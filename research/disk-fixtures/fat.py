"""Build FAT images and check the files without mounting any volume."""

import argparse
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def run(*args, **kwargs):
    env = dict(os.environ, TZ="UTC", LC_ALL="C.UTF-8")
    return subprocess.run(args, check=True, env=env, **kwargs)


def pack(path, out):
    with path.open("rb") as src, (out / (path.name + ".gz")).open("xb") as file:
        with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as dest:
            shutil.copyfileobj(src, dest)


def fat(work, out, bits, size):
    disk = work / f"fat{bits}.img"
    with disk.open("xb") as image:
        image.truncate(size)
    run("mkfs.fat", "--invariant", "-F", str(bits), "-s", "1", "-n", "JOURNAL", disk)
    clock = ("faketime", "2026-01-16 12:30:00")
    run(*clock, "mmd", "-i", disk, "::/Documents", "::/Empty")
    files = {"Documents/Field notes.txt": b"Blue notes.\n", "BLANK.BIN": b"",
             "Documents/Palette.bin": bytes(range(256)) * 5}
    for path, data in files.items():
        run(*clock, "mcopy", "-i", disk, "-", "::/" + path, input=data)
        result = run("7z", "x", "-tfat", "-so", disk, path, stdout=subprocess.PIPE)
        assert result.stdout == data
        print(bits, path, hashlib.sha256(result.stdout).hexdigest())
    run("fsck.fat", "-n", disk)
    run("mdir", "-i", disk, "-/b", "::")
    pack(disk, out)


def partition(work, out):
    source = work / "fat12.img"
    disk = work / "journal.img"
    sectors = source.stat().st_size // 512
    with disk.open("xb") as image:
        image.truncate((2048 + sectors + 8) * 512)
    run("sfdisk", "--no-tell-kernel", "--no-reread", "--quiet", disk,
        input=f"label: dos\nlabel-id: 0x4267f073\n\nstart=2048,size={sectors},type=1\n",
        text=True)
    with disk.open("r+b") as image, source.open("rb") as payload:
        image.seek(2048 * 512)
        shutil.copyfileobj(payload, image)
        image.write(b"Past the end of the partition.\n")
    partition_bytes = run("7z", "x", "-tmbr", "-so", disk, "0.fat", stdout=subprocess.PIPE).stdout
    assert partition_bytes == source.read_bytes()
    extracted = work / "partition.fat"
    extracted.write_bytes(partition_bytes)
    result = run("7z", "x", "-tfat", "-so", extracted, "Documents/Field notes.txt",
                 stdout=subprocess.PIPE)
    assert result.stdout == b"Blue notes.\n"
    print("Partition 1, Documents/Field notes.txt", hashlib.sha256(result.stdout).hexdigest())
    pack(disk, out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    folder = parser.parse_args().out.absolute()
    folder.mkdir()
    with tempfile.TemporaryDirectory() as workdir:
        for width, length in [(12, 1440 * 1024), (16, 8 << 20), (32, 34 << 20)]:
            fat(Path(workdir), folder, width, length)
        partition(Path(workdir), folder)
