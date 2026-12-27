"""Build one SquashFS image for each compressor and writer, without a mount.

Needs squashfs-tools and squashfs-tools-ng. `unsquashfs` or `rdsquashfs` must
read every image as the tree says before it is kept.
"""

import argparse
import hashlib
import os
from pathlib import Path
import stat
import struct
import subprocess
import tempfile

TIME = 1767225600


def code():
    """Calls to one place from many: the x86 filter makes them equal."""
    data = bytearray()
    for n in range(1200):
        data += b"\xe8" + struct.pack("<i", 0x4000 - (len(data) + 5))
        data += b"\x89" + hashlib.sha256(bytes([n % 7])).digest()[:4]
    return bytes(data)


def programs():
    """Calls to one place, as each processor has them. The XZ filter for the
    processor turns them into the same bytes."""
    target, size = 0x8000, 20 << 10

    def program(length, call):
        data = bytearray()
        while len(data) < size:
            data += call(target - len(data)) + hashlib.sha256(bytes([len(data) % 7])).digest()[:length]
        return bytes(data[:size])

    def thumb(far):
        far = (far - 4) >> 1 & 0x3fffff
        return struct.pack("<2H", 0xf000 | far >> 11, 0xf800 | far & 0x7ff)

    def ia64(far):
        # Two empty instructions and a call, which has its distance in two parts.
        far = far >> 4 & 0x1fffff
        call = 5 << 37 | (far & 0xfffff) << 13 | (far >> 20) << 36
        return (0x10 | call << 87).to_bytes(16, "little")

    return {
        "arm": program(12, lambda far: struct.pack("<I", 0xeb000000 | (far - 8) >> 2 & 0xffffff)),
        "armthumb": program(4, thumb),
        "ia64": program(16, ia64),
        "powerpc": program(12, lambda far: struct.pack(">I", 0x48000001 | far & 0x3fffffc)),
        "sparc": program(12, lambda far: struct.pack(">I", 0x40000000 | far >> 2 & 0x3fffffff)),
    }


def filters(image):
    """The filters before LZMA2 in the headers of the XZ blocks."""
    data = image.read_bytes()
    found, at = set(), 0
    while (at := data.find(b"\xfd7zXZ\0", at)) >= 0:
        flags, at = data[at + 13], at + 14
        # The packed and the plain size can come before the filters.
        for _ in range((flags >> 6).bit_count()):
            while data[at] & 0x80:
                at += 1
            at += 1
        if flags & 3:
            found.add(data[at])
    return found


def content():
    return {
        "Code.bin": code(),
        "Guide.txt": b"Read the field notes.\n",
        "Notes/Blue.txt": b"Blue notes.\n",
        "Notes/Empty": b"",
        "Notes/Lines.txt": b"".join(b"Line %d of the notes\n" % n for n in range(1500)),
        "Notes/Noise.bin": hashlib.shake_256(b"noise").digest(5000),
        "Notes/Sparse.bin": (b"Lake" * 1024 + bytes(40960) + b"Last page.\n"),
    }


def tree(root):
    for name, data in content().items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    (root / "Notes/Same.txt").hardlink_to(root / "Notes/Blue.txt")
    (root / "Notes/Link").symlink_to("Blue.txt")
    for path in [*root.rglob("*"), root]:
        path.is_symlink() or path.chmod(0o755 if path.is_dir() else 0o644)
        os.utime(path, (TIME, TIME), follow_symlinks=False)


def check(image, work, fifo):
    target = work / (image.stem + "-out")
    subprocess.run(["unsquashfs", "-quiet", "-no-progress", "-no-xattrs", "-d", target, image],
                   check=True, stdout=subprocess.DEVNULL)
    names = {"Notes", "Notes/Same.txt", "Notes/Link", *content()}
    if fifo:
        names.add("Queue")
        assert stat.S_ISFIFO((target / "Queue").lstat().st_mode)
    assert {str(p.relative_to(target)) for p in target.rglob("*")} == names
    for name, payload in content().items():
        assert (target / name).read_bytes() == payload
        assert int((target / name).stat().st_mtime) == TIME
    assert os.readlink(target / "Notes/Link") == "Blue.txt"
    data = image.read_bytes()
    print(image.name, len(data), hashlib.sha256(data).hexdigest())


def squash(source, image, *options):
    subprocess.run(["mksquashfs", source, image, "-quiet", "-no-progress", "-noappend",
                    "-processors", "1", "-all-root", "-b", "16384", "-nopad",
                    "-mkfs-time", str(TIME), *options], check=True)


