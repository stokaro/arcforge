"""Measure ZIP creation with a serial baseline and bounded worker counts.

Run inside a new benchmark directory containing only the public compiler/
fixture. Generated inputs, scratch folders and output archives are temporary.
Run with -B so imports do not modify an exported checkout.
"""

import argparse
from collections import Counter
import contextlib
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

from validate import TREES, attributes, check, compare_attributes, comparison


SIZES = ("compiler", "mixed", "noise", "single", "tiny")
MIB = 1024 * 1024


@contextlib.contextmanager
def fixture(base, name):
    if name == "compiler":
        yield base
        return
    rng = random.Random(889)
    with tempfile.TemporaryDirectory(dir=base) as directory:
        root = Path(directory)
        src = root / name
        src.mkdir()
        if name == "single":
            (src / "one.bin").write_bytes(rng.randbytes(12 * MIB))
        elif name == "noise":
            for i in range(64):
                (src / f"{i:02}.bin").write_bytes(rng.randbytes(MIB // 4))
        elif name == "tiny":
            for i in range(5):
                (src / f"{i}.txt").write_bytes(b"line\n" * i)
        else:
            (src / "empty").mkdir()
            (src / "020.txt").write_bytes(b"plain text\n" * 250_000)
            (src / "094.dat").write_bytes(rng.randbytes(3 * MIB))
            for i in range(128):
                count = rng.randint(8, 160) * 1024
                block = rng.randbytes(4096 if i % 4 else count)
                (src / f"{i:03}.log").write_bytes((block * (1 + count // len(block)))[:count])
        for path in itertools.chain(src.iterdir(), [src]):
            path.chmod(0o755 if path.is_dir() else 0o644)
            os.utime(path, (1700000000, 1700000000))
        yield root


def stored(root):
    # A stage can acquire its final name between two stats. Count one
    # file once even when the publication links it at both names.
    sizes = {}
    for item in root.rglob("*"):
        try:
            if item.is_file():
                stat = item.stat()
                sizes[(stat.st_dev, stat.st_ino)] = stat.st_size
        except FileNotFoundError:
            pass
    return sum(sizes.values())


def run(executable, source, root, key, checks, sample=False):
    with tempfile.TemporaryDirectory(dir=root) as work:
        target = Path(work) / "output.zip"
        scratch = Path(work) / "tmp"
        scratch.mkdir(mode=0o700)
        env = dict(os.environ, TMPDIR=str(scratch), TZ="UTC", COPYFILE_DISABLE="1")
        env.pop("ARCFORGE_ZIP_THREADS", None)
        if key.isdigit():
            env["ARCFORGE_ZIP_THREADS"] = key
        argv = ([executable, "compress", source, target] if key == "ouch"
                else [executable, "create", target, source])
        temp_peak = all_peak = 0
        start = time.monotonic_ns()
        with subprocess.Popen(argv, cwd=root, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as command:
            if sample:
                while command.poll() is None:
                    temp_peak = max(temp_peak, stored(scratch))
                    all_peak = max(all_peak, stored(target.parent))
                    time.sleep(.002)
            else:
                _, status, usage = os.wait4(command.pid, 0)
                elapsed = time.monotonic_ns() - start
                command.returncode = os.waitstatus_to_exitcode(status)
            check(command.returncode == 0, f"{key} returned {command.returncode}")
        size = target.stat().st_size
        check(not stored(scratch), "temporary payload survived creation")
        check(set(target.parent.iterdir()) == {scratch, target}, "unexpected stage")
        if key == "ouch" or sample:
            actual, details = comparison.archive_details(target, "zip")
            check(actual == checks["tree"], "different ZIP contents")
        if key != "ouch":
            digest = comparison.file_sha256(target)
            check(digest == checks.setdefault("sha256", digest), "different ZIP bytes")
            if sample:
                compare_attributes(checks["attributes"], comparison.archive_metadata(target, "zip"))
        if sample:
            subprocess.run(["unzip", "-tqq", target], check=True, env=env)
            return {"archive_bytes": size, "private_peak": temp_peak,
                    "stage_and_scratch_peak": max(size, all_peak), "methods": details["zip_methods"]}
        return {"elapsed_ns": elapsed, "user_s": usage.ru_utime, "system_s": usage.ru_stime,
                "rss_bytes": usage.ru_maxrss * (1 if platform.system() == "Darwin" else 1024),
                "bytes": size}


def measure(args, name, maximum):
    with fixture(args.root.resolve(), name) as root:
        tree = comparison.tree_inventory(root / name, name)
        digest = comparison.inventory_digest(tree)
        if name in TREES:
            check(digest == TREES[name], f"unexpected {name} tree")
        checks = {"tree": tree, "attributes": attributes(root, tree)}
        commands = {"old": args.before.resolve()}
        for count in (1, 2, 4, maximum):
            commands[str(count)] = args.cli.resolve()
        commands["ouch"] = args.ouch.resolve()
        disk = {k: run(v, name, root, k, checks, True) for k, v in commands.items()}
        result = {"inventory": digest, "counts": dict(Counter(kind for kind, _ in tree.values())),
                  "afc_sha256": checks["sha256"], "disk": disk, "orders": [],
                  "rows": {k: [] for k in commands}, "load_before": os.getloadavg()[0]}
        rng = random.Random(889)
        for i in range(args.rounds + 2):
            order = list(commands)
            rng.shuffle(order)
            if i >= 2:
                result["orders"].append(order)
            for key in order:
                row = run(commands[key], name, root, key, checks)
                if i >= 2:
                    result["rows"][key].append(row)
        result["load_after"] = os.getloadavg()[0]
        print(name, {k: round(statistics.median(r["elapsed_ns"] for r in rows) / 1e6, 2)
                     for k, rows in result["rows"].items()}, file=sys.stderr, flush=True)
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "before", "cli", "ouch"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--case", action="append", choices=SIZES)
    args = parser.parse_args()
    version = subprocess.check_output([args.ouch, "--version"], text=True).strip()
    check(version.split()[-1] == "0.8.3", "ouch 0.8.3 is required")
    logical = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count()
    check(args.rounds > 0 and logical >= 4, "need a positive count and at least four CPUs")
    maximum = min(logical, 8)
    report = {"system": platform.system(), "machine": platform.machine(), "ouch": version,
              "cpu_count": logical, "cap": maximum, "warmups": 2, "rounds": args.rounds,
              "cases": {n: measure(args, n, maximum) for n in args.case or SIZES}}
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
