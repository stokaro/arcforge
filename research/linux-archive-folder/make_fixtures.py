#!/usr/bin/env python3
"""Write the archives of the folder study (#881) into a new directory.

    python3 -I make_fixtures.py OUT

Writes the trees and the archives that only need the Python standard
library. bench.sh adds the 7z and RAR forms with 7-Zip and afc.

tree/     1,000 folders of 100 small files each (100,000 files)
flat/     one folder of 100,000 small files
payload/  100 text files of 2 MiB, then zz/last.txt, so a reader of
          last.txt in a solid stream decodes about 200 MiB first
names/    a small mixed archive for the safety checks
"""

import os
import random
import stat
import sys
import tarfile
import zipfile
from pathlib import Path

WORDS = (
    "archive folder entry member stream header block window offset index "
    "listing reader writer buffer cache mount path name link file data"
).split()


def small(index):
    return f"file {index}\n".encode() * 4


def write_tree(root, folders, per_folder):
    for folder in range(folders):
        directory = root / f"d{folder:04}"
        directory.mkdir(parents=True)
        for item in range(per_folder):
            (directory / f"f{item:05}.txt").write_bytes(small(folder * per_folder + item))


def write_payload(root):
    rng = random.Random(881)
    data = root / "data"
    data.mkdir(parents=True)
    for index in range(100):
        words = rng.choices(WORDS, k=2 * 1024 * 1024 // 6)
        text = " ".join(words).encode()[: 2 * 1024 * 1024]
        (data / f"part{index:03}.txt").write_bytes(text)
    last = root / "zz"
    last.mkdir()
    (last / "last.txt").write_bytes(b"the last member\n" * 4096)


def zip_dir(source, target, method=zipfile.ZIP_DEFLATED):
    with zipfile.ZipFile(target, "w", method, compresslevel=6) as archive:
        for directory, folders, files in os.walk(source):
            folders.sort()
            relative = Path(directory).relative_to(source)
            if str(relative) != ".":
                archive.write(directory, f"{relative.as_posix()}/")
            for name in sorted(files):
                path = Path(directory) / name
                archive.write(path, (relative / name).as_posix())


def add_sorted(archive, source):
    for directory, folders, files in os.walk(source):
        folders.sort()
        relative = Path(directory).relative_to(source)
        if str(relative) != ".":
            archive.add(directory, relative.as_posix(), recursive=False)
        for name in sorted(files):
            archive.add(Path(directory) / name, (relative / name).as_posix())


def tar_sorted(source, target, mode):
    with tarfile.open(target, mode, format=tarfile.PAX_FORMAT) as archive:
        add_sorted(archive, source)


def names_zip(target, png):
    """A ZIP with the cases the folder view must handle."""
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Docs/readme.txt", b"plain text\n")
        archive.writestr("Docs/Readme.TXT", b"differs only in case\n")
        archive.writestr("Pictures/red.png", png)
        archive.writestr("Pictures/stored.png", png, compress_type=zipfile.ZIP_STORED)
        archive.writestr("Docs/readme.txt", b"a second member with the same name\n")
        archive.writestr("../outside.txt", b"a path that climbs out\n")
        archive.writestr("/absolute.txt", b"an absolute path\n")
        # Patched below to a code page 437 name without the UTF-8 flag.
        archive.writestr("MXller.txt", b"cp437 name\n")
        for name, target_text in (
            ("Links/inside", "../Docs/readme.txt"),
            ("Links/up", "../.."),
            ("Links/absolute", "/etc/hostname"),
            ("Links/self", "."),
            ("Links/through-self", "self/../.."),
        ):
            link = zipfile.ZipInfo(name)
            link.create_system = 3
            link.external_attr = (stat.S_IFLNK | 0o777) << 16
            archive.writestr(link, target_text)
        nested = zipfile.ZipInfo("Nested/inner.zip")
        buffer = Path(target).with_suffix(".inner.zip")
        with zipfile.ZipFile(buffer, "w") as inner:
            inner.writestr("inner.txt", b"inside the nested archive\n")
        archive.writestr(nested, buffer.read_bytes())
        buffer.unlink()
    # 0x81 is u with diaeresis in code page 437. The name is in no CRC.
    data = Path(target).read_bytes()
    assert data.count(b"MXller.txt") == 2
    Path(target).write_bytes(data.replace(b"MXller.txt", b"M\x81ller.txt"))


def names_tar(target, png):
    import io

    with tarfile.open(target, "w", format=tarfile.PAX_FORMAT) as archive:
        def add(name, data=b"", kind=tarfile.REGTYPE, link=""):
            info = tarfile.TarInfo(name)
            info.type = kind
            info.linkname = link
            info.size = len(data) if kind == tarfile.REGTYPE else 0
            info.mode = 0o644
            archive.addfile(info, io.BytesIO(data) if data else None)

        add("Docs/readme.txt", b"plain text\n")
        add("Pictures/red.png", png)
        add("Links/hard", kind=tarfile.LNKTYPE, link="Docs/readme.txt")
        add("Links/inside", kind=tarfile.SYMTYPE, link="../Docs/readme.txt")
        add("Links/up", kind=tarfile.SYMTYPE, link="../..")
        add("Special/fifo", kind=tarfile.FIFOTYPE)


def png_bytes():
    import struct
    import zlib

    width = height = 64
    rows = b"".join(b"\x00" + b"\xd0\x30\x30" * width for _ in range(height))

    def chunk(kind, body):
        crc = zlib.crc32(kind + body) & 0xFFFFFFFF
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", crc)

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


def main():
    out = Path(sys.argv[1])
    out.mkdir()
    trees = out / "trees"
    write_tree(trees / "tree", 1000, 100)
    write_tree(trees / "flat", 1, 100000)
    write_payload(trees / "payload")
    for name in ("tree", "flat"):
        zip_dir(trees / name, out / f"{name}.zip")
        tar_sorted(trees / name, out / f"{name}.tar", "w")
    tar_sorted(trees / "tree", out / "tree.tar.gz", "w:gz")
    tar_sorted(trees / "payload", out / "payload.tar.gz", "w:gz")
    zip_dir(trees / "payload", out / "payload.zip")
    png = png_bytes()
    names_zip(out / "names.zip", png)
    names_tar(out / "names.tar", png)


if __name__ == "__main__":
    main()
