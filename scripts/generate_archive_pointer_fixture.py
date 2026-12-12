#!/usr/bin/env python3
"""Generate the original ZIP fixture for the native archive pointer replay."""

import argparse
from pathlib import Path
from zipfile import ZipFile, ZipInfo


def pointer_entries():
    return {
        name: f"ArcForge pointer fixture for {name}\n".encode()
        for name in ("Alpha.txt", "Beta.txt", "Docs/Readme.txt")
    }


def verify_added(path, incoming):
    expected = pointer_entries()
    expected[incoming.name] = incoming.read_bytes()
    with ZipFile(path) as archive:
        if sorted(archive.namelist()) != sorted(expected):
            raise SystemExit("Wrong ZIP members after the native drop")
        for name, data in expected.items():
            if archive.read(name) != data:
                raise SystemExit(f"Payload changed for {name}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--verify-added", type=Path, help="Verify a saved fixture after adding this file")
    args = parser.parse_args()
    if args.verify_added:
        verify_added(args.output, args.verify_added)
        return

    with ZipFile(args.output, "x") as archive:
        for path, data in pointer_entries().items():
            entry = ZipInfo(path, (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, data)


if __name__ == "__main__":
    main()
