#!/usr/bin/env python3
"""Measure #545 positional and scratch-file previews with generated entries."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile


TEST = "archive::preview_spool_research::preview_spool_yields_a_pending_page_and_cleans_up"
RANGE_TEST = "archive::provider::preview_range_research::stored_range_reads_only_requested_windows"
RANGE_GUARDS = (
    "archive::provider::preview_range_research::stored_range_rejects_replaced_sources_and_compressed_entries"
)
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


def gzip_entry(destination, source):
    with (
        source.open("rb") as stream,
        destination.open("wb") as raw,
        gzip.GzipFile(filename=source.name, fileobj=raw, mode="wb", mtime=0) as compressed,
    ):
        shutil.copyfileobj(stream, compressed, length=MIB)


def tar_entries(destination, entries):
    with destination.open("wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|") as archive:
            for path, name in entries:
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                with path.open("rb") as stream:
                    archive.addfile(member, stream)


def solid_sevenz(cli, destination, entries):
    subprocess.run(
        [
            str(cli), "create", "--output", str(destination), "--format", "7z",
            "--solid", "--level", "1", "--",
            *(path.name for path in entries),
        ],
        cwd=destination.parent,
        capture_output=True,
        text=True,
        timeout=120,
        check=True,
    )


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def measure(executable, archive, scratch, cancel=False, *, test=TEST, deflated=None):
    env = dict(os.environ, LC_ALL="C")
    env["ARCFORGE_PREVIEW_PROBE_ARCHIVE"] = str(archive)
    env["ARCFORGE_PREVIEW_PROBE_ROOT"] = str(scratch)
    env.pop("ARCFORGE_PREVIEW_PROBE_CANCEL", None)
    if cancel:
        env["ARCFORGE_PREVIEW_PROBE_CANCEL"] = "1"
    if deflated is not None:
        env["ARCFORGE_PREVIEW_PROBE_DEFLATED"] = str(deflated)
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
        [*timer, str(executable), "--ignored", "--exact", test, "--nocapture"],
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
    parser.add_argument("--ranges-only", action="store_true")
    parser.add_argument("--arcforge-cli", type=Path, help="also measure a solid 7z made by ArcForge")
    args = parser.parse_args()
    if args.arcforge_cli and args.ranges_only:
        parser.error("--arcforge-cli requires the spool samples")
    if args.repetitions < 1:
        parser.error("--repetitions must be positive")
    executable = args.test_binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="arcforge-preview-probe-", dir=args.scratch) as root:
        scratch = Path(root)
        payload = scratch / "Preview.txt"
        write_blocks(payload, 96)
        stored, deflated = scratch / "stored.zip", scratch / "deflated.zip"
        zip_entry(stored, payload, zipfile.ZIP_STORED)
        zip_entry(deflated, payload, zipfile.ZIP_DEFLATED)
        inputs = [stored, deflated]
        if not args.ranges_only:
            earlier = scratch / "Earlier.txt"
            late_tar = scratch / "late.tar.gz"
            write_blocks(earlier, 64)
            tar_entries(late_tar, [(earlier, "Earlier.txt"), (payload, "Preview.txt")])
            unknown_gzip = scratch / "Preview.txt.gz"
            gzip_entry(unknown_gzip, payload)
            inputs.extend((late_tar, unknown_gzip))
            if args.arcforge_cli:
                late_sevenz = scratch / "late.7z"
                solid_sevenz(args.arcforge_cli.resolve(strict=True), late_sevenz, (earlier, payload))
                inputs.append(late_sevenz)
        before = {archive: digest(archive) for archive in inputs}

        ranges = [
            measure(executable, stored, scratch, test=RANGE_TEST)
            for _ in range(args.repetitions)
        ]
        guards = measure(executable, stored, scratch, test=RANGE_GUARDS, deflated=deflated)
        results = []
        if not args.ranges_only:
            for archive in inputs:
                samples = [
                    measure(executable, archive, scratch, cancel)
                    for _ in range(args.repetitions)
                    for cancel in (False, True)
                ]
                results.append(
                    {"fixture": archive.name, "archive_bytes": archive.stat().st_size, "samples": samples}
                )

        if any(digest(archive) != fingerprint for archive, fingerprint in before.items()):
            raise RuntimeError("The source changed.")
        if any((scratch / "sessions").iterdir()):
            raise RuntimeError("A session survived the experiment.")
        print(json.dumps({
            "system": platform.system(),
            "machine": platform.machine(),
            "stored_range": ranges,
            "range_guards": guards,
            "results": results,
        }, indent=2))


if __name__ == "__main__":
    main()
