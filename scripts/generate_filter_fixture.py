#!/usr/bin/env python3
"""Write the archive of tests/fixtures/filter-cases.json again.

The core and the CLI run the cases of that file over the same ZIP. Its records
are written here byte by byte, since no ZIP tool makes duplicate names, a name
with a newline, a missing date or an undeclared CP866 name. Edit ENTRIES, run
the script, then check the entry IDs of the cases: they are positions here.
"""

import json
from pathlib import Path
import struct
import zlib

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "tests/fixtures/filter-cases.json"
UTF8 = 0x0800
OLD = (2001, 2, 3, 12, 0)
NEW = (2099, 1, 2, 12, 0)

# Name bytes, general purpose flags, kind, size, date.
ENTRIES = [
    (b"README.md", 0, "file", 120, OLD),
    (b"docs/", 0, "folder", 0, OLD),
    (b"docs/guide.txt", 0, "file", 300, OLD),
    (b"docs/draft.TXT", 0, "file", 40, NEW),
    (b"docs/notes.log", 0, "file", 5, OLD),
    (b"build/out/a.o", 0, "file", 4000, OLD),
    (b"build/out/b.o", 0, "file", 10, NEW),
    (b"build/out/keep.txt", 0, "file", 1, OLD),
    (b".git/config", 0, "file", 20, OLD),
    (b".git/objects/", 0, "folder", 0, OLD),
    (b"src/.git/HEAD", 0, "file", 21, NEW),
    (b"empty/", 0, "folder", 0, NEW),
    (b"empty/inner/", 0, "folder", 0, NEW),
    # Decomposed, as macOS writes it.
    ("docs/café.txt".encode(), UTF8, "file", 7, OLD),
    (b"docs/line\nbreak.txt", 0, "file", 8, OLD),
    (b"dup.txt", 0, "file", 2, OLD),
    (b"dup.txt", 0, "file", 3, NEW),
    (b"no-date.txt", 0, "file", 9, None),
    # Not declared as UTF-8: read as CP437 until the user chooses CP866.
    ("отчет.txt".encode("cp866"), 0, "file", 11, OLD),
    # Declared as UTF-8 and not valid.
    (b"docs/\xff.txt", UTF8, "file", 12, OLD),
    (b"docs/link", 0, "link", 9, OLD),
    (b"big.bin", 0, "file", 70000, OLD),
    (b"[x].txt", 0, "file", 4, OLD),
]


def archive() -> bytes:
    body, directory = bytearray(), bytearray()
    for index, (name, flags, kind, size, date) in enumerate(ENTRIES):
        data = b"guide.txt" if kind == "link" else bytes([65 + index]) * size
        packer = zlib.compressobj(9, zlib.DEFLATED, -15)
        packed = packer.compress(data) + packer.flush()
        method = 8 if len(packed) < len(data) else 0
        packed = packed if method else data
        year, month, day, hour, minute = date or (1980, 0, 0, 0, 0)
        stamp = struct.pack(
            "<HH", hour << 11 | minute << 5, (year - 1980) << 9 | month << 5 | day
        )
        sizes = struct.pack("<III", zlib.crc32(data), len(packed), len(data))
        offset = len(body)
        body += b"PK\x03\x04" + struct.pack("<HHH", 20, flags, method)
        body += stamp + sizes + struct.pack("<HH", len(name), 0) + name + packed
        mode = {"file": 0o100644, "folder": 0o040755, "link": 0o120777}[kind]
        directory += b"PK\x01\x02" + struct.pack("<HHHH", 3 << 8 | 20, 20, flags, method)
        directory += stamp + sizes + struct.pack("<HHHHH", len(name), 0, 0, 0, 0)
        directory += struct.pack("<II", mode << 16, offset) + name
    end = struct.pack("<HHHHIIH", 0, 0, len(ENTRIES), len(ENTRIES), len(directory), len(body), 0)
    return bytes(body + directory + b"PK\x05\x06" + end)


def main() -> None:
    fixture = json.loads(FIXTURE.read_text(encoding="utf-8")) if FIXTURE.exists() else {}
    fixture = {
        "archive": archive().hex(),
        "entries": [
            f"{index}: {name.decode('utf-8', 'backslashreplace')!r} {kind} {size} "
            + ("no date" if date is None else f"{date[0]}")
            for index, (name, _, kind, size, date) in enumerate(ENTRIES)
        ],
        "cases": fixture.get("cases", []),
        "invalid": fixture.get("invalid", []),
    }
    FIXTURE.write_text(
        json.dumps(fixture, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
