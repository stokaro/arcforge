"""Wrap an ISO 9660 image in CUE/BIN, NRG, MDS/MDF and ISZ images and check them.

No free tool writes Nero, Alcohol or ISZ images, and none writes raw CD
sectors from an ISO image without a drive, so this script writes them from
the layouts that libmirage (CDEmu) documents in its parsers and from the
ISZ specification. The sectors carry an EDC and both ECC parity blocks as
ECMA-130 defines them. Other programs then read every image back:

  check DIR   in Debian, with libmirage 3.2 through GObject introspection
              (every format: track bytes, the disc sector of each track
              and EDC/ECC verification of raw sectors), bchunk (CUE/BIN),
              nrg2iso (NRG), mdf2iso (MDF), libcdio's cd-read (CUE/BIN) and
              isoinfo (the second session's file system)

`session2 PLAIN OUT` has xorriso write the second session of a disc whose
first session is PLAIN, at disc sector SECOND (Debian, xorriso 1.5.6).

`write PLAIN JOLIET SESSION2 DIR` writes the images. The data track is the
genisoimage image `optical-plain.iso` from optical.py; the audio track is
one second of PCM from SHAKE-256, and the Form 2 track and subchannel
bytes come from SHAKE-256 too, so every byte is reproducible. The ISZ
images and the DVD descriptor hold the hdiutil image
`optical-hdiutil-joliet.iso`, because libmirage 3.2 reads no ISO image
shorter than 300 sectors.

`pack DIR` compresses them into tests/fixtures/disk as optical-*.gz.
"""

import argparse
import bz2
import gzip
import os
import hashlib
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SYNC = b"\x00" + b"\xff" * 10 + b"\x00"
# One second of PCM. It repeats every 1009 bytes, a prime, so it packs
# well and a read that is off by any number of sectors still differs.
AUDIO = (hashlib.shake_256(b"ArcForge audio").digest(1009) * 175)[: 75 * 2352]
PREGAP = 150  # two seconds, as a disc stores before each track
# Where the second session's track starts: after the first session's 196
# sectors, its 6750-sector lead-out, the next 4500-sector lead-in and the
# track's pregap, as on a recorded disc.
SECOND = 196 + 6750 + 4500 + 150
STAMP = 1735689600  # 2025-01-01 00:00:00 UTC, as in optical.py
# Mode 2 Form 2 user data, as a Video CD's MPEG tracks hold it.
FORM2 = (hashlib.shake_256(b"ArcForge Form 2").digest(1013) * 70)[: 30 * 2324]
# P-W subchannel bytes after each frame. A reader must skip them.
SUBCODE = hashlib.shake_256(b"ArcForge subchannel").digest(96 * 7)

# ECMA-130 Annex A: the EDC polynomial, reflected, and the GF(2^8) tables
# of the P and Q parity (Reed-Solomon over x^8 + x^4 + x^3 + x^2 + 1).
EDC_TABLE = []
for i in range(256):
    edc = i
    for _ in range(8):
        edc = (edc >> 1) ^ (0xD8018001 if edc & 1 else 0)
    EDC_TABLE.append(edc)
ECC_F = [0] * 256
ECC_B = [0] * 256
for i in range(256):
    j = ((i << 1) ^ (0x11D if i & 0x80 else 0)) & 0xFF
    ECC_F[i] = j
    ECC_B[i ^ j] = i


def edc(data):
    value = 0
    for byte in data:
        value = (value >> 8) ^ EDC_TABLE[(value ^ byte) & 0xFF]
    return value


def ecc_block(src, major_count, minor_count, major_mult, minor_inc):
    size = major_count * minor_count
    out = bytearray(major_count * 2)
    for major in range(major_count):
        index = (major >> 1) * major_mult + (major & 1)
        a = b = 0
        for _ in range(minor_count):
            temp = src[index]
            index += minor_inc
            if index >= size:
                index -= size
            a ^= temp
            b ^= temp
            a = ECC_F[a]
        a = ECC_B[ECC_F[a] ^ b]
        out[major] = a
        out[major + major_count] = a ^ b
    return bytes(out)


