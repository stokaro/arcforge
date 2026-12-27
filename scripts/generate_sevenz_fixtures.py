#!/usr/bin/env python3
"""Write the archives of tests/fixtures/sevenz-corpus.txt.

They are 7z archives with the coders that ArcForge did not read: BCJ2, PPMd,
Deflate64, Swap2 and Swap4, filters in a row, and the methods of the 7-Zip forks
(#1112). Each line of the output is

    <name> <zlib data as hexadecimal digits>

The files in them are lines of their own, `program.bin` and `text.txt`. Both are
made up here. The program has calls and jumps as code for x86 has them.

Run it on Debian 13 with 7zip, zstd and python3-py7zr:

    python3 -I scripts/generate_sevenz_fixtures.py > tests/fixtures/sevenz-corpus.txt
"""

import os
import random
import struct
import subprocess
import tempfile
import zlib

TIME = 1_700_000_000
PASSWORD = "seven"

# What follows "7z a". All archives have both files, in one block unless -ms=off.
SEVENZ = {
    # What -mx=9 takes for programs.
    "bcj2.7z": "-mx=9 -mf=BCJ2",
    "bcj2-files.7z": "-mx=9 -mf=BCJ2 -ms=off",
    "bcj2-bare.7z": "-m0=BCJ2",
    "bcj2-ppmd-aes.7z": f"-m0=BCJ2 -m1=PPMd -m2=Deflate64 -m3=BZip2 -mb0s0:1 -mb0s1:2 -mb0s2:3 -p{PASSWORD}",
    "bcj2-names.7z": f"-mx=9 -mf=BCJ2 -p{PASSWORD} -mhe=on",
    "ppmd.7z": "-m0=PPMd",
    "ppmd-small.7z": "-m0=PPMd:o=32:mem=16 -ms=off",
    "deflate64.7z": "-m0=Deflate64",
    "swap2.7z": "-m0=Swap2 -m1=LZMA2",
    "swap4.7z": "-m0=Swap4 -m1=PPMd -ms=off",
    "chain.7z": "-m0=Delta:4 -m1=BCJ -m2=LZMA2",
    "chain-aes.7z": f"-m0=ARM64 -m1=Delta:2 -m2=Swap4 -m3=Deflate -p{PASSWORD}",
    "two-methods.7z": "-m0=PPMd -m1=LZMA",
    # The address of the first byte, which only the newer filters can have.
    "arm64-start.7z": "-m0=ARM64:4096 -m1=LZMA2",
}


def program():
    """Code for x86, roughly: short instructions, and branches to a few functions."""
    rng = random.Random(1112)
    size = 2400
    functions = [rng.randrange(size) & ~15 for _ in range(8)]
    code = bytearray(b"\x7fELF" + bytes(12))
    while len(code) < size:
        choice = rng.randrange(8)
        if choice < 5:
            code += rng.choice([b"\x55\x89\xe5", b"\x8b\x45\x08", b"\x83\xec\x18", b"\x5d\xc3", b"\x31\xc0"])
            continue
        opcode = [b"\xe8", b"\xe9", b"\x0f\x84"][choice - 5]
        target = rng.choice(functions) - (len(code) + len(opcode) + 4)
        code += opcode + target.to_bytes(4, "little", signed=True)
    # Calls of ARM64, which start at a multiple of four bytes.
    code += bytes(-len(code) % 4)
    for number in range(16):
        code += (0x94000000 | 4 * number + 1).to_bytes(4, "little")
    # An odd size leaves bytes that fill no unit of a filter.
    return bytes(code) + b"end"


def unread(data):
    """The PPMd archive `data`, whose header is not packed, as one with LZ4, which ArcForge does not read."""
    data = bytearray(data)
    start = 32 + int.from_bytes(data[12:20], "little")
    at = data.index(b"\x23\x03\x04\x01\x05", start)
    data[at:at + 10] = b"\x24\x04\xf7\x11\x04\x04" + bytes(4)
    data[28:32] = zlib.crc32(data[start:]).to_bytes(4, "little")
    data[8:12] = zlib.crc32(data[12:32]).to_bytes(4, "little")
    return bytes(data)


def in_frames(data, content):
    """The archive `data` with Brotli as the forks write it with several threads.

    There is a stream for each part of the data, with a frame before it, as the
    README of zstdmt describes them.
    """
    import brotli
    start = 32 + int.from_bytes(data[12:20], "little")
    middle = len(content) // 2
    packed = b""
    for part in (content[:middle], content[middle:]):
        stream = brotli.compress(part, quality=3)
        packed += struct.pack("<IIIHH", 0x184D2A50, 8, len(stream), 0x5242, 1) + stream
    header = data[start:]
    old, new = (bytes([0x80 | size >> 8, size & 255]) for size in (start - 32, len(packed)))
    if header.count(old) != 1:
        raise SystemExit("the size of the packed stream is not clear")
    header = header.replace(old, new)
    first = struct.pack("<QQI", len(packed), len(header), zlib.crc32(header))
    return data[:8] + struct.pack("<I", zlib.crc32(first)) + first + packed + header


def number(value):
    """A number as the header of a 7z has it."""
    for extra in range(8):
        if value < 1 << 7 * (extra + 1):
            first = 0xFF00 >> extra & 0xFF | value >> 8 * extra
            return bytes([first]) + (value & (1 << 8 * extra) - 1).to_bytes(extra, "little")
    return b"\xff" + value.to_bytes(8, "little")


