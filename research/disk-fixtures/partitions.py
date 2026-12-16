"""Create small data-only reference images. Run as an ordinary user in an empty directory."""

import argparse
import os
from pathlib import Path
import subprocess


def image(name, length):
    file = root / name
    with file.open("xb") as target:
        target.truncate(length)
    return file


def table(file, sector, spec):
    subprocess.run(["sfdisk", "--quiet", "--no-reread", "--no-tell-kernel",
                    "--sector-size", str(sector), file], input=spec, check=True, text=True)
    subprocess.run(["sfdisk", "--sector-size", str(sector), "--dump", file], check=True)


def marker(file, start):
    with file.open("r+b") as output:
        output.seek(start)
        output.write(b"Field notes\n")


def gpt(sector, size):
    file = image(f"gpt-{sector}.img", size)
    table(file, sector, """label: gpt
label-id: DA583A5D-5B0A-4C6D-A0BB-AAFEF6422B04
unit: sectors
first-lba: 34

start=40,size=8,type=linux,uuid=35746E9C-F4CD-4EFB-88AC-C43FD3204BCD,name="North"
start=50,size=8,type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7,uuid=AE144990-5363-41CA-825C-5D2F7901D952,name="Files"
""")
    marker(file, 50 * sector)


def dos():
    file = image("mbr-extended.img", 80 * 1024)
    table(file, 512, """label: dos
label-id: 0x33002211
unit: sectors

start=1,size=8,type=83
start=16,size=144,type=5
start=17,size=16,type=b
start=90,size=40,type=83
""")
    marker(file, 90 * 512)


def mac(sector=512, empty=False):
    key = "apple-empty" if empty else ("apple" if sector == 512 else f"apple-{sector}")
    file = image(key + ".img", 256 * sector)
    partitions = [] if empty else ["mkpart", "Archive", "hfs", "64s", "99s",
                                    "mkpart", "Data", "hfs", "100s", "159s"]
    subprocess.run(["parted", "-s", file, "mklabel", "mac", *partitions, "unit", "s", "print"],
                   env=dict(os.environ, PARTED_SECTOR_SIZE=str(sector)), check=True)
    if not empty:
        marker(file, 64 * sector)
    subprocess.run(["mmls", "-b", str(sector), file], check=True)


def empty(kind, key):
    file = image(f"empty-{kind}.img", 96 * 1024)
    table(file, 512, f"label: {kind}\nlabel-id: {key}\nunit: sectors\n\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    root = parser.parse_args().out.absolute()
    root.mkdir()
    gpt(512, 96 * 1024)
    gpt(4096, 288 * 1024)
    dos()
    mac()
    mac(2048)
    mac(4096)
    mac(empty=True)
    empty("gpt", "DA583A5D-5B0A-4C6D-A0BB-AAFEF6422B04")
    empty("dos", "0x9ea54581")
