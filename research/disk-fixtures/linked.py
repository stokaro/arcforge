"""Build virtual disks with compressed parts and ones that need other files.

QEMU reads every image back without a mount. The digest of what it reads is the
record that the tests compare with.
"""

import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path
import struct
import subprocess
import tarfile
import tempfile
import zlib

SECTOR = 512
SIZE = 8 << 20


def run(*command, check=True):
    subprocess.run([str(part) for part in command], check=check, stdout=subprocess.DEVNULL)


def guest(source):
    data = gzip.decompress(source.read_bytes())
    data = data.ljust(SIZE - SECTOR, b"\0") + bytes(range(256)) * 2
    assert len(data) == SIZE
    return data


def convert(raw, image, kind, *options, compress=False):
    # QEMU 10.0 writes a whole compressed QCOW 1 image and then fails. The
    # comparison below decides.
    check = kind != "qcow"
    run("qemu-img", "convert", "-m", 1, *(["-c"] if compress else []), "-f", "raw", "-O", kind,
        *(["-o", ",".join(options)] if options else []), raw, image, check=check)
    if not check:
        run("qemu-img", "compare", "-f", "raw", "-F", kind, raw, image)


def write(image, *commands, kind="qcow2"):
    run("qemu-io", "-f", kind, *(part for c in commands for part in ("-c", c)), image)


def patch(image, at, data):
    whole = bytearray(image.read_bytes())
    whole[at:at + len(data)] = data
    image.write_bytes(whole)


def fixed_id(image, value, parent=None):
    """Replace the random identifiers of a VMDK descriptor."""
    data = image.read_bytes()
    start = data.index(b"# Disk DescriptorFile")
    end = data.find(b"\0", start)
    end = len(data) if end < 0 or start == 0 else end
    lines = data[start:end].split(b"\n")
    for n, line in enumerate(lines):
        if line.startswith(b"CID="):
            lines[n] = b"CID=" + value
        if line.startswith(b"parentCID=") and parent:
            lines[n] = b"parentCID=" + parent
    text = b"\n".join(lines)
    if start:
        text = text.ljust(end - start, b"\0")
        assert len(text) <= 20 * SECTOR
        data = data[:start] + text + data[start + len(text):]
    else:
        data = text
    image.write_bytes(data)


