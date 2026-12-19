#!/usr/bin/env python3
"""Write the small synthetic fixtures. Usage: python3 -I make_fixtures.py FOLDER

Every file is built from the layouts in docs/research/installers.md and the
text below. The "programs" are a header and one section of zero bytes: they
have no entry point and no code. expected.txt lists what a reader must
produce: fixture, SHA-256, size and path.
"""

import base64
import hashlib
import io
import lzma
import pathlib
import struct
import sys
import zipfile
import zlib

TEXT = "".join(f"Line {n}: the payload of a test installer.\n" for n in range(120)).encode()
NOISE = b"".join(hashlib.sha256(bytes([n])).digest() for n in range(96))
SMALL = b"small file\r\n"
DATE, TIME = (2001 - 1980) << 9 | 2 << 5 | 3, 4 << 11 | 5 << 5

p16, p32, p64 = (lambda n, f=f: struct.pack(f, n) for f in ("<H", "<I", "<Q"))
expected = []


def expect(fixture, files):
    for name, data in files.items():
        expected.append(f"{fixture}\t{hashlib.sha256(data).hexdigest()}\t{len(data)}\t{name}\n")


def program(section=b""):
    """A PE header and one section. Not runnable."""
    section = section.ljust(0x200, b"\0")
    header = bytearray(0x200)
    header[:2] = b"MZ"
    header[0x3C:0x40] = p32(0x40)
    header[0x40:0x58] = b"PE\0\0" + struct.pack("<HHIIIHH", 0x14C, 1, 0, 0, 0, 0xE0, 0x102)
    header[0x58:0x5A] = p16(0x10B)
    header[0x58 + 92:0x58 + 96] = p32(16)
    table = 0x58 + 0xE0
    header[table:table + 40] = struct.pack(
        "<8sIIIIIIHHI", b".data", len(section), 0x1000, len(section), 0x200, 0, 0, 0, 0, 0x40000040)
    return bytes(header) + section


def raw_deflate(data):
    packer = zlib.compressobj(9, zlib.DEFLATED, -15)
    return packer.compress(data) + packer.flush()


# InstallShield cabinets


def chunks(data, size=2000):
    parts = (raw_deflate(data[i:i + size]) for i in range(0, len(data), size))
    return b"".join(p16(len(part)) + part for part in parts)


def obfuscate(data):
    out = bytearray()
    for i, byte in enumerate(data):
        byte = (byte + i % 0x47) & 0xFF
        out.append((byte << 2 | byte >> 6) & 0xFF ^ 0xD5)
    return bytes(out)


