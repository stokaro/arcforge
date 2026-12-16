"""Build compressed file systems with the Linux utilities, without mounting them."""

import argparse
import hashlib
import os
from pathlib import Path
import stat
import subprocess
import tempfile


def content():
    return {
        "Guide.txt": b"Read the field notes.\n",
        "Notes/Blue.txt": b"Blue notes.\n",
        "Notes/Empty": b"",
        "Notes/Samples.bin": (b"Lake" * 1024 + bytes(4096)
                              + hashlib.shake_256(b"sample").digest(4096)
                              + b"Last page.\n"),
    }


def check(image, work, special):
    target = work / image.stem
    if image.suffix == ".sqfs":
        subprocess.run(["unsquashfs", "-processors", "1", "-no-progress", "-d",
                        target, image], check=True)
    else:
        subprocess.run(["fsck.cramfs", "-b", "4096", f"--extract={target}", image], check=True)
    expected = {"Notes", *content()}
    if special:
        expected.update(("Readme", "Queue"))
        assert (target / "Readme").readlink() == Path("Guide.txt")
        assert stat.S_ISFIFO((target / "Queue").lstat().st_mode)
    assert {str(p.relative_to(target)) for p in target.rglob("*")} == expected
    for name, payload in content().items():
        assert (target / name).read_bytes() == payload
    print(image.name, image.stat().st_size, hashlib.sha256(image.read_bytes()).hexdigest())


def squash(src, image, options):
    subprocess.run(["mksquashfs", src, image, "-quiet", "-processors", "1",
                    "-no-progress", "-noappend", "-no-xattrs", "-no-exports",
                    "-comp", "gzip", "-b", "4096", "-all-root",
                    "-all-time", "1735689600", "-mkfs-time", "1735689600",
                    *options], check=True)


def build(out, work):
    src = work / "Files"
    (src / "Notes").mkdir(parents=True)
    for name, data in content().items():
        (src / name).write_bytes(data)
    # Ordinary 4.0 defaults, including the export lookup table.
    exported = out / "export.sqfs"
    subprocess.run(["mksquashfs", src, exported, "-noappend", "-quiet", "-processors", "1",
                    "-no-progress", "-all-root", "-all-time", "1735689600",
                    "-mkfs-time", "1735689600"], check=True)
    check(exported, work, False)
    for special in (False, True):
        if special:
            (src / "Readme").symlink_to("Guide.txt")
            os.mkfifo(src / "Queue")
        for name, options in [
            ("fragment", ["-always-use-fragments"]),
            ("stored", ["-no-fragments", "-noI", "-noD", "-noF"]),
        ]:
            if special and name == "stored":
                continue
            image = out / (("links" if special else name) + ".sqfs")
            squash(src, image, options)
            check(image, work, special)
        for endian in ("little", "big"):
            if special and endian == "big":
                continue
            image = out / (("special" if special else endian) + ".cramfs")
            subprocess.run(["fakeroot", "mkfs.cramfs", "-b", "4096", "-N", endian,
                            "-n", "ArcForge", src, image], check=True)
            check(image, work, special)

    # A compressed shared fragment followed in the same stream by both a
    # zero page and an incompressible page. Check the original file bytes.
    mixed = work / "Mixed"
    mixed.mkdir()
    for name in ("Red", "Blue"):
        (mixed / name).write_bytes((name + "\n").encode() * 64)
    (mixed / "Samples.bin").write_bytes(content()["Notes/Samples.bin"])
    image = out / "mixed.sqfs"
    squash(mixed, image, [])
    target = work / "mixed-copy"
    subprocess.run(["unsquashfs", "-processors", "1", "-no-progress", "-d",
                    target, image], check=True)
    for source in mixed.iterdir():
        assert (target / source.name).read_bytes() == source.read_bytes()

    # A directory and an inode table spanning multiple metadata blocks.
    tree = work / "Directory"
    tree.mkdir()
    for i in range(360):
        (tree / f"Page number {i:04d}.txt").write_bytes(f"Page {i}\n".encode())
    (tree / "Also page 1").hardlink_to(tree / "Page number 0001.txt")
    image = out / "directory.sqfs"
    squash(tree, image, [])
    target = work / "copy"
    subprocess.run(["unsquashfs", "-processors", "1", "-no-progress", "-d",
                    target, image], check=True)
    assert sorted(p.name for p in target.iterdir()) == sorted(p.name for p in tree.iterdir())
    assert all((target / p.name).read_bytes() == p.read_bytes() for p in tree.iterdir())
    assert (target / "Also page 1").samefile(target / "Page number 0001.txt")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    args.out.mkdir()
    os.umask(0o022)
    with tempfile.TemporaryDirectory() as work:
        build(args.out, Path(work))
