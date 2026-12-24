"""Write what make_more_mpq.c needs, and MPQ files that StormLib only reads.

    python3 wrap_mpq.py before INPUTS OUT   three sounds, the start of a map
    python3 wrap_mpq.py after INPUTS OUT    after make_mpq and make_more_mpq
"""
import hashlib
import math
import struct
import sys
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


main()
