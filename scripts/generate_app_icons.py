#!/usr/bin/env python3
"""Regenerate the native ArcForge application icons from the brand artwork."""

import argparse
from pathlib import Path
import shutil
import struct
import subprocess
from tempfile import TemporaryDirectory

BRAND = Path(__file__).resolve().parents[1] / "assets" / "brand"
MACOS_ICON = BRAND / "macos" / "ArcForge.icon"
MACOS_ARTWORK = MACOS_ICON / "Assets" / "ArcForge-Thaw.png"
# ArcForge Unpacker Free (#643): the same artwork in teal, so that the two
# applications are told apart in Finder and the Dock. The artwork is
# ArcForge-Thaw.png after `magick ... -modulate 97,70,76` and `oxipng -o 3`.
UNPACKER_ICON = BRAND / "macos" / "ArcForgeUnpackerFree.icon"
UNPACKER_ARTWORK = UNPACKER_ICON / "Assets" / "ArcForge-Unpacker.png"
UNPACKER = BRAND / "unpacker"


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


def write_macos_icons(directory, icon=MACOS_ICON, artwork=MACOS_ARTWORK, name="ArcForge"):
    """Write `<name>.icns` from `artwork` and `catalog/Assets.car` from the
    Icon Composer file `icon` into `directory`."""
    iconset = directory / f"{name}.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale, suffix in ((1, ""), (2, "@2x")):
            path = iconset / f"icon_{size}x{size}{suffix}.png"
            pixels = str(size * scale)
            subprocess.run(
                ["sips", "-z", pixels, pixels, str(artwork), "--out", str(path)],
                check=True,
                stdout=subprocess.DEVNULL,
            )
    subprocess.run(["iconutil", "-c", "icns", str(iconset)], check=True)
    catalog = directory / "catalog"
    catalog.mkdir()
    subprocess.run(
        [
            "xcrun", "actool", str(icon), "--compile", str(catalog),
            "--platform", "macosx", "--minimum-deployment-target", "13.0",
            "--app-icon", name, "--output-partial-info-plist", str(directory / "Icon.plist"),
        ],
        check=True,
    )


def write_unpacker_icons():
    with TemporaryDirectory(prefix="arcforge-unpacker-icons-") as directory:
        temporary = Path(directory)
        write_macos_icons(temporary, UNPACKER_ICON, UNPACKER_ARTWORK, "ArcForgeUnpackerFree")
        UNPACKER.mkdir(exist_ok=True)
        shutil.copyfile(temporary / "ArcForgeUnpackerFree.icns", UNPACKER / "ArcForgeUnpackerFree.icns")
        shutil.copyfile(temporary / "catalog" / "Assets.car", UNPACKER / "Assets.car")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--llvm-rc", default="llvm-rc", help="path to the LLVM resource compiler")
    parser.add_argument("--unpacker-only", action="store_true",
                        help="regenerate only the icons of ArcForge Unpacker Free, which needs no llvm-rc")
    args = parser.parse_args()
    write_unpacker_icons()
    if args.unpacker_only:
        return
    resource_compiler = shutil.which(args.llvm_rc)
    if resource_compiler is None:
        parser.error("llvm-rc is required to regenerate arcforge.res")

    windows_sizes = (16, 24, 32, 40, 48, 64, 96, 128, 256)
    rendered = {size: render(size) for size in windows_sizes}
    with TemporaryDirectory(prefix="arcforge-icons-") as directory:
        temporary = Path(directory)
        write_macos_icons(temporary)
        write_ico(temporary / "ArcForge.ico", [(size, rendered[size]) for size in windows_sizes])
        (temporary / "arcforge.rc").write_text('1 ICON "ArcForge.ico"\n', encoding="utf-8")
        subprocess.run(
            [resource_compiler, "/fo", "arcforge.res", "arcforge.rc"], cwd=temporary, check=True
        )
        shutil.copyfile(temporary / "ArcForge.icns", BRAND / "ArcForge.icns")
        shutil.copyfile(temporary / "catalog" / "Assets.car", BRAND / "Assets.car")
        shutil.copyfile(temporary / "ArcForge.ico", BRAND / "ArcForge.ico")
        shutil.copyfile(temporary / "arcforge.res", BRAND / "arcforge.res")
    (BRAND / "arcforge.png").write_bytes(rendered[256])


if __name__ == "__main__":
    main()
