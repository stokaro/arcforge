"""Generate and independently validate the ZIP used for a late Cancel replay."""

import argparse
import hashlib
import json
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ARCHIVE_NAME = "Late extraction.zip"
NAMES = ("01-index.bin", "02-report.bin", "03-summary.bin", "04-payload.bin")
SIZE = 32 * 1024 * 1024
BLOCK_SIZE = 256 * 1024
TOTAL_SIZE = len(NAMES) * SIZE
MINIMUM_AT_CANCEL = 7 * TOTAL_SIZE // 8


def block(name):
    tile = hashlib.shake_256(name.encode()).digest(4096)
    return tile * (BLOCK_SIZE // len(tile))


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def create(archive):
    with ZipFile(archive, "x", compression=ZIP_DEFLATED, compresslevel=1) as output:
        for name in NAMES:
            info = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            info.compress_type = ZIP_DEFLATED
            info.file_size = SIZE
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            contents = block(name)
            with output.open(info, "w") as member:
                for _ in range(SIZE // BLOCK_SIZE):
                    member.write(contents)
    return {"archive_sha256": digest(archive), "entries": list(NAMES), "total_bytes": TOTAL_SIZE}


def late_sample(destination):
    """Return the disk state only after the completed prefix and partial last file exist."""
    try:
        sizes = {name: (destination / name).stat().st_size for name in NAMES}
    except FileNotFoundError:
        return None
    partial_size = sizes[NAMES[-1]]
    if any(sizes[name] != SIZE for name in NAMES[:-1]):
        return None
    total = sum(sizes.values())
    if total < MINIMUM_AT_CANCEL or not 0 < partial_size < SIZE:
        return None
    return {"completed_files": len(NAMES) - 1, "partial_bytes": partial_size, "written_bytes": total,
            "total_bytes": TOTAL_SIZE}


def verify(archive, source_hash, destination):
    assert digest(archive) == source_hash, "Extraction changed the source ZIP."
    assert sorted(path.name for path in destination.iterdir()) == list(NAMES), "Unexpected extraction output."
    sample = late_sample(destination)
    assert sample, "The retained output must include three completed files and a partial last file."
    for name in NAMES:
        expected = block(name)
        with (destination / name).open("rb") as extracted:
            while (chunk := extracted.read(BLOCK_SIZE)):
                assert chunk == expected[:len(chunk)], f"Extracted bytes differ in {name}."
    return {**sample, "source_bytes_unchanged": True, "contents_verified": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    generate = commands.add_parser("generate")
    generate.add_argument("archive", type=Path)
    sample = commands.add_parser("sample")
    sample.add_argument("destination", type=Path)
    check = commands.add_parser("verify")
    check.add_argument("archive", type=Path)
    check.add_argument("source_sha256")
    check.add_argument("destination", type=Path)
    args = parser.parse_args()
    if args.command == "generate":
        result = create(args.archive)
    elif args.command == "sample":
        result = late_sample(args.destination)
    else:
        result = verify(args.archive, args.source_sha256, args.destination)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
