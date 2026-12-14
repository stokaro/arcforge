#!/usr/bin/env python3
"""Write the original, redistributable images for the desktop preview replay."""

import struct
import sys
import zlib
from pathlib import Path
from zipfile import ZIP_STORED, ZipFile, ZipInfo


def png(color):
    width, height = 180, 160

    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    # A small white tile provides a known feature to follow while panning.
    rows = []
    for y in range(height):
        row = bytearray(b"\0")
        for x in range(width):
            tile = 43 <= x < 58 and 67 <= y < 86
            row.extend((255, 255, 255) if tile else color)
        rows.append(row)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(
        b"IDAT", zlib.compress(b"".join(rows))
    ) + chunk(b"IEND", b"")


def generate(path):
    entries = [
        ("01 Gallery Red.png", png((201, 34, 30))),
        ("02 Hidden Blue.png", png((30, 50, 201))),
        ("03 Gallery Notes.txt", b"Do not navigate to this text file.\n"),
        ("04 Gallery Green.png", png((26, 150, 43))),
        ("05 Gallery Broken.png", b"This member has an image name and plain text bytes.\n"),
    ]
    with ZipFile(path, "x", compression=ZIP_STORED) as archive:
        for name, data in entries:
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), data)


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
