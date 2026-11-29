#!/usr/bin/env python3
"""Generate original mixed-encoding ZIPs for the bounded native filename flow."""

import argparse
from hashlib import sha256
from pathlib import Path
import struct
import zlib


def archive(entries):
    local = bytearray()
    central = bytearray()
    time, date = (10 << 11) | (30 << 5), (46 << 9) | (1 << 5) | 15
    for raw, flags, content, comment in entries:
        offset = len(local)
        crc = zlib.crc32(content)
        local += struct.pack(
            "<IHHHHHIIIHH", 0x04034B50, 20, flags, 0, time, date, crc,
            len(content), len(content), len(raw), 0,
        ) + raw + content
        central += struct.pack(
            "<IHHHHHHIIIHHHHHII", 0x02014B50, (3 << 8) | 20, 20, flags, 0,
            time, date, crc, len(content), len(content), len(raw), 0,
            len(comment), 0, 0, 0o100644 << 16, offset,
        ) + raw + comment
    comment = b"Original ArcForge native filename workflow fixture"
    return bytes(local + central + struct.pack(
        "<IHHHHIIH", 0x06054B50, 0, 0, len(entries), len(entries),
        len(central), len(local), len(comment),
    ) + comment)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--collision-output", type=Path, required=True)
    args = parser.parse_args()
    mixed = [
        (b"Group/S\x9bren.txt", 0, b"Legacy filename fixture.\n", b"Legacy entry comment"),
        ("Group/café.txt".encode(), 0x800, b"Declared Unicode remains unchanged.\n", b""),
        (b"Other/S\x9bren.txt", 0, b"Outside the selected group.\n", b"Unchanged outside comment"),
        (b"plain.txt", 0, b"ASCII entry.\n", b""),
    ]
    collisions = [
        (b"Group/A.txt", 0, b"Uppercase path.\n", b""),
        (b"Group/a.txt", 0, b"Lowercase path.\n", b""),
    ]
    for path, entries in [(args.output, mixed), (args.collision_output, collisions)]:
        data = archive(entries)
        with path.open("xb") as output:
            output.write(data)
        print(f"{path}: {len(data)} ZIP bytes; sha256 {sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
