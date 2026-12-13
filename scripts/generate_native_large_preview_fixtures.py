#!/usr/bin/env python3
"""Generate the PDF, solid 7z, and gzip for the macOS large preview replay."""

import argparse
import gzip
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

from probe_macos_pdf_ranges import write_pdf
from probe_preview_spool import gzip_entry, write_blocks


def generate(folder: Path, seven_zip: str, *, stored_gzip: bool = False) -> None:
    folder.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="large-preview-", dir=folder) as directory:
        work = Path(directory)
        earlier = work / "Earlier.txt"
        preview = work / "Preview.txt"
        unknown = work / "Unknown.txt"
        pdf = work / "Pages.pdf"
        write_blocks(earlier, 768)
        write_blocks(preview, 96)
        write_blocks(unknown, 192)
        with earlier.open("r+b") as output:
            output.write(b"Predecessor data\n")
        write_pdf(pdf)

        # The predecessor and target need to share a block above the ArcForge
        # writer's 256 MiB block limit, so use a separate reference writer.
        solid = work / "Solid.7z"
        subprocess.run(
            [seven_zip, "a", "-t7z", "-mx=1", "-m0=lzma2", "-ms=1g", "-mmt=2",
             solid.name, earlier.name, preview.name],
            cwd=work, check=True, stdout=subprocess.DEVNULL, timeout=120,
        )
        listing = subprocess.run(
            [seven_zip, "l", "-slt", solid.name],
            cwd=work, check=True, capture_output=True, text=True, timeout=30,
        ).stdout.splitlines()
        members = [line for line in listing if line.startswith("Path = ")][1:]
        blocks = [line for line in listing if line.startswith("Block = ")]
        if (
            "Solid = +" not in listing
            or "Blocks = 1" not in listing
            or members != ["Path = Earlier.txt", "Path = Preview.txt"]
            or blocks != ["Block = 0", "Block = 0"]
        ):
            raise RuntimeError("expected Earlier.txt then Preview.txt in one solid block")

        unknown_gzip = work / "Unknown.txt.gz"
        if stored_gzip:
            # Keep the byte counters observable on fast hosted desktops.
            with (unknown.open("rb") as source, unknown_gzip.open("wb") as raw,
                  gzip.GzipFile(filename=unknown.name, mode="wb", fileobj=raw,
                                compresslevel=0, mtime=0) as target):
                shutil.copyfileobj(source, target, length=1024 * 1024)
        else:
            gzip_entry(unknown_gzip, unknown)
        pages = work / "Pages.zip"
        with zipfile.ZipFile(pages, "x", compression=zipfile.ZIP_STORED) as target:
            target.write(pdf, pdf.name)
        for fixture in (solid, unknown_gzip, pages):
            fixture.rename(folder / fixture.name)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="new directory for the fixtures")
    parser.add_argument("--seven-zip", default="7zz", help="7-Zip reference CLI")
    parser.add_argument("--stored-gzip", action="store_true", help="make gzip preparation easier to observe")
    args = parser.parse_args()
    seven_zip = shutil.which(args.seven_zip)
    if seven_zip is None:
        parser.error("7-Zip reference CLI not found")
    generate(args.folder.resolve(), str(Path(seven_zip).resolve()), stored_gzip=args.stored_gzip)


if __name__ == "__main__":
    main()
