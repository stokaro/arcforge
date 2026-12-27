#!/usr/bin/env python3
"""Make optical-hdiutil-large.sp.gz on macOS: a disc with files over 4 GiB.

`hdiutil makehybrid` writes ISO 9660 and UDF trees for the same files. A size
in ISO 9660 has 32 bits, and hdiutil stores 4,294,967,295 for each larger one.
The image has 9 GB, nearly all of it zeros, so only its blocks with other data
are kept: the length of the image, and then the place, the length and the bytes
of each block of 64 KiB, all numbers little-endian.

usage: large.py WORK_FOLDER OUTPUT
"""
import gzip
import pathlib
import struct
import subprocess
import sys

BLOCK = 1 << 16
FILES = {"large.img": 4300 << 20, "exact.img": 4096 << 20}


def main():
    work = pathlib.Path(sys.argv[1])
    source = work / "source"
    source.mkdir(parents=True)
    for name, size in FILES.items():
        with open(source / name, "wb") as file:
            file.write(b"ArcForge large file\n")
            file.truncate(size)
    (source / "small.txt").write_bytes(b"ArcForge small file\n")
    image = work / "large.iso"
    subprocess.run(["hdiutil", "makehybrid", "-quiet", "-iso", "-udf", "-default-volume-name",
                    "LARGE", "-o", image, source], check=True)
    packed = bytearray(struct.pack("<Q", image.stat().st_size))
    with open(image, "rb") as file:
        at = 0
        while block := file.read(BLOCK):
            if block.count(0) != len(block):
                packed += struct.pack("<QI", at, len(block)) + block
            at += len(block)
    pathlib.Path(sys.argv[2]).write_bytes(gzip.compress(packed, 9, mtime=0))


if __name__ == "__main__":
    main()
