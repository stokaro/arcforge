"""Build data-only firmware file and Intel HEX examples. No boot code or device access."""

import argparse
import lzma
from pathlib import Path
import struct
import subprocess
import tempfile
from uuid import UUID

FFS2 = UUID("8c8ce578-8a3d-4f1c-9935-896185c32dd3")
LZMA = UUID("ee4e5898-3914-4259-9d6e-dc7bd79403cf")
FILE = UUID("c9857d9d-44ce-4a05-acbb-8c5192427ae0")
NOTE = b"A line of blue text.\n"


def u24(num):
    return num.to_bytes(3, "little")


def section(kind, data):
    return u24(4 + len(data)) + bytes([kind]) + data


def align(payload, width, byte):
    return payload + byte * (-len(payload) % width)


def freeform(guid, data):
    fields = b"\x02\x40" + u24(24 + len(data))
    check = bytes([(-sum(guid.bytes_le + fields)) % 256, (-sum(data)) % 256])
    return guid.bytes_le + check + fields + b"\xf8" + data


def block(files):
    length = 4096
    header = bytearray(struct.pack(
        "<16s16sQ4sIHHHBBIIII", bytes(16), FFS2.bytes_le, length, b"_FVH",
        0x0004FEFF, 72, 0, 0, 0, 2, 1, length, 0, 0))
    check = -sum(struct.unpack("<36H", header)) & 65535
    struct.pack_into("<H", header, 50, check)
    assert len(header) + len(files) <= length
    return (header + files).ljust(length, b"\xff")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--objcopy", default="llvm-objcopy")
    parser.add_argument("--seven-zip", help="optional path to an independent 7-Zip reader")
    parser.add_argument("--srec-cat", help="optional path to an independent SRecord writer")
    args = parser.parse_args()
    args.out.mkdir()
    raw = section(0x19, NOTE)
    (args.out / "notes.ffs").write_bytes(freeform(FILE, raw))
    (args.out / "notes.fv").write_bytes(block(freeform(FILE, raw)))
    small = section(0x19, b"One record.\n")
    nested = section(0x01, struct.pack("<IB", len(small), 0) + small)
    decoded = section(0x19, b"Archive section\n" * 20)
    stream = lzma.compress(decoded, format=lzma.FORMAT_ALONE, preset=1)
    stream = stream[:5] + struct.pack("<Q", len(decoded)) + stream[13:]
    assert lzma.decompress(stream, format=lzma.FORMAT_ALONE) == decoded
    guided = section(2, LZMA.bytes_le + struct.pack("<HH", 24, 1) + stream)
    body = align(nested, 4, b"\0") + guided
    (args.out / "nested.fv").write_bytes(block(freeform(FILE, body)))
    subprocess.run([args.objcopy, "-I", "binary", "-O", "ihex", "-", args.out / "notes.ihex"],
                   input=NOTE, check=True)
    (args.out / 'notes.ihex').chmod(0o644)

    # SRecord 1.64's Intel output for two separate 11-byte input files.
    sparse = args.out / "sparse.ihex"
    sparse.write_bytes(b":020000040001F9\n:0B0200006F6666736574206F6E650A00\n"
                       b":02000004FFFFFC\n:0BFE00006F66667365742074776F0AEC\n:00000001FF\n")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        if args.srec_cat:
            first, second = root / "first", root / "second"
            first.write_bytes(b"offset one\n")
            second.write_bytes(b"offset two\n")
            subprocess.run([args.srec_cat, first, "-Binary", "-offset", "0x00010200",
                            second, "-Binary", "-offset", "0xfffffe00",
                            "-o", root / "reference.hex", "-Intel"], check=True)
            assert sparse.read_bytes() == (root / "reference.hex").read_bytes()
        if args.seven_zip:
            for fixture, format_id, expected in (
                ("notes.ihex", "IHex", [NOTE]),
                ("notes.fv", "UEFIf", [NOTE]),
                ("nested.fv", "UEFIf", [b"One record.\n", b"Archive section\n" * 20]),
            ):
                target = root / fixture
                subprocess.run([args.seven_zip, "x", "-t" + format_id, args.out / fixture,
                                "-o" + str(target)], check=True)
                actual = [p.read_bytes() for p in target.rglob("*") if p.is_file()]
                assert sorted(actual) == sorted(expected)


if __name__ == "__main__":
    main()
