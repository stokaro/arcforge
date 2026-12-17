"""Populate a reproducible exfatprogs volume. Verify it with fsck, fls and icat."""

import argparse
import gzip
import hashlib
from pathlib import Path
import struct
import subprocess
import tempfile


def checksum(data, width):
    result = 0
    for byte in data:
        result = ((result >> 1) | ((result & 1) << (width - 1))) + byte
        result &= (1 << width) - 1
    return result


def records(name, first, size, *, linked=False, folder=False):
    data = bytearray(96)
    struct.pack_into("<BBHH", data, 0, 0x85, 2, 0, 16 if folder else 32)
    for offset in (8, 12, 16):
        struct.pack_into("<HH", data, offset, (12 << 11) + (30 << 5), (46 << 9) + 48)
    data[22:25] = bytes([0x80] * 3)
    name_hash = checksum(name.upper().encode("utf-16le"), 16)
    struct.pack_into("<BBBBH", data, 32, 0xc0, 1 if linked else 3, 0, len(name), name_hash)
    struct.pack_into("<Q", data, 40, size)
    struct.pack_into("<IQ", data, 52, first, size)
    data[64] = 0xc1
    data[66:66 + len(name) * 2] = name.encode("utf-16le")
    struct.pack_into("<H", data, 2, checksum(data[:2] + data[4:], 16))
    return data


def build(path):
    with path.open("xb") as file:
        file.truncate(8 << 20)
    subprocess.run(["mkfs.exfat", "-L", "JOURNAL", "-P", "none", "-c", "4K", path], check=True)
    b = bytearray(path.read_bytes())
    # exfatprogs 1.4.3. Never guess a layout from a different formatter.
    assert struct.unpack_from("<5I", b, 80) == (2048, 15, 4096, 1536, 5)
    assert b[108:110] == bytes([9, 3])
    for start in (0, 12 * 512):
        data = b[start:start + 11 * 512]
        struct.pack_into("<I", data, 100, 0x12345678)
        data[112] = 1
        check = checksum(data[:106] + data[108:112] + data[113:], 32)
        b[start:start + 12 * 512] = data + struct.pack("<I", check) * 128
    fat, heap = 1 << 20, 2 << 20
    root = heap + 3 * 4096
    assert b[heap] == 15 and b[root + 128] == 0
    b[heap:heap+2] = b"\xff\x01"
    struct.pack_into("<I", b, fat + 7 * 4, 9)
    struct.pack_into("<I", b, fat + 9 * 4, 0xffffffff)
    note = b"Blue notes.\n"
    blocks = b"A" * 4096 + b"B" * 528
    card = b"A blue card.\n"
    b[root + 128:root + 416] = (records("Notes.txt", 6, len(note)) +
                                 records("Blocks.bin", 7, len(blocks), linked=True) +
                                 records("Cards", 8, 4096, folder=True))
    for cluster, payload in [(6, note), (7, blocks[:4096]),
                             (8, records("Card.txt", 10, len(card))),
                             (9, blocks[4096:]), (10, card)]:
        start = heap + (cluster - 2) * 4096
        b[start:start + len(payload)] = payload
    path.write_bytes(b)
    subprocess.run(["fsck.exfat", "-n", path], check=True)
    result = subprocess.check_output(["fls", "-f", "exfat", "-rp", path], text=True)
    for name, payload in [("Notes.txt", note), ("Blocks.bin", blocks), ("Cards/Card.txt", card)]:
        inode, = [line.split()[1].rstrip(":") for line in result.splitlines()
                  if line.endswith("\t" + name)]
        actual = subprocess.check_output(["icat", "-f", "exfat", path, inode])
        assert actual == payload
        print(name, hashlib.sha256(actual).hexdigest())
    return b


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    folder = parser.parse_args().out.absolute()
    folder.mkdir()
    with tempfile.TemporaryDirectory() as workdir:
        data = build(Path(workdir) / "notes.img")
        with (folder / "exfat.img.gz").open("xb") as file:
            with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                stream.write(data)
