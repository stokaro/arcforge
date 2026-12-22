#!/usr/bin/env python3
"""Compare how builds of afc serve large files from a mounted archive.

Usage: measure_linux.py FOLDER afc-before afc-after

FOLDER needs about 25 GiB on a real disk. The archives stay there for the
next run. Each mount starts with an empty cache. The archive itself is in the
page cache.
"""

import json
import os
import random
import shutil
import subprocess
import sys
import time
from pathlib import Path

MIB = 1 << 20
SIZES = {"1 MiB": MIB, "1 GiB": 1 << 30, "4 GiB": 4 << 30}


def archives(folder: Path, afc: str) -> dict[str, Path]:
    made = {}
    for label, size in SIZES.items():
        name = label.replace(" ", "")
        source = folder / f"{name}.bin"
        made |= {
            f"{kind}, {label}": folder / f"{name}.{kind}" for kind in ("zip", "7z", "tar.gz")
        }
        todo = [k for k in ("zip", "7z", "tar.gz") if not (folder / f"{name}.{k}").exists()]
        if not todo:
            continue
        # Half of each block repeats, so that every decoder has work.
        chance = random.Random(size)
        with source.open("wb") as out:
            for _ in range(size // MIB):
                out.write(chance.randbytes(MIB // 4).hex().encode() + bytes(MIB // 2))
        for kind in todo:
            subprocess.run(
                [afc, "create", folder / f"{name}.{kind}", source], check=True, stdout=subprocess.DEVNULL
            )
        source.unlink()
    return made


def stats(pid: int) -> tuple[int, int]:
    memory = next(
        int(line.split()[1]) * 1024
        for line in Path(f"/proc/{pid}/status").read_text().splitlines()
        if line.startswith("VmHWM")
    )
    written = next(
        int(line.split()[1])
        for line in Path(f"/proc/{pid}/io").read_text().splitlines()
        if line.startswith("write_bytes")
    )
    return memory, written


def measure(afc: str, archive: Path, jump: bool) -> str:
    env = {k: v for k, v in os.environ.items() if k != "TMPDIR"}
    child = subprocess.Popen(
        [afc, "mount", "--json", archive], env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True
    )
    try:
        point = Path(json.loads(child.stdout.readline())["data"]["path"])
        file = next(path for path in point.rglob("*") if path.is_file())
        size = file.stat().st_size
        start = time.monotonic()
        try:
            with file.open("rb", buffering=0) as data:
                count = len(data.read(4096))
                first = time.monotonic() - start
                if jump:
                    data.seek(-4096, os.SEEK_END)
                    assert len(data.read(4096)) == 4096
                else:
                    while part := data.read(MIB):
                        count += len(part)
                    assert count == size, (count, size)
        except OSError as error:
            return f"| {os.strerror(error.errno)} | | | |"
        total = time.monotonic() - start
        memory, written = stats(child.pid)
        return f"| {first:.3f} s | {total:.2f} s | {written / MIB:,.0f} MiB | {memory / MIB:.0f} MiB |"
    finally:
        child.terminate()
        child.wait()


def main() -> None:
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    builds = sys.argv[2:]
    made = archives(folder, builds[-1])
    for jump in (False, True):
        print("\nFirst 4 KiB, then the last 4 KiB\n" if jump else "\nThe whole file in order\n")
        print("| Archive | Build | First bytes | Total | Written to disk | Peak memory |")
        print("| --- | --- | --- | --- | --- | --- |")
        for label, archive in made.items():
            with archive.open("rb") as data:
                shutil.copyfileobj(data, open(os.devnull, "wb"), MIB)
            for build in builds:
                print(f"| {label} | {Path(build).name} {measure(build, archive, jump)}", flush=True)


main()
