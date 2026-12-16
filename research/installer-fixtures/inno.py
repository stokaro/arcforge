"""Reduce our ISCC 6.0.5 examples to resource-only PE files. No setup code survives."""
import argparse
import hashlib
import lzma
from pathlib import Path
import struct
import subprocess
import tempfile
import zlib

TAG = b"rDlPtS\xcd\xe6\xd7{\x0b*"
STANDALONE = ("stored", "zip", "solid-zip", "lzma", "solid-lzma",
              "lzma2", "solid-lzma2", "bzip")


def word(data, at):
    return struct.unpack_from("<I", data, at)[0]


def number(value):
    return struct.pack("<I", value)


def checked(data):
    return number(zlib.crc32(data)) + data


def decode(data, at):
    crc, length, compressed = struct.unpack_from("<IIB", data, at)
    if crc != zlib.crc32(data[at+4:at+9]):
        raise ValueError("header checksum")
    end = at + 9 + length
    body = bytearray()
    for pos in range(at + 9, end, 4100):
        payload = data[pos+4:min(pos + 4100, end)]
        if zlib.crc32(payload) != word(data, pos):
            raise ValueError("packet checksum")
        body += payload
    if compressed:
        body = lzma.decompress(body[:5] + b"\xff" * 8 + body[5:], lzma.FORMAT_ALONE)
    return bytes(body), end


def encode(data, compressed=True):
    if compressed:
        stream = lzma.compress(data, format=lzma.FORMAT_ALONE, filters=[
            {"id": lzma.FILTER_LZMA1, "dict_size": 2097152}])
        data = stream[:5] + stream[13:]
    body = b"".join(checked(data[p:p+4096]) for p in range(0, len(data), 4096))
    return checked(struct.pack("<IB", len(body), compressed)) + body


def words_end(data, pos, count):
    for _ in range(count):
        pos += 4 + word(data, pos)
    return pos


def file_table(raw):
    # Drop messages, language data, artwork, helper libraries and references
    # to the compiler's defaults. Preserve the file records byte for byte.
    at = words_end(raw, 0, 34)
    fields = bytearray(raw[at:at+167])
    languages, messages, *rest = struct.unpack_from("<16I", fields)
    if rest != [0]*5 + [3, 3] + [0]*7 or any(fields[102:130]):
        raise ValueError("expected three original files and no password")
    fields[:8] = bytes(8)
    pos = at + 167
    for _ in range(languages):
        pos = words_end(raw, pos, 10) + 21
    for _ in range(messages):
        pos = words_end(raw, pos, 2) + 4
    first = pos
    for _ in range(3):
        pos = words_end(raw, pos, 10) + 43
    text = ["Archive Notes", "", "Archive Notes"] + [""] * 6 + ["1.0"] + [""] * 24
    strings = b"".join(number(len(s)*2) + s.encode("utf-16le") for s in text)
    return strings + fields + raw[first:pos] + bytes(12 if fields[148] in (1, 2) else 8)


def wrapper(work):
    (work / "value").write_bytes(TAG + bytes(32))
    (work / "only.rc").write_text('LANGUAGE 9, 1\n11111 RCDATA "value"\n', encoding="ascii")
    subprocess.run(["llvm-rc", "/no-preprocess", "/FO", "only.res", "only.rc"], cwd=work, check=True)
    subprocess.run(["lld-link", "/dll", "/noentry", "/nodefaultlib", "/timestamp:0",
                    "/machine:x86", "/out:only.dll", "only.res"], cwd=work, check=True)
    return (work / "only.dll").read_bytes()


def compact(original, pe, packed=True):
    index = original.index(TAG)
    if word(original, index+40) != zlib.crc32(original[index:index+40]):
        raise ValueError("unexpected loader")
    table, data = struct.unpack_from("<II", original, index+32)
    meta, after = decode(original, table + 64)
    locations, end = decode(original, after)
    if len(locations) != 3 * 74 or end != word(original, index+20):
        raise ValueError("unexpected index size")
    headers = original[table:table+64] + encode(file_table(meta), packed) + encode(locations, packed and bool(data))
    payload = original[data:table] if data else b""
    total = len(pe) + len(payload) + len(headers)
    record = TAG + struct.pack("<7I", 1, total, total, 0, 0, len(pe) + len(payload),
                               len(pe) if data else 0)
    offset = pe.index(TAG)
    return pe[:offset] + record + number(zlib.crc32(record)) + pe[offset+44:] + payload + headers


def write(dest, name, data):
    (dest / name).write_bytes(data)
    print(name, len(data), hashlib.sha256(data).hexdigest())


def generate(source, dest):
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        pe = wrapper(Path(work))
    for name in (*STANDALONE, "external"):
        write(dest, name + ".bin", compact((source / (name + ".exe")).read_bytes(), pe))
    # Accessible table bytes for focused record and framing tests.
    write(dest, "plain-table.bin", compact((source / "stored.exe").read_bytes(), pe, False))
    write(dest, "external-1.bin", (source / "external-1.bin").read_bytes())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    generate(args.source, args.destination)
