#!/usr/bin/env python3
"""Write classic ARC archives of the methods that arc 5.21 reads but does not
write any more: 1, 5, 6 and 7.

    make_old_arc.py OUTPUT_DIRECTORY FILE...

Each archive has every FILE with one method. The rules for the codes of
methods 5 and 6 are those of deark's `fmtutil-lzw.c` (MIT-style license). Method
7 differs only in where the table puts a string. That rule was found by giving
arc 5.21q archives of one code each and reading what it printed: byte B has
code (B - 1) * 2785 modulo 4096.
"""
import struct
import sys
from pathlib import Path

CODES = 4096
NONE = 0xFFFF


def crc16(data):
    crc = 0
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = crc >> 1 ^ (0xA001 if crc & 1 else 0)
    return crc


def runs(data):
    """`90 count` repeats the byte before it, and `90 00` is the byte 90."""
    out = bytearray()
    at = 0
    while at < len(data):
        byte = data[at]
        end = at
        while end < len(data) and data[end] == byte and end - at < 255:
            end += 1
        count = end - at
        if byte == 0x90:
            out += b"\x90\0" * count
        elif count > 3:
            out += bytes([byte, 0x90, count])
        else:
            out += bytes([byte]) * count
        at = end
    return bytes(out)


def middle_of_square(before, byte):
    key = (before + byte | 0x800) & 0xFFFF
    return (key * key >> 6) % CODES


def product(before, byte):
    return ((before + byte) & 0xFFFF) * 2785 % CODES


class Table:
    def __init__(self, place):
        self.place = place
        self.used = [False] * CODES
        self.next = [None] * CODES
        self.count = 0
        self.codes = {}
        for byte in range(256):
            self.add(NONE, byte)

    def add(self, before, byte):
        if self.count == CODES:
            return
        at = self.place(before, byte)
        if self.used[at]:
            while self.next[at] is not None:
                at = self.next[at]
            last = at
            at = (at + 101) % CODES
            while self.used[at]:
                at = (at + 1) % CODES
            self.next[last] = at
        self.used[at] = True
        self.count += 1
        self.codes[before, byte] = at


def crunch(data, place):
    """Codes of 12 bits, the highest bit first, from a table that is never
    cleared."""
    if not data:
        return b""
    table = Table(place)
    codes = []
    before = table.codes[NONE, data[0]]
    for byte in data[1:]:
        known = table.codes.get((before, byte))
        if known is None:
            codes.append(before)
            table.add(before, byte)
            known = table.codes[NONE, byte]
        before = known
    codes.append(before)
    out = bytearray()
    for first in range(0, len(codes), 2):
        pair = codes[first:first + 2]
        if len(pair) == 2:
            out += (pair[0] << 12 | pair[1]).to_bytes(3, "big")
        else:
            out += (pair[0] << 4).to_bytes(2, "big")
    return bytes(out)


METHODS = {
    1: lambda data: data,
    5: lambda data: crunch(data, middle_of_square),
    6: lambda data: crunch(runs(data), middle_of_square),
    7: lambda data: crunch(runs(data), product),
}


def member(name, method, data):
    packed = METHODS[method](data)
    # 3 February 2001, 04:05:06, as the other fixtures have it.
    date = (2001 - 1980) << 9 | 2 << 5 | 3
    time = 4 << 11 | 5 << 5 | 3
    header = bytes([0x1A, method]) + name.encode("ascii").ljust(13, b"\0")
    header += struct.pack("<IHHH", len(packed), date, time, crc16(data))
    if method != 1:
        header += struct.pack("<I", len(data))
    return header + packed


def main():
    output = Path(sys.argv[1])
    files = [Path(name) for name in sys.argv[2:]]
    for method in METHODS:
        members = [member(file.name, method, file.read_bytes()) for file in files]
        (output / f"method{method}.arc").write_bytes(b"".join(members) + b"\x1a\0")


if __name__ == "__main__":
    main()
