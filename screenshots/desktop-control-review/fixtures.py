"""Build the small desktop review archives and two existing destination files."""

import argparse
from pathlib import Path
import struct
import zipfile
import zlib


def make_fixtures(target: Path) -> None:
    target.mkdir(parents=True, exist_ok=False)
    archive = target / "Review.zip"
    with zipfile.ZipFile(archive, "x") as output:
        for name, contents in (
            ("Notes.txt", b"Archive notes.\n"),
            ("Drawings/Guide.txt", b"Illustration guide.\n"),
        ):
            member = zipfile.ZipInfo(name, (2026, 12, 20, 13, 35, 30))
            member.create_system = 3
            output.writestr(member, contents, zipfile.ZIP_DEFLATED)

    # This two-entry ZIP has a standard, comment-free end record.
    data = archive.read_bytes()
    directory_offset = struct.unpack_from("<I", data, len(data) - 6)[0]
    if data[directory_offset : directory_offset + 4] != b"PK\x01\x02":
        raise ValueError("Expected the central directory of Review.zip")
    recovered = data[:directory_offset]
    (target / "Recovery.zip").write_bytes(recovered)
    (target / "Partial.zip").write_bytes(recovered + b"PK\x03\x04")

    existing = target / "Extracted"
    (existing / "Drawings").mkdir(parents=True)
    (existing / "Notes.txt").write_bytes(b"Existing file.\n")
    (existing / "Drawings" / "Guide.txt").write_bytes(b"Existing guide.\n")

    root = Path(__file__).resolve().parents[2]
    fixture = root / "tests" / "fixtures" / "split-zip-sets.hex"
    parts = fixture.read_text(encoding="ascii").splitlines()
    for name in ("Field.z01", "Field.z02", "Field.zip"):
        lines = []
        for line in parts[parts.index(name) + 1 :]:
            if "." in line:
                break
            lines.append(line)
        (target / name).write_bytes(zlib.decompress(bytes.fromhex("".join(lines)), -15))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", type=Path, help="a new directory")
    make_fixtures(parser.parse_args().target)
