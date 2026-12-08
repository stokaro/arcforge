#!/usr/bin/env python3
"""Generate the original ZIP fixture for the native archive pointer replay."""

import argparse
from pathlib import Path
from zipfile import ZipFile, ZipInfo


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()

    with ZipFile(args.output, "x") as archive:
        for path in ("Alpha.txt", "Beta.txt", "Docs/Readme.txt"):
            entry = ZipInfo(path, (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, f"ArcForge pointer fixture for {path}\n")


if __name__ == "__main__":
    main()