def qcow(work, raw):
    convert(raw, work / "packed.qcow", "qcow", compress=True)
    # One cluster that was written twice. The second time its data is longer,
    # and the length in the table stays.
    run("qemu-img", "create", "-q", "-f", "qcow", work / "twice.qcow", 3 << 20)
    for byte in (1, 200):
        write(work / "twice.qcow", f"write -c -P {byte} 2M 4k", kind="qcow")
    convert(raw, work / "zlib.qcow2", "qcow2", "cluster_size=4k", compress=True)
    convert(raw, work / "zstd.qcow2", "qcow2", "compression_type=zstd", compress=True)
    convert(raw, work / "wide.qcow2", "qcow2", "extended_l2=on", "cluster_size=16k",
            "refcount_bits=1")
    write(work / "wide.qcow2", "write -z 1M 1k", "write -P 7 5M 512", "write -P 8 5130k 1k")
    convert(raw, work / "counts.qcow2", "qcow2", "refcount_bits=64", "lazy_refcounts=on")
    # The bits that say "not closed" and "corrupt".
    patch(work / "counts.qcow2", 79, b"\x03")
    kept = work / "snapshots.qcow2"
    convert(raw, kept, "qcow2", "refcount_bits=8")
    run("qemu-img", "snapshot", "-c", "Before", kept)
    write(kept, "write -P 90 4M 64k", "discard 1M 64k")
    run("qemu-img", "snapshot", "-c", "After the change", kept)
    write(kept, "write -P 91 4160k 512")
    run("qemu-img", "bitmap", "--add", kept, "changes")
    # The data in a file of its own, in the order of the disk and not.
    run("qemu-img", "create", "-q", "-f", "qcow2", "-o",
        f"data_file={work}/outside.raw,data_file_raw=on", work / "outside.qcow2", SIZE)
    write(work / "outside.qcow2", "write -P 3 1M 64k", "write -P 4 7M 1M")
    run("qemu-img", "create", "-q", "-f", "qcow2", "-o", f"data_file={work}/loose.data",
        work / "loose.qcow2", SIZE)
    write(work / "loose.qcow2", "write -P 5 7M 64k", "write -P 6 1M 64k")
    for name, data in (("outside", "outside.raw"), ("loose", "loose.data")):
        image = work / f"{name}.qcow2"
        plain = image.read_bytes()
        long, short = f"{work}/{data}".encode(), data.encode()
        at = plain.index(struct.pack(">II", 0x44415441, len(long)))
        room = 8 + (len(long) + 7) // 8 * 8
        rest = plain[at + room:4096]
        field = struct.pack(">II", 0x44415441, len(short)) + short
        field = field.ljust((len(field) + 7) // 8 * 8, b"\0")
        patch(image, at, (field + rest).ljust(4096 - at, b"\0"))
    # Three levels, with clusters of different sizes and a disk that grows.
    run("qemu-img", "create", "-q", "-f", "qcow2", "-b", "station.raw", "-F", "raw",
        "-o", "cluster_size=64k,compression_type=zstd", work / "middle.qcow2")
    write(work / "middle.qcow2", "write -c -P 33 2M 64k", "write -z 1M 4k", "write -P 34 3M 5k")
    run("qemu-img", "create", "-q", "-f", "qcow2", "-b", "middle.qcow2", "-F", "qcow2",
        "-o", "cluster_size=16k,extended_l2=on", work / "top.qcow2", SIZE + (1 << 20))
    write(work / "top.qcow2", "write -P 44 2080k 1k", "write -z 3M 1k", "write -P 45 8M 512")
    return ["packed.qcow", "twice.qcow", "zlib.qcow2", "zstd.qcow2", "wide.qcow2", "counts.qcow2",
            "snapshots.qcow2", "outside.qcow2", "loose.qcow2", "middle.qcow2", "top.qcow2"]


def server_extent(parts, sectors):
    """An extent of ESX servers: a list of tables, and grains of one sector."""
    tables = (sectors + 4095) // 4096
    first = 4 + (tables * 4 + SECTOR - 1) // SECTOR
    header = struct.pack("<4s7I", b"COWD", 1, 3, sectors, 1, 4, tables, 0)
    lists, rows, data = [0] * tables, {}, b""
    place = first + 32 * len({sector // 4096 for sector in parts})
    for sector, content in sorted(parts.items()):
        table = sector // 4096
        if table not in rows:
            rows[table] = [0] * 4096
            lists[table] = first + 32 * (len(rows) - 1)
        rows[table][sector % 4096] = place + len(data) // SECTOR
        data += content
    body = header.ljust(4 * SECTOR, b"\0") + struct.pack(f"<{tables}I", *lists)
    body = body.ljust(first * SECTOR, b"\0")
    for row in rows.values():
        body += struct.pack("<4096I", *row)
    return body + data


def marker(sectors, kind):
    return struct.pack("<QII", sectors, 0, kind).ljust(SECTOR, b"\0")


def padded(data):
    return data.ljust((len(data) + SECTOR - 1) // SECTOR * SECTOR, b"\0")


def one_pass(data, text):
    """A stream that never went back: the list of its grains is at the end, as
    the programs that make appliances write it."""
    grain = 128 * SECTOR
    header = bytearray(struct.pack("<4sIIQQQQIQQQB4sH", b"KDMV", 3, 0x30001, len(data) // SECTOR,
                                   128, 1, 20, 512, 0, 2**64 - 1, 128, 0, b"\n \r\n", 1))
    out = bytearray(padded(header) + text.ljust(20 * SECTOR, b"\0"))
    out = out.ljust(128 * SECTOR, b"\0")
    directory = []
    for table in range(0, len(data), 512 * grain):
        slots = []
        for at in range(table, min(table + 512 * grain, len(data)), grain):
            part = data[at:at + grain]
            if not any(part):
                slots.append(0)
                continue
            slots.append(len(out) // SECTOR)
            packed = zlib.compress(part, 9)
            out += padded(struct.pack("<QI", at // SECTOR, len(packed)) + packed)
        out += marker(4, 1)
        directory.append(len(out) // SECTOR)
        out += struct.pack("<512I", *(slots + [0] * (512 - len(slots))))
    out += marker(1, 2)
    struct.pack_into("<Q", header, 56, len(out) // SECTOR)
    out += padded(struct.pack(f"<{len(directory)}I", *directory))
    out += marker(1, 3) + padded(header) + marker(0, 0)
    return bytes(out)


def descriptor(kind, extents, value, parent=None, hint=None):
    lines = ["# Disk DescriptorFile", "version=1", f"CID={value}",
             f"parentCID={parent or 'ffffffff'}", f'createType="{kind}"']
    if hint:
        lines.append(f'parentFileNameHint="{hint}"')
    lines += ["", "# Extent description", *extents, "", "# The Disk Data Base", "#DDB", "",
              'ddb.virtualHWVersion = "13"', 'ddb.adapterType = "lsilogic"', ""]
    return "\n".join(lines).encode()


def vmdk(work, raw, data):
    convert(raw, work / "stream.vmdk", "vmdk", "subformat=streamOptimized")
    fixed_id(work / "stream.vmdk", b"ac71f801")
    (work / "appliance.vmdk").write_bytes(one_pass(data, descriptor("streamOptimized", [
        f'RDONLY {SIZE // SECTOR} SPARSE "station-disk1.vmdk"'], "ac71f806")))
    convert(raw, work / "flat.vmdk", "vmdk", "subformat=monolithicFlat")
    fixed_id(work / "flat.vmdk", b"ac71f802")
    half = SIZE // 2
    (work / "half.raw").write_bytes(data[:half])
    convert(work / "half.raw", work / "split.vmdk", "vmdk", "subformat=twoGbMaxExtentSparse")
    (work / "split-f002.vmdk").write_bytes(b"\xff" * SECTOR + data[half:])
    (work / "split.vmdk").write_bytes(descriptor("twoGbMaxExtentSparse", [
        f'RW {half // SECTOR} SPARSE "split-s001.vmdk"',
        f'RW {half // SECTOR} FLAT "split-f002.vmdk" 1'], "ac71f803"))
    # A disk that is based on another, with grains that say "zeros".
    run("qemu-img", "create", "-q", "-f", "vmdk", "-b", "stream.vmdk", "-F", "vmdk",
        "-o", "zeroed_grain=on", work / "child.vmdk")
    write(work / "child.vmdk", "write -P 55 2M 64k", "write -z 1M 64k", kind="vmdk")
    fixed_id(work / "child.vmdk", b"ac71f804", b"ac71f801")
    # The snapshot of a server, on the flat disk.
    parts = {2048 + n: bytes([n + 1]) * SECTOR for n in range(3)}
    parts[SIZE // SECTOR - 1] = b"End." * 128
    (work / "server-delta.vmdk").write_bytes(server_extent(parts, SIZE // SECTOR))
    (work / "server.vmdk").write_bytes(descriptor("vmfsSparse", [
        f'RW {SIZE // SECTOR} VMFSSPARSE "server-delta.vmdk"'], "ac71f805", "ac71f802",
        "flat.vmdk"))
    # An appliance: its description and its disk.
    with tarfile.open(work / "station.ova", "w", format=tarfile.USTAR_FORMAT) as ova:
        for name, content in (("station.ovf", b"<Envelope/>\n"),
                              ("station-disk1.vmdk", (work / "appliance.vmdk").read_bytes())):
            entry = tarfile.TarInfo(name)
            entry.size, entry.mtime = len(content), 1767225600
            ova.addfile(entry, io.BytesIO(content))
    return ["stream.vmdk", "appliance.vmdk", "flat.vmdk", "split.vmdk", "child.vmdk", "server.vmdk"]


def main(out, disk):
    out.mkdir()
    record = {}
    with tempfile.TemporaryDirectory(prefix="linked-") as folder:
        work = Path(folder)
        data = guest(disk)
        raw = work / "station.raw"
        raw.write_bytes(data)
        images = qcow(work, raw) + vmdk(work, raw, data)
        for name in images:
            back = work / "back.raw"
            # QEMU takes the names of other files from the folder it runs in.
            subprocess.run(["qemu-img", "convert", "-U", "-O", "raw", name, back], cwd=work,
                           check=True)
            content = back.read_bytes()
            back.unlink()
            record[name] = {"size": len(content), "sha256": hashlib.sha256(content).hexdigest()}
            print(name, record[name])
        (work / "half.raw").unlink()
        for path in sorted(work.iterdir()):
            with (out / f"{path.name}.gz").open("xb") as file:
                with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                    stream.write(path.read_bytes())
    (out / "linked.json").write_text(json.dumps(record, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    parser.add_argument("disk", type=Path, help="journal.img.gz from fat.py")
    options = parser.parse_args()
    main(options.out, options.disk)
