"""Build virtual disks over the same MBR/FAT fixture without mounting them."""

import argparse
import gzip
import hashlib
from pathlib import Path
import struct
import subprocess
import tempfile


def header_crc(header):
    header[4:8] = bytes(4)
    state = 0xffffffff
    for byte in header:
        state ^= byte
        for _ in range(8):
            state = (state >> 1) ^ (0x82f63b78 if state & 1 else 0)
    struct.pack_into("<I", header, 4, state ^ 0xffffffff)


def fixed_ids(image, kind):
    """Stabilize only fields assigned at creation. Reopen the result in QEMU."""
    if kind == "vdi":
        image[392:424] = bytes.fromhex("c52277ed986e6f4a8f3a90d256935308"
                                       "84990d7a43197e48b71c584eac688a0f")
    if kind == "vmdk":
        cid = image.index(b"\nCID=", 512, 512 * 21) + 5
        end = image.index(b"\n", cid)
        assert 1 <= end - cid <= 8
        descriptor = b"ac71f801" + image[end:512 * 21].rstrip(b"\0")
        image[cid:512 * 21] = descriptor.ljust(512 * 21 - cid, b"\0")
    if kind == "vhdx":
        for counter, offset in enumerate((65536, 131072), 10):
            header = image[offset:offset + 4096]
            assert header[:4] == b"head" and not any(header[48:64])
            struct.pack_into("<Q", header, 8, counter)
            header[16:32] = bytes.fromhex("b80294abb7ba144aa1cea7ce74888d9b")
            header[32:48] = bytes.fromhex("544e033603c1f148a7aa78487399b307")
            header_crc(header)
            image[offset:offset + 4096] = header
        # Both LogGuid fields are zero, so these log entries are obsolete.
        assert struct.unpack_from("<IQ", header, 68) == (1 << 20, 1 << 20)
        image[1 << 20:2 << 20] = bytes(1 << 20)
        meta = 3 << 20
        assert image[meta:meta + 8] == b"metadata"
        guid = bytes.fromhex("ab12cabee6b2234593efc309e000c746")
        item = image.index(guid, meta, meta + 65536)
        start, length = struct.unpack_from("<II", image, item + 16)
        assert length == 16
        image[meta + start:meta + start + length] = bytes.fromhex(
            "ee741939478f914c8dd019eb9cd68eae")
    if kind == "vpc":
        offsets = [len(image) - 512]
        if image.startswith(b"conectix"):
            offsets.append(0)
        for start in offsets:
            footer = image[start:start + 512]
            assert footer[:8] == b"conectix"
            footer[24:28] = bytes(4)
            footer[68:84] = bytes.fromhex("27db940b83af472fb3611aa1971f4928")
            footer[64:68] = bytes(4)
            struct.pack_into(">I", footer, 64, 0xffffffff - sum(footer))
            image[start:start + 512] = footer


def build(work, out, raw, name, kind, options):
    args = ["-o", options] if options else []
    output = work / name
    subprocess.run(["qemu-img", "convert", "-m", "1", "-f", "raw", "-O", kind, *args,
                    raw, output], check=True)
    data = bytearray(output.read_bytes())
    fixed_ids(data, kind)
    output.write_bytes(data)
    back = work / (name + ".raw")
    subprocess.run(["qemu-img", "convert", "-f", kind, "-O", "raw", output, back],
                   check=True)
    assert back.read_bytes() == raw.read_bytes()
    print(name, len(data), hashlib.sha256(data).hexdigest(),
          hashlib.sha256(back.read_bytes()).hexdigest())
    with (out / (name + ".img.gz")).open("xb") as file:
        with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
            stream.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    parser.add_argument("disk", type=Path, help="journal.img.gz from fat.py")
    args = parser.parse_args()
    args.out.mkdir()
    with tempfile.TemporaryDirectory() as workdir:
        work = Path(workdir)
        raw = work / "disk.raw"
        with gzip.open(args.disk, "rb") as file:
            content = file.read()
        assert len(content) == (2048 + 2880 + 8) * 512
        with raw.open("xb") as file:
            file.write(content)
            file.seek((8 << 20) - 512)
            file.write(bytes(range(256)) * 2)
        for name, kind, options in [
            ("vdi-dynamic", "vdi", "static=off"),
            ("vdi-fixed", "vdi", "static=on"),
            ("vhd-dynamic", "vpc", "force_size=on,subformat=dynamic"),
            ("vhd-fixed", "vpc", "force_size=on,subformat=fixed"),
            ("vmdk-sparse", "vmdk", "subformat=monolithicSparse"),
            ("vhdx-dynamic", "vhdx", "block_size=1048576,subformat=dynamic"),
            ("vhdx-fixed", "vhdx", "block_size=1048576,subformat=fixed"),
            ("qcow-v1", "qcow", ""),
            ("qcow2-v2", "qcow2", "compat=0.10,cluster_size=4096"),
            ("qcow2-v3", "qcow2", "compat=1.1,cluster_size=65536"),
        ]:
            build(work, args.out, raw, name, kind, options)
