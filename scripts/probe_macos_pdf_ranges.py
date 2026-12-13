#!/usr/bin/env python3
"""Measure Core Graphics reads from a synthetic Stored ZIP and a verified spool."""

import argparse
import hashlib
import json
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


def write_pdf(path):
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
        object_(2, b"<< /Type /Pages /Count 3 /Kids [3 0 R 5 0 R 8 0 R] >>")
        object_(3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 512 512] /Contents 4 0 R >>")
        stream(4, b"1 0 0 rg 0 0 512 512 re f\n")
        object_(
            5,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 512 512] "
            b"/Resources << /XObject << /Scan 7 0 R >> >> /Contents 6 0 R >>",
        )
        stream(6, b"q 512 0 0 512 0 0 cm /Scan Do Q\n")
        start_object(7)
        file.write(
            f"<< /Type /XObject /Subtype /Image /ColorSpace /DeviceRGB /BitsPerComponent 8 "
            f"/Width {WIDTH} /Height {HEIGHT} /Length {WIDTH * HEIGHT * 3} >>\nstream\n"
            .encode()
        )
        row = bytes([32, 192, 64]) * WIDTH
        for _ in range(HEIGHT):
            file.write(row)
        file.write(b"\nendstream\nendobj\n")
        object_(8, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 512 512] /Contents 9 0 R >>")
        stream(9, b"0 0 1 rg 0 0 512 512 re f\n")
        xref = file.tell()
        file.write(b"xref\n0 10\n0000000000 65535 f \n")
        for number in range(1, 10):
            file.write(f"{offsets[number]:010d} 00000 n \n".encode())
        file.write(f"trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())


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


def observe(executable, source, start, size):
    results = {}
    command = ["/usr/bin/time", "-l", executable, source, str(start), str(size)]
    for name, flags in (("light_pages", []), ("with_scan", ["--scan"])):
        completed = subprocess.run(
            command + flags, text=True, capture_output=True, timeout=30
        )
        if completed.returncode:
            raise RuntimeError(completed.stderr.strip())
        phases = json.loads(completed.stdout)
        peak = re.search(r"^\s*(\d+)\s+maximum resident set size$", completed.stderr, re.MULTILINE)
        if not peak:
            raise RuntimeError("time -l did not report peak RSS")
        expected = ["open", "first", "last", "first_again"]
        if flags:
            expected.append("scan")
        if [phase["phase"] for phase in phases] != expected:
            raise RuntimeError(f"unexpected render phases: {phases}")
        early = sum(phase["read_bytes"] for phase in phases[:4])
        if early >= MIB or (flags and phases[4]["read_bytes"] < 32 * MIB):
            raise RuntimeError(f"unexpected light-page or raster I/O: {phases}")
        results[name] = {"phases": phases, "peak_rss_bytes": int(peak[1])}
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    probe = args.probe.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="pdf-ranges-", dir=args.scratch) as root:
        work = Path(root)
        fixture = work / MEMBER
        archive = work / "PDF ranges.zip"
        write_pdf(fixture)
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_STORED) as target:
            target.write(fixture, MEMBER)
        fixture.unlink()
        with archive.open("rb") as placed:
            original = hashlib.file_digest(placed, "sha256").digest()
        for attempt in range(1, args.repeats + 1):
            with zipfile.ZipFile(archive) as source:
                start, size = stored_range(archive, source.getinfo(MEMBER))
                direct = observe(probe, archive, start, size)
                spool = work / "spool.pdf"
                started = time.monotonic()
                # ZipExtFile checks the full member CRC before reaching EOF.
                with source.open(MEMBER) as member, spool.open("xb") as output:
                    shutil.copyfileobj(member, output, MIB)
                prepare_ms = (time.monotonic() - started) * 1000
                if spool.stat().st_size != size:
                    raise RuntimeError("spool length differs from the original entry")
                prepared = observe(probe, spool, 0, size)
                spool.unlink()
            print(json.dumps({
                "attempt": attempt, "member_bytes": size,
                "stored": direct, "spooled": prepared, "spool_prepare_ms": prepare_ms,
            }), flush=True)
        with archive.open("rb") as placed:
            if original != hashlib.file_digest(placed, "sha256").digest():
                raise RuntimeError("source archive changed")


if __name__ == "__main__":
    main()
