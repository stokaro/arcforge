#!/usr/bin/env python3
"""Regenerate the original native-preview hierarchy scene, using Python zipfile."""

from io import BytesIO
from pathlib import Path
import warnings
from zipfile import ZIP_STORED, ZipFile, ZipInfo


def main() -> None:
    output = BytesIO()
    with ZipFile(output, "w") as archive, warnings.catch_warnings():
        warnings.filterwarnings("ignore", "Duplicate name:", UserWarning)
        for name, data in [
            ("Trip Photos/", b""),
            ("Trip Photos/Beach/readme.txt", b"beach\n"),
            ("Trip Photos/Beach/readme.txt", b"duplicate\n"),
            ("Trip Photos/café.txt", b"notes\n"),
            (".private/notes.txt", b"private\n"),
            ("__MACOSX/._Trip Photos", b"resource\n"),
            ("empty/", b""),
            ("Readme.txt", b"top\n"),
        ]:
            entry = ZipInfo(name, (2024, 1, 2, 3, 4, 6))
            entry.create_system = 3
            entry.compress_type = ZIP_STORED
            entry.external_attr = (
                (0o40755 << 16) | 0x10 if name.endswith("/") else 0o100644 << 16
            )
            archive.writestr(entry, data)
    root = Path(__file__).resolve().parent.parent
    destination = root / "tests/fixtures/native-preview.hex"
    data = output.getvalue().hex()
    destination.write_text("\n".join(data[i:i + 96] for i in range(0, len(data), 96)) + "\n")
    print(f"Wrote {destination.relative_to(root)} ({len(data) // 2} ZIP bytes)")


if __name__ == "__main__":
    main()
