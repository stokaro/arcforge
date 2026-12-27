"""Build data-only firmware file and Intel HEX examples. No boot code or device access."""

import argparse
from collections import Counter
import lzma
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
from uuid import UUID
import zlib

import brotli

import tiano

FFS2 = UUID("8c8ce578-8a3d-4f1c-9935-896185c32dd3")
LZMA = UUID("ee4e5898-3914-4259-9d6e-dc7bd79403cf")
LZMA_X86 = UUID("d42ae6bd-1352-4bfb-909a-ca72a6eae889")
BROTLI = UUID("3d532050-5cda-4fd0-879e-0f7f630d5afb")
TIANO = UUID("a31280ad-481e-41b6-95e8-127f4c984779")
CRC32 = UUID("fc1bcdb0-7d31-49aa-936a-a4600d9dd083")
SETTINGS = UUID("fff12b8d-7696-4c8b-a985-2747075b4f50")
SIGNED = UUID("aaf32c78-947b-439a-a180-2e144ec37792")
FILE = UUID("c9857d9d-44ce-4a05-acbb-8c5192427ae0")
VOLUME = UUID("0b7ab5a2-4d5c-4fe6-9d4b-4f2b8a3f6c11")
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


def guided(guid, data, required=1, more=b""):
    return section(2, guid.bytes_le + struct.pack("<HH", 24 + len(more), required) + more + data)


def name(text):
    return section(0x15, (text + "\0").encode("utf-16le"))


def volume(system, length, body, extended=0):
    header = bytearray(struct.pack(
        "<16s16sQ4sIHHHBBIIII", bytes(16), system.bytes_le, length, b"_FVH",
        0x0004FEFF, 72, 0, extended, 0, 2, length // 4096, 4096, 0, 0))
    struct.pack_into("<H", header, 50, -sum(struct.unpack("<36H", header)) & 65535)
    assert len(header) + len(body) <= length
    return (header + body).ljust(length, b"\xff")


def file(number, kind, data):
    """A file with a GUID that ends with its number."""
    guid = UUID(int=(FILE.int & ~0xff) | number)
    fields = bytes([kind, 0x40]) + u24(24 + len(data))
    check = bytes([(-sum(guid.bytes_le + fields)) % 256, (-sum(data)) % 256])
    return align(guid.bytes_le + check + fields + b"\xf8" + data, 8, b"\xff")


def sections(*parts):
    return b"".join(align(part, 4, b"\0") for part in parts[:-1]) + parts[-1]


def lzma_alone(data):
    stream = lzma.compress(data, format=lzma.FORMAT_ALONE, preset=1)
    return stream[:5] + struct.pack("<Q", len(data)) + stream[13:]


def lzma_x86(data):
    """The filter for x86 code in front of LZMA, under the usual header."""
    options = {"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16, "lc": 3, "lp": 0, "pb": 2}
    raw = lzma.compress(data, format=lzma.FORMAT_RAW,
                        filters=[{"id": lzma.FILTER_X86}, options])
    return struct.pack("<BIQ", 0x5d, 1 << 16, len(data)) + raw


def variable(text, data, state, guid=FILE):
    text = (text + "\0").encode("utf-16le")
    head = struct.pack("<HBBIQ16sIII16s", 0x55aa, state, 0, 7, 0, bytes(16), 0, len(text),
                       len(data), guid.bytes_le)
    return align(head + text + data, 4, b"\xff")


# Calls of one place from many, which the filter for x86 code makes equal.
CALLS = b"".join(b"\xe8" + struct.pack("<i", 4096 - 5 * i) for i in range(40))


def image():
    """Settings, empty space, a volume with an extended header and the kinds of
    sections that hold others, and data that is no volume."""
    records = (variable("Timeout", b"\x05\0", 0x3f) + variable("Lang", b"old", 0x3d)
               + variable("Lang", b"eng", 0x3f))
    store = (SIGNED.bytes_le + struct.pack("<IBBHI", 2048, 0x5a, 0xfe, 0, 0) + records).ljust(
        2048, b"\xff")
    settings = volume(SETTINGS, 4096, store + b"Copy of a write.")
    text = section(0x19, b"Compressed line\n" * 40)
    inner = volume(FFS2, 4096, file(9, 7, sections(section(0x19, b"Deep line.\n"), name("Inner"))))
    # The extended header is the data of a file that fills space.
    pad = file(255, 0xf0, VOLUME.bytes_le + struct.pack("<I", 20))
    files = pad + b"".join([
        file(1, 7, sections(section(0x13, b"\x06\x08"), section(0x19, NOTE), name("NotesDxe"))),
        file(2, 2, section(1, struct.pack("<IB", len(text), 1) + tiano.compress(text, 4))),
        file(3, 2, guided(TIANO, tiano.compress(text, 5))),
        file(4, 2, guided(CRC32, text, 2, struct.pack("<I", zlib.crc32(text)))),
        file(5, 0xb, guided(LZMA, lzma_alone(section(0x17, inner)))),
        file(6, 1, b"Raw line.\n"),
        file(7, 2, guided(LZMA_X86, lzma_x86(section(0x19, CALLS)))),
        file(8, 2, guided(BROTLI, struct.pack("<QQ", len(text), 0) + brotli.compress(text))),
    ])
    main = volume(FFS2, 8192, files, 72 + 24)
    return settings + b"\xff" * 4096 + main + b"No volume here.\n".ljust(512, b"\0")


def extracted(program, path, work):
    """What UEFIExtract finds in an image, by kind and contents."""
    copy = Path(work) / path.name
    shutil.copy(path, copy)
    subprocess.run([program, copy, "all"], check=True, stdout=subprocess.DEVNULL)
    return Counter(body.read_bytes() for body in Path(f"{copy}.dump").rglob("body.bin"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--objcopy", default="llvm-objcopy")
    parser.add_argument("--seven-zip", help="optional path to an independent 7-Zip reader")
    parser.add_argument("--uefi-extract", help="optional path to UEFIExtract")
    parser.add_argument("--only-image", action="store_true", help="only the image with volumes")
    parser.add_argument("--srec-cat", help="optional path to an independent SRecord writer")
    args = parser.parse_args()
    args.out.mkdir()
    with tempfile.TemporaryDirectory() as work:
        path = args.out / "image.fd"
        path.write_bytes(image())
        if args.uefi_extract:
            found = extracted(args.uefi_extract, path, work)
            for data, count in ((NOTE, 1), (b"Compressed line\n" * 40, 3), (b"Deep line.\n", 1),
                                (b"Raw line.\n", 1), (CALLS, 1), (b"eng", 1), (b"\x05\0", 1)):
                assert found[data] >= count, data
    if args.only_image:
        return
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
