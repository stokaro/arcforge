#!/usr/bin/env python3
"""Measure a real afc mount. Supply a release CLI and an unused report path."""

import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from verify_linux_archive_mount import mounted, require

COUNTS = (1_000, 100_000)
PASSES = 5


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def memory(pid):
    fields = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith(("VmHWM:", "VmRSS:")):
            key, value, unit = line.split()
            require(unit == "kB", "unknown process memory units")
            fields[key[:-1]] = int(value)
    require(len(fields) == 2, "missing resident set data")
    return fields


def payload(index):
    return f"entry {index:06d} xyz\n".encode("ascii") * 8


def timed_read(parent, index):
    name = parent / f"{index:06d}.txt"
    then = perf_counter_ns()
    data = name.read_bytes()
    elapsed = perf_counter_ns() - then
    require(data == payload(index), f"wrong content at entry {index}")
    return elapsed


def cache(root):
    return [p.read_bytes() for p in (root / "private").rglob("payload")]


def measure(cli, root, count):
    archive = root / f"deflate-{count}.zip"
    info = {"files": count, "archive_sha256": sha(archive)}
    then = perf_counter_ns()
    with mounted(cli, root, archive, idle=180) as (point, child):
        info["ready_ns"] = perf_counter_ns() - then
        info["ready_kib"] = memory(child.pid)
        parent = point / "files"
        require(not cache(root), "mounting extracted data")
        info["last_ns"] = timed_read(parent, count - 1)
        require(cache(root) == [payload(count - 1)], "first read prepared other files")
        hits = [timed_read(parent, count - 1) for _ in range(100)]
        info["repeat_median_ns"] = statistics.median(hits)
        info["repeat_p95_ns"] = sorted(hits)[94]
        then = perf_counter_ns()
        entries = os.listdir(parent)
        info["list_ns"] = perf_counter_ns() - then
        require(len(entries) == count, "wrong directory length")
        require(set(entries) == {f"{i:06d}.txt" for i in range(count)}, "wrong directory names")
        require(cache(root) == [payload(count - 1)], "listing extracted data")
        info["list_kib"] = memory(child.pid)

        # The prime step visits distinct files for both archive sizes.
        indices = [(i * 997) % count for i in range(128)]
        require((count - 1) not in indices and len(set(indices)) == len(indices), "bad sample")
        times = [timed_read(parent, index) for index in indices]
        info["miss_median_ns"] = statistics.median(times)
        info["miss_p95_ns"] = sorted(times)[121]
        copies = cache(root)
        require(len(copies) == 64 and set(copies) == {payload(i) for i in indices[-64:]},
                "cache did not retain only the last 64 files")

        # Keep timing separate from correctness stress. Overlap reads of the
        # same entries with eviction, including the entry that was read first.
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda i: timed_read(parent, i), [count - 1, *indices] * 2))
        copies = cache(root)
        require(len(copies) == len(set(copies)) == 64, "cache count after concurrent reads")
        info["cache_bytes"] = sum(map(len, copies))
        info["final_kib"] = memory(child.pid)
        subprocess.run(["fusermount3", "-u", point], check=True, timeout=10)
        out, err = child.communicate(timeout=10)
        require(child.returncode == 0 and not out and not err, (child.returncode, out, err))
    require(sha(archive) == info["archive_sha256"], "archive changed")
    return info


def run(cli, report):
    require(os.geteuid() != 0, "use an ordinary user account")
    require(Path("/dev/fuse").is_char_device(), "missing FUSE device")
    require(not report.exists(), "choose a new report")
    root = Path(tempfile.mkdtemp(prefix="folder-reads-")).resolve()
    data = {
        "machine": platform.machine(),
        "kernel": platform.release(),
        "python": platform.python_version(),
        "cli_sha256": sha(cli),
        "trials": [],
    }
    try:
        (root / "runtime").mkdir(mode=0o700)
        (root / "private").mkdir(mode=0o700)
        subprocess.run([sys.executable, "-IB", ROOT / "research/archive-folder-core/make_deflated.py",
                        root], check=True)
        for turn in range(PASSES):
            for count in (COUNTS if turn % 2 == 0 else reversed(COUNTS)):
                trial = measure(cli, root, count)
                data["trials"].append(trial)
                print(json.dumps(trial), flush=True)
        with report.open("x", encoding="utf-8") as output:
            json.dump(data, output, indent=2)
            output.write("\n")
    finally:
        if not any(path.is_mount() for path in (root / "runtime/arcforge").glob("archive-*")):
            shutil.rmtree(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    run(args.cli.resolve(strict=True), args.report)
