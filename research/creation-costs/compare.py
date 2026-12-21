"""Compare two local afc builds against a fixed Rust 1.65.0 input.

Use the same folder and storage for the two commands. Each timed invocation
creates its own output. Outside the timed window check every byte against
the known archive, and delete only that invocation's output.
"""

import argparse
from contextlib import nullcontext
import filecmp
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time


def read_markers(log):
    log.seek(0)
    samples, spill, flushes = {}, {}, []
    fields = {}
    for line in log:
        event, *rest = line.split()
        if event in ("sample", "spill"):
            label, *values = rest
            rows = samples if event == "sample" else spill
            if label in rows or len(values) != 3:
                raise ValueError(f"unexpected {event} row for {label}")
            rows[label] = list(map(int, values))
        elif event == "sync":
            flushes.append(int(rest[0]))
        elif event in ("inventory", "streamed"):
            fields[event] = list(map(int, rest))
        else:
            raise ValueError("unexpected diagnostic or command output")
    if "result" not in samples or samples.keys() != spill.keys() or not flushes:
        raise ValueError("missing samples or sync counts")
    if "streamed" in fields and spill["result"][0] != 0:
        raise ValueError("private plan or index remained open at return")
    return dict(phases=samples, private_bytes=spill, sync_ns=flushes, **fields)


def measure(cli, root, source, kind, reference=None, phases=False):
    with tempfile.TemporaryDirectory(dir=root) as work:
        path = Path(work) / ("result." + kind)
        capture = tempfile.TemporaryFile(mode="w+t", dir=work) if phases else nullcontext()
        with capture as log:
            started = time.monotonic_ns()
            with subprocess.Popen([cli, "create", path, source], cwd=root,
                                  stdout=subprocess.DEVNULL, stderr=log) as command:
                _, status, usage = os.wait4(command.pid, 0)
                elapsed = time.monotonic_ns() - started
                command.returncode = os.waitstatus_to_exitcode(status)
                if command.returncode:
                    raise RuntimeError(f"afc exited with code {command.returncode}")
            markers = read_markers(log) if phases else {}
        size = path.stat().st_size
        if reference is not None:
            if not filecmp.cmp(reference, path, shallow=False):
                raise ValueError(f"{kind} bytes differ from the reference")
        return {"elapsed_ns": elapsed, "user_s": usage.ru_utime,
                "system_s": usage.ru_stime, "rss_bytes": usage.ru_maxrss *
                (1 if platform.system() == "Darwin" else 1024), "bytes": size, **markers}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd())
    parser.add_argument("--old", type=Path, required=True)
    parser.add_argument("--new", type=Path, required=True)
    parser.add_argument("--rounds", default=10, type=int)
    parser.add_argument("--warmup", default=2, type=int)
    parser.add_argument("--case", action="append", choices=["tar", "zip", "tar.gz"])
    parser.add_argument("--phases", action="store_true", help="both binaries were built using observe.py")
    args = parser.parse_args()
    if args.rounds < 1 or args.warmup < 0:
        parser.error("use positive rounds and a nonnegative warmup")
    root = args.root.resolve()
    data = {"system": platform.system(), "machine": platform.machine(),
            "instrumented": args.phases, "warmup": args.warmup, "rounds": args.rounds, "cases": {}}
    for kind in args.case or ["tar", "tar.gz", "zip"]:
        source = "rust" if kind == "tar" else "compiler"
        reference = root / ("baseline." + kind)
        if not reference.is_file():
            raise ValueError(f"missing reference {reference}")
        trials = data["cases"][kind] = {"old": [], "new": []}
        pair = [("old", args.old.resolve()), ("new", args.new.resolve())]
        for n in range(-args.warmup, args.rounds):
            for label, cli in (pair if n % 2 == 0 else reversed(pair)):
                result = measure(cli, root, source, kind, reference, args.phases)
                if n >= 0:
                    trials[label].append(result)
        for label, rows in trials.items():
            print(kind, label, statistics.median(r["elapsed_ns"] for r in rows) / 1e6,
                  max(r["rss_bytes"] for r in rows), file=sys.stderr, flush=True)
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
