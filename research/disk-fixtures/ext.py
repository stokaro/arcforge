"""Create unmounted ext2, ext3 and ext4 volumes. Check their bytes with two readers."""

import argparse
import gzip
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile


def generate(folder, fs, size, mib):
    payload = folder / "Entries"
    payload.mkdir()
    (payload / "Cards").mkdir()
    (payload / "Unused").mkdir()
    files = {"Cards/Field notes.txt": b"Blue notes.\n",
             "Palette.bin": bytes(range(256)) * 97,
             "Sparse": b"header" + bytes(18432 - 6) + b"tail"}
    for name, data in files.items():
        with (payload / name).open("xb") as file:
            if name == "Sparse":
                file.write(data[:6])
                file.seek(18432)
                file.write(data[-4:])
            else:
                file.write(data)
    for path in [payload, *payload.rglob("*")]:
        os.utime(path, (1768566600, 1768566600))
    image = folder / "volume.img"
    with image.open("xb") as file:
        file.truncate(mib << 20)
    subprocess.run(["faketime", "-f", "2026-01-16 12:30:00",
                    "mke2fs", "-t", fs, "-q", "-I", "256", "-b", str(size),
                    "-O", "^orphan_file",
                    "-E", "hash_seed=25a23f8e-e277-489d-ab7d-60921ecab4b7,"
                          "lazy_itable_init=0,lazy_journal_init=0,root_owner=0:0",
                    "-U", "901101f4-f3eb-416e-90e7-af091257ffce", "-L", "JOURNAL",
                    "-d", payload, image], check=True)
    if mib > 8:
        # A sparse backup group can leave its block bitmap uninitialized.
        # Recompute the descriptor checksum before reopening the image.
        subprocess.run(["debugfs", "-w", "-f", "-", image], check=True,
                       input=b"set_bg 3 flags 7\nset_bg 3 checksum calc\n")
    subprocess.run(["e2fsck", "-fn", image], check=True)
    listing = subprocess.check_output(["fls", "-f", fs, "-rp", image], text=True)
    for name, data in files.items():
        inode, = [line.split()[1].rstrip(":") for line in listing.splitlines()
                  if line.endswith("\t" + name)]
        assert subprocess.check_output(["icat", "-f", fs, image, inode]) == data
        assert subprocess.check_output(["debugfs", "-R", 'cat "/' + name + '"', image]) == data
        print(fs, size, name, inode, hashlib.sha256(data).hexdigest())
    return image.read_bytes()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    folder = parser.parse_args().out.absolute()
    folder.mkdir()
    os.environ.update(TZ="UTC", LC_ALL="C", E2FSPROGS_FAKE_TIME="1768566600",
                      SOURCE_DATE_EPOCH="1768566600")
    os.umask(0)
    for filesystem, block, mib in (("ext2", 1024, 8), ("ext3", 1024, 8), ("ext4", 1024, 8),
                                   ("ext4", 4096, 8), ("ext4", 1024, 40)):
        suffix = "-multi" if mib > 8 else ""
        with tempfile.TemporaryDirectory() as workdir:
            content = generate(Path(workdir), filesystem, block, mib)
            with (folder / f"{filesystem}-{block}{suffix}.img.gz").open("xb") as file:
                with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                    stream.write(content)
