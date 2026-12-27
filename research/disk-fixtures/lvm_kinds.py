#!/usr/bin/env python3
"""Pack the volume group of lvm_kinds.sh into one disk with five partitions.

Only the start of each volume is kept, so that the fixture stays small: what is
behind the first bytes of a part of a volume becomes zeros, and so is the most of
each block of the thin pool. The blocks that are
not empty are written, each behind its offset. It needs sgdisk.

usage: lvm_kinds.py FOLDER_OF_LVM_KINDS_SH OUTPUT_FILE
"""
import gzip
import pathlib
import re
import struct
import subprocess
import sys
import tempfile

MIB = 1 << 20
BLOCK = 4096
PART = 40 * MIB
EXTENT = 64 << 10
FIRST = 512 * 512
POOL_BLOCK = 64 << 10
# These have maps and changes, not the data of a volume.
WHOLE = re.compile(r"_rmeta_|_tmeta|_cmeta|_cdata|_mlog|^snap$|^lvol")


def forget(part):
    """Keep only the newest description of the group in the ring for them."""
    area = 4096
    at, length = struct.unpack_from("<QQ", part, area + 40)
    size = struct.unpack_from("<Q", part, area + 32)[0]
    ring = part[area + 512:area + size]
    kept = bytearray(len(ring))
    for number in range(length):
        place = (at - 512 + number) % len(ring)
        kept[place] = ring[place]
    part[area + 512:area + size] = kept


def main():
    source = pathlib.Path(sys.argv[1])
    parts = [bytearray((source / f"pv{number}.img").read_bytes()) for number in range(5)]
    meta = (source / "lvm-meta.txt").read_text()
    volumes = meta[meta.index("logical_volumes {"):]
    kept = 0
    for name, body in re.findall(r"\n\t\t([\w.-]+) \{\n(.*?)\n\t\t\}", volumes, re.S):
        if WHOLE.search(name):
            continue
        for first, count, part, start in re.findall(
                r"start_extent = (\d+)\s+extent_count = (\d+).*?type = \"striped\""
                r"\s+stripe_count = 1.*?\"pv(\d)\", (\d+)", body, re.S):
            assert first == "0", name
            at = FIRST + int(start) * EXTENT
            length = int(count) * EXTENT
            # The parity goes once over all images in five rows of 8 KiB.
            first = (40 if re.match("r[56]", name) else 16) << 10
            step = POOL_BLOCK if name == "pool_tdata" else length
            for block in range(at, at + length, step):
                some = BLOCK if step == POOL_BLOCK else first
                parts[int(part)][block + some:block + step] = bytes(step - some)
            kept += 1
    for part in parts:
        forget(part)
    print(kept, "parts of volumes are shorter")
    size = MIB + 5 * PART + MIB
    with tempfile.TemporaryDirectory() as folder:
        disk = pathlib.Path(folder) / "disk.img"
        with open(disk, "wb") as file:
            file.truncate(size)
        guid = "00000000-1111-4222-8333-4444444444{:02}"
        command = ["sgdisk", "-U", guid.format(0)]
        for number in range(5):
            start = (MIB + number * PART) // 512
            command += ["-n", f"{number + 1}:{start}:+40M", "-t", f"{number + 1}:8e00", "-u",
                        f"{number + 1}:{guid.format(number + 1)}"]
        subprocess.run([*command, str(disk)], check=True, capture_output=True)
        image = bytearray(disk.read_bytes())
    for number, part in enumerate(parts):
        image[MIB + number * PART:MIB + (number + 1) * PART] = part
    blocks = b"".join(struct.pack("<Q", at) + image[at:at + BLOCK]
                      for at in range(0, size, BLOCK) if image[at:at + BLOCK].strip(b"\0"))
    pathlib.Path(sys.argv[2]).write_bytes(gzip.compress(blocks, 9, mtime=0))


if __name__ == "__main__":
    main()
