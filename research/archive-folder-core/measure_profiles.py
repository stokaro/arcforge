"""Collect three warm trials per ZIP layout using a compiled check.rs."""

import argparse
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import sys
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def trial(binary, archive, profile):
    result = subprocess.run([binary, archive, profile], text=True,
                            stdout=subprocess.PIPE, check=True, timeout=180)
    rows = result.stdout.splitlines()
    if rows.count("budget_bytes 4096 rejected_start 1 verified_reads 1003") != 1:
        raise ValueError(f"{archive.name} lacks a complete read check")
    times = {}
    singles = {}
    for line in rows:
        key, *parts = line.split()
        if key == "session_ns":
            times.update({f"{parts[i]}_ns": int(parts[i + 1]) for i in range(0, 6, 2)})
        elif key == "session_us":
            singles[parts[0]] = int(parts[1])
        elif key.endswith("_us"):
            times[key] = int(parts[0])
    if set(singles) != {"0", "99999", "50000"} or set(times) != {
        "list_us", "folder_us", "walk_lookup_us", "start_us", "random_1000_us",
        "p50_ns", "p95_ns", "max_ns",
    }:
        raise ValueError(f"{archive.name} lacks measurements")
    return {"layout": archive.stem, "individual_us": singles, **times}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("profile", choices=["macos", "windows", "linux"])
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        generator = Path(__file__).with_name("make_fixtures.py")
        subprocess.run([sys.executable, "-B", generator, root], check=True, stdout=sys.stderr)
        layouts = [root / "tree.zip", root / "flat.zip"]
        fingerprints = {p.name: digest(p) for p in layouts}
        for path in layouts:
            trial(binary, path, args.profile)
        trials = []
        for _ in range(3):
            trials.extend(trial(binary, path, args.profile) for path in layouts)
            layouts.reverse()
        if any(fingerprints[p.name] != digest(p) for p in layouts):
            raise ValueError("the ZIP bytes changed during the trials")
        print(json.dumps({
            "profile": args.profile, "host": platform.system(), "machine": platform.machine(),
            "binary_sha256": digest(binary), "sha256": fingerprints, "trials": trials,
        }))


if __name__ == "__main__":
    main()