def ecc(sector):
    """P then Q parity over bytes 12..2076 (P) and 12..2248 (Q)."""
    sector[2076:2248] = ecc_block(sector[12:2076] + bytes(172), 86, 24, 2, 86)[:172]
    sector[2248:2352] = ecc_block(sector[12:2248], 52, 43, 86, 88)[:104]


def bcd(n):
    return (n // 10) << 4 | n % 10


def msf(frame):
    return bytes([bcd(frame // 4500), bcd(frame // 75 % 60), bcd(frame % 75)])


def mode1(data, frame):
    s = bytearray(2352)
    s[:12] = SYNC
    s[12:15] = msf(frame)
    s[15] = 1
    s[16:2064] = data
    s[2064:2068] = struct.pack("<I", edc(s[:2064]))
    ecc(s)
    return bytes(s)


SUBHEADER = bytes([0, 0, 0x08, 0]) * 2  # file 0, channel 0, data, Form 1


def mode2(data, frame):
    s = bytearray(2352)
    s[:12] = SYNC
    s[12:15] = msf(frame)
    s[15] = 2
    s[16:24] = SUBHEADER
    s[24:2072] = data
    s[2072:2076] = struct.pack("<I", edc(s[16:2072]))
    header = s[12:16]
    s[12:16] = bytes(4)  # Form 1 parity leaves the header out
    ecc(s)
    s[12:16] = header
    return bytes(s)


FORM2_SUBHEADER = bytes([1, 1, 0x64, 0]) * 2  # file 1, channel 1, video, Form 2, real time


def form2(data, frame, with_edc=True):
    s = bytearray(2352)
    s[:12] = SYNC
    s[12:15] = msf(frame)
    s[15] = 2
    s[16:24] = FORM2_SUBHEADER
    s[24:2348] = data
    if with_edc:  # the EDC of a Form 2 sector is optional
        s[2348:2352] = struct.pack("<I", edc(s[16:2348]))
    return bytes(s)


def swapped(audio):
    """16-bit samples in the other byte order."""
    out = bytearray(audio)
    out[0::2], out[1::2] = audio[1::2], audio[0::2]
    return bytes(out)


def with_subcode(frames, size=2352):
    return b"".join(
        frames[i : i + size] + SUBCODE[(i // size) * 96 % len(SUBCODE) :][:96] for i in range(0, len(frames), size)
    )


def sectors(iso, encode, first=PREGAP):
    return b"".join(encode(iso[i : i + 2048], first + i // 2048) for i in range(0, len(iso), 2048))


def write_cue(out, iso):
    # One BIN: a Mode 1 data track, then an audio track with its pregap.
    data = sectors(iso, mode1)
    (out / "cue-mode1.bin").write_bytes(data + bytes(PREGAP * 2352) + AUDIO)
    track2 = len(data) // 2352
    (out / "cue-mode1.cue").write_text(
        'FILE "cue-mode1.bin" BINARY\r\n'
        "  TRACK 01 MODE1/2352\r\n"
        "    INDEX 01 00:00:00\r\n"
        "  TRACK 02 AUDIO\r\n"
        f"    INDEX 00 {cue_time(track2)}\r\n"
        f"    INDEX 01 {cue_time(track2 + PREGAP)}\r\n",
        newline="",
    )
    # Two BINs: a Mode 2 Form 1 data track and an audio track.
    (out / "cue-split-data.bin").write_bytes(sectors(iso, mode2))
    (out / "cue-split-audio.bin").write_bytes(bytes(PREGAP * 2352) + AUDIO)
    (out / "cue-split.cue").write_text(
        'REM two files\nFILE "cue-split-data.bin" BINARY\n'
        "  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n"
        'FILE "cue-split-audio.bin" BINARY\n'
        "  TRACK 02 AUDIO\n    INDEX 00 00:00:00\n    INDEX 01 00:02:00\n",
        newline="",
    )
    # User data only, then Mode 2 sectors without sync and header.
    (out / "cue-cooked.bin").write_bytes(iso)
    (out / "cue-cooked.cue").write_text(
        'FILE "cue-cooked.bin" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n',
        newline="",
    )
    # A MOTOROLA file: a CD-i track of Form 2 sectors, every other one
    # without its EDC, then big-endian audio.
    video = b"".join(form2(FORM2[i * 2324 : (i + 1) * 2324], PREGAP + i, i % 2 == 0) for i in range(30))
    big = swapped(AUDIO)
    (out / "cue-motorola.bin").write_bytes(video + bytes(PREGAP * 2352) + big)
    track2 = 30
    (out / "cue-motorola.cue").write_text(
        'FILE "cue-motorola.bin" MOTOROLA\n  TRACK 01 CDI/2352\n    INDEX 01 00:00:00\n'
        f"  TRACK 02 AUDIO\n    INDEX 00 {cue_time(track2)}\n    INDEX 01 {cue_time(track2 + PREGAP)}\n",
        newline="",
    )
    (out / "cue-bare.bin").write_bytes(b"".join(s[16:] for s in chunks(sectors(iso, mode2), 2352)))
    (out / "cue-bare.cue").write_text(
        'FILE "cue-bare.bin" BINARY\n  TRACK 01 MODE2/2336\n    INDEX 01 00:00:00\n',
        newline="",
    )


def chunks(data, size):
    return [data[i : i + size] for i in range(0, len(data), size)]


def cue_time(frame):
    return f"{frame // 4500:02d}:{frame // 75 % 60:02d}:{frame % 75:02d}"


def nrg_chunk(name, body):
    return name + struct.pack(">I", len(body)) + body


def cue_block(ctl, track, index, lba):
    """`track` is already BCD, so the lead-out can be 0xAA."""
    return struct.pack(">BBBBi", ctl, track, bcd(index), 0, lba)


def write_nrg(out, iso):
    # Version 2, disc at once: the pregaps are stored, as Nero stores them.
    pre1 = bytes(PREGAP * 2048)
    track1 = pre1 + iso
    pre2 = bytes(PREGAP * 2352)
    image = track1 + pre2 + AUDIO
    n1 = len(iso) // 2048
    offsets = [
        (2048, 0x00, 0, len(pre1), len(track1)),
        (2352, 0x07, len(track1), len(track1) + len(pre2), len(image)),
    ]
    dao = struct.pack(">I", 22 + 42 * 2) + b"\0" * 13 + bytes([0, 0x00, 0, 1, 2])
    for size, mode, pregap, start, end in offsets:
        dao += b"\0" * 12 + struct.pack(">HB3xQQQ", size, mode, pregap, start, end)
    cue = (
        cue_block(0x41, 0, 0, -PREGAP)
        + cue_block(0x41, 1, 0, -PREGAP)
        + cue_block(0x41, 1, 1, 0)
        + cue_block(0x01, 2, 0, n1)
        + cue_block(0x01, 2, 1, n1 + PREGAP)
        + cue_block(0x01, 0xAA, 1, n1 + PREGAP + 75)  # lead-out
    )
    chunks_ = (
        nrg_chunk(b"CUEX", cue)
        + nrg_chunk(b"DAOX", dao)
        + nrg_chunk(b"SINF", struct.pack(">I", 2))
        + nrg_chunk(b"MTYP", struct.pack(">I", 1))
        + nrg_chunk(b"END!", b"")
    )
    (out / "nrg-dao.nrg").write_bytes(image + chunks_ + b"NER5" + struct.pack(">Q", len(image)))
    # Version 2, disc at once, with 96 subchannel bytes after each sector:
    # Mode 1 (code 0x0f) after its stored pregap, then audio (0x10) with
    # no pregap.
    pre = with_subcode(sectors(bytes(PREGAP * 2048), mode1, 0))
    data = pre + with_subcode(sectors(iso, mode1))
    sound = with_subcode(AUDIO)
    image = data + sound
    dao = struct.pack(">I", 22 + 42 * 2) + b"\0" * 13 + bytes([0, 0x00, 0, 1, 2])
    dao += b"\0" * 12 + struct.pack(">HB3xQQQ", 2448, 0x0F, 0, len(pre), len(data))
    dao += b"\0" * 12 + struct.pack(">HB3xQQQ", 2448, 0x10, len(data), len(data), len(image))
    cue = (
        cue_block(0x41, 0, 0, -PREGAP)
        + cue_block(0x41, 1, 0, -PREGAP)
        + cue_block(0x41, 1, 1, 0)
        + cue_block(0x01, 2, 0, n1)
        + cue_block(0x01, 2, 1, n1)
        + cue_block(0x01, 0xAA, 1, n1 + 75)
    )
    chunks_ = (
        nrg_chunk(b"CUEX", cue)
        + nrg_chunk(b"DAOX", dao)
        + nrg_chunk(b"SINF", struct.pack(">I", 2))
        + nrg_chunk(b"END!", b"")
    )
    (out / "nrg-subchannel.nrg").write_bytes(image + chunks_ + b"NER5" + struct.pack(">Q", len(image)))
    # Version 1, track at once: one raw Mode 2 track from the start.
    data = sectors(iso, mode2)
    etn = struct.pack(">II3xBII", 0, len(data), 0x06, 0, 0)
    chunks_ = nrg_chunk(b"ETNF", etn) + nrg_chunk(b"SINF", struct.pack(">I", 1)) + nrg_chunk(b"END!", b"")
    (out / "nrg-tao.nrg").write_bytes(data + chunks_ + b"NERO" + struct.pack(">I", len(data)))


def mds_descriptor(sessions, name=b"*.mdf\0", dvd=False):
    """An MDS 1.3 descriptor. Each session is a list of track tuples:
    (number, mode, sector size, subchannel, start sector, MDF offset,
    pregap, length). On a CD its lead-in blocks A0, A1 and A2 come first
    and each track has an extra block with its pregap and length. A DVD
    descriptor has neither; Alcohol keeps the track length in the extra
    block's offset field."""
    header_size, session_size, block_size = 88, 24, 80
    lead_in = 0 if dvd else 3
    blocks_at = header_size + session_size * len(sessions)
    count = sum(lead_in + len(tracks) for tracks in sessions)
    extras_at = blocks_at + count * block_size
    footer_at = extras_at + (0 if dvd else 8 * sum(len(tracks) for tracks in sessions))
    name_at = footer_at + 16

    def entry(mode, sub, adr_ctl, point, pmsf=0, extra=0, size=0, sector=0, offset=0, files=0, footer=0):
        msf = (pmsf // 4500, pmsf // 75 % 60, pmsf % 75)
        return struct.pack(
            "<BBBBBBBBBBBBIH18xIQII24x",
            mode, sub, adr_ctl, 0, point, 0, 0, 0, 0, *msf, extra, size, sector, offset, files, footer,
        )

    session_table, blocks, extras = b"", b"", b""
    at = blocks_at
    for number, tracks in enumerate(sessions, 1):
        first, last = tracks[0], tracks[-1]
        end = last[4] + last[7]
        session_table += struct.pack(
            "<iiHBBHHII", first[4] - first[6], end, number, lead_in + len(tracks), lead_in, first[0], last[0], 0, at
        )
        if not dvd:
            blocks += entry(0, 0, 0x14, 0xA0, first[0] * 4500)
            blocks += entry(0, 0, 0x14, 0xA1, last[0] * 4500)
            blocks += entry(0, 0, 0x14, 0xA2, end + 150)
        for track, mode, size, sub, sector, offset, pregap, length in tracks:
            extra = length if dvd else extras_at + len(extras)
            ctl = 0x10 if mode == 0xA9 else 0x14
            blocks += entry(mode, sub, ctl, track, sector + 150, extra, size, sector, offset, 1, footer_at)
            if not dvd:
                extras += struct.pack("<II", pregap, length)
        at += (lead_in + len(tracks)) * block_size
    medium = 0x10 if dvd else 0
    header = b"MEDIA DESCRIPTOR" + bytes([1, 3]) + struct.pack("<HH", medium, len(sessions)) + bytes(4)
    header += struct.pack("<H", 0) + bytes(8) + struct.pack("<I", 0) + bytes(24) + struct.pack("<I", 0)
    header += bytes(12) + struct.pack("<II", header_size, 0)
    assert len(header) == header_size
    footer = struct.pack("<IIII", name_at, 0, 0, 0)
    return header + session_table + blocks + extras + footer + name


def write_mds(out, iso, session2, big):
    # One session: a raw Mode 1 track and an audio track. Alcohol records
    # the first track's two-second pregap, which the MDF does not store.
    data = sectors(iso, mode1)
    n1 = len(data) // 2352
    (out / "mds-cd.mdf").write_bytes(data + AUDIO)
    (out / "mds-cd.mds").write_bytes(mds_descriptor([[
        (1, 0xAA, 2352, 0, 0, 0, PREGAP, n1),
        (2, 0xA9, 2352, 0, n1 + PREGAP, len(data), PREGAP, 75),
    ]]))
    # Two sessions, each a data track. The second session's file system,
    # written by xorriso at sector SECOND, also lists the first session's
    # files where they are, in track 1.
    first = sectors(iso, mode1)
    second = sectors(session2, mode1, SECOND)
    (out / "mds-sessions.mdf").write_bytes(first + second)
    (out / "mds-sessions.mds").write_bytes(mds_descriptor([
        [(1, 0xAA, 2352, 0, 0, 0, PREGAP, n1)],
        [(2, 0xAA, 2352, 0, SECOND, len(first), PREGAP, len(second) // 2352)],
    ]))
    # A DVD: one track of 2048-byte sectors that fills the MDF.
    (out / "mds-dvd.mdf").write_bytes(big)
    (out / "mds-dvd.mds").write_bytes(mds_descriptor([
        [(1, 0xAA, 2048, 0, 0, 0, 0, len(big) // 2048)],
    ], dvd=True))


def isz(iso, chunk, packer):
    """An ISZ image: `packer` returns a chunk's type and stored bytes."""
    parts, table = [], bytearray()
    for i in range(0, len(iso), chunk):
        kind, stored = packer(iso[i : i + chunk])
        table += struct.pack("<I", kind << 22 | len(stored))[:3]
        parts.append(stored)
    mask = bytes(~b & 0xFF for b in b"IsZ!")
    table = bytes(b ^ mask[i % 4] for i, b in enumerate(table))
    header_size = 48
    data_at = header_size + len(table)
    header = b"IsZ!" + struct.pack(
        "<BBIHIBQIIBbIIIB",
        header_size, 1, 0x41524346, 2048, len(iso) // 2048, 0, 0, len(parts), chunk, 3, 0, header_size, 0, data_at, 0,
    )
    assert len(header) == header_size
    return header + table + b"".join(parts)


def zlib_chunk(block):
    packed = zlib.compress(block, 9)
    if block == bytes(len(block)):
        return 0, b""
    return (2, packed) if len(packed) < len(block) else (1, block)


def bzip2_chunk(block):
    if block == bytes(len(block)):
        return 0, b""
    packed = bz2.compress(block, 9)
    if len(packed) >= len(block):
        return 1, block
    # UltraISO overwrites the stream's "BZh" signature.
    return 3, bytes(3) + packed[3:]


def write_isz(out, iso):
    (out / "isz-zlib.isz").write_bytes(isz(iso, 32768, zlib_chunk))
    (out / "isz-bzip2.isz").write_bytes(isz(iso, 65536, bzip2_chunk))


def write(plain, joliet, session2, out):
    iso = Path(plain).read_bytes()
    big = Path(joliet).read_bytes()
    second = Path(session2).read_bytes()
    assert len(iso) % 2048 == 0 and len(big) % 2048 == 0 and len(big) >= 300 * 2048
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    write_cue(out, iso)
    write_nrg(out, iso)
    write_mds(out, iso, second, big)
    write_isz(out, big)


IMAGES = {
    "cue-mode1.cue": [("data", 1), ("audio", 2)],
    "cue-split.cue": [("data", 1), ("audio", 2)],
    "cue-cooked.cue": [("data", 1)],
    "cue-bare.cue": [("data", 1)],
    "nrg-dao.nrg": [("data", 1), ("audio", 2)],
    "nrg-tao.nrg": [("data", 1)],
    "mds-cd.mds": [("data", 1), ("audio", 2)],
    "isz-zlib.isz": [("joliet", 1)],
    "isz-bzip2.isz": [("joliet", 1)],
    # libmirage returns the stored big-endian samples.
    "cue-motorola.cue": [("form2", 1), ("big-audio", 2)],
    "nrg-subchannel.nrg": [("data", 1), ("audio", 2)],
    "mds-sessions.mds": [("data", 1), ("session2", 2)],
    "mds-dvd.mds": [("joliet", 1)],
}
# The disc sector of each track's index 1, as libmirage lays the disc out.
STARTS = {
    "cue-mode1.cue": [0, 346],
    "nrg-dao.nrg": [0, 346],
    "mds-cd.mds": [0, 346],
    "cue-motorola.cue": [0, 180],
    "nrg-subchannel.nrg": [0, 196],
    "mds-sessions.mds": [0, SECOND],
}
SESSION2_TEXT = b"Written in the second session.\n"


def build_session2(plain, out):
    """The second session of a disc whose first session is `plain`: new
    files, and the first session's files where they already are."""
    with tempfile.TemporaryDirectory() as work:
        src = Path(work) / "new"
        src.mkdir()
        (src / "Session 2.txt").write_bytes(SESSION2_TEXT)
        os.utime(src / "Session 2.txt", (STAMP, STAMP))
        os.utime(src, (STAMP, STAMP))
        env = dict(os.environ, SOURCE_DATE_EPOCH=str(STAMP))
        subprocess.run(
            ["xorriso", "-as", "mkisofs", "-quiet", "-R", "-J", "-V", "SESSION2",
             "-C", f"0,{SECOND}", "-M", str(plain), "-o", str(out), str(src)],
            check=True, env=env,
        )


def mirage_read(path):
    """Every track's user data or audio, as libmirage reads it."""
    import gi

    gi.require_version("Mirage", "3.2")
    from gi.repository import Mirage

    Mirage.initialize()
    context = Mirage.Context()
    disc = context.load_image([str(path)])
    tracks = []
    for t in range(disc.get_number_of_tracks()):
        track = disc.get_track_by_index(t)
        lba = track.layout_get_start_sector() + track.get_track_start()
        kind = track.get_sector_type()
        start = track.get_track_start()
        data = bytearray()
        raw = 0
        for address in range(start, track.layout_get_length()):
            sector = track.get_sector(address, False)
            if kind == Mirage.SectorType.AUDIO:
                ok, buffer = sector.get_data()
            else:
                ok, buffer = sector.get_data()
                if sector.verify_lec():
                    raw += 1
            data += bytes(buffer)
        tracks.append((track.layout_get_track_number(), kind.value_nick, bytes(data), raw, lba))
    return tracks


def check(directory):
    directory = Path(directory)
    iso = gzip.decompress((ROOT / "tests/fixtures/disk/optical-plain.iso.gz").read_bytes())
    joliet = gzip.decompress((ROOT / "tests/fixtures/disk/optical-hdiutil-joliet.iso.gz").read_bytes())
    session2 = gzip.decompress((ROOT / "tests/fixtures/disk/optical-session2.iso.gz").read_bytes())
    want_bytes = {
        "data": iso,
        "joliet": joliet,
        "audio": AUDIO,
        "big-audio": swapped(AUDIO),
        "form2": FORM2,
        "session2": session2,
    }
    failures = 0
    for name, expected in IMAGES.items():
        tracks = mirage_read(directory / name)
        shown = [(number, kind, len(data), raw, lba) for number, kind, data, raw, lba in tracks]
        good = len(tracks) == len(expected)
        for (number, kind, data, raw, lba), (want, want_number) in zip(tracks, expected):
            good &= number == want_number
            good &= data == want_bytes[want]
        if name in STARTS:
            good &= [t[4] for t in tracks] == STARTS[name]
        print(("ok  " if good else "BAD ") + f"libmirage {name}: {shown}")
        failures += not good
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        for cue in ("cue-mode1",):  # bchunk knows no MODE1/2048 track
            subprocess.run(["bchunk", str(directory / f"{cue}.bin"), str(directory / f"{cue}.cue"), str(scratch / cue)],
                           check=True, capture_output=True)
            got = (scratch / f"{cue}01.iso").read_bytes()
            good = got[: len(iso)] == iso
            print(("ok  " if good else "BAD ") + f"bchunk {cue}: track 1 {len(got)} bytes")
            failures += not good
        subprocess.run(["nrg2iso", str(directory / "nrg-dao.nrg"), str(scratch / "nrg.iso")], check=True, capture_output=True)
        got = (scratch / "nrg.iso").read_bytes()
        good = got[: len(iso)] == iso
        print(("ok  " if good else "BAD ") + f"nrg2iso nrg-dao: {len(got)} bytes")
        failures += not good
        subprocess.run(["mdf2iso", str(directory / "mds-cd.mdf"), str(scratch / "mdf.iso")], check=True, capture_output=True)
        got = (scratch / "mdf.iso").read_bytes()
        good = got[: len(iso)] == iso
        print(("ok  " if good else "BAD ") + f"mdf2iso mds-cd: {len(got)} bytes")
        failures += not good
        # libcdio maps NRG tracks from the CUEX chunk by its own guess (its
        # source says so) and crashes on the two-file sheet, so it checks
        # only the one-file sheet here.
        subprocess.run(["cd-read", "--mode=m1f1", "--start=0", f"--number={len(iso) // 2048}",
                        f"--output-file={scratch / 'cdio.iso'}", f"--cue-file={directory / 'cue-mode1.cue'}"],
                       check=True, capture_output=True)
        good = (scratch / "cdio.iso").read_bytes() == iso
        print(("ok  " if good else "BAD ") + "libcdio cd-read cue-mode1: track 1")
        failures += not good
        # The second session's file system counts sectors from the start
        # of the disc; isoinfo reads it at that offset.
        (scratch / "session2.iso").write_bytes(session2)
        listing = subprocess.run(["isoinfo", "-R", "-f", "-N", str(SECOND), "-i", str(scratch / "session2.iso")],
                                 capture_output=True, text=True, check=True).stdout.splitlines()
        text = subprocess.run(["isoinfo", "-R", "-N", str(SECOND), "-i", str(scratch / "session2.iso"),
                               "-x", "/Session 2.txt"], capture_output=True, check=True).stdout
        good = "/Session 2.txt" in listing and text == SESSION2_TEXT
        print(("ok  " if good else "BAD ") + f"isoinfo session 2 at sector {SECOND}: {listing}")
        failures += not good
    if failures:
        sys.exit(f"{failures} checks failed")


def pack(directory):
    directory = Path(directory)
    for path in sorted(directory.iterdir()):
        if path.suffix in (".cue", ".bin", ".nrg", ".mds", ".mdf", ".isz"):
            target = ROOT / "tests/fixtures/disk" / f"optical-{path.name}.gz"
            with open(target, "wb") as raw:
                with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0, compresslevel=9) as packed:
                    packed.write(path.read_bytes())
            print(target.relative_to(ROOT), path.stat().st_size, target.stat().st_size)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="action", required=True)
    w = sub.add_parser("write")
    w.add_argument("plain")
    w.add_argument("joliet")
    w.add_argument("session2")
    w.add_argument("out")
    s2 = sub.add_parser("session2")
    s2.add_argument("plain")
    s2.add_argument("out")
    for action in ("check", "pack"):
        sub.add_parser(action).add_argument("directory")
    args = parser.parse_args()
    if args.action == "write":
        write(args.plain, args.joliet, args.session2, args.out)
    elif args.action == "session2":
        build_session2(args.plain, args.out)
    elif args.action == "check":
        check(args.directory)
    else:
        pack(args.directory)


if __name__ == "__main__":
    main()
