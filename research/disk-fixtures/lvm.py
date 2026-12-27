#!/usr/bin/env python3
"""Make a disk image whose three partitions are one volume group of LVM, and an
image that is one physical volume.

The volumes are made by LVM and written through the device mapper of Linux, so
their hashes are what the kernel reads. It needs root and loop devices, as in a
privileged container, and it lets LVM see only its own devices.

usage: lvm.py OUTPUT_FOLDER
"""
import gzip
import hashlib
import json
import pathlib
import struct
import subprocess
import sys
import tempfile

SECTOR = 512
PART = 3 << 20
STARTS = [1 << 20, (1 << 20) + PART, (1 << 20) + 2 * PART]
GROUP = "vg_box"


def run(*command):
    return subprocess.run([str(part) for part in command], check=True, capture_output=True,
                          text=True).stdout


class Lvm:
    """Commands that see the given devices alone and ask no udev."""

    def __init__(self, devices):
        accepted = "".join(f'"a|^{device}$|",' for device in devices)
        self.config = (
            f'devices{{use_devicesfile=0 global_filter=[{accepted}"r|.*|"] pv_min_size=512}} '
            "activation{udev_sync=0 udev_rules=0} backup{backup=0 archive=0}")

    def __call__(self, command, *arguments):
        return run("lvm", command, "--config", self.config, "-q", *arguments)


def table(image):
    """An MBR with three partitions of LVM."""
    head = bytearray(SECTOR)
    struct.pack_into("<I", head, 440, 0x4C564D32)
    for number, start in enumerate(STARTS):
        struct.pack_into("<B3sB3sII", head, 446 + 16 * number, 0, b"", 0x8E, b"",
                         start // SECTOR, PART // SECTOR)
    head[510:] = b"\x55\xaa"
    image[:SECTOR] = head


def text(name, length):
    line = f"The volume {name} has this line. "
    return "".join(f"{number:06} {line}\n" for number in range(length // len(line)))[:length]


def single(output):
    """A group with one physical volume, which is the whole image."""
    size, found = 2 << 20, {}
    with tempfile.TemporaryDirectory() as folder:
        image = pathlib.Path(folder) / "volume.img"
        image.write_bytes(bytes(size))
        loop = run("losetup", "-f", "--show", image).strip()
        try:
            lvm = Lvm([loop])
            lvm("pvcreate", "--dataalignment", "64k", "--metadatasize", "60k", loop)
            lvm("vgcreate", "-s", "64k", "vg_cards", loop)
            for name, length in [("notes", 256 << 10), ("cards", 128 << 10)]:
                lvm("lvcreate", "-y", "-Wn", "-Zn", "-n", name, "-L", f"{length}b", "vg_cards")
                device = f"/dev/mapper/vg_cards-{name}"
                pathlib.Path(device).write_bytes(text(name, length).encode())
                run("sync", device)
                data = pathlib.Path(device).read_bytes()
                found[name] = {"size": length, "sha256": hashlib.sha256(data).hexdigest()}
            lvm("vgchange", "-an", "vg_cards")
        finally:
            run("losetup", "-d", loop)
        data = image.read_bytes()
    (output / "lvm-single.img.gz").write_bytes(gzip.compress(data, 9, mtime=0))
    return found


def main():
    output = pathlib.Path(sys.argv[1])
    output.mkdir(parents=True, exist_ok=True)
    loops, found = [], {}
    with tempfile.TemporaryDirectory() as folder:
        disk = pathlib.Path(folder) / "disk.img"
        image = bytearray(STARTS[-1] + PART)
        table(image)
        disk.write_bytes(image)
        try:
            for start in STARTS:
                loops.append(run("losetup", "-f", "--show", "-o", start, "--sizelimit", PART,
                                 disk).strip())
            lvm = Lvm(loops)
            lvm("pvcreate", "--dataalignment", "64k", "--metadatasize", "60k", *loops)
            lvm("vgcreate", "-s", "64k", GROUP, *loops)

            def make(name, size, *where):
                lvm("lvcreate", "-y", "-Wn", "-Zn", "-n", name, "-L", size, *where)

            make("root", "1M", GROUP, loops[0])
            make("only-first", "128k", GROUP, loops[0])
            # A second piece behind the other volume, and a third one elsewhere.
            lvm("lvextend", "-L", "1536k", f"{GROUP}/root", loops[0])
            lvm("lvextend", "-L", "3M", f"{GROUP}/root", loops[1])
            make("striped", "768k", "-i", "2", "-I", "4k", GROUP, loops[1], loops[2])
            for name, length in [("root", 3 << 20), ("only-first", 128 << 10),
                                 ("striped", 768 << 10)]:
                device = f"/dev/mapper/{GROUP}-{name.replace('-', '--')}"
                if name == "root":
                    files = pathlib.Path(folder) / "files"
                    files.mkdir()
                    (files / "notes.txt").write_text(text(name, 256 << 10))
                    run("mkfs.ext4", "-q", "-E", "root_owner=0:0", "-d", files, device)
                else:
                    pathlib.Path(device).write_bytes(text(name, length).encode())
                run("sync", device)
                data = pathlib.Path(device).read_bytes()
                assert len(data) == length
                found[name] = {"size": length, "sha256": hashlib.sha256(data).hexdigest()}
            lvm("vgchange", "-an", GROUP)
        finally:
            for loop in loops:
                run("losetup", "-d", loop)
        (output / "lvm-disk.img.gz").write_bytes(gzip.compress(disk.read_bytes(), 9, mtime=0))
    found["single"] = single(output)
    (output / "lvm.json").write_text(json.dumps(found, indent=2) + "\n")


if __name__ == "__main__":
    main()
