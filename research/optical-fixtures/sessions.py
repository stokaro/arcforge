#!/usr/bin/env python3
"""Make images of discs that were written in several sessions.

Each session is made for its place on the disc with `-C` and names the files of
the one before with `-M`, as for a CD. The image has the sessions one after the
other, as a copy of the whole disc has them. A real CD has 11,400 sectors
between two sessions, and these images have a few.

usage: sessions.py OUTPUT_FOLDER
"""
import gzip
import os
import pathlib
import subprocess
import sys
import tempfile

SECTOR = 2048
TIME = 1_700_000_000
# What each session adds or changes.
SESSIONS = [
    {"old.txt": b"From the first session.\n", "same.txt": b"First version.\n",
     "Folder/deep.txt": b"In a folder.\n"},
    {"new.txt": b"From the second session.\n", "same.txt": b"Second version.\n"},
    {"last.txt": b"From the third session.\n", "same.txt": b"Third version.\n"},
]
TOOLS = {"genisoimage": ["genisoimage", "-quiet"], "xorriso": ["xorriso", "-as", "mkisofs", "-quiet"]}


def main():
    output = pathlib.Path(sys.argv[1])
    output.mkdir(parents=True, exist_ok=True)
    for name, tool in TOOLS.items():
        with tempfile.TemporaryDirectory() as folder:
            work = pathlib.Path(folder)
            image, last = b"", 0
            for number, files in enumerate(SESSIONS):
                source = work / str(number)
                for file, data in files.items():
                    path = source / file
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(data)
                    os.utime(path, (TIME, TIME))
                (work / "before.iso").write_bytes(image)
                # The next session starts at a multiple of 16 sectors.
                start = -(-len(image) // SECTOR // 16) * 16
                place = ["-C", f"{last},{start}", "-M", work / "before.iso"] if image else []
                subprocess.run(
                    [*tool, "-R", "-J", "-V", "SESSIONS", *place, "-o", work / "next.iso", source],
                    check=True, env=os.environ | {"SOURCE_DATE_EPOCH": str(TIME)})
                image = image.ljust(start * SECTOR, b"\0") + (work / "next.iso").read_bytes()
                last = start
        (output / f"optical-sessions-{name}.iso.gz").write_bytes(
            gzip.compress(image, 9, mtime=0))


if __name__ == "__main__":
    main()
