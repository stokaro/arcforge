#!/usr/bin/env python3
"""Compare PDF preview acquisition from a synthetic Stored ZIP."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import time
import zipfile


MEMBER = "Pages.pdf"
WIDTH = 8192
HEIGHT = 4096
MIB = 1024 * 1024


def write_pdf(path, *, tiled_scan=False, scan_height=HEIGHT):
    page_side = 512
    half = page_side // 2
    scans = (
        (("Scan", 4096, 4096, 0), ("Scan2", 4096, 4096, half))
        if tiled_scan else (("Scan", WIDTH, scan_height, 0),)
    )
    last_page = 7 + len(scans)
    last_content = last_page + 1
    offsets = {}
    with path.open("wb") as file:
        def start_object(number):
            offsets[number] = file.tell()
            file.write(f"{number} 0 obj\n".encode())

        def object_(number, body):
            start_object(number)
            file.write(body + b"\nendobj\n")

        def stream(number, content):
            object_(
                number,
                f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"\nendstream",
            )

        file.write(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
        object_(1, b"<< /Type /Catalog /Pages 2 0 R >>")
        object_(2, f"<< /Type /Pages /Count 3 /Kids [3 0 R 5 0 R {last_page} 0 R] >>".encode())
        page = f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_side} {page_side}]"
        object_(3, f"{page} /Contents 4 0 R >>".encode())
        stream(4, f"1 0 0 rg 0 0 {page_side} {page_side} re f\n".encode())
        resources = " ".join(
            f"/{name} {number} 0 R" for number, (name, _, _, _) in enumerate(scans, 7)
        )
        object_(
            5,
            f"{page} /Resources << /XObject << {resources} >> >> /Contents 6 0 R >>".encode(),
        )
        tile_width = page_side // len(scans)
        stream(6, "".join(
            f"q {tile_width} 0 0 {page_side} {left} 0 cm /{name} Do Q\n"
            for name, _, _, left in scans
        ).encode())
        for number, (_, width, height, _) in enumerate(scans, 7):
            start_object(number)
            file.write(
                f"<< /Type /XObject /Subtype /Image /ColorSpace /DeviceRGB /BitsPerComponent 8 "
                f"/Width {width} /Height {height} /Length {width * height * 3} >>\nstream\n"
                .encode()
            )
            row = bytes([32, 192, 64]) * width
            for _ in range(height):
                file.write(row)
            file.write(b"\nendstream\nendobj\n")
        object_(last_page, f"{page} /Contents {last_content} 0 R >>".encode())
        stream(last_content, f"0 0 1 rg 0 0 {page_side} {page_side} re f\n".encode())
        xref = file.tell()
        size = last_content + 1
        file.write(f"xref\n0 {size}\n0000000000 65535 f \n".encode())
        for number in range(1, size):
            file.write(f"{offsets[number]:010d} 00000 n \n".encode())
        file.write(
            f"trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
        )


def stored_range(archive, member):
    # This only interprets the local header of the fixture made in this process.
    with archive.open("rb") as file:
        file.seek(member.header_offset)
        header = file.read(30)
        marker, _, flags, method = struct.unpack_from("<4sHHH", header)
        if marker != b"PK\x03\x04" or flags != 0 or method != zipfile.ZIP_STORED:
            raise RuntimeError("expected an unencrypted Stored fixture with a local size")
        name, extra = struct.unpack_from("<HH", header, 26)
        if file.read(name) != MEMBER.encode() or member.compress_size != member.file_size:
            raise RuntimeError("fixture local record and central directory disagree")
    return member.header_offset + 30 + name + extra, member.file_size


def measure(command, env=None):
    completed = subprocess.run(
        ["/usr/bin/time", "-l", *command],
        env=env, text=True, capture_output=True, timeout=30
    )
    if completed.returncode:
        raise RuntimeError(f"{completed.stdout.strip()}\n{completed.stderr.strip()}")
    peak = re.search(
        r"^\s*(\d+)\s+maximum resident set size$", completed.stderr, re.MULTILINE
    )
    if not peak:
        raise RuntimeError("time -l did not report peak RSS")
    return completed.stdout, int(peak[1])


def observe(executable, source, start, size, raster_side):
    results = {}
    command = [executable, source, str(start), str(size)]
    if raster_side == 1024:
        command.append("--raster-1024")
    for name, flags in (("light_pages", []), ("with_scan", ["--scan"])):
        output, peak = measure(command + flags)
        phases = json.loads(output)
        expected = ["open", "first", "last", "first_again"]
        if flags:
            expected.append("scan")
        if [phase["phase"] for phase in phases] != expected:
            raise RuntimeError(f"unexpected render phases: {phases}")
        early = sum(phase["read_bytes"] for phase in phases[:4])
        if early >= MIB or (flags and phases[4]["read_bytes"] < 32 * MIB):
            raise RuntimeError(f"unexpected light-page or raster I/O: {phases}")
        results[name] = {"phases": phases, "peak_rss_bytes": peak}
    return results


def observe_builtin(executable, archive, member_bytes):
    command = [
        executable, "--ignored", "--exact", "--nocapture",
        "preview_pdf::tests::measure_builtin_pdf_acquisition",
    ]
    prefix = "ARCFORGE_PDF_RESEARCH "
    env = os.environ.copy()
    env["ARCFORGE_PDF_RESEARCH_ARCHIVE"] = str(archive)
    env.pop("ARCFORGE_PDF_RESEARCH_SCAN", None)
    results = {}
    for name in ("light_pages", "with_scan"):
        if name == "with_scan":
            env["ARCFORGE_PDF_RESEARCH_SCAN"] = "1"
        output, peak = measure(command, env=env)
        records = [line.partition(prefix)[2] for line in output.splitlines() if prefix in line]
        if len(records) != 1:
            raise RuntimeError(f"expected one built-in PDF measurement: {output.strip()}")
        sample = json.loads(records[0])
        expected = ["archive_open", "acquire", "open", "first", "last", "first_again"]
        if name == "with_scan":
            expected.append("scan")
        if (
            sample["member_bytes"] != member_bytes
            or sample["whole_entry_limit"] >= member_bytes
            or not sample["crc_verified"]
            or sample["raster_side"] != 1024
            or [phase["phase"] for phase in sample["phases"]] != expected
        ):
            raise RuntimeError(f"unexpected built-in PDF measurement: {sample}")
        sample["peak_rss_bytes"] = peak
        results[name] = sample
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument(
        "--builtin-test-binary", type=Path,
        help="also measure ArcForge's built-in renderer at the same 1024-pixel raster size",
    )
    parser.add_argument(
        "--tiled-scan", action="store_true",
        help="use two smaller images with the same total original scan bytes",
    )
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    probe = args.probe.resolve(strict=True)
    builtin = args.builtin_test_binary
    if builtin:
        builtin = builtin.resolve(strict=True)
    raster_side = 1024 if builtin else 512
    with tempfile.TemporaryDirectory(prefix="pdf-ranges-", dir=args.scratch) as root:
        work = Path(root)
        fixture = work / MEMBER
        archive = work / "PDF ranges.zip"
        write_pdf(fixture, tiled_scan=args.tiled_scan)
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_STORED) as target:
            target.write(fixture, MEMBER)
        fixture.unlink()
        with archive.open("rb") as placed:
            original = hashlib.file_digest(placed, "sha256").digest()
        for attempt in range(1, args.repeats + 1):
            with zipfile.ZipFile(archive) as source:
                start, size = stored_range(archive, source.getinfo(MEMBER))
                direct = observe(probe, archive, start, size, raster_side)
                spool = work / "spool.pdf"
                started = time.monotonic()
                # ZipExtFile checks the full member CRC before reaching EOF.
                with source.open(MEMBER) as member, spool.open("xb") as output:
                    shutil.copyfileobj(member, output, MIB)
                prepare_ms = (time.monotonic() - started) * 1000
                if spool.stat().st_size != size:
                    raise RuntimeError("spool length differs from the original entry")
                prepared = observe(probe, spool, 0, size, raster_side)
                spool.unlink()
            result = {
                "attempt": attempt, "member_bytes": size, "raster_side": raster_side,
                "scan_layout": "tiled" if args.tiled_scan else "single",
                "stored": direct, "spooled": prepared, "spool_prepare_ms": prepare_ms,
            }
            if builtin:
                result["builtin"] = observe_builtin(builtin, archive, size)
            print(json.dumps(result), flush=True)
        with archive.open("rb") as placed:
            if original != hashlib.file_digest(placed, "sha256").digest():
                raise RuntimeError("source archive changed")


if __name__ == "__main__":
    main()
