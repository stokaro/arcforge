"""Reproduce the exact synthetic ZIP used for the physical pane motion replay."""

import argparse
from pathlib import Path
import zipfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    options = parser.parse_args()
    with zipfile.ZipFile(options.archive, "x") as archive:
        for number in range(120):
            name = f"entry-{number:03d}.txt"
            entry = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            entry.create_system = 3
            archive.writestr(entry, f"Original pane motion fixture for {name}\n".encode())


if __name__ == "__main__":
    main()
