#!/usr/bin/env python3
"""Regenerate the native ArcForge application icons from the supplied SVG."""

import argparse
from pathlib import Path
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

BRAND = Path(__file__).resolve().parents[1] / "assets" / "brand"


def render(size):
    return subprocess.check_output(
        ["rsvg-convert", "-w", str(size), "-h", str(size), str(BRAND / "arcforge.svg")]
    )


def write_ico(path, images):
    # ICONDIR followed by one directory entry per PNG and then the PNGs.
    entries = []
    offset = 6 + 16 * len(images)
    for size, png in images:
        dimension = size % 256  # ICO represents 256 pixels with zero.
        entries.append(struct.pack("<BBBBHHII", dimension, dimension, 0, 0, 1, 32, len(png), offset))
        offset += len(png)
    path.write_bytes(
        struct.pack("<HHH", 0, 1, len(images)) + b"".join(entries) + b"".join(png for _, png in images)
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--llvm-rc", default="llvm-rc", help="path to the LLVM resource compiler")
    args = parser.parse_args()
    resource_compiler = shutil.which(args.llvm_rc)
    if resource_compiler is None:
        parser.error("llvm-rc is required to regenerate arcforge.res")

    mac_sizes = (16, 32, 128, 256, 512)
    windows_sizes = (16, 24, 32, 40, 48, 64, 96, 128, 256)
    sizes = set(mac_sizes) | {2 * size for size in mac_sizes} | set(windows_sizes)
    rendered = {size: render(size) for size in sorted(sizes)}
    with TemporaryDirectory(prefix="arcforge-icons-") as directory:
        temporary = Path(directory)
        iconset = temporary / "ArcForge.iconset"
        iconset.mkdir()
        for size in mac_sizes:
            (iconset / f"icon_{size}x{size}.png").write_bytes(rendered[size])
            (iconset / f"icon_{size}x{size}@2x.png").write_bytes(rendered[2 * size])
        subprocess.run(["iconutil", "-c", "icns", str(iconset)], check=True)
        write_ico(temporary / "ArcForge.ico", [(size, rendered[size]) for size in windows_sizes])
        (temporary / "arcforge.rc").write_text('1 ICON "ArcForge.ico"\n', encoding="utf-8")
        subprocess.run(
            [resource_compiler, "/fo", "arcforge.res", "arcforge.rc"], cwd=temporary, check=True
        )
        shutil.copyfile(temporary / "ArcForge.icns", BRAND / "ArcForge.icns")
        shutil.copyfile(temporary / "ArcForge.ico", BRAND / "ArcForge.ico")
        shutil.copyfile(temporary / "arcforge.res", BRAND / "arcforge.res")
    (BRAND / "arcforge.png").write_bytes(rendered[256])


if __name__ == "__main__":
    main()
