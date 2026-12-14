#!/usr/bin/env python3
"""Measure checked range, private spool and whole-entry raster preview on macOS."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

from probe_macos_pdf_ranges import measure
from probe_preview_spool import digest


MODULE = "preview_image::research"
RASTERS = ("Preview.jpg", "Preview.png", "Preview.tif")
MODES = ("whole", "stored", "spooled")
MIB = 1024 * 1024


def args_for(binary, test):
    return [binary, "--ignored", "--exact", f"{MODULE}::{test}", "--nocapture"]


def package(destination, source, method):
    with zipfile.ZipFile(destination, "w", compression=method, compresslevel=1) as archive:
        archive.write(source, arcname=source.name)


def observe(binary, archive, mode, root, member_bytes):
    prefix = "ARCFORGE_RASTER_RESEARCH "
    with tempfile.TemporaryDirectory(prefix="sample-", dir=root) as temporary:
        env = dict(os.environ, TMPDIR=temporary, ARCFORGE_RASTER_PROBE_ARCHIVE=str(archive),
                   ARCFORGE_RASTER_PROBE_MODE=mode)
        output, peak = measure(args_for(binary, "measure_raster_preview"), env=env)
        lines = [line.partition(prefix)[2] for line in output.splitlines() if prefix in line]
        if len(lines) != 1:
            raise RuntimeError(f"expected one raster measurement: {output.strip()}")
        report = json.loads(lines[0])
        if any(Path(temporary).glob("arcforge-*/session-*")):
            raise RuntimeError("a private test session survived")
    if report["member_bytes"] != member_bytes or report["mode"] != mode:
        raise RuntimeError(f"unexpected raster measurement: {report}")
    if report["integrity"] != ("partial" if mode == "stored" else "verified"):
        raise RuntimeError(f"unexpected verification state: {report}")
    if report["materialized_bytes"] != (0 if mode == "stored" else member_bytes):
        raise RuntimeError(f"unexpected original bytes acquired: {report}")
    if mode != "whole" and not (0 < report["largest_range_read"] <= 128 * 1024):
        raise RuntimeError(f"unexpected range read: {report}")
    report["peak_rss_bytes"] = peak
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--test-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    binary = args.test_binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="raster-preview-", dir=args.scratch) as root:
        root = Path(root)
        subprocess.run(args_for(binary, "write_raster_fixtures"), check=True, timeout=120,
                       env=dict(os.environ, ARCFORGE_RASTER_PROBE_FIXTURES=str(root)),
                       stdout=subprocess.DEVNULL)
        for name in RASTERS:
            image = root / name
            member_bytes = image.stat().st_size
            if not (0 < member_bytes <= 64 * MIB):
                raise RuntimeError(f"fixture exceeds the whole-entry limit: {name}, {member_bytes} bytes")
            stored, deflated = root / "Stored.zip", root / "Deflated.zip"
            package(stored, image, zipfile.ZIP_STORED)
            package(deflated, image, zipfile.ZIP_DEFLATED)
            image.unlink()
            before = {archive: digest(archive) for archive in (stored, deflated)}
            for attempt in range(1, args.repeats + 1):
                samples = {
                    mode: observe(binary, deflated if mode == "spooled" else stored,
                                  mode, root, member_bytes)
                    for mode in MODES
                }
                if any(sample["samples"] != samples["whole"]["samples"] for sample in samples.values()):
                    raise RuntimeError(f"matched raster pixels differ for {name}: {samples}")
                print(json.dumps({"fixture": name, "attempt": attempt, **samples}), flush=True)
            if any(digest(archive) != fingerprint for archive, fingerprint in before.items()):
                raise RuntimeError(f"source archive changed for {name}")
            stored.unlink()
            deflated.unlink()


if __name__ == "__main__":
    main()
