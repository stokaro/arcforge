#!/usr/bin/env python3
"""Compare two afc builds and ouch on one fixed, trusted Info-ZIP input.

Run each permutation once per block. Time only the process. Inspect the
output in the first and last groups, then remove each private trial tree.
If needed, apply a timeout to the whole command, outside the measurements.
"""

import argparse
import itertools
import json
import os
from pathlib import Path
import random
import statistics
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import benchmark_ouch_comparison as comparison


def summarize(times):
    return {"mean_ms": statistics.mean(times), "median_ms": statistics.median(times),
            "sd_ms": statistics.stdev(times), "min_ms": min(times), "max_ms": max(times)}


def paired_interval(after, other):
    """Percentile interval on the ratio of means, resampling whole groups."""
    rng = random.Random(890)
    pairs = list(zip(after, other, strict=True))
    ratios = []
    for _ in range(10_000):
        sample = rng.choices(pairs, k=len(pairs))
        a, b = zip(*sample)
        ratios.append(sum(a) / sum(b))
    ratios.sort()
    return {"ratio": sum(after) / sum(other), "low": ratios[249], "high": ratios[9749]}


def call_counts(work, archive, root, expected, metadata, details, commands):
    """Count all threads outside the timed runs, including rejected syscalls."""
    records = {}
    env = dict(os.environ, LC_ALL="C", TZ="UTC")
    for label, command in commands.items():
        for preserve in (False, True):
            with tempfile.TemporaryDirectory(dir=work) as folder:
                run = command if preserve else command[:-1]
                subprocess.run(["strace", "-c", "-f", "-qq", "-o", "calls.txt", *run],
                               cwd=folder, env=env, check=True, stdout=subprocess.DEVNULL,
                               stdin=subprocess.DEVNULL, timeout=600)
                lines = (Path(folder) / "calls.txt").read_text().strip().splitlines()
                if not lines or not lines[-1].endswith("total"):
                    raise ValueError("Missing strace total")
                count = sum(int(line.split()[3]) for line in lines[2:-2])
                if int(lines[-1].split()[3]) != count:
                    raise ValueError("Incomplete strace summary")
                output = Path(folder) / "trial"
                if comparison.extracted_inventory(output, root) != expected:
                    raise ValueError(f"{label} output differs from the archive")
                fields = comparison.extracted_metadata(output, metadata) if preserve else {}
                if preserve and fields["mismatches"]:
                    raise ValueError(f"{label} failed the metadata check")
                key = label + ("-preserve" if preserve else "-default")
                records[key] = {"total": count, "content": True, **fields, "strace": lines}
    if comparison.file_sha256(archive) != details["sha256"]:
        raise ValueError("The reference archive changed")
    return {"input": details, "entries": len(expected), "calls": records,
            "binaries": {name: comparison.file_sha256(Path(command[0]))
                         for name, command in commands.items()}}


def measure(args):
    archive = args.archive.resolve(strict=True)
    expected, details = comparison.archive_details(archive, "zip")
    metadata = comparison.archive_metadata(archive, "zip")
    roots = {name.split("/")[0] for name in expected}
    if len(roots) != 1:
        raise ValueError("Expected the compiler tree in one folder")
    root, = roots
    before, after, ouch = (str(path.resolve(strict=True)) for path in
                           (args.before, args.after, args.ouch))
    commands = {
        "before": [before, "extract", str(archive), "-o", "trial", "--preserve-metadata"],
        "after": [after, "extract", str(archive), "-o", "trial", "--preserve-metadata"],
        "ouch": [ouch, "decompress", str(archive), "--dir", "trial"],
        "quiet": [ouch, "decompress", "--quiet", str(archive), "--dir", "trial"],
    }
    if args.calls:
        return call_counts(args.work, archive, root, expected, metadata, details,
                           {name: commands[name] for name in ("before", "after")})
    rng = random.Random(890)
    orders = []
    for _ in range(args.blocks):
        block = list(itertools.permutations(commands))
        rng.shuffle(block)
        orders.extend(block)
    times = {key: [] for key in commands}
    checks = []
    env = dict(os.environ, LC_ALL="C", TZ="UTC")
    start = os.getloadavg()
    for index, order in enumerate(orders[:4] + orders, -4):
        for key in order:
            with tempfile.TemporaryDirectory(dir=args.work) as folder:
                # A subprocess timeout makes CPython 3.13 poll for exit on Linux.
                # Its 50 ms polling interval can dominate the measured difference.
                begin = time.perf_counter_ns()
                subprocess.run(commands[key], cwd=folder, env=env, check=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               stdin=subprocess.DEVNULL)
                elapsed = (time.perf_counter_ns() - begin) / 1e6
                if index >= 0:
                    times[key].append(elapsed)
                if index in (0, len(orders) - 1):
                    output = Path(folder) / "trial"
                    if comparison.extracted_inventory(output, root) != expected:
                        raise ValueError(f"{key} output differs from the archive")
                    fields = comparison.extracted_metadata(output, metadata)
                    if key in ("before", "after") and fields["mismatches"]:
                        raise ValueError(f"{key} failed the metadata check")
                    checks.append({"group": index, "tool": key, "content": True, **fields})
    if comparison.file_sha256(archive) != details["sha256"]:
        raise ValueError("The reference archive changed")
    return {"input": details, "entries": len(expected), "checks": checks,
            "binaries": {key: comparison.file_sha256(Path(commands[key][0]))
                         for key in ("before", "after", "ouch")},
            "load": [start, os.getloadavg()], "warmups": 4, "orders": orders,
            "wall_ms": times, "summary": {k: summarize(v) for k, v in times.items()},
            "after_vs": {k: paired_interval(times["after"], times[k])
                         for k in ("before", "ouch", "quiet")}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "ouch", "archive", "work"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--blocks", type=int, default=1)
    parser.add_argument("--calls", action="store_true", help="Count Linux calls instead of timing")
    args = parser.parse_args()
    if args.blocks < 1:
        parser.error("--blocks must be positive")
    os.umask(0o022)
    print(json.dumps(measure(args), indent=2))
