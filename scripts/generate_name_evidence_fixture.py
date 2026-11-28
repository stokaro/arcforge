#!/usr/bin/env python3
"""Generate an original stored ZIP with disagreeing valid Unicode Path fields.

The local and central headers retain the same legacy name and payload metadata.
Only their independently CRC-validated Unicode Path evidence disagrees. This is
optional maintainer tooling; tests consume the committed hexadecimal fixture.
"""

import argparse
from hashlib import sha256
from pathlib import Path
import struct
import zlib


def fixture() -> bytes:
    raw = b"legacy.txt"
    content = b"Filename evidence stays tied to this entry.\n"
    crc = zlib.crc32(content)

    def unicode_path(name: str) -> bytes:
        value = b"\x01" + struct.pack("<I", zlib.crc32(raw)) + name.encode("utf-8")
        return struct.pack("<HH", 0x7075, len(value)) + value

    local_extra = unicode_path("Local name.txt")
    central_extra = unicode_path("Central name.txt")
    # Fixed DOS date 2026-01-15, time 10:30:00. Stored payload, no EFS/data descriptor.
    time, date = (10 << 11) | (30 << 5), (46 << 9) | (1 << 5) | 15
    local = struct.pack(
        "<IHHHHHIIIHH", 0x04034B50, 20, 0, 0, time, date, crc,
        len(content), len(content), len(raw), len(local_extra),
    ) + raw + local_extra + content
    central = struct.pack(
        "<IHHHHHHIIIHHHHHII", 0x02014B50, (3 << 8) | 20, 20, 0, 0,
        time, date, crc, len(content), len(content), len(raw), len(central_extra),
        0, 0, 0, 0o100644 << 16, 0,
    ) + raw + central_extra
    end = struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, 1, 1, len(central), len(local), 0)
    return local + central + end


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--hex", action="store_true", help="write the committed text fixture")
    args = parser.parse_args()
    data = fixture()
    if args.hex:
        hexadecimal = data.hex()
        lines = (hexadecimal[n:n + 96] for n in range(0, len(hexadecimal), 96))
        payload = ("\n".join(lines) + "\n").encode("ascii")
    else:
        payload = data
    with args.output.open("xb") as output:
        output.write(payload)
    print(f"{args.output}: {len(data)} ZIP bytes; sha256 {sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
