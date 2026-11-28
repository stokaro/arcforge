#!/usr/bin/env python3
"""Regenerate the independent Python-zipfile interoperability fixtures.

Normal Rust builds/tests consume the committed hexadecimal file without Python.
"""

from io import BytesIO
from pathlib import Path
import zipfile
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo


def main() -> None:
    output = BytesIO()
    with ZipFile(output, "w") as archive:
        archive.comment = b"ArcForge independent fixture"
        for name, data, method in [
            ("hello.txt", b"Hello from ArcForge.\n", ZIP_STORED),
            ("folder/Привет.txt", "Привет из ZIP.\n".encode(), ZIP_DEFLATED),
        ]:
            entry = ZipInfo(name, (2024, 1, 2, 3, 4, 6))
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            entry.compress_type = method
            archive.writestr(entry, data)
    write_fixture("python-zipfile.hex", output)
    output = BytesIO()
    # Exercise both the entry's ZIP64 fields and the ZIP64 archive footer with
    # a small fixture that the normal tests can read on all targets.
    limit = zipfile.ZIP64_LIMIT
    try:
        zipfile.ZIP64_LIMIT = 0
        with ZipFile(output, "w") as archive:
            entry = ZipInfo("hello.txt", (2024, 1, 2, 3, 4, 6))
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, b"Hello from ZIP64.\n")
    finally:
        zipfile.ZIP64_LIMIT = limit
    write_fixture("python-zip64.hex", output)

    output = BytesIO()
    with ZipFile(output, "w") as archive:
        for name, data in [
            ("Soren.txt", b"Legacy filename fixture.\n"),
            ("café.txt", b"Declared UTF-8 filename.\n"),
        ]:
            entry = ZipInfo(name, (2024, 1, 2, 3, 4, 6))
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, data)
    # Python writes non-ASCII names with EFS. Replace a same-length ASCII
    # placeholder in the two headers to model a legacy writer with no flags.
    data = output.getvalue()
    placeholder = b"Soren.txt"
    legacy = "Søren.txt".encode("cp850")
    assert data.count(placeholder) == 2 and len(placeholder) == len(legacy)
    write_fixture("python-cp850.hex", BytesIO(data.replace(placeholder, legacy)))


def write_fixture(filename: str, output: BytesIO) -> None:
    root = Path(__file__).resolve().parent.parent
    destination = root / "tests/fixtures" / filename
    destination.parent.mkdir(parents=True, exist_ok=True)
    data = output.getvalue().hex()
    destination.write_text("\n".join(data[i:i + 96] for i in range(0, len(data), 96)) + "\n")
    print(f"Wrote {destination.relative_to(root)} ({len(data) // 2} ZIP bytes)")


if __name__ == "__main__":
    main()
