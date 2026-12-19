#!/usr/bin/env python3
"""Write the probe's archives and their manifests.

    python3 -I make_fixtures.py OUT          small.{zip,tar,tar.gz}
    python3 -I make_fixtures.py OUT --big    also big.{zip,tar,tar.gz}: a folder of
                                             100,000 files and a 128 MiB file at the end
    python3 -I make_fixtures.py OUT --tree   also writes the big tree as files under
                                             OUT/tree, for other archivers

Every archive gets OUT/NAME.json: what the volume must show. Standard
library only; the content is deterministic.
"""

import hashlib
import io
import json
import os
import random
import struct
import sys
import tarfile
import unicodedata
import zipfile
import zlib

MTIME = 1_766_000_000  # 2025-12-17


def png(width=64, height=64):
    rows = b"".join(b"\x00" + b"".join(bytes((x * 4 % 256, y * 4 % 256, 160)) for x in range(width))
                    for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))


def inner_zip():
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr(info("inside.txt"), b"A file in a ZIP inside the archive.\n")
    return buffer.getvalue()


def info(name, mode=0o644, directory=False):
    item = zipfile.ZipInfo(name, date_time=(2025, 12, 17, 10, 0, 0))
    item.create_system = 3
    item.external_attr = ((0o040000 if directory else 0o100000) | mode) << 16
    if directory:
        item.external_attr |= 0x10
    item.compress_type = zipfile.ZIP_DEFLATED
    return item


NFC = unicodedata.normalize("NFC", "café")
NFD = unicodedata.normalize("NFD", "café")
LONG = "L" * 200 + ".txt"
TOO_LONG = "T" * 300 + ".txt"


def small_tree():
    """(path, kind, data or link target, mode). Paths as stored."""
    return [
        ("Read Me.txt", "file", b"Upper-case name.\n", 0o644),
        ("read me.txt", "file", b"Lower-case name; differs only in case.\n", 0o644),
        ("Docs/", "dir", None, 0o755),
        ("Docs/Guide.md", "file", b"# Guide\n\nA Markdown file.\n" * 20, 0o644),
        ("Docs/Images/pattern.png", "file", png(), 0o644),
        (f"Unicode/{NFC}-nfc.txt", "file", b"Name in NFC.\n", 0o644),
        (f"Unicode/{NFD}-nfd.txt", "file", b"Name in NFD.\n", 0o644),
        ("Empty Folder/", "dir", None, 0o755),
        ("Links/inside", "link", "../Docs/Guide.md", 0o777),
        ("Links/outside", "link", "../../../etc/hosts", 0o777),
        ("Links/absolute", "link", "/etc/hosts", 0o777),
        ("../evil.txt", "file", b"Must not appear.\n", 0o644),
        ("/abs.txt", "file", b"Stored with a leading slash.\n", 0o644),
        ("Nested/inner.zip", "file", inner_zip(), 0o644),
        ("Deep/a/b/c/d/e/f/g/h/i/j/deep.txt", "file", b"Eleven levels down.\n", 0o644),
        (f"Names/{LONG}", "file", b"A 204-byte name.\n", 0o644),
        (f"Names/{TOO_LONG}", "file", b"A 304-byte name cannot be shown.\n", 0o644),
        ("bin/run.sh", "file", b"#!/bin/sh\necho from the archive\n", 0o755),
    ]


def expected(tree, zip_only=False):
    """What the volume shows for a tree, as manifest records."""
    records = []
    seen = set()
    for path, kind, data, mode in tree:
        parts = [p for p in path.split("/") if p and p != "."]
        visible = "/".join(parts)
        record = {"path": visible}
        if ".." in parts or any(len(p.encode()) > 255 for p in parts):
            record = {"path": path.lstrip("/"), "kind": "absent"}
        elif kind == "dir":
            record["kind"] = "dir"
        elif kind == "link":
            depth = len(parts) - 1
            level = depth
            leaves = data.startswith("/")
            for p in data.split("/"):
                if p == "..":
                    level -= 1
                    if level < 0:
                        leaves = True
                elif p and p != ".":
                    level += 1
            if leaves:
                # ZIP shows it as an unreadable empty file, TAR hides it.
                record["kind"] = "absent-link"
            else:
                record.update(kind="link", link=data)
        else:
            record.update(kind="file", size=len(data), sha256=hashlib.sha256(data).hexdigest())
        if record["path"] in seen:
            continue
        seen.add(record["path"])
        records.append(record)
    return records


