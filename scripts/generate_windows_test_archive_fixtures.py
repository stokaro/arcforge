"""Generate intact, deterministic ZIPs for the Windows Test Archive replay."""

import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


def entry(name: str, compression: int) -> ZipInfo:
    result = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
    result.compress_type = compression
    return result


def generate(directory: Path) -> None:
    with ZipFile(directory / "Checksum Replay.zip", "x") as archive:
        archive.writestr(entry("notes.txt", ZIP_DEFLATED), b"abc")
        archive.writestr(entry("other.txt", ZIP_DEFLATED), b"second entry\n")

    # Three ordinary 1 GiB members give the observer time to click Stop.
    # Stream each member so the generator and test have bounded memory use.
    block = bytes(1024 * 1024)
    with ZipFile(directory / "Stop Replay.zip", "x") as archive:
        archive.writestr(entry("notes.txt", ZIP_DEFLATED), b"abc")
        for index in range(3):
            with archive.open(entry(f"data-{index + 1}.bin", ZIP_DEFLATED), "w") as member:
                for _ in range(1024):
                    member.write(block)


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
