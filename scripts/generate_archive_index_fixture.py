"""Write the deterministic 100,000-entry ZIP used by the index benchmark."""

import argparse
from pathlib import Path
from zipfile import ZipFile, ZipInfo

ENTRY_COUNT = 100_000
MATCH_INTERVAL = 100


def generate(destination: Path):
    with ZipFile(destination, "x") as archive:
        for number in range(ENTRY_COUNT):
            prefix = "match" if number % MATCH_INTERVAL == 0 else "item"
            entry = ZipInfo(f"{prefix}-{number:06d}.txt", (2026, 1, 15, 10, 30, 0))
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, f"ArcForge index fixture {number:06d}\n".encode("ascii"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new ZIP file")
    generate(parser.parse_args().destination)


if __name__ == "__main__":
    main()