# ZipCrypto (traditional PKWARE encryption), enough for an encrypted entry.
def zipcrypto(data, password, check_byte):
    crc_table = []
    for i in range(256):
        c = i
        for _ in range(8):
            c = (c >> 1) ^ 0xEDB88320 if c & 1 else c >> 1
        crc_table.append(c)
    keys = [0x12345678, 0x23456789, 0x34567890]

    def update(byte):
        keys[0] = crc_table[(keys[0] ^ byte) & 0xFF] ^ (keys[0] >> 8)
        keys[1] = (keys[1] + (keys[0] & 0xFF)) & 0xFFFFFFFF
        keys[1] = (keys[1] * 134775813 + 1) & 0xFFFFFFFF
        keys[2] = crc_table[(keys[2] ^ (keys[1] >> 24)) & 0xFF] ^ (keys[2] >> 8)

    for byte in password:
        update(byte)
    out = bytearray()
    header = bytes(random.Random(7).randrange(256) for _ in range(11)) + bytes([check_byte])
    for byte in header + data:
        temp = (keys[2] | 2) & 0xFFFF
        out.append(byte ^ (((temp * (temp ^ 1)) >> 8) & 0xFF))
        update(byte)
    return bytes(out)


def write_zip(path, tree, extra_zip=True):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, kind, data, mode in tree:
            if kind == "dir":
                archive.writestr(info(name, mode, directory=True), b"")
            elif kind == "link":
                item = info(name)
                item.external_attr = (0o120000 | 0o777) << 16
                item.compress_type = zipfile.ZIP_STORED
                archive.writestr(item, data.encode())
            else:
                archive.writestr(info(name, mode), data)
        if extra_zip:
            # Two members with one name: the first stays visible.
            archive.writestr(info("dup.txt"), b"First of two members named dup.txt.\n")
            import warnings
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                archive.writestr(info("dup.txt"), b"Second member, hidden.\n")
            # A legacy name, patched to code page 437 below.
            archive.writestr(info("MXnchen.txt"), b"Name in code page 437.\n")
    if not extra_zip:
        return
    raw = bytearray(open(path, "rb").read())
    raw = raw.replace(b"MXnchen.txt", b"M\x81nchen.txt")
    open(path, "wb").write(bytes(raw))
    add_encrypted(path, "secret.txt", b"Readable only with the password.\n", b"secret")


def add_encrypted(path, name, data, password):
    """Appends a ZipCrypto entry by rewriting the archive with raw headers."""
    raw = open(path, "rb").read()
    cd_offset = struct.unpack("<I", raw[raw.rfind(b"PK\x05\x06") + 16: raw.rfind(b"PK\x05\x06") + 20])[0]
    locals_part = raw[:cd_offset]
    central = raw[cd_offset: raw.rfind(b"PK\x05\x06")]
    count = struct.unpack("<H", raw[raw.rfind(b"PK\x05\x06") + 10: raw.rfind(b"PK\x05\x06") + 12])[0]
    crc = zlib.crc32(data)
    dostime, dosdate = (10 << 11), ((2025 - 1980) << 9) | (12 << 5) | 17
    payload = zipcrypto(data, password, (crc >> 24) & 0xFF)
    encoded = name.encode()
    offset = len(locals_part)
    local = struct.pack("<IHHHHHIIIHH", 0x04034B50, 20, 1, 0, dostime, dosdate, crc, len(payload), len(data),
                        len(encoded), 0) + encoded + payload
    entry = struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, (3 << 8) | 20, 20, 1, 0, dostime, dosdate, crc,
                        len(payload), len(data), len(encoded), 0, 0, 0, 0, (0o100644 << 16), offset) + encoded
    new_central = central + entry
    cd_start = offset + len(local)
    eocd = struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, count + 1, count + 1, len(new_central), cd_start, 0)
    open(path, "wb").write(locals_part + local + new_central + eocd)


