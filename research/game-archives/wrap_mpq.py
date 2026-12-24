"""Write what make_more_mpq.c needs, and MPQ files that StormLib only reads.

    python3 wrap_mpq.py before INPUTS OUT   three sounds, the start of a map
    python3 wrap_mpq.py after INPUTS OUT    after make_mpq and make_more_mpq
"""
import hashlib
import math
import struct
import sys
import zlib
from pathlib import Path


def wave(channels):
    """A short sound with 16-bit samples that fades out."""
    samples = b"".join(
        struct.pack("<h", int(12000 * math.sin(at / (9 + 5 * channel)) * math.exp(-at / 900)))
        for at in range(1500)
        for channel in range(channels)
    )
    head = struct.pack("<IHHIIHH", 16, 1, channels, 8000, 16000 * channels, 2 * channels, 16)
    body = b"WAVEfmt " + head + b"data" + struct.pack("<I", len(samples)) + samples
    return b"RIFF" + struct.pack("<I", len(body)) + body


def crypt_table():
    """The numbers of the cipher and of the hash of a name."""
    seed, table = 0x100001, [0] * 0x500
    for row in range(0x100):
        for part in range(5):
            words = []
            for _ in range(2):
                seed = (seed * 125 + 3) % 0x2AAAAB
                words.append(seed & 0xFFFF)
            table[part * 0x100 + row] = words[0] << 16 | words[1]
    return table


CRYPT = crypt_table()


def key_of(name):
    first, second = 0x7FED7FED, 0xEEEEEEEE
    for byte in name.upper().encode():
        first = CRYPT[0x300 + byte] ^ (first + second) & 0xFFFFFFFF
        second = byte + first + second * 33 + 3 & 0xFFFFFFFF
    return first


def cipher(data, name, encrypt):
    """Only whole words are encrypted."""
    key, second, out = key_of(name), 0xEEEEEEEE, bytearray(data)
    for at in range(0, len(data) // 4 * 4, 4):
        second = second + CRYPT[0x400 + (key & 0xFF)] & 0xFFFFFFFF
        (word,) = struct.unpack_from("<I", data, at)
        other = word ^ (key + second) & 0xFFFFFFFF
        struct.pack_into("<I", out, at, other)
        plain = word if encrypt else other
        key = ((~key << 21) + 0x11111111 | key >> 11) & 0xFFFFFFFF
        second = plain + second * 33 + 3 & 0xFFFFFFFF
    return bytes(out)


def packed(data, name, head=0):
    """A table with zlib. The first `head` bytes stay as they are."""
    plain = cipher(data[head:], name, False)
    small = b"\x02" + zlib.compress(plain, 9)
    assert len(small) < len(plain), name
    return data[:head] + cipher(small, name, True)


def main():
    step, inputs, out = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
    if step == "before":
        (inputs / "sound/mono.wav").write_bytes(wave(1))
        (inputs / "sound/stereo.wav").write_bytes(wave(2))
        (inputs / "sound/odd.wav").write_bytes(wave(1) + b"\x07")
        (out / "warcraft3.w3x").write_bytes(b"HM3W\0\0\0\0ArcForge\0".ljust(512, b"\0"))
        return
    archive = (out / "v4-zlib.mpq").read_bytes()
    # A replay of StarCraft II has data of the game before the archive.
    user = b"MPQ\x1b" + struct.pack("<III", 0x200, 0x400, 0x1B) + b"StarCraft II replay\x1b11"
    (out / "starcraft2.mpq").write_bytes(user.ljust(0x400, b"\0") + archive)
    # The later tables alone: the header has no hash table and no block table,
    # and their bytes are gone.
    later = bytearray(archive)
    places = struct.unpack_from("<II", later, 16)
    counts = struct.unpack_from("<II", later, 24)
    for place, count in zip(places, counts):
        later[place : place + 16 * count] = bytes(16 * count)
    struct.pack_into("<IIII", later, 16, 0, 0, 0, 0)
    struct.pack_into("<HH", later, 40, 0, 0)
    struct.pack_into("<QQ", later, 68, 0, 0)
    # The MD5 of the two tables, and the one of the header.
    later[112:144] = bytes(32)
    later[192:208] = hashlib.md5(later[:192]).digest()
    (out / "v4-later.mpq").write_bytes(later)
    # The same with a compressed BET. StormLib reads it and has no way to write
    # it. HET is too short here: StormLib wants a compressed table to be shorter
    # than the plain one by the 12 bytes of its head.
    (bet,) = struct.unpack_from("<Q", later, 52)
    (size,) = struct.unpack_from("<Q", later, 100)
    table = packed(bytes(later[bet : bet + size]), "(block table)", 12)
    small = later[:bet] + table
    struct.pack_into("<I", small, 8, len(small))
    struct.pack_into("<Q", small, 44, len(small))
    struct.pack_into("<Q", small, 100, len(table))
    small[160:176] = hashlib.md5(table).digest()
    small[192:208] = hashlib.md5(small[:192]).digest()
    (out / "v4-packed.mpq").write_bytes(small)
    # Version 3 has no sizes of the tables: a compressed one ends where the next
    # one starts, or the archive. The hash table is plain, because StormLib
    # takes a compressed one for a table that was cut and drops some rows.
    archive = (out / "v3-sparse.mpq").read_bytes()
    (place,) = struct.unpack_from("<I", archive, 20)
    (count,) = struct.unpack_from("<I", archive, 28)
    small = bytearray(archive[:place])
    small += packed(archive[place : place + 16 * count], "(block table)")
    struct.pack_into("<I", small, 8, len(small))
    struct.pack_into("<QQQ", small, 44, len(small), 0, 0)
    (out / "v3-packed.mpq").write_bytes(small)


main()
