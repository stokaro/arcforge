#!/usr/bin/env python3
"""Make small XFS and Btrfs volumes that Linux fills, and record what it shows.

Of the volumes that are larger or have few files only the blocks with data are
kept. The volumes are mounted, filled and mounted again to read them, so the record is
what the kernel reads. A kernel without XFS of version 4 cannot mount that one,
so mkfs.xfs fills it from a list. It needs root and loop devices, as in a
privileged container, xfsprogs 6 and btrfs-progs 6.

usage: linux_volumes.py OUTPUT_FOLDER
"""
import gzip
import hashlib
import json
import os
import pathlib
import stat
import struct
import subprocess
import sys
import tempfile

MIB = 1 << 20
NANO = 10 ** 9
# The volumes whose loop devices are still to be freed after an error.
OPEN = []


def run(*command):
    done = subprocess.run([str(part) for part in command], capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"{command}: {done.stderr or done.stdout}")
    return done.stdout.strip()


def text(name, length):
    """Lines that no other file has, so that a test finds them in the image."""
    line = f"This is {name}. "
    count = length // (len(line) + 7) + 1
    return "".join(f"{number:06} {line}" for number in range(count)).encode()[:length]


def fill(top, pieces):
    """What a volume of Linux can have, in few blocks."""
    def write(name, data):
        (top / name).write_bytes(data)

    (top / "folder/a/b").mkdir(parents=True)
    write("folder/a/b/deep.txt", b"deep\n")
    write("empty", b"")
    write("small.txt", text("small.txt", 100))
    write("text.txt", text("text.txt", 150_001))
    with open(top / "holes", "wb") as file:
        for at in (0, 70_000, 5 * MIB + 3):
            file.seek(at)
            file.write(b"data at %d" % at)
        file.truncate(6 * MIB)
    with open(top / "reserved", "wb") as file:
        os.posix_fallocate(file.fileno(), 0, 200_000)
        file.seek(50_000)
        file.write(text("reserved", 9000))
    # Two files that grow in turn get many extents.
    with open(top / "pieces", "wb") as first, open(top / "others", "wb") as second:
        for number in range(pieces):
            for file in (first, second):
                file.write(text(f"piece {number}", 4096))
                file.flush()
                os.fdatasync(file.fileno())
    os.unlink(top / "others")
    os.sync()
    run("cp", "--reflink=always", top / "text.txt", top / "shared.txt")
    with open(top / "shared.txt", "r+b") as file:
        file.seek(60_000)
        file.write(b"changed in the copy")
    (top / "many").mkdir()
    names = [f"many/{number:03}-{'n' * (number % 60 + 20)}" for number in range(150)]
    for name in names:
        write(name, b"")
    for name in names[::5]:
        os.unlink(top / name)
    (top / "names").mkdir()
    write("names/ünïcode-日本.txt", b"a name\n")
    write("names/back\\slash:", b"a name\n")
    pathlib.Path(os.fsdecode(os.fsencode(top) + b"/names/latin-\xe9.txt")).write_bytes(b"latin\n")
    os.symlink("folder/a", top / "link")
    os.symlink("t" * 900, top / "long-link")
    os.link(top / "small.txt", top / "folder/second-name")
    os.mkfifo(top / "fifo")
    os.mknod(top / "device", stat.S_IFCHR | 0o600, os.makedev(4, 65))
    write("program", b"#!/bin/sh\n")
    os.chmod(top / "program", 0o4755)
    os.chown(top / "program", 1000, 70_000)
    os.setxattr(top / "program", "user.note", b"blue")
    for name, time in (("old", -5 * NANO + 250_000_000), ("late", 5_000_000_000 * NANO + 123_456_789)):
        write(name, name.encode())
        os.utime(top / name, ns=(time, time))


def shown(top):
    """Every item below `top` as the kernel shows it, in the order of the
    folders."""
    found, inodes = {}, {}
    queue = [os.fsencode(top)]
    while queue:
        for item in [entry.path for entry in os.scandir(queue.pop(0))]:
            info = os.lstat(item)
            if stat.S_ISDIR(info.st_mode):
                queue.append(item)
            path = os.path.relpath(item, os.fsencode(top)).decode(errors="replace")
            row = {"mode": info.st_mode, "owner": [info.st_uid, info.st_gid],
                   "modified": divmod(info.st_mtime_ns, NANO)}
            if stat.S_ISREG(info.st_mode):
                data = pathlib.Path(os.fsdecode(item)).read_bytes()
                row.update(size=len(data), sha256=hashlib.sha256(data).hexdigest())
                first = inodes.setdefault((info.st_dev, info.st_ino), path)
                if first != path:
                    row["first"] = first
            elif stat.S_ISLNK(info.st_mode):
                row["target"] = os.readlink(item).decode()
            found[path] = row
    return found