def write_tar(path, tree, compress=False, extra=True):
    mode = "w:gz" if compress else "w"
    with tarfile.open(path, mode, format=tarfile.PAX_FORMAT) as archive:
        for name, kind, data, perm in tree:
            item = tarfile.TarInfo(name.rstrip("/") if kind == "dir" else name)
            item.mtime = MTIME
            item.mode = perm
            item.uname = item.gname = ""
            if kind == "dir":
                item.type = tarfile.DIRTYPE
                archive.addfile(item)
            elif kind == "link":
                item.type = tarfile.SYMTYPE
                item.linkname = data
                archive.addfile(item)
            else:
                item.size = len(data)
                archive.addfile(item, io.BytesIO(data))
        if extra:
            item = tarfile.TarInfo("Docs/Guide-hardlink.md")
            item.type = tarfile.LNKTYPE
            item.linkname = "Docs/Guide.md"
            item.mtime = MTIME
            archive.addfile(item)


def large_payload(size):
    words = [w.encode() for w in ("archive volume finder mount entry folder byte stream deflate index "
                                  "access point window member header record table quarter river stone "
                                  "lantern harbor violet copper meadow signal").split()]
    rng = random.Random(1)
    out = bytearray()
    while len(out) < size:
        out += b" ".join(rng.choice(words) for _ in range(12)) + b"\n"
    return bytes(out[:size])


def big_tree():
    tree = [("first/first.txt", "file", b"The first member.\n", 0o644), ("many/", "dir", None, 0o755)]
    for n in range(100_000):
        tree.append((f"many/file-{n:06d}.txt", "file", f"File {n} of 100,000.\n".encode() * 3, 0o644))
    tree.append(("large/large.bin", "file", large_payload(128 << 20), 0o644))
    tree.append(("zz-last/last.txt", "file", b"The last member.\n", 0o644))
    return tree


def manifest(path, records):
    visible = [r for r in records if r["kind"] not in ("absent", "absent-link")]
    with open(path, "w") as stream:
        json.dump({"entries": records, "visible_entries": len(visible) + implied_folders(visible)}, stream)


def implied_folders(records):
    paths = {r["path"] for r in records}
    folders = set()
    for path in paths:
        parts = path.split("/")
        for i in range(1, len(parts)):
            folders.add("/".join(parts[:i]))
    return len(folders - paths)


def main():
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    tree = small_tree()
    records = [dict(r, kind="absent") if r["kind"] == "absent-link" else r for r in expected(tree)]
    write_zip(os.path.join(out, "small.zip"), tree)
    extra = [
        {"path": "dup.txt", "kind": "file", "size": 36,
         "sha256": hashlib.sha256(b"First of two members named dup.txt.\n").hexdigest()},
        {"path": "M\u00fcnchen.txt", "kind": "file", "size": 23,
         "sha256": hashlib.sha256(b"Name in code page 437.\n").hexdigest()},
        {"path": "secret.txt", "kind": "encrypted"},
    ]
    manifest(os.path.join(out, "small.zip.json"), records + extra)
    guide = next(r for r in records if r["path"] == "Docs/Guide.md")
    tar_records = records + [dict(guide, path="Docs/Guide-hardlink.md")]
    for suffix, compress in (("tar", False), ("tar.gz", True)):
        write_tar(os.path.join(out, f"small.{suffix}"), tree, compress)
        manifest(os.path.join(out, f"small.{suffix}.json"), tar_records)
    if "--big" in sys.argv or "--tree" in sys.argv:
        tree = big_tree()
        records = expected(tree)
        if "--big" in sys.argv:
            write_zip(os.path.join(out, "big.zip"), tree, extra_zip=False)
            manifest(os.path.join(out, "big.zip.json"), records)
            for suffix, compress in (("tar", False), ("tar.gz", True)):
                write_tar(os.path.join(out, f"big.{suffix}"), tree, compress, extra=False)
                manifest(os.path.join(out, f"big.{suffix}.json"), records)
        if "--tree" in sys.argv:
            root = os.path.join(out, "tree")
            for name, kind, data, mode in tree:
                target = os.path.join(root, name)
                if kind == "dir":
                    os.makedirs(target, exist_ok=True)
                    continue
                os.makedirs(os.path.dirname(target), exist_ok=True)
                with open(target, "wb") as stream:
                    stream.write(data)


if __name__ == "__main__":
    main()
