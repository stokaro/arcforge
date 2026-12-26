"""Make a small fixture of an NTFS volume that Windows wrote: only the clusters that a test reads.

The volume of tests/fixtures/disk/ntfs-windows.ranges.gz is from Windows Server 2025. The same three generated files
were copied to five folders. `compact /c /exe:METHOD` compressed four of them, one for each METHOD of xpress4k,
xpress8k, xpress16k and lzx, and `Dism /Apply-Image /Compact` wrote the fifth. Then the disk was detached.

    python3 ntfs_windows.py VOLUME OUT KEEP...

VOLUME is the raw partition, OUT the new file, and each KEEP the path of a file whose data stays. The data of the other
files and of the file system's own files is left out, except for the file table, the sizes in the boot record and the
state of the log. The start program of Windows is not kept. OUT is a gzip file with a run of ranges: the offset
(8 bytes), the length (4 bytes) and the data. Everything else reads as zeros."""

import gzip
from pathlib import Path
import struct
import sys


def number(data, at, size):
    return int.from_bytes(data[at:at + size], "little")


def runs(attribute):
    """The clusters of an attribute, without its holes."""
    at, cluster, found = number(attribute, 32, 2), 0, []
    while attribute[at]:
        width, delta = attribute[at] & 15, attribute[at] >> 4
        count = number(attribute, at + 1, width)
        if delta:
            cluster += int.from_bytes(attribute[at + 1 + width:at + 1 + width + delta], "little", signed=True)
            found.append((cluster, count))
        at += 1 + width + delta
    return found


def attributes(record):
    at = number(record, 20, 2)
    while number(record, at, 4) != 0xFFFFFFFF:
        attribute = record[at:at + number(record, at + 4, 4)]
        name = number(attribute, 10, 2)
        yield number(attribute, 0, 4), attribute[name:name + 2 * attribute[9]].decode("utf-16-le"), attribute
        at += len(attribute)


def records(volume, cluster):
    table = number(volume, 48, 8) * cluster
    first = next(a for kind, _, a in attributes(restored(volume[table:table + 1024])) if kind == 0x80)
    data = b"".join(volume[at * cluster:(at + count) * cluster] for at, count in runs(first))
    for at in range(0, len(data), 1024):
        if data[at:at + 4] == b"FILE" and number(data, at + 22, 2) & 1:
            yield at // 1024, restored(data[at:at + 1024])


def restored(record):
    record, array = bytearray(record), number(record, 4, 2)
    for i in (1, 2):
        record[i * 512 - 2:i * 512] = record[array + 2 * i:array + 2 * i + 2]
    return bytes(record)


def pack(volume, keep):
    assert volume[3:7] == b"NTFS" and number(volume, 11, 2) == 512
    cluster = volume[13] * 512
    # The sector after the volume has a copy of the boot record.
    volume = volume[:84] + bytes(426) + volume[510:number(volume, 40, 8) * 512]
    names, all_records = {5: ""}, list(records(volume, cluster))
    for n, record in all_records:
        for kind, _, a in attributes(record):
            key = a[number(a, 20, 2):]
            if kind == 0x30 and n != 5 and key[65] != 2:
                names[n] = (number(key, 0, 6), key[66:66 + 2 * key[64]].decode("utf-16-le"))
    def path(n):
        parts = []
        while n != 5:
            n, name = names[n]
            parts.append(name)
        return "/".join(reversed(parts))
    left_out, kept = set(), set()
    for n, record in all_records:
        if n < 2:
            continue
        for kind, _, a in attributes(record):
            if kind == 0x80 and a[8] and path(n) in keep:
                kept.add(path(n))
            elif kind == 0x80 and a[8]:
                clusters = [c for at, count in runs(a) for c in range(at, at + count)]
                # The first two pages of the log say whether the volume was closed.
                left_out.update(clusters[max(1, 8192 // cluster):] if n == 2 else clusters)
    assert kept == keep, keep - kept
    left_out.discard(0)
    volume = volume[:512] + bytes(cluster - 512) + volume[cluster:]
    out, ranges = bytearray(), 0
    for n in range(-(-len(volume) // cluster)):
        data = volume[n * cluster:(n + 1) * cluster].rstrip(b"\0")
        if data and n not in left_out:
            out += struct.pack("<QI", n * cluster, len(data)) + data
            ranges += 1
    print(len(volume), "bytes,", ranges, "clusters kept")
    return bytes(out)


if __name__ == "__main__":
    volume, out, *keep = sys.argv[1:]
    data = pack(Path(volume).read_bytes(), set(keep))
    with open(out, "xb") as file:
        with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
            stream.write(data)
