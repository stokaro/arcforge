#!/usr/bin/env python3
"""Measure the #545 scratch-file experiment with generated entries only."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import tarfile
import tempfile
import zipfile


TEST = "archive::preview_spool_research::preview_spool_yields_a_pending_page_and_cleans_up"
MIB = 1024 * 1024


def write_blocks(path, count):
    with path.open("wb") as stream:
        for index in range(count):
            heading = f"Block {index:04d}\n".encode()
            line = b"ArcForge preview research text.\n"
            content = line * (MIB // len(line) + 1)
            stream.write(heading)
            stream.write(content[: MIB - len(heading)])


def zip_entry(destination, source, method):
    with zipfile.ZipFile(destination, "w", compression=method, compresslevel=1) as archive:
        archive.write(source, "Preview.txt")


def tar_entries(destination, entries):
    with destination.open("wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|") as archive:
            for path, name in entries:
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                with path.open("rb") as stream:
                    archive.addfile(member, stream)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def measure(executable, archive, scratch, cancel):
    env = dict(os.environ, LC_ALL="C")
    env["ARCFORGE_PREVIEW_PROBE_ARCHIVE"] = str(archive)
    env["ARCFORGE_PREVIEW_PROBE_ROOT"] = str(scratch)
    env.pop("ARCFORGE_PREVIEW_PROBE_CANCEL", None)
    if cancel:
        env["ARCFORGE_PREVIEW_PROBE_CANCEL"] = "1"
    if platform.system() == "Darwin":
        timer = ["/usr/bin/time", "-l"]
        memory = r"^\s*(\d+)\s+maximum resident set size"
        unit = 1
    elif platform.system() == "Linux":
        timer = ["/usr/bin/time", "-f", "peak_kib=%M"]
        memory = r"^peak_kib=(\d+)"
        unit = 1024
    else:
        raise SystemExit("The replay needs macOS or GNU time on Linux.")
    run = subprocess.run(
        [*timer, str(executable), "--ignored", "--exact", TEST, "--nocapture"],
        capture_output=True,
        text=True,
        env=env,
        timeout=120,
        check=False,
    )
    if run.returncode:
        raise RuntimeError(run.stdout + run.stderr)
    report = next(json.loads(line) for line in run.stdout.splitlines() if line.startswith("{"))
    report["max_resident_bytes"] = int(re.search(memory, run.stderr, re.MULTILINE)[1]) * unit
    report["expected_cancel"] = cancel
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--test-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--repetitions", type=int, default=3)
    args = parser.parse_args()
    if args.repetitions < 1:
        parser.error("--repetitions must be positive")
    executable = args.test_binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="arcforge-preview-probe-", dir=args.scratch) as root:
        scratch = Path(root)
        payload, earlier = scratch / "payload.txt", scratch / "earlier.txt"
        write_blocks(payload, 96)
        write_blocks(earlier, 64)
        stored, deflated = scratch / "stored.zip", scratch / "deflated.zip"
        late_tar = scratch / "late.tar.gz"
        zip_entry(stored, payload, zipfile.ZIP_STORED)
        zip_entry(deflated, payload, zipfile.ZIP_DEFLATED)
        tar_entries(late_tar, [(earlier, "Earlier.txt"), (payload, "Preview.txt")])

        results = []
        for archive in (stored, deflated, late_tar):
            before = digest(archive)
            samples = [
                measure(executable, archive, scratch, cancel)
                for _ in range(args.repetitions)
                for cancel in (False, True)
            ]
            if digest(archive) != before or any((scratch / "sessions").iterdir()):
                raise RuntimeError("The source changed or a session survived the experiment.")
            results.append(
                {"fixture": archive.name, "archive_bytes": archive.stat().st_size, "samples": samples}
            )

        print(json.dumps({"system": platform.system(), "machine": platform.machine(), "results": results}, indent=2))


if __name__ == "__main__":
    main()