def main(out):
    out.mkdir()
    with tempfile.TemporaryDirectory(prefix="squashfs-") as folder:
        work = Path(folder)
        source = work / "Files"
        source.mkdir()
        tree(source)
        for name, options in {
            "xz": ["-comp", "xz"],
            "xz-x86": ["-comp", "xz", "-Xbcj", "x86", "-Xdict-size", "8192"],
            "zstd": ["-comp", "zstd", "-Xcompression-level", "19"],
            "lzo": ["-comp", "lzo"],
            "lz4": ["-comp", "lz4", "-Xhc"],
            "lzma": ["-comp", "lzma"],
            "options": ["-Xcompression-level", "5", "-Xwindow-size", "14",
                        "-Xstrategy", "default,huffman_only",
                        "-p", f"Queue I {TIME} 644 0 0 f"],
        }.items():
            image = out / f"{name}.sqfs"
            squash(source, image, "-no-xattrs", *options)
            check(image, work, name == "options")
        # The same long value twice, so that the second refers to the first.
        long = "The same long remark. " * 20
        image = out / "attributes.sqfs"
        squash(source, image, "-p", "Guide.txt x user.comment=First",
               "-p", f"Guide.txt x user.remark={long}",
               "-p", f"Code.bin x user.remark={long}",
               "-p", "Code.bin x security.capability=0x0100000200200000000000000000000000000000",
               "-p", "Notes x trusted.color=blue",
               "-p", "Notes/Link x trusted.kind=link")
        check(image, work, False)
        # A filter for each processor but x86, which has an image above.
        code = work / "Programs"
        code.mkdir()
        for name, data in programs().items():
            (code / f"{name}.bin").write_bytes(data)
        for path in [*code.iterdir(), code]:
            path.chmod(0o755)
            os.utime(path, (TIME, TIME))
        image = out / "xz-programs.sqfs"
        squash(code, image, "-no-xattrs", "-no-fragments", "-comp", "xz",
               "-Xbcj", ",".join(programs()))
        assert filters(image) == {5, 6, 7, 8, 9}, filters(image)
        back = work / "programs-out"
        subprocess.run(["unsquashfs", "-quiet", "-no-progress", "-d", back, image], check=True,
                       stdout=subprocess.DEVNULL)
        for name, data in programs().items():
            assert (back / f"{name}.bin").read_bytes() == data
            print(f"{name}.bin", len(data), hashlib.sha256(data).hexdigest())
        # A folder without a file: its list of names takes no byte.
        (work / "Empty").mkdir()
        os.utime(work / "Empty", (TIME, TIME))
        image = out / "empty.sqfs"
        squash(work / "Empty", image, "-no-xattrs")
        subprocess.run(["unsquashfs", "-quiet", "-no-progress", "-d", work / "empty-out", image],
                       check=True, stdout=subprocess.DEVNULL)
        assert not list((work / "empty-out").iterdir())
        # A long file without data that has many names.
        links = work / "Links"
        links.mkdir()
        with (links / "Name 0000").open("wb") as file:
            file.truncate(256 << 20)
        for n in range(1, 3000):
            (links / f"Name {n:04}").hardlink_to(links / "Name 0000")
        for path in [*links.iterdir(), links]:
            path.chmod(0o755 if path.is_dir() else 0o644)
            os.utime(path, (TIME, TIME))
        image = out / "many-names.sqfs"
        squash(links, image, "-no-xattrs", "-b", "4096", "-comp", "xz")
        # squashfs-tools-ng: from a folder and from a TAR file.
        image = out / "gensquashfs.sqfs"
        subprocess.run(["gensquashfs", "--pack-dir", source, "--keep-time", "--all-root", "-q",
                        "-c", "gzip", "-b", "16384", "-B", "1024", "-j", "1",
                        "-d", f"mtime={TIME}", image], check=True)
        check(image, work, False)
        image = out / "tar2sqfs.sqfs"
        archive = subprocess.run(["tar", "--sort=name", "--owner=0", "--group=0", "-C", source,
                                  "-c", "."], check=True, stdout=subprocess.PIPE).stdout
        subprocess.run(["tar2sqfs", "-q", "-c", "xz", "-b", "16384", "-B", "1024", "-j", "1",
                        "-d", f"mtime={TIME}", image], check=True, input=archive)
        check(image, work, False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    main(parser.parse_args().out)
