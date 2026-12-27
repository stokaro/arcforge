"""Make ext volumes with the features that Linux uses, and record what debugfs reads from them.

Needs mke2fs, e2fsck and debugfs of e2fsprogs 1.47 or later. No mount and no administrator rights. The checksum
seed, the numbers of the files and the times of the volume itself differ from run to run."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

TIME = 1768566600
WORDS = b"".join(b"%d green cards in the blue box. " % n for n in range(9000))


def debugfs(image, *commands, write=False):
    """The output of each command."""
    out = subprocess.run(["debugfs", *(["-w"] if write else []), "-f", "-", image], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                         input=b"".join(os.fsencode(c) + b"\n" for c in commands)).stdout
    return [part.partition(b"\n")[2] for part in re.split(rb"(?m)^debugfs: +", out)[1:]]


def quoted(name):
    return '"' + name.replace('"', '""') + '"'


class Volume:
    def __init__(self, work, name, megabytes, *options):
        self.image, self.tree = work / name, work / (name + ".d")
        self.megabytes, self.options = megabytes, options
        self.tree.mkdir()

    def file(self, path, data, time=TIME):
        path = os.fsencode(self.tree) + b"/" + os.fsencode(path)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "xb") as file:
            for at in range(0, len(data), 65536):
                part = data[at:at + 65536]
                if any(part):
                    file.seek(at)
                    file.write(part)
            file.truncate(len(data))
        os.utime(path, (time, time))

    def link(self, path, target):
        (self.tree / path).parent.mkdir(exist_ok=True)
        os.symlink(target, self.tree / path)
        os.utime(self.tree / path, (TIME, TIME), follow_symlinks=False)

    def make(self, *commands, repair=False):
        for path in [self.tree, *self.tree.rglob("*")]:
            if path.is_dir() and not path.is_symlink():
                os.utime(path, (TIME, TIME))
        with self.image.open("xb") as file:
            file.truncate(self.megabytes << 20)
        subprocess.run(["mke2fs", "-q", "-F", *self.options, "-d", self.tree, self.image], check=True, stderr=subprocess.DEVNULL)
        if commands:
            debugfs(self.image, *commands, write=True)
        # The repair (-D) also makes the index of large folders.
        done = subprocess.run(["e2fsck", "-fyD" if repair else "-fn", self.image], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        assert done.returncode in (0, 1) if repair else done.returncode == 0, done.stdout.decode()

    def items(self):
        """What debugfs reads. Bytes of a name that are no UTF-8 are written as \\xNN."""
        found, queue = {}, [(2, "")]
        while queue:
            inode, folder = queue.pop(0)
            listing = debugfs(self.image, f"ls -p <{inode}>")[0]
            for number, mode, name in re.findall(rb"/(\d+)/([0-7]+)/\d+/\d+/([^/]*)/\d*/\n", listing):
                number, mode = int(number), int(mode, 8)
                if name in (b".", b"..") or number == 0:
                    continue
                path = folder + name.decode("utf-8", "backslashreplace")
                found[path] = self.item(number, mode)
                if mode >> 12 == 4:
                    queue.append((number, path + "/"))
        return found

    def item(self, number, mode):
        text = debugfs(self.image, f"stat <{number}>")[0].decode("utf-8", "surrogateescape")
        field = lambda pattern: re.search(pattern, text)
        seconds = int(field(r"mtime: 0x([0-9a-f]+)")[1], 16)
        seconds -= (seconds >> 31) << 32
        extra = field(r"mtime: 0x[0-9a-f]+:([0-9a-f]+)")
        seconds += (int(extra[1], 16) & 3) << 32 if extra else 0
        item = {"inode": number, "mode": mode, "uid": int(field(r"User: +(\d+)")[1]), "gid": int(field(r"Group: +(\d+)")[1]), "modified": seconds}
        size = int(field(r"Size: (\d+)")[1])
        device = field(r"Device major/minor number: (\d+):(\d+)")
        if device:
            item["device"] = f"{int(device[1])}, {int(device[2])}"
        attributes = re.findall(r"^  ([\w.]+) \((\d+)\)", text, re.M)
        if any(name != "system.data" for name, _ in attributes):
            item["attributes"] = [f"{name} ({size} bytes)" for name, size in attributes if name != "system.data"]
        if mode >> 12 in (8, 10):
            if size < 65536 and mode >> 12 == 10 and "Fast link dest" in text:
                data = field(r'(?s)Fast link dest: "(.*?)"\n')[1].encode()
            else:
                out = self.image.parent / "dump"
                debugfs(self.image, f"dump <{number}> {out}")
                data = out.read_bytes()[:size]  # It writes all 60 bytes of inline data.
                out.unlink()
            if mode >> 12 == 10:
                item["target"] = data.decode()
            else:
                item.update(size=size, sha256=hashlib.sha256(data).hexdigest())
        return item

    def save(self, to):
        with (to / (self.image.name + ".gz")).open("xb") as file:
            with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                stream.write(self.image.read_bytes())


def usual(work):
    """What a plain mkfs.ext4 makes of a root file system."""
    v = Volume(work, "ext4-default.img", 24, "-t", "ext4", "-b", "1024", "-L", "Fotos ä")
    v.file("etc/hosts", b"127.0.0.1 localhost\n")
    os.link(v.tree / "etc/hosts", v.tree / "etc/hosts.copy")
    os.link(v.tree / "etc/hosts", v.tree / "hosts")
    v.link("bin", "usr/bin")
    v.link("etc/long", "../" + "a/" * 40 + "target")
    v.link("etc/longer", "../" + "folder/" * 30 + "target")
    v.file("usr/bin/tool", WORDS)
    v.file("sparse.bin", bytes(700000) + b"middle" + bytes(1500000) + b"end")
    v.file("empty", b"")
    v.file("names/colon:and\\backslash", b"1\n")
    v.file(b"names/latin-\xe4\xf6.txt", b"2\n")
    v.file("names/line\nbreak", b"3\n")
    v.file("names/日本語 😀.txt", b"4\n")
    v.file("times/2100", b"5\n")
    v.file("times/1960", b"6\n", -315619200)
    v.file("secret", b"7\n" * 1000)
    for n in range(700):
        v.file(f"many/A file with a rather long name, number {n:04d}.txt", b"%d\n" % n)
    (work / "value").write_bytes(WORDS[:900])
    v.make("mknod dev-null c 1 3", "mknod dev-disk b 259 1000", "mknod pipe p", "sif dev-null mode 020666", "sif etc/hosts uid 100000", "sif etc/hosts gid 70000",
           "ea_set usr/bin/tool security.selinux system_u:object_r:bin_t:s0", f"ea_set -f {work}/value usr/bin/tool user.note", "ea_set names user.color blue",
           "mknod socket p", "sif socket mode 0140755", "sif times/2100 mtime @4102444800", *(f"sif {n} mtime @{TIME}" for n in ("dev-null", "dev-disk", "pipe", "socket")), repair=True)
    return v


def inline(work):
    v = Volume(work, "ext4-inline.img", 8, "-t", "ext4", "-b", "1024", "-O", "inline_data")
    v.file("short", b"in the map\n")
    v.file("exact", b"x" * 60)
    v.file("longer", b"in the map and in an attribute, which is where the rest of a small file is\n")
    v.file("outside", b"z" * 400)
    v.file("folder/a", b"a\n")
    for n in range(5):
        v.file(f"fuller/name {n}", b"%d\n" % n)
    v.link("link", "../" + "short/" * 14 + "x")
    v.make()
    return v


def small(work, name, megabytes, *options, commands=(), repair=False):
    v = Volume(work, name, megabytes, *options)
    v.file("Cards/Field notes.txt", b"Blue notes.\n")
    v.file("Palette.bin", bytes(range(256)) * 700)
    v.file("Sparse", b"header" + bytes(300000) + b"tail")
    v.link("Notes", "Cards/Field notes.txt")
    os.link(v.tree / "Palette.bin", v.tree / "Cards/Colors.bin")
    for n in range(60):
        v.file(f"Many/A file with a rather long name, number {n:04d}.txt", b"%d\n" % n)
    v.make(*commands, repair=repair)
    return v


def deep(work):
    """Folders whose last names are at a longer path than Linux programs can write in one piece."""
    v = Volume(work, "ext4-deep.img", 4, "-t", "ext4", "-b", "1024", "-O", "^has_journal")
    v.file("top", b"top\n")
    name = "deep " * 50
    v.make(*[command for _ in range(17) for command in (f"mkdir {quoted(name)}", f"cd {quoted(name)}")], f"write {v.tree}/top bottom")
    return v


def volumes(work):
    yield usual(work)
    yield inline(work)
    yield small(work, "ext4-clusters.img", 16, "-t", "ext4", "-b", "1024", "-C", "16384", "-O", "bigalloc")
    # Groups of 1 MiB, so that the group table needs several blocks. The repair counts the quota of the files, and the
    # blocks of the long attribute.
    (work / "large").write_bytes(WORDS[:5000])
    yield small(work, "ext4-groups.img", 40, "-t", "ext4", "-b", "1024", "-g", "1024", "-O",
                "meta_bg,^resize_inode,64bit,large_dir,casefold,quota,project,mmp,verity,stable_inodes,fast_commit,sparse_super2,encrypt,ea_inode",
                commands=(f"ea_set -f {work}/large Palette.bin user.large",), repair=True)
    yield small(work, "ext4-blocks-64k.img", 32, "-t", "ext4", "-b", "65536", "-O", "^has_journal")
    yield small(work, "ext4-crc16.img", 16, "-t", "ext4", "-b", "4096", "-I", "128", "-O", "^metadata_csum,uninit_bg,^64bit,^has_journal")
    yield small(work, "ext2-revision-0.img", 4, "-t", "ext2", "-b", "1024", "-I", "128", "-O", "none", commands=("ssv rev_level 0",))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    out = parser.parse_args().out.absolute()
    out.mkdir()
    os.environ.update(TZ="UTC", LC_ALL="C")
    os.umask(0o022)
    record = []
    with tempfile.TemporaryDirectory() as work:
        for volume in volumes(Path(work)):
            items = volume.items()
            volume.save(out)
            # One line for each item. The files in the large folders are made by rule, and not listed.
            lines = [f"  {json.dumps(k)}: {json.dumps(v, ensure_ascii=False)}" for k, v in items.items() if not re.match(r"many/|Many/", k)]
            record.append(json.dumps(volume.image.name) + ": {\n" + ",\n".join(lines) + "\n }")
            print(volume.image.name, len(items), "items")
        volume = deep(Path(work))
        volume.save(out)
    (out / "ext-features.json").write_text("{\n " + ",\n ".join(record) + "\n}\n")
