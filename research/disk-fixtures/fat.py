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


def unusual(work, out):
    """Volumes that need more than the usual layout. mtools leaves the short
    names in the code page of its settings, as DOS does, and with -b it writes
    folders whose "." record has cluster 0."""
    settings = work / "mtoolsrc"
    settings.write_text("default_codepage=866\n")
    source = work / "Папка"
    (source / "Глубже").mkdir(parents=True)
    (source / "Глубже/Notes.txt").write_bytes(b"Blue notes.\n")
    (source / "Palette.bin").write_bytes(bytes(range(256)) * 300)
    os.environ.update(MTOOLSRC=str(settings), SOURCE_DATE_EPOCH="1768566600")
    for name, size, unit, options in [
            ("short-names", 360 * 1024, 1024, ["-F", "12"]),
            ("big-clusters", 4 << 20, 65536, ["-F", "32", "-s", "128"]),
            ("atari", 1 << 20, 1024, ["-A", "-f", "3"])]:
        disk = work / f"fat-{name}.img"
        with disk.open("xb") as image:
            image.truncate(size)
        run("mkfs.fat", "--invariant", *options, disk)
        run("mcopy", "-s", "-b", "-i", disk, source, "::")
        if name == "short-names":
            run("mmd", "-i", disk, "::/ПИСЬМА")
            for path in ["ПИСЬМА/ПРИВЕТ.TXT", "РАК.TXT", "README.TXT"]:
                run("mcopy", "-i", disk, "-", "::/" + path, input=path.encode())
        run("mdir", "-i", disk, "-/b", "::")
        for path in source.rglob("*.*"):
            name = "::/" + str(path.relative_to(work))
            found = run("mcopy", "-i", disk, name, "-", stdout=subprocess.PIPE).stdout
            assert found == path.read_bytes(), name
            # mcopy fills the last cluster with memory that it did not clear.
            data = disk.read_bytes()
            at = data.index(found)
            end = at + -(-len(found) // unit) * unit
            disk.write_bytes(data[:at + len(found)] + bytes(end - at - len(found)) + data[end:])
        pack(disk, out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    parser.add_argument("--unusual", action="store_true",
                        help="only the volumes with an unusual layout")
    args = parser.parse_args()
    folder = args.out.absolute()
    folder.mkdir()
    with tempfile.TemporaryDirectory() as workdir:
        if not args.unusual:
            for width, length in [(12, 1440 * 1024), (16, 8 << 20), (32, 34 << 20)]:
                fat(Path(workdir), folder, width, length)
            partition(Path(workdir), folder)
        unusual(Path(workdir), folder)