def zstd_in_a_row(packed, inner, rest):
    """A 7z with a file `x` of one byte and one of `rest` bytes, packed with Zstandard several times. `inner` has what
    the coders below the last one give."""
    count = len(inner) + 1
    folder = number(count) + b"\x04\x04\xf7\x11\x01" * count
    folder += b"".join(number(at) + number(at + 1) for at in range(count - 1))
    header = b"\x01\x04\x06\x00\x01\x09" + number(len(packed)) + b"\x00\x07\x0b\x01\x00" + folder
    header += b"\x0c" + b"".join(map(number, [1 + rest, *inner])) + b"\x00"
    # Two files, the size of the first one, and the checksum of both.
    header += b"\x08\x0d\x02\x09\x01\x0a\x01" + struct.pack("<II", zlib.crc32(b"x"), 0) + b"\x00\x00"
    names = "x\0rest\0".encode("utf-16-le")
    header += b"\x05\x02\x11" + number(1 + len(names)) + b"\x00" + names + b"\x00\x00"
    first = struct.pack("<QQI", len(packed), len(header), zlib.crc32(header))
    return b"7z\xbc\xaf\x27\x1c\x00\x04" + struct.pack("<I", zlib.crc32(first)) + first + packed + header


def frame(window, blocks):
    """A frame of Zstandard. A block is bytes, or a number of zeros up to 128 KiB."""
    out = bytearray(b"\x28\xb5\x2f\xfd\x00" + bytes([window]))
    for at, block in enumerate(blocks):
        zeros = isinstance(block, int)
        size = block if zeros else len(block)
        out += (size << 3 | zeros << 1 | (at == len(blocks) - 1)).to_bytes(3, "little")
        out += b"\0" if zeros else block
    return bytes(out)


def hostile():
    """Small archives that take long, or much memory."""
    # 100 frames of 4 GiB to skip, before one with a byte.
    skipped = 0xFFFFFFFF
    skip = struct.pack("<II", 0x184D2A50, skipped)
    zeros = [1 << 17] * (skipped >> 17) + [skipped & (1 << 17) - 1]
    last = frame(0x50, [b"x"])
    middle = frame(0x50, ([skip] + zeros) * 100 + [last])
    packed = subprocess.run(["zstd", "-19", "-c", "--no-check"], input=middle, stdout=subprocess.PIPE, check=True).stdout
    unpacked = 100 * (8 + skipped) + len(last)
    emit("skips.7z", zstd_in_a_row(packed, [unpacked, len(middle)], unpacked))
    # Windows of 256 MiB, each in the one before it.
    data = b"x"
    for _ in range(3):
        data = frame(18 << 3, [data])
    emit("windows.7z", zstd_in_a_row(data, [1 << 30] * 2, 1 << 30))


def main():
    folder = tempfile.mkdtemp()
    files = {"program.bin": program(), "text.txt": b"".join(b"line %d of the text\n" % n for n in range(80))}
    for name, data in files.items():
        with open(os.path.join(folder, name), "wb") as file:
            file.write(data)
        os.utime(os.path.join(folder, name), (TIME, TIME))
        emit(name, data)

    def run(name, command, change=bytes):
        path = os.path.join(folder, "out-" + name)
        subprocess.run([part.replace("$A", path) for part in command], cwd=folder,
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=True)
        with open(path, "rb") as file:
            emit(name, change(file.read()))

    for name, options in SEVENZ.items():
        run(name, ["7z", "a", *options.split(), "$A", *files])
    run("lz4.7z", ["7z", "a", "-m0=PPMd", "-mhc=off", "$A", *files], unread)
    hostile()
    import py7zr
    for name, method in [("zstd.7z", py7zr.FILTER_ZSTD), ("brotli.7z", py7zr.FILTER_BROTLI)]:
        path = os.path.join(folder, "out-" + name)
        filters = [{"id": py7zr.FILTER_X86}, {"id": method, "level": 3}]
        with py7zr.SevenZipFile(path, "w", filters=filters) as archive:
            for file in files:
                archive.write(os.path.join(folder, file), file)
        with open(path, "rb") as file:
            emit(name, file.read())
    # py7zr writes two bytes more than the properties of PPMd have.
    path = os.path.join(folder, "ppmd-py7zr.7z")
    with py7zr.SevenZipFile(path, "w", filters=[{"id": py7zr.FILTER_PPMD, "order": 6, "mem": 24}]) as archive:
        for file in files:
            archive.write(os.path.join(folder, file), file)
    with open(path, "rb") as file:
        emit("ppmd-py7zr.7z", file.read())
    # And it marks a link of Unix as a reparse point too.
    path = os.path.join(folder, "link-py7zr.7z")
    os.symlink("text.txt", os.path.join(folder, "link"))
    with py7zr.SevenZipFile(path, "w", filters=[{"id": py7zr.FILTER_COPY}]) as archive:
        for file in ("text.txt", "link"):
            archive.write(os.path.join(folder, file), file)
    with open(path, "rb") as file:
        emit("link-py7zr.7z", file.read())
    path = os.path.join(folder, "plain.7z")
    with py7zr.SevenZipFile(path, "w", filters=[{"id": py7zr.FILTER_BROTLI, "level": 3}]) as archive:
        archive.set_encoded_header_mode(False)
        for file in files:
            archive.write(os.path.join(folder, file), file)
    with open(path, "rb") as file:
        emit("brotli-frames.7z", in_frames(file.read(), b"".join(files.values())))


def emit(name, data):
    print(name, zlib.compress(data, 9).hex(), flush=True)


if __name__ == "__main__":
    main()