def cabinet_set(major):
    """data1.hdr and two volumes. The second file starts in one volume and
    ends in the next; the last record is marked invalid."""
    version = 0x01000000 | major << 12 if major < 16 else 0x04000000 | major * 100
    encode = (lambda s: s.encode("utf-16-le") + b"\0\0") if major >= 17 else (lambda s: s.encode() + b"\0")
    word = p32 if major <= 5 else p64
    # name, directory, flags, stored bytes, content
    items = [
        ("lines.txt", 0, 4, chunks(TEXT), TEXT),
        ("noise.bin", 1, 6, obfuscate(chunks(NOISE)), NOISE),
        ("small.txt", 1, 0, SMALL, SMALL),
        ("gone.txt", 1, 8, b"", b""),
    ]
    cut = 1500
    first, rest = items[1][3][:cut], items[1][3][cut:]
    base = 0x200
    one, two = items[0][3] + first, rest + items[2][3]
    offsets = [base, base + len(items[0][3]), base + len(rest), 0]
    common = lambda offset, size: b"ISc(" + p32(version) + p32(0) + p32(offset) + p32(size)

    def volume(body, span, start, end):
        header = common(0x200, 0) + p64(base) + p32(span[0]) + p32(span[1])
        for number in start + end:
            header += word(number)
        return header.ljust(base, b"\0") + body

    volumes = [
        volume(one, (0, 1), (offsets[0], len(TEXT), len(items[0][3])), (offsets[1], len(NOISE), cut)),
        volume(two, (1, 2), (base, len(NOISE), len(rest)), (offsets[2], len(SMALL), len(SMALL))),
    ]
    if major > 5:
        # Two records for the same data: the second links to the first.
        items.append(("link.txt", 0, 4, items[0][3], TEXT))
        offsets.append(offsets[0])

    directories = ["Program_Files", "Program_Files\\data"]
    slots = len(directories) + (len(items) if major <= 5 else 0)
    size = 0x3A if major <= 5 else 0x57
    records_at = slots * 4
    strings_at = records_at + size * len(items)
    strings, where = b"", {}
    for text in directories + [item[0] for item in items] + ["Group"]:
        where[text] = strings_at + len(strings)
        strings += encode(text)
    table = b"".join(p32(where[d]) for d in directories)
    if major <= 5:
        table += b"".join(p32(records_at + size * i) for i in range(len(items)))
    for i, (name, folder, flags, stored, content) in enumerate(items):
        digest = hashlib.md5(content).digest()
        if major <= 5:
            table += struct.pack("<IIHII20xI16s", where[name], folder, flags, len(content), len(stored), offsets[i], digest)
        else:
            split = flags | (i == 1)
            table += struct.pack("<HQQQ16s16xIH12xII", split, len(content), len(stored), offsets[i], digest,
                                 where[name], folder, 0, 0)
            table += bytes([1 if name == "link.txt" else 0]) + p16(2 if i in (1, 2) and i == 2 else 1)
    table += strings
    # Two lists of 71 offsets, for file groups and components, end at 0x276.
    # One group with all files follows; other readers go by it.
    descriptor = bytearray(0x280)
    descriptor[0x3E:0x42] = p32(len(descriptor))
    descriptor += p32(where["Group"]) + p32(len(descriptor) + 12) + p32(0)
    descriptor += p32(where["Group"]) + bytes(0x48 if major <= 5 else 0x12) + p32(0) + p32(len(items) - 1)
    descriptor[0x0C:0x10] = p32(len(descriptor))
    descriptor[0x14:0x1C] = p32(len(table)) * 2
    descriptor[0x1C:0x20] = p32(len(directories))
    descriptor[0x28:0x2C] = p32(len(items))
    descriptor[0x2C:0x30] = p32(records_at)
    header = common(0x200, len(descriptor) + len(table)).ljust(0x200, b"\0") + descriptor + table
    files = {"Program_Files/lines.txt": TEXT, "Program_Files/data/noise.bin": NOISE, "Program_Files/data/small.txt": SMALL}
    if major > 5:
        files["Program_Files/link.txt"] = TEXT
    return {"data1.hdr": header, "data1.cab": volumes[0], "data2.cab": volumes[1]}, files


# InstallShield programs


def code(name, data, block):
    key = [a ^ b for a, b in zip(name.encode(), b"\x13\x35\x86\x07" * 99)]
    out = bytearray()
    for i, byte in enumerate(data):
        byte = ~byte & 0xFF ^ key[i % block % len(key)]
        out.append((byte << 4 | byte >> 4) & 0xFF)
    return bytes(out)


def setup_stream(files, wide):
    out = (b"ISSetupStream\0" if wide else b"InstallShield\0") + p16(len(files)) + p32(4 if wide else 0)
    out = out.ljust(46, b"\0")
    for number, (name, data) in enumerate(files.items()):
        packed = number == 0
        flags = (6 if wide else 2) if number != 2 else 0
        data = zlib.compress(data, 9) if packed else data
        if flags:
            data = code(name, data, 1024 if flags & 4 else len(data))
        if wide:
            text = name.encode("utf-16-le")
            out += struct.pack("<IIHI8xH24x", len(text), flags, 0, len(data), packed) + text
        else:
            out += (name.encode().ljust(260, b"\0") + struct.pack("<III8xH", flags, 0, len(data), packed)).ljust(312, b"\0")
        out += data
    return program() + out


def coded_list(groups):
    """The names are coded in a way that is not known, so any bytes will do.
    A zero ends a group."""
    out = b""
    for files in groups:
        out += b"".join(p32(60) + NOISE[:60] + p32(0x72952677) + p32(len(data)) + data for data in files) + p32(0)
    return program() + out[:-4]