class Volume:
    """An image, or partitions of one, that Linux mounts."""

    def __init__(self, folder, size, starts=(0,)):
        self.image = folder / "volume.img"
        self.top = folder / "top"
        self.top.mkdir()
        self.image.write_bytes(b"")
        os.truncate(self.image, starts[-1] + size)
        self.loops = []
        OPEN.append(self)
        for start in starts:
            loop = run("losetup", "-f", "--show", "-o", start, "--sizelimit", size, self.image)
            self.loops.append(loop)

    def mount(self, *options):
        others = [f"device={loop}" for loop in self.loops[1:]]
        run("mount", "-o", ",".join(["noatime", *others, *options]), self.loops[0], self.top)

    def unmount(self):
        run("umount", self.top)

    def finish(self):
        """Leave no old blocks, and unmount."""
        run("fstrim", self.top)
        self.unmount()

    def free(self):
        while self.loops:
            run("losetup", "-d", self.loops.pop())

    def close(self):
        self.free()
        data = self.image.read_bytes()
        self.image.unlink()
        self.top.rmdir()
        return data


def xfs(folder):
    volume = Volume(folder, 34 * MIB)
    run("mkfs.xfs", "-q", "--unsupported", "-b", "size=1k", "-m", "bigtime=1,reflink=1,rmapbt=0",
        "-d", "agcount=2", "-L", "Cards", volume.loops[0])
    volume.mount("wsync")
    fill(volume.top, 40)
    volume.finish()
    run("xfs_repair", "-L", volume.loops[0])
    volume.mount("ro")
    record = shown(volume.top)
    volume.unmount()
    return volume.close(), record


