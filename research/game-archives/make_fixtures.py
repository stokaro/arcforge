#!/usr/bin/env python3
"""Write small game archives with known contents. Standard library only.

    python3 -I make_fixtures.py write DIR    write inputs and archives
    python3 -I make_fixtures.py check DIR    compare DIR with a new run

Every byte is fixed: no clock, no random source. The inputs are synthetic
(no game data). Layouts follow the public descriptions named in README.md.
"""
import gzip
import hashlib
import io
import lzma
import pickle
import struct
import sys
import zipfile
import zlib
from pathlib import Path

TIME = 946684800  # 2000-01-01T00:00:00Z
u16 = lambda *v: struct.pack(f"<{len(v)}H", *v)
u32 = lambda *v: struct.pack(f"<{len(v)}I", *(x & 0xFFFFFFFF for x in v))
u64 = lambda *v: struct.pack(f"<{len(v)}Q", *v)
be32 = lambda *v: struct.pack(f">{len(v)}I", *v)
be64 = lambda *v: struct.pack(f">{len(v)}Q", *v)


def inputs():
    readme = "".join(f"line {i:02}: plain text that packs well\r\n" for i in range(12)).encode()
    tga = struct.pack("<BBBHHBHHHHBB", 0, 0, 2, 0, 0, 0, 0, 0, 8, 8, 24, 0)
    tga += bytes(v for y in range(8) for x in range(8) for v in (x * 32, y * 32, (x ^ y) * 32))
    tone = bytes(128 + (60 if (i // 8) % 2 else -60) for i in range(400))
    wav = b"RIFF" + u32(36 + len(tone)) + b"WAVEfmt " + u32(16) + u16(1, 1)
    wav += u32(8000, 8000) + u16(1, 8) + b"data" + u32(len(tone)) + tone
    # 5000 bytes, so it crosses a 4096-byte MPQ sector; half of it repeats.
    state, big = 0x2545F491, bytearray()
    while len(big) < 5000:
        state = (state * 1103515245 + 12345) & 0x7FFFFFFF
        big += struct.pack("<I", state) + b"REPT"
    return {
        "text/readme.txt": readme,
        "art/pixels.tga": tga,
        "sound/tone.wav": wav,
        "data/big.bin": bytes(big[:5000]),
    }


def vp(files):
    """FreeSpace VP: header, data, table with directory markers."""
    data, table = bytearray(), []
    entry = lambda off, size, name, when: u32(off, size) + name.encode().ljust(32, b"\0") + u32(when)
    table.append(entry(16, 0, "data", 0))
    for path, body in files.items():
        folder, name = path.split("/")
        table.append(entry(16 + len(data), 0, folder, 0))
        table.append(entry(16 + len(data), len(body), name, TIME))
        data += body
        table.append(entry(16 + len(data), 0, "..", 0))
    table.append(entry(16 + len(data), 0, "..", 0))
    return b"VPVP" + u32(2, 16 + len(data), len(table)) + data + b"".join(table)


def quake_pak(files):
    data, table = bytearray(), bytearray()
    for path, body in files.items():
        table += path.encode().ljust(56, b"\0") + u32(12 + len(data), len(body))
        data += body
    return b"PACK" + u32(12 + len(data), len(table)) + data + table


def miptex():
    """A 16x16 GoldSrc texture: four mip levels, then a 256-color palette."""
    levels = b"".join(bytes((x ^ y) * (16 // n) for y in range(n) for x in range(n)) for n in (16, 8, 4, 2))
    palette = u16(256) + bytes(v for i in range(256) for v in (i, 255 - i, i))
    return b"bricks".ljust(16, b"\0") + u32(16, 16, 40, 296, 360, 376) + levels + palette


def wad(magic, files):
    """WAD2 (Quake) and WAD3 (GoldSrc) share one 32-byte directory entry."""
    rows = [(path.split("/")[1].split(".")[0], 0x40, body) for path, body in files.items()]
    if magic == b"WAD3":
        rows.append(("bricks", 0x43, miptex()))
    data, table = bytearray(), bytearray()
    for name, kind, body in rows:
        table += u32(12 + len(data), len(body), len(body)) + bytes([kind, 0, 0, 0]) + name.encode().ljust(16, b"\0")
        data += body
    return magic + u32(len(rows), 12 + len(data)) + data + table


def vpk(files, version, archives, preload=0):
    """Valve VPK. archives=0 keeps the data in the directory file (0x7FFF)."""
    parts = [bytearray() for _ in range(max(archives, 1))]
    tree = {}
    for n, (path, body) in enumerate(files.items()):
        folder, name = path.rsplit("/", 1)
        stem, ext = name.rsplit(".", 1)
        head, rest = body[:preload], body[preload:]
        part = parts[n % len(parts)]
        index = n % archives if archives else 0x7FFF
        where = (len(part), len(rest))
        part += rest
        record = u32(zlib.crc32(body)) + u16(len(head), index) + u32(*where) + b"\xff\xff" + head
        tree.setdefault(ext, {}).setdefault(folder, {})[stem] = record
    out = bytearray()
    for ext, folders in tree.items():
        out += ext.encode() + b"\0"
        for folder, names in folders.items():
            out += folder.encode() + b"\0"
            for stem, record in names.items():
                out += stem.encode() + b"\0" + record
            out += b"\0"
        out += b"\0"
    out += b"\0"
    embedded = bytes(parts[0]) if not archives else b""
    header = u32(0x55AA1234, version, len(out))
    if version == 2:
        header += u32(len(embedded), 0, 48, 0)
    body = header + out + embedded
    if version == 2:  # tree MD5, (empty) chunk-table MD5, whole-file MD5
        body += hashlib.md5(out).digest() + hashlib.md5(b"").digest()
        body += hashlib.md5(body).digest()
    return body, [bytes(p) for p in parts] if archives else []


def map_zip(files, method):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as archive:
        for path, body in files.items():
            info = zipfile.ZipInfo(path, (2000, 1, 1, 0, 0, 0))
            info.create_system = 0
            info.compress_type = method
            archive.writestr(info, body)
    return out.getvalue()


def vbsp(files, packed=False):
    """Source map: 64 lumps, entities in lump 0, a ZIP in lump 40.

    packed: as bspzip -repack -compress writes it. The table has the size of a
    packed lump, and the files in the ZIP are packed one by one."""
    entities = b'{\n"classname" "worldspawn"\n}\n\0'
    lumps = {0: (entities, 0), 40: (map_zip(files, zipfile.ZIP_LZMA if packed else zipfile.ZIP_STORED), 0)}
    if packed:
        props = {"id": lzma.FILTER_LZMA1, "dict_size": 1 << 24, "lc": 3, "lp": 0, "pb": 2}
        body = lzma.compress(entities, lzma.FORMAT_RAW, filters=[props])
        lumps[0] = b"LZMA" + u32(len(entities), len(body)) + b"\x5d" + u32(1 << 24) + body, len(entities)
    table, data = bytearray(), bytearray()
    for n in range(64):
        body, size = lumps.get(n, (b"", 0))
        table += u32(1036 + len(data) if body else 0, len(body), 0, size)
        data += body
    return b"VBSP" + u32(20) + table + u32(1) + data


def goldsrc_bsp():
    body = b'{\n"classname" "worldspawn"\n"wad" "textures.wad"\n}\n\0'
    table = u32(124, len(body)) + u32(124 + len(body), 0) * 14
    return u32(30) + table + body


def x3(files, dat_name):
    """X2/X3 catalog: both files are masked; the .dat has no table."""
    text = dat_name + "\n" + "".join(f"{p} {len(b)}\n" for p, b in files.items())
    cat = bytes(c ^ ((0xDB + i) & 0xFF) for i, c in enumerate(text.encode("latin-1")))
    return cat, bytes(c ^ 0x33 for c in b"".join(files.values()))


def x4(files):
    text = "".join(f"{p} {len(b)} {TIME} {hashlib.md5(b).hexdigest()}\n" for p, b in files.items())
    return text.encode(), b"".join(files.values())


def egosoft_pck(body, key0):
    """Loose PCK/PBD/PBB: a key byte, then gzip masked with key0 ^ 0xC8."""
    packed = gzip.compress(body, 9, mtime=0)
    return bytes([key0]) + bytes(c ^ key0 ^ 0xC8 for c in packed)


def lzss(body):
    """Homeworld's packing: a 1 and a byte, or a 0, a place in a ring of 4096
    bytes and a length of 2 to 17. The ring starts at place 1; place 0 ends."""
    bits, at, seen = [], 0, {}
    number = lambda value, count: bits.extend(value >> n & 1 for n in reversed(range(count)))
    while at < len(body):
        length, place = 1, 0
        for start in reversed(seen.get(body[at:at + 2], [])[-64:]):
            run = 2
            while run < 17 and at + run < len(body) and body[start + run] == body[at + run]:
                run += 1
            if run > length and at - start < 4096 - 17 and (start + 1) % 4096:
                length, place = run, (start + 1) % 4096
        if length == 1:
            number(1, 1)
            number(body[at], 8)
        else:
            number(place, 13)
            number(length - 2, 4)
        for n in range(at, at + length):
            seen.setdefault(body[n:n + 2], []).append(n)
        at += length
    number(0, 13)
    bits += [0] * (-len(bits) % 8)
    return bytes(int("".join(map(str, bits[n:n + 8])), 2) for n in range(0, len(bits), 8))


def homeworld_big(files, packed=False):
    """Homeworld RBF1.23: hashed table, masked names, stored or LZSS data."""
    rows, data = [], bytearray()
    base = 15 + 32 * len(files)
    for path, body in files.items():
        name = path.replace("/", "\\").encode()
        half = len(name) // 2
        key = (zlib.crc32(name[:half].lower()), zlib.crc32(name[half:].lower()))
        last, masked = 0xD5, bytearray()
        for c in name:
            masked.append(c ^ last)
            last = c
        stored = lzss(body) if packed else body
        row = u32(*key, len(name), len(stored), len(body), base + len(data), TIME)
        rows.append((key, row + bytes([packed, 0xC9, 0xCA, 0xCB])))
        data += masked + b"\0" + stored
    return b"RBF1.23" + u32(len(files), 1) + b"".join(r for _, r in sorted(rows)) + data


def sga2(files):
    """Relic SGA version 2 (Homeworld 2, Dawn of War)."""
    names, folders, rows, data = bytearray(b"\0"), [], [], bytearray()
    for n, (path, body) in enumerate(files.items()):
        folder, name = path.split("/")
        folders.append(u32(len(names)) + u16(0, 0, n, n + 1))
        names += folder.encode() + b"\0"
        packed = zlib.compress(body, 9)
        data += name.encode().ljust(256, b"\0") + u32(TIME, zlib.crc32(body))
        rows.append(u32(len(names), 0x10, len(data), len(packed), len(body)))
        names += name.encode() + b"\0"
        data += packed
    count = len(folders) + 1
    drive = b"data".ljust(64, b"\0") + b"root".ljust(64, b"\0") + u16(0, count, 0, len(rows), 0)
    root = u32(0) + u16(1, count, 0, 0)
    at = 24
    toc = u32(at) + u16(1)
    at += len(drive)
    toc += u32(at) + u16(count)
    at += 12 * count
    toc += u32(at) + u16(len(rows))
    at += 20 * len(rows)
    toc += u32(at) + u16(2 * len(rows) + 1)
    head = toc + drive + root + b"".join(folders) + b"".join(rows) + names
    title = "fixture".encode("utf-16-le").ljust(128, b"\0")
    sums = [hashlib.md5(salt + head + extra).digest() for salt, extra in (
        (b"E01519D6-2DB7-4640-AF54-0A23319C56C3", bytes(data)),
        (b"DFC9AF62-FC1B-4180-BC27-11CCE87D3EFF", b""))]
    return b"_ARCHIVE" + u16(2, 0) + sums[0] + title + sums[1] + u32(len(head), 180 + len(head)) + head + data


def rpa(files, version, protocol=2, start=0):
    """Ren'Py: data, then a zlib-compressed pickle. RPA-1.0 has a .rpi.

    start: bytes of each file kept in the index, as Ren'Py's reader takes
    them: the file is those bytes, then the recorded length at the offset.
    """
    key = 0xDEADBEEF if version == 3 else 0
    head = {1: 0, 2: 25, 3: 34}[version]
    data, index = bytearray(), {}
    for path, body in files.items():
        row = ((head + len(data)) ^ key, (len(body) - start) ^ key)
        data += body[start:]
        index[path] = [row] if version < 3 else [row + (body[:start],)]
    packed = zlib.compress(pickle.dumps(index, protocol))  # Ren'Py wants 78 9C
    if version == 1:
        return bytes(data), packed
    where = f"{head + len(data):016x}"
    line = f"RPA-2.0 {where}\n" if version == 2 else f"RPA-3.0 {where} {key:08x}\n"
    assert len(line) == head
    return line.encode() + data + packed, b""


def rgss_mask(body, key):
    out = bytearray(body)
    for at in range(0, len(body), 4):
        for i, k in enumerate(u32(key)[: len(body) - at]):
            out[at + i] ^= k
        key = (key * 7 + 3) & 0xFFFFFFFF
    return bytes(out)


def rgss1(files):
    """RPG Maker XP and VX: one running key, 0xDEADCAFE."""
    key, out = 0xDEADCAFE, bytearray(b"RGSSAD\0\x01")

    def step():
        nonlocal key
        now, key = key, (key * 7 + 3) & 0xFFFFFFFF
        return now

    for path, body in files.items():
        name = path.replace("/", "\\").encode()
        out += u32(len(name) ^ step())
        out += bytes(c ^ (step() & 0xFF) for c in name)
        out += u32(len(body) ^ step())
        out += rgss_mask(body, key)
    return bytes(out)


def rgss3(files, seed=0x1234):
    """RPG Maker VX Ace: a table; its seed is in the header."""
    key = seed * 9 + 3
    table, data = bytearray(), bytearray()
    base = 12 + sum(16 + len(p) for p in files) + 4
    for n, (path, body) in enumerate(files.items()):
        name, own = path.replace("/", "\\").encode(), 0x41C64E6D * (n + 1) & 0xFFFFFFFF
        table += u32((base + len(data)) ^ key, len(body) ^ key, own ^ key, len(name) ^ key)
        table += bytes(c ^ u32(key)[i % 4] for i, c in enumerate(name))
        data += rgss_mask(body, own)
    return b"RGSSAD\0\x03" + u32(seed) + table + u32(key) + data


def zanzarah(files):
    table, data = bytearray(), bytearray()
    for path, body in files.items():
        name = ("..\\" + path.replace("/", "\\")).encode()
        table += u32(len(name)) + name + u32(len(data), len(body) + 8)
        data += u32(0x101) + body + u32(0x202)
    return u32(0, len(files)) + table + data


def lz4_literals(body):
    """A valid LZ4 block of literals with one run, so matches are used too."""
    run = body[0] if body else 0
    if body[:64] == bytes([run]) * 64:  # 1 literal, a match of 58, the rest
        out = bytes([0x1F, run]) + u16(1) + bytes([58 - 19])
        body = body[59:]
    else:
        out = b""
    n = len(body)
    out += bytes([min(n, 15) << 4])
    if n >= 15:
        out += b"\xff" * ((n - 15) // 255) + bytes([(n - 15) % 255])
    return out + body


def unityfs(files, codec, block=4096, version=6):
    """UnityFS 6, or 9 with padded blocks. Nodes are opaque; this is not a
    Unity build."""
    raw, nodes = bytearray(b"\0" * 64), [(0, 64, 4, "CAB-zero")]
    for path, body in files.items():
        nodes.append((len(raw), len(body), 4, "CAB-" + path.replace("/", "_")))
        raw += body
    props = {"dict_size": 1 << 16, "lc": 3, "lp": 0, "pb": 2, "id": lzma.FILTER_LZMA1}

    def pack(data, kind):
        if kind == 1:
            body = lzma.compress(data, lzma.FORMAT_RAW, filters=[props])
            return bytes([0x5D]) + u32(1 << 16) + body
        return lz4_literals(data) if kind in (2, 3) else data

    step = len(raw) if codec == 1 else block
    pieces = [bytes(raw[i : i + step]) for i in range(0, len(raw), step)]
    packed = [pack(p, codec) for p in pieces]
    info, at = bytes(16) + be32(len(pieces)), 0
    for a, b in zip(pieces, packed):
        info += be32(len(a), len(b)) + struct.pack(">H", codec)
        if version == 9:
            info += be64(at)
            at += len(b) + -len(b) % 32
    if version == 9:
        packed = [b + bytes(-len(b) % 32) for b in packed]
    info += be32(len(nodes))
    for offset, size, flags, name in nodes:
        info += be64(offset, size) + be32(flags) + name.encode() + b"\0"
    small = pack(info, 2)
    if version == 9:
        head = b"UnityFS\0" + be32(9) + b"5.x.x\0" + b"7000.0.0b2\0"
        start = len(head) + 20
        before = bytes(-start % 16)
        after = bytes(-(start + len(before) + len(small)) % 16)
        body = before + small + after + b"".join(packed)
        return head + be64(start + len(body)) + be32(len(small), len(info), 0x242) + body
    head = b"UnityFS\0" + be32(6) + b"5.x.x\0" + b"2018.4.0f1\0"
    total = len(head) + 20 + len(small) + sum(map(len, packed))
    return head + be64(total) + be32(len(small), len(info), 0x42) + small + b"".join(packed)


def unity_old(files, web):
    """UnityRaw and UnityWeb, header version 3 (Unity 3.5 to 4)."""
    names = list(files)
    at = 4 + sum(len(n.split("/")[1]) + 9 for n in names)
    table, data = be32(len(names)), b""
    for name in names:
        table += name.split("/")[1].encode() + b"\0" + be32(at + len(data), len(files[name]))
        data += files[name]
    raw = table + data
    if web:
        props = [{"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16, "lc": 3, "lp": 0, "pb": 2}]
        packed = b"\x5d" + u32(1 << 16) + u64(len(raw)) + lzma.compress(raw, lzma.FORMAT_RAW, filters=props)
    else:
        packed = raw
    head = (b"UnityWeb\0" if web else b"UnityRaw\0") + be32(3) + b"3.x.x\0" + b"4.7.2f1\0"
    size = len(head) + 36
    size += -size % 4
    head += be32(size + len(packed), size, 1, 1, len(packed), len(raw), size + len(packed), at, 0)
    return head.ljust(size, b"\0") + packed


class Reduce:
    """Pickles to GLOBAL and REDUCE. The reader must refuse, not call."""

    def __reduce__(self):
        return (print, ("this must never run",))


def hostile(files):
    out = {}
    good = vp(files)
    out["bad-vp-offset.vp"] = good[:8] + u32(0xFFFFFFF0) + good[12:]
    pak = bytearray(quake_pak(files))
    struct.pack_into("<I", pak, len(pak) - 4, 0x80000000)
    out["bad-pak-size.pak"] = bytes(pak)
    body = zlib.compress(pickle.dumps({"a.txt": [(34, 1, b"")], "x": Reduce()}, 2))
    out["bad-rpa-reduce.rpa"] = b"RPA-3.0 %016x %08x\n" % (34, 0) + body
    body = zlib.compress(b"\0" * (20 << 20), 9)
    out["bad-rpa-bomb.rpa"] = b"RPA-3.0 %016x %08x\n" % (34, 0) + body
    name, rest = b"CAB-bomb\0", b"\xff" * 64 + b"\0"
    block = b"\x1f\0\x01\0" + rest  # one literal, a match of about 16 KiB
    info = bytes(16) + be32(1) + be32(64, len(block)) + struct.pack(">H", 2)
    info += be32(1) + be64(0, 64) + be32(4) + name
    head = b"UnityFS\0" + be32(6) + b"5.x.x\0" + b"2018.4.0f1\0"
    total = len(head) + 20 + len(info) + len(block)
    out["bad-unityfs-lz4.bundle"] = head + be64(total) + be32(len(info), len(info), 0x40) + info + block
    return out


def build():
    files = inputs()
    out = {f"inputs/{k}": v for k, v in files.items()}
    out["sample.vp"] = vp(files)
    out["quake.pak"] = quake_pak(files)
    out["quake.wad"] = wad(b"WAD2", files)
    out["goldsrc.wad"] = wad(b"WAD3", files)
    for version, stem in ((1, "v1"), (2, "v2")):
        body, parts = vpk(files, version, 2, preload=10)
        out[f"{stem}_dir.vpk"] = body
        for n, part in enumerate(parts):
            out[f"{stem}_{n:03}.vpk"] = part
    out["single.vpk"] = vpk(files, 2, 0)[0]
    out["lonely_dir.vpk"] = vpk(files, 1, 1)[0]  # its _000 file is absent
    out["source.bsp"] = vbsp(files)
    out["source-lzma.bsp"] = vbsp(files, packed=True)
    out["goldsrc.bsp"] = goldsrc_bsp()
    out["x3.cat"], out["x3.dat"] = x3(files, "01.dat")
    out["x4.cat"], out["x4.dat"] = x4(files)
    out["masked.pck"] = egosoft_pck(files["text/readme.txt"], 0x5A)
    out["homeworld.big"] = homeworld_big(files)
    out["homeworld-lzss.big"] = homeworld_big(files, packed=True)
    out["homeworld2.big"] = sga2(files)
    out["v1.rpa"], out["v1.rpi"] = rpa(files, 1)
    out["v2.rpa"] = rpa(files, 2)[0]
    out["v3.rpa"] = rpa(files, 3)[0]
    out["v3-start.rpa"] = rpa(files, 3, 4, start=16)[0]
    out["xp.rgssad"] = rgss1(files)
    out["ace.rgss3a"] = rgss3(files)
    out["zanzarah.pak"] = zanzarah(files)
    for name, codec in (("stored", 0), ("lzma", 1), ("lz4", 2)):
        out[f"unityfs-{name}.bundle"] = unityfs(files, codec)
    out["unityfs-v9.bundle"] = unityfs(files, 3, version=9)
    out["old.unityraw"] = unity_old(files, False)
    out["old.unity3d"] = unity_old(files, True)
    out.update(hostile(files))
    return out


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("write", "check"):
        sys.exit(__doc__)
    folder, bad = Path(sys.argv[2]), 0
    for name, body in build().items():
        path = folder / name
        if sys.argv[1] == "write":
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(body)
        elif not path.is_file() or path.read_bytes() != body:
            print("differs:", name)
            bad += 1
    sys.exit(1 if bad else 0)


main()