def plain_list(files):
    out = b""
    for name, data in files.items():
        out += name.encode() + b"\0" + b"Disk1\\" + name.encode() + b"\0" + b"9.0.0.333\0" + str(len(data)).encode() + b"\0" + data
    return program() + out


def microsoft_cabinet(name, data):
    """One file in one stored block."""
    block = struct.pack("<IHH", 0, len(data), len(data)) + data
    entry = struct.pack("<IIHHHH", len(data), 0, 0, DATE, TIME, 0x20) + name.encode() + b"\0"
    start = 36 + 8 + len(entry)
    header = struct.pack("<4sIIIIIBBHHHHH", b"MSCF", 0, start + len(block), 0, 44, 0, 3, 1, 1, 1, 0, 1, 0)
    return header + struct.pack("<IHH", start, 1, 0) + entry + block


# Install4j


def zip_of(files, folder=None):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
        if folder:
            info = zipfile.ZipInfo(folder + "\\/", (2001, 2, 3, 4, 5, 0))
            archive.writestr(info, b"")
        for name, data in files.items():
            info = zipfile.ZipInfo(name, (2001, 2, 3, 4, 5, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)
    return out.getvalue()


def data_files(files):
    head = struct.pack(">II", 0xE8E413D5, len(files))
    for name, data in files.items():
        head += struct.pack(">H", len(name)) + name.encode() + struct.pack(">Q", len(data))
    return head + b"".join(files.values())


def alone(data):
    return lzma.compress(data, lzma.FORMAT_ALONE, filters=[{"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16}])


def install4j(files):
    media = data_files({
        "0.dat": zip_of({"bin/lines.txt": TEXT}, "bin"),
        "1.dat": alone(zip_of({"noise.bin": NOISE})),
    })
    launcher = {"i4jparams.conf": b"<config/>\n", "stats.properties": b"size=1\n"}
    names = ";".join(launcher).encode()
    body = p32(2) + p32(1000) + p32(1) + b"x" + p32(2003) + p32(len(names)) + names
    text = "title".encode("utf-16-le")
    body += p32(1) + p32(1) + p32(len(text)) + text + p32(0)
    for data in launcher.values():
        body += p64(len(data)) + bytes(b ^ 0x88 for b in data)
    body += media
    windows = program() + p32(0xE8E413D5) + p32(1) + p32(zlib.crc32(body)) + p64(len(body)) + body + bytes(20)
    runtime = b"\x1f\x8b" + NOISE[:200]
    script = "#!/bin/sh\n# not a launcher: the two lengths are all a reader needs\ntail -c {} \"$0\"\n: -Dexe4j.totalDataLength={}\nexit 1\n"
    unix = script.format(len(runtime), len(media) + len(runtime)).encode() + media + runtime
    common = {"0.dat/bin/lines.txt": TEXT, "1.dat/noise.bin": NOISE}
    files["install4j/media.exe"] = windows
    expect("install4j/media.exe", {**{f"launcher/{n}": d for n, d in launcher.items()}, **common})
    files["install4j/media.sh"] = unix
    expect("install4j/media.sh", {**common, "launcher/sfx_archive.tar.gz": runtime})


# Wise


def wise():
    stub = program()
    fixed = {"WISE0001.DLL": NOISE[:300], "FILE0009.DAT": b"dialog\n"}
    installed = {"%MAINDIR%\\lines.txt": TEXT, "%MAINDIR%\\data\\noise.bin": NOISE, "%SYS32%\\small.txt": SMALL}

    def local(name, data):
        packed = raw_deflate(data)
        fields = struct.pack("<HHHHHIIIH", 20, 0, 8, TIME, DATE, zlib.crc32(data), len(packed), len(data), len(name))
        return b"PK\3\4" + fields + p16(0) + name.encode() + packed, fields

    position, script = 0, b"\x00\x00WISE"
    entries = []
    for number, (path, data) in enumerate(installed.items()):
        entry, fields = local(f"FILE{number:04}", data)
        entries.append((f"FILE{number:04}", entry, fields))
        script += b"\0\0" + p32(position) + p32(position + len(entry)) + p16(DATE) + p16(TIME) + p32(len(data))
        script += bytes(20) + p32(0) + path.encode() + b"\0"
        position += len(entry)
    front = [(name, *local(name, data)) for name, data in {"SCRIPT.BIN": script, **fixed}.items()]
    lengths = [len(entry) for _, entry, _ in front]
    header_size = 25 + 4 * 6
    payload = b"".join(entry for _, entry, _ in front + entries)
    start = len(stub) + header_size
    central, offset = b"", start
    for name, entry, fields in front + entries:
        central += b"PK\1\2" + p16(20) + fields + bytes(12) + p32(offset) + name.encode()
        offset += len(entry)
    count = len(front) + len(entries)
    end = b"PK\5\6" + struct.pack("<HHHHIIH", 0, 0, count, count, len(central), offset, 0)
    whole = start + len(payload) + len(central) + len(end)
    header = bytes(25) + p32(len(script)) + b"".join(map(p32, lengths)) + p32(len(fixed["FILE0009.DAT"])) + p32(whole)
    files = {path.replace("%", "").replace("\\", "/"): data for path, data in installed.items()}
    offset = start
    for (name, entry, _), data in zip(front, [script, *fixed.values()]):
        files[f"installer/{offset:08x}-{name}"] = data
        offset += len(entry)
    files["installer/script.bin"] = script
    return stub + header + payload + central + end, files


# Setup Factory 9


def setup_factory():
    runtime = program(b"runtime")
    coded = bytes(b ^ 7 for b in runtime[:2000]) + runtime[2000:]

    def lzma2(data):
        raw = lzma.compress(data, lzma.FORMAT_RAW, filters=[{"id": lzma.FILTER_LZMA2, "dict_size": 1 << 16}])
        return bytes([8]) + p64(len(data)) + raw

    text = lambda s: bytes([len(s)]) + s.encode()
    installed = [
        ("lines.txt", "%AppFolder%", TEXT, lzma2(TEXT), 0),
        ("noise.bin", "%AppFolder%\\data", NOISE, alone(NOISE), 0),
        ("small.txt", "%AppFolder%\\data", SMALL, SMALL, 1),
    ]
    table = b"settings" + p16(len(installed)) + b"\xff\xff\x01\0\x0e\0CSetupFileData"
    for number, (name, folder, data, packed, stored) in enumerate(installed):
        table += b"\1\0\0\0\0" if number == 0 else b"\4\x80\1\0\0\0\0"
        for field in ("C:\\build\\" + name, name, "C:\\build", ".txt", "", ""):
            table += text(field)
        table += p16(0) + p64(len(data)) + b"\x20" + (p32(0x8000000A) + p64(0)) * 3 + bytes(25)
        table += text(folder) + bytes(98) + p64(len(packed)) + p32(zlib.crc32(data)) + bytes([stored])
    out = b"".join(bytes([0xE0 + n, 0xE0 + n]) for n in range(8)) + bytes(10) + p64(len(coded)) + coded
    support = {"irsetup.dat": table, "license.txt": SMALL}
    out += p32(len(support))
    for name, data in support.items():
        packed = lzma2(data)
        out += name.encode().ljust(264, b"\0") + p64(len(packed)) + p32(zlib.crc32(data)) + p32(0) + packed
    out += b"".join(item[3] for item in installed)
    files = {"installer/irsetup.exe": runtime}
    files.update({f"installer/{name}": data for name, data in support.items()})
    files.update({f"{folder}/{name}".replace("%", "").replace("\\", "/"): data for name, folder, data, _, _ in installed})
    return program() + out, files


# CreateInstall


# TEXT packed by the LZGE encoder of gentee/c-gentee f231d698 (MIT), level 8.
# README.md says how that program was built.
TEXT_LZGE = base64.b64decode(
    "SaiqEjoAAABUhULfrQukjbbZZKfkjwgS5HCDvwz+J+/pcNEWTaG0LIkZ/DPP7yYDv8/Tjbl3bdfL7vXf459N/Dbp47b/nx79dv3f"
    "Xfnz49u3s/+sFcLASBKEwThQFIVqaZVLLVWy1UctVXLVTy1V8tVArVUK1UiuVcq5VyrlXKuVcq5VysFYKwVgrBWCsFYKwVgpCkKQ"
    "pCkKQpCkKQpClKUpSlKUpSlKUpSlKYpimKYpimKYpimKYpynKcpynKcpynKcpyoKgqCoKgqCoKgqCoKkqSpKkqSpKkqSpKkq3Kqx"
    "f01RLNVSzVMs1XLNUKzVSs1SrNVqzTGtDHD5bXZw1xcNdXDXNw13cNcPDXTw1C8A"
)


def gea():
    files = {"setup/lines.txt": TEXT, "setup/data/noise.bin": NOISE, "setup/data/small.txt": SMALL}
    table, body = b"", b""
    previous = None
    for path, data in files.items():
        folder, name = path.rsplit("/", 1)
        packed = b"\0" + p64(len(data)) + data
        if data is TEXT:
            packed = b"\x11" + p64(len(TEXT_LZGE)) + TEXT_LZGE
        table += p16(0x10 if folder != previous else 0) + p64(0) + p64(len(data)) + p64(len(packed))
        table += p32(~zlib.crc32(data) & 0xFFFFFFFF) + name.encode() + b"\0"
        if folder != previous:
            table += folder.replace("/", "\\").encode() + b"\0"
        previous = folder
        body += packed
    moved = 64
    body = body[-moved:] + body[:-moved]
    parts = [b"launcher dll", b"bytecode"]
    base = 0x400 + sum(map(len, parts))
    header = 73 + 1 + len(table)
    whole = base + header + len(body)
    archive = b"GEA\0" + p16(0) + p32(1) + p16(2) + p64(0) + p32(0) + p16(1) + p32(header) + p64(len(body))
    archive += p32(len(table)) + p64(whole) + bytes(16) + p32(moved) + bytes([1, 1, 0])
    archive = (archive + b"\0" + table).ljust(header, b"\0") + body
    sizes = [len(part) for part in parts] + [len(archive)]
    record = b"Gentee Launcher\0" + p32(0x400) + p32(whole) + bytes([0, len(sizes)])
    record = record.ljust(45, b"\0") + p32(0x220) + b"".join(p64(size) for size in sizes + [0] * (8 - len(sizes)))
    out = program(bytes(0x20) + record) + b"".join(parts) + archive
    assert len(out) == whole, (len(out), whole)
    return out, files


def main(root):
    files = {}
    for major in (5, 7, 17):
        parts, content = cabinet_set(major)
        for name, data in parts.items():
            files[f"is-cab/v{major}/{name}"] = data
        expect(f"is-cab/v{major}/data1.hdr", content)
    content = {"setup.ini": TEXT, "noise.bin": NOISE, "plain.txt": SMALL}
    for name, data in (("ISSetupStream.exe", setup_stream(content, True)), ("InstallShield.exe", setup_stream(content, False))):
        files[f"is-exe/{name}"] = data
        expect(f"is-exe/{name}", content)
    files["is-exe/list.exe"] = plain_list(content)
    expect("is-exe/list.exe", {f"Disk1/{name}": data for name, data in content.items()})
    files["is-exe/coded-list.exe"] = coded_list([[TEXT, SMALL], [NOISE]])
    expect("is-exe/coded-list.exe", {"member-1": TEXT, "member-2": SMALL, "member-3": NOISE})
    cabinet = microsoft_cabinet("lines.txt", TEXT)
    files["is-exe/PackageForTheWeb.exe"] = program() + p32(40) + NOISE[:40] + cabinet
    expect("is-exe/PackageForTheWeb.exe", {"package.cab": cabinet})
    install4j(files)
    for name, (data, content) in (
        ("wise/zip-form.exe", wise()),
        ("setup-factory/v9.exe", setup_factory()),
        ("createinstall/gea2.exe", gea()),
    ):
        files[name] = data
        expect(name, content)
    files["expected.txt"] = "".join(expected).encode()
    for name, data in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


if __name__ == "__main__":
    main(pathlib.Path(sys.argv[1]))
