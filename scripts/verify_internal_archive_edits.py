"""Generate and independently verify the native archive-edit replay ZIP."""

import argparse
import hashlib
import json
from pathlib import Path
from zipfile import ZipFile, ZipInfo

SOURCE = {
    "Documents/": b"",
    "Media/": b"",
    "Move me.txt": b"ArcForge moves this file into Documents.\n",
    "Copy me.txt": b"ArcForge keeps the original and writes a copy into Media.\n",
}
EXPECTED = {
    "Documents/": b"",
    "Documents/Review/": b"",
    "Documents/Move me.txt": SOURCE["Move me.txt"],
    "Media/": b"",
    "Media/Copy me.txt": SOURCE["Copy me.txt"],
    "Copy me.txt": SOURCE["Copy me.txt"],
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def create(path):
    with ZipFile(path, "x") as archive:
        for name, payload in SOURCE.items():
            info = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            info.create_system = 3
            info.external_attr = (0o40755 << 16 | 0x10) if name.endswith("/") else 0o100644 << 16
            archive.writestr(info, payload)


def verify(source, original_digest, saved):
    assert digest(source) == original_digest, "The source ZIP changed."
    with ZipFile(saved) as archive:
        assert archive.testzip() is None, "A saved entry failed its CRC check."
        names = archive.namelist()
        assert sorted(names) == sorted(EXPECTED), names
        assert all(archive.getinfo(name).is_dir() for name in EXPECTED if name.endswith("/"))
        assert {name: archive.read(name) for name in names} == EXPECTED
    return {
        "source_bytes_unchanged": True,
        "source_sha256": original_digest,
        "saved_sha256": digest(saved),
        "entries": sorted(names),
        "crc_verified": True,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    generate = commands.add_parser("generate")
    generate.add_argument("source", type=Path)
    check = commands.add_parser("verify")
    check.add_argument("source", type=Path)
    check.add_argument("source_sha256")
    check.add_argument("saved", type=Path)
    options = parser.parse_args()
    if options.command == "generate":
        create(options.source)
    else:
        print(json.dumps(verify(options.source, options.source_sha256, options.saved)))


if __name__ == "__main__":
    main()