def xfs_4(folder):
    """Folders, files, links and a device by a list that mkfs.xfs reads."""
    volume = Volume(folder, 34 * MIB)
    notes = folder / "notes.txt"
    notes.write_bytes(text("notes.txt", 30_000))
    names = [f"file-{number:03}-{'n' * 60}" for number in range(60)]
    lines = ["/dev/null", "0 0", "d--755 0 0",
             f"notes.txt ---640 7 8 {notes}", "link l--777 0 0 folder/deep", "device c--600 0 0 4 65",
             "fifo p--644 0 0", "folder d--750 5 6", f"deep -u-755 1 2 {notes}",
             *(f"{name} ---644 0 0 /dev/null" for name in names), "$", "$"]
    proto = folder / "proto"
    proto.write_text("\n".join(lines) + "\n")
    run("mkfs.xfs", "-q", "--unsupported", "-m", "crc=0", "-d", "agcount=2", "-p",
        proto, volume.loops[0])
    run("xfs_repair", "-n", volume.loops[0])
    data = notes.read_bytes()
    file = {"size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
    empty = {"size": 0, "sha256": hashlib.sha256(b"").hexdigest()}
    record = {
        "notes.txt": {"mode": 0o100640, "owner": [7, 8], **file},
        "link": {"mode": 0o120777, "owner": [0, 0], "target": "folder/deep"},
        "device": {"mode": 0o020600, "owner": [0, 0]},
        "fifo": {"mode": 0o010644, "owner": [0, 0]},
        "folder": {"mode": 0o040750, "owner": [5, 6]},
        "folder/deep": {"mode": 0o104755, "owner": [1, 2], **file},
        **{f"folder/{name}": {"mode": 0o100644, "owner": [0, 0], **empty} for name in names},
    }
    return volume.close(), record


def disk(name):
    """A disk image with one partition, whose data is text."""
    data = text(f"partition of {name}", 200 << 10)
    return partitioned(bytes(4096) + data, (4096,), len(data))


def partitioned(image, starts, size):
    image = bytearray(image)
    for number, start in enumerate(starts):
        struct.pack_into("<B3sB3sII", image, 446 + 16 * number, 0, b"", 0x83, b"", start // 512,
                         size // 512)
    image[510:512] = b"\x55\xaa"
    return bytes(image)


def btrfs(folder):
    """Compressed files, and a snapshot that is the default subvolume."""
    volume = Volume(folder, 60 * MIB)
    run("mkfs.btrfs", "-q", "-m", "single", "-d", "single", "-n", "4k", "-L", "Cards",
        volume.loops[0])
    volume.mount()
    top = volume.top
    run("btrfs", "subvolume", "create", top / "main")
    fill(top / "main", 40)
    for kind in ("zlib", "lzo", "zstd"):
        for name, data in ((f"{kind}.txt", text(f"{kind}.txt", 300_001)),
                           (f"{kind}-small.txt", text(f"{kind}-small.txt", 1500)),
                           (f"{kind}.img", disk(kind))):
            path = top / "main" / name
            path.write_bytes(b"")
            run("btrfs", "property", "set", path, "compression", kind)
            with open(path, "r+b") as file:
                file.write(data)
    path = top / "main/unchecked"
    path.write_bytes(b"")
    run("chattr", "+C", path)
    path.write_bytes(text("unchecked", 20_000))
    run("btrfs", "subvolume", "create", top / "main/inner")
    (top / "main/inner/inside.txt").write_bytes(b"inside\n")
    os.sync()
    run("btrfs", "subvolume", "snapshot", top / "main", top / "snapshot")
    (top / "snapshot/new.txt").write_bytes(b"new\n")
    (top / "main/later.txt").write_bytes(b"later\n")
    number = run("btrfs", "inspect-internal", "rootid", top / "snapshot")
    run("btrfs", "subvolume", "set-default", number, top)
    os.sync()
    volume.finish()
    volume.mount("ro", "subvolid=5")
    record = shown(top)
    # The kernel gives the folder in place of a subvolume the time of now.
    del record["snapshot/inner"]["modified"]
    volume.unmount()
    return volume.close(), record


def few(top):
    (top / "Cards").mkdir()
    (top / "Cards/notes.txt").write_bytes(text("notes.txt", 60_000))
    (top / "palette.bin").write_bytes(text("palette.bin", 9000))
    for number in range(60):
        (top / f"Cards/{number:02}-{'n' * 40}").write_bytes(b"card %d\n" % number)


def btrfs_cards(folder):
    """Few files, and a snapshot from before the last change."""
    volume = Volume(folder, 60 * MIB)
    run("mkfs.btrfs", "-q", "-m", "single", "-d", "single", volume.loops[0])
    volume.mount()
    top = volume.top
    run("btrfs", "subvolume", "create", top / "main")
    (top / "main/Cards").mkdir()
    (top / "main/Cards/notes.txt").write_bytes(text("notes.txt", 30_000))
    (top / "main/empty.txt").write_bytes(b"")
    os.symlink("Cards/notes.txt", top / "main/link")
    os.sync()
    run("btrfs", "subvolume", "snapshot", "-r", top / "main", top / "before")
    (top / "main/new.txt").write_bytes(b"new\n")
    run("btrfs", "subvolume", "set-default", run("btrfs", "inspect-internal", "rootid", top / "main"),
        top)
    os.sync()
    volume.finish()
    volume.mount("ro", "subvolid=5")
    record = shown(top)
    volume.unmount()
    return volume.close(), record


def btrfs_mkfs(kind):
    """A volume that mkfs.btrfs fills from a folder, as the images of Fedora for
    clouds are made. It compresses the end of a file without the zeros that fill
    the last block, so the data is shorter than its extent says."""
    def make(folder):
        source = folder / "source"
        source.mkdir()
        for name, length in (("long.txt", 300_001), ("page.txt", 17_877), ("small.txt", 1500),
                             ("tiny.txt", 30)):
            (source / name).write_bytes(text(name, length))
        volume = Volume(folder, 60 * MIB)
        run("mkfs.btrfs", "-q", "-m", "single", "-d", "single", "--compress", kind, "--rootdir",
            source, volume.loops[0])
        volume.mount("ro")
        record = shown(volume.top)
        volume.unmount()
        return volume.close(), record
    return make


def btrfs_dup(folder):
    """Two copies of all, on one device."""
    volume = Volume(folder, 240 * MIB)
    run("mkfs.btrfs", "-q", "-m", "dup", "-d", "dup", "-n", "4k", "--csum", "xxhash",
        volume.loops[0])
    volume.mount()
    few(volume.top)
    os.sync()
    volume.finish()
    volume.mount("ro")
    record = shown(volume.top)
    volume.unmount()
    return volume.close(), record


def btrfs_raid(folder):
    """Two partitions with one volume."""
    size, starts = 110 * MIB, (MIB, 111 * MIB)
    volume = Volume(folder, size, starts)
    run("mkfs.btrfs", "-q", "--mixed", "-m", "raid1", "-d", "raid1", "-n", "4k", "--csum",
        "blake2", *volume.loops)
    volume.mount()
    few(volume.top)
    os.sync()
    volume.finish()
    volume.mount("ro")
    record = shown(volume.top)
    volume.unmount()
    return partitioned(volume.close(), starts, size), record


def blocks(image):
    """The blocks that are not empty, each behind its offset."""
    size = 4096
    offsets = range(0, len(image), size)
    return b"".join(struct.pack("<Q", at) + image[at:at + size] for at in offsets
                    if image[at:at + size].strip(b"\0"))


def main():
    output = pathlib.Path(sys.argv[1])
    output.mkdir(parents=True, exist_ok=True)
    records = {}
    for name, make in (("xfs", xfs), ("xfs-4", xfs_4), ("btrfs", btrfs),
                       ("btrfs-cards", btrfs_cards), ("btrfs-dup", btrfs_dup),
                       ("btrfs-raid1", btrfs_raid),
                       *((f"btrfs-mkfs-{kind}", btrfs_mkfs(kind))
                         for kind in ("zlib", "lzo", "zstd"))):
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
            try:
                image, records[name] = make(pathlib.Path(folder))
            finally:
                for volume in OPEN:
                    subprocess.run(["umount", volume.top], capture_output=True, check=False)
                    volume.free()
        if name.startswith(("btrfs-dup", "btrfs-raid1", "btrfs-mkfs")):
            records[name] = {"size": len(image), "items": records[name]}
            name, image = f"{name}.blocks", blocks(image)
        else:
            name += ".img"
        (output / f"{name}.gz").write_bytes(gzip.compress(image, 9, mtime=0))
    versions = [run("mkfs.xfs", "-V"), run("mkfs.btrfs", "--version").splitlines()[0]]
    record = {"kernel": os.uname().release, "programs": versions, "volumes": records}
    (output / "linux-volumes.json").write_text(
        json.dumps(record, ensure_ascii=False, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
