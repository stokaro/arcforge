"""Rotate two afc builds and ouch over the same archive creation inputs.

Compare the tools' usual commands. Direct file and mode checks for the afc
reference live in validate.py. Verify each timed output outside the clock.
"""

import argparse
import filecmp
import itertools
import json
import os
from pathlib import Path
import platform
import random
import statistics
import subprocess
import sys
import tempfile
import time

from validate import TREES, check, comparison


def trial(root, executable, source, kind, expected, competitor):
    with tempfile.TemporaryDirectory(dir=root) as work:
        path = Path(work) / ("output." + kind)
        argv = ([executable, "compress", source, path] if competitor
                else [executable, "create", path, source])
        start = time.monotonic_ns()
        with subprocess.Popen(argv, cwd=root, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as command:
            _, status, usage = os.wait4(command.pid, 0)
            elapsed = time.monotonic_ns() - start
            command.returncode = os.waitstatus_to_exitcode(status)
            check(command.returncode == 0, f"{executable.name} returned {command.returncode}")
        if competitor:
            actual, _ = comparison.archive_details(path, kind)
            check(expected == actual, "competitor archive did not round-trip")
        else:
            check(filecmp.cmp(root / ("baseline." + kind), path, shallow=False),
                  "output differs from the checked reference archive")
        return {"elapsed_ns": elapsed, "user_s": usage.ru_utime, "system_s": usage.ru_stime,
                "rss_bytes": usage.ru_maxrss * (1 if platform.system() == "Darwin" else 1024),
                "bytes": path.stat().st_size}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd())
    for name in ("old", "new", "ouch"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--case", action="append", choices=("tar", "tar.gz", "zip"))
    parser.add_argument("--blocks", type=int, default=2, help="six permutations per block")
    args = parser.parse_args()
    if args.blocks < 1:
        parser.error("--blocks must be positive")
    root = args.root.resolve()
    tools = {name: getattr(args, name).resolve() for name in ("old", "new", "ouch")}
    version = subprocess.check_output([tools["ouch"], "--version"], text=True).strip()
    check(version.split()[-1] == "0.8.3", "ouch 0.8.3 is required")
    result = {"system": platform.system(), "machine": platform.machine(), "ouch": version,
              "cpu_count": os.cpu_count(), "warmups": 2, "blocks": args.blocks, "cases": {}}
    rng = random.Random(886)
    for kind in args.case or ["tar", "tar.gz", "zip"]:
        source = "rust" if kind == "tar" else "compiler"
        expected = comparison.tree_inventory(root / source, source)
        check(comparison.inventory_digest(expected) == TREES[source], "unexpected reference tree")
        actual, _ = comparison.archive_details(root / ("baseline." + kind), kind)
        check(expected == actual, "bad reference archive")
        orders = [list(tools), list(reversed(tools))]
        for _ in range(args.blocks):
            block = list(itertools.permutations(tools))
            rng.shuffle(block)
            orders.extend(block)
        rows = {name: [] for name in tools}
        record = {"orders": orders[2:], "rows": rows, "load_before": os.getloadavg()[0]}
        for index, order in enumerate(orders):
            for name in order:
                row = trial(root, tools[name], source, kind, expected, name == "ouch")
                if index >= 2:
                    rows[name].append(row)
        record["load_after"] = os.getloadavg()[0]
        result["cases"][kind] = record
        print(kind, {k: round(statistics.median(r["elapsed_ns"] for r in v) / 1e6, 2)
                     for k, v in rows.items()}, file=sys.stderr, flush=True)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
