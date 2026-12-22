#!/usr/bin/env python3
"""Write the synthetic fixtures and the hostile inputs for this study.

    python3 -I generate.py fixtures OUT_DIR SAMPLE_PDB
    python3 -I generate.py hostile OUT_DIR

Needs Python 3.14 or later (compression.zstd). Nothing here is copied from a
real document: every payload is written below.
"""

import base64
import hashlib
import lzma
import struct
import sys
import zlib
from compression import zstd
from pathlib import Path

TINY_JPEG = base64.b64decode(
    "/9j/4AAQSkZJRgABAgAAAQABAAD/2wBDAAgSEhUSFRgYGBgYGB0bHR4eHh0dHR0eHh4gICAmJiYgICAeHiAgJCQmJikqKScnJicqKi0tLTY2"
    "MzM/P0FNTV3/xABwAAEBAAAAAAAAAAAAAAAAAAAFBgEBAQEAAAAAAAAAAAAAAAAABgMAEAACAQMFAAMBAQAAAAAAAAACAQMREgQhAAUxIhNh"
    "UUEUEQACAQIGAgEFAQEAAAAAAAABAgMRBBMxEiEABUEiUZJhgSQUQrH/wAARCAAQABADARIAAhIAAxIA/9oADAMBAAIRAxEAPwCZ+KTA4+Eh"
    "NicgKRkBNaHaQpPRryWv3XVrdDKMOXgwL/RGFkccbdRdLBEav0qVt62p6+ytpm1SxJKT4kAZfpNV/wAjeleHLDtJo58FbOST7gtl80EZ235o"
    "5TOt2rhf01hWE03XHbVIa/LUC18KKDM1hdK3Xf1Yatci6wyGUEBRCaEimvUKsAcqEjiublricgJIwEY0Q3gICqi7UVqVvqhNrVK7vYnKRz8h"
    "NJEoZBp00JHXr+UX5sX193cTCks0ktc9bFztXy1SPxxJadZBDDiR3sUxGaqF2zzpI3/PHLQwpM9676mNrgYHs2mPFFJNK10+3nblOsljlN2s"
    "rpbvc4Po7AMmEK5MVLVG+Qpz/9k="
)
NOTES = b"Plain attachment.\nSecond line.\n"
CSV = "name,value\ncaf\u00e9,1\n".encode() * 40
XML = b"<?xml version='1.0'?><invoice><total>12.50</total></invoice>\n"
PINNED = bytes((i * 7) & 0xFF for i in range(1024))
RGB = bytes((x * 30, y * 30, (x ^ y) * 30)[c] for y in range(8) for x in range(8) for c in range(3))
XMP = (
    b'<?xpacket begin="\xef\xbb\xbf" id="W5M0MpCehiHzreSzNTczkc9d"?>\n'
    b'<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
    b'<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title><rdf:Alt>'
    b'<rdf:li xml:lang="x-default">Synthetic sample</rdf:li></rdf:Alt></dc:title></rdf:Description>'
    b'</rdf:RDF></x:xmpmeta>\n<?xpacket end="w"?>\n'
)


# PDF


def png_up(data, row):
    """Apply PNG filter 2 (Up) to each row, as /Predictor 12 and above allow."""
    out, above = bytearray(), bytes(row)
    for at in range(0, len(data), row):
        line = data[at : at + row]
        out.append(2)
        out += bytes((a - b) & 0xFF for a, b in zip(line, above))
        above = line
    return bytes(out)


def stream(dictionary, data):
    return b"<< %s /Length %d >>\nstream\n%s\nendstream" % (dictionary, len(data), data)


def embedded(data, checksum=None, filters=b"", stored=None):
    stored = data if stored is None else stored
    digest = hashlib.md5(data).hexdigest() if checksum is None else checksum
    return stream(
        b"/Type /EmbeddedFile /Params << /Size %d /CheckSum <%s> >> %s" % (len(data), digest.encode(), filters), stored
    )


def pdf(objects, trailer=b"", root=1):
    """Write {number: body} as a PDF 1.7 file with a classic cross-reference table."""
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, objects[number])
    table = len(out)
    size = max(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for number in range(1, size):
        at = offsets.get(number)
        out += b"0000000000 00000 f \n" if at is None else b"%010d 00000 n \n" % at
    out += b"trailer\n<< /Size %d /Root %d 0 R %s >>\nstartxref\n%d\n%%%%EOF\n" % (size, root, trailer, table)
    return bytes(out)


KEPT_LINES = b"Keep\nendstream\nendobj\nthese lines.\n"


def stored_files():
    """Two named, unfiltered attachments and an unreachable embedded stream.

    The second one stores its length and parameters in separate objects.
    """
    return pdf({
        1: b"<< /Type /Catalog /Pages 2 0 R /Names 3 0 R >>",
        2: b"<< /Type /Pages /Kids [11 0 R] /Count 1 >>",
        3: b"<< /EmbeddedFiles 4 0 R >>",
        4: b"<< /Kids [5 0 R 6 0 R] >>",
        5: b"<< /Limits [(a) (a)] /Names [(a) 7 0 R] >>",
        6: b"<< /Limits [(b) (b)] /Names [(b) 8 0 R] >>",
        7: b"<< /Type /Filespec /F (part.bin) /EF << /F 9 0 R >> >>",
        8: b"<< /Type /Filespec /F (readme.txt) /EF << /F 10 0 R >> >>",
        9: stream(b"/Type /EmbeddedFile /Params << /Size 5 >>", b"\x00\xff\x10\x0a\x01"),
        10: b"<< /Type /EmbeddedFile /Params 14 0 R /Length 13 0 R >>\nstream\n%s\nendstream" % KEPT_LINES,
        11: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> >>",
        12: stream(b"/Type /EmbeddedFile", b"Not listed\n"),
        13: b"%d" % len(KEPT_LINES),
        14: b"<< /Size 13 0 R >>",
    })


def attachments():
    flate = b"/Filter /FlateDecode"
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 3 0 R /JavaScript 4 0 R >>"
        b" /OpenAction 20 0 R /Metadata 30 0 R /AF [12 0 R] >>",
        2: b"<< /Type /Pages /Kids [5 0 R] /Count 1 >>",
        3: b"<< /Kids [6 0 R 7 0 R] >>",
        4: b"<< /Names [(init) 22 0 R] >>",
        5: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [50 0 R 51 0 R 52 0 R]"
        b" /AA << /O << /S /Launch /F (never-started.exe) >> >>"
        b" /Resources << /XObject << /Jpeg 60 0 R /Flat 61 0 R >> >> /Contents 8 0 R >>",
        6: b"<< /Limits [(a-notes) (a-notes)] /Names [(a-notes) 10 0 R] >>",
        7: b"<< /Limits [(b-data) (e-external)] /Names [(b-data) 11 0 R (c-escape) 13 0 R"
        b" (d-damaged) 17 0 R (e-external) 16 0 R] >>",
        8: stream(b"", b"q 64 0 0 64 20 20 cm /Jpeg Do Q q 64 0 0 64 100 20 cm /Flat Do Q"),
        10: b"<< /Type /Filespec /F (notes.txt) /UF (notes.txt) /Desc (A plain note) /EF << /F 40 0 R /UF 40 0 R >> >>",
        11: b"<< /Type /Filespec /F (donnees.csv) /UF <%s> /AFRelationship /Data /EF << /F 41 0 R >> >>"
        % ("\ufeffdonn\u00e9es.csv".encode("utf-16-be").hex().encode()),
        12: b"<< /Type /Filespec /UF (invoice.xml) /F (invoice.xml) /AFRelationship /Alternative /EF << /F 42 0 R >> >>",
        13: b"<< /Type /Filespec /F (../../escape.txt) /EF << /F 43 0 R >> >>",
        14: b"<< /Type /Filespec /F (pinned.bin) /EF << /F 44 0 R >> >>",
        15: b"<< /Type /Filespec /F (notes copy.txt) /EF << /F 40 0 R >> >>",
        16: b"<< /Type /Filespec /FS /URL /F (https://example.invalid/never-fetched.txt) >>",
        17: b"<< /Type /Filespec /F (damaged.txt) /EF << /F 47 0 R >> >>",
        20: rb"<< /S /JavaScript /JS (app.alert\('open action, never run'\);) /Next 21 0 R >>",
        21: b"<< /S /JavaScript /JS 45 0 R /Next 20 0 R >>",
        22: b"<< /S /JavaScript /JS 46 0 R >>",
        30: stream(b"/Type /Metadata /Subtype /XML", XMP),
        31: b"<< /Title (Synthetic sample) /Author (Nobody) /Producer (generate.py) /CreationDate (D:20260101000000Z) >>",
        40: embedded(NOTES),
        41: embedded(CSV, filters=flate, stored=zlib.compress(CSV, 9)),
        42: embedded(XML, filters=b"/Subtype /text#2Fxml " + flate, stored=zlib.compress(XML, 9)),
        43: embedded(b"escape attempt\n"),
        44: embedded(
            PINNED,
            filters=flate + b" /DecodeParms << /Predictor 12 /Columns 32 >>",
            stored=zlib.compress(png_up(PINNED, 32), 9),
        ),
        45: stream(b"", b"var chained = 'never run';\n"),
        46: stream(flate, zlib.compress(b"function init() { return 'never run'; }\n", 9)),
        47: embedded(b"changed after the checksum\n", checksum="00" * 16),
        50: b"<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 10 10] /FS 14 0 R /Contents (pinned) >>",
        51: b"<< /Type /Annot /Subtype /FileAttachment /Rect [20 0 30 10] /FS 15 0 R >>",
        52: b"<< /Type /Annot /Subtype /Link /Rect [40 0 50 10] /A << /S /URI /URI (https://example.invalid/link) >> >>",
        60: stream(
            b"/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceRGB /BitsPerComponent 8"
            b" /Filter /DCTDecode",
            TINY_JPEG,
        ),
        61: stream(
            b"/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8"
            b" /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors 3 /BitsPerComponent 8 /Columns 8 >>",
            zlib.compress(png_up(RGB, 24), 9),
        ),
        62: b"<< /Length 0 /F (https://example.invalid/stream-data.bin) >>\nstream\n\nendstream",
    }
    return pdf(objects, b"/Info 31 0 R")


def rc4(key, data):
    state, j = list(range(256)), 0
    for i in range(256):
        j = (j + state[i] + key[i % len(key)]) & 0xFF
        state[i], state[j] = state[j], state[i]
    out, i, j = bytearray(), 0, 0
    for byte in data:
        i = (i + 1) & 0xFF
        j = (j + state[i]) & 0xFF
        state[i], state[j] = state[j], state[i]
        out.append(byte ^ state[(state[i] + state[j]) & 0xFF])
    return bytes(out)


def attachments_only_encryption(password=b"open-me"):
    """Only the embedded files are encrypted (V 4, R 4, RC4): one through /EFF alone, one by its own /Crypt filter."""
    pad = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")
    file_id = hashlib.md5(b"arcforge research").digest()
    permissions = struct.pack("<i", -4)
    padded = (password + pad)[:32]

    def strengthen(digest):
        for _ in range(50):
            digest = hashlib.md5(digest).digest()
        return digest

    def twenty(key, data, steps):
        for i in steps:
            data = rc4(bytes(b ^ i for b in key), data)
        return data

    owner = twenty(strengthen(hashlib.md5(padded).digest()), padded, range(20))
    key = strengthen(hashlib.md5(padded + owner + permissions + file_id).digest())
    user = twenty(key, hashlib.md5(pad + file_id).digest(), range(20)) + bytes(16)

    def object_key(number):
        return hashlib.md5(key + struct.pack("<I", number)[:3] + b"\0\0").digest()

    secret, named = b"Encrypted attachment.\n", b"Names its own crypt filter.\n"
    crypt = b"/Filter /Crypt /DecodeParms << /Type /CryptFilterDecodeParms /Name /StdCF >>"
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(named) 7 0 R (secret) 4 0 R] >> >> >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
        4: b"<< /Type /Filespec /F (secret.txt) /EF << /F 5 0 R >> >>",
        5: embedded(secret, stored=rc4(object_key(5), secret)),
        7: b"<< /Type /Filespec /F (named.txt) /EF << /F 8 0 R >> >>",
        8: embedded(named, filters=crypt, stored=rc4(object_key(8), named)),
        6: b"<< /Filter /Standard /V 4 /R 4 /Length 128 /P -4 /O <%s> /U <%s>"
        b" /CF << /StdCF << /CFM /V2 /AuthEvent /EFOpen /Length 16 >> >>"
        b" /StmF /Identity /StrF /Identity /EFF /StdCF >>" % (owner.hex().encode(), user.hex().encode()),
    }
    ident = file_id.hex().encode()
    return pdf(objects, b"/Encrypt 6 0 R /ID [<%s> <%s>]" % (ident, ident))


def one_attachment(spec, others, names=b"<< /Names [(x) 4 0 R] >>"):
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 9 0 R >> >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
        4: b"<< /Type /Filespec /F (x.bin) /EF << /F %s >> >>" % spec,
        9: names,
    }
    objects.update(others)
    return pdf(objects)


def zeros(size):
    """A zlib stream of `size` zero bytes."""
    packer, out, block = zlib.compressobj(9), bytearray(), bytes(1 << 20)
    for _ in range(size >> 20):
        out += packer.compress(block)
    return bytes(out + packer.flush())


def object_streams(count, each=64 << 20):
    """`count` object streams of one small object and padding, listed by a cross-reference stream."""
    small = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
    }
    out, entries = bytearray(b"%PDF-1.7\n"), {0: (0, 0, 65535)}

    def add(number, body):
        entries[number] = (1, len(out), 0)
        out.extend(b"%d 0 obj\n%s\nendobj\n" % (number, body))

    for number, body in small.items():
        add(number, body)
    for index in range(count):
        inner, holder = 10 + index, 10 + count + index
        head = b"%d 0 " % inner
        packer = zlib.compressobj(9)
        data = packer.compress(head + b"<< /Inner true >>")
        for _ in range(each >> 20):
            data += packer.compress(b" " * (1 << 20))
        data += packer.flush()
        add(holder, stream(b"/Type /ObjStm /N 1 /First %d /Filter /FlateDecode" % len(head), data))
        entries[inner] = (2, holder, 0)
    table, size = 10 + 2 * count, 11 + 2 * count
    entries[table] = (1, len(out), 0)
    rows = b"".join(struct.pack(">BIH", *entries.get(n, (0, 0, 0))) for n in range(size))
    at = len(out)
    add(table, stream(b"/Type /XRef /W [1 4 2] /Size %d /Root 1 0 R" % size, rows))
    return bytes(out + b"startxref\n%d\n%%%%EOF\n" % at)


def hostile_pdfs():
    good = embedded(NOTES)
    flate = b"/Type /EmbeddedFile /Filter /FlateDecode"
    bomb = zeros(1 << 30)
    yield "cyclic-names.pdf", one_attachment(
        b"5 0 R",
        {5: good, 10: b"<< /Kids [11 0 R 11 0 R] >>", 11: b"<< /Kids [10 0 R 9 0 R 10 0 R] /Names [(x) 4 0 R] >>"},
        b"<< /Kids [10 0 R 11 0 R] >>",
    )
    levels = {20 + i: b"<< /Kids [%d 0 R %d 0 R] >>" % (21 + i, 21 + i) for i in range(40)}
    yield "doubling-names.pdf", one_attachment(
        b"5 0 R", {5: good, **levels, 60: b"<< /Names [(x) 4 0 R] >>"}, b"<< /Kids [20 0 R 20 0 R] >>"
    )
    chain = {20 + i: b"<< /Kids [%d 0 R] >>" % (21 + i) for i in range(100_000)}
    yield "deep-names.pdf", one_attachment(
        b"5 0 R", {5: good, **chain, 100_020: b"<< /Names [(x) 4 0 R] >>"}, b"<< /Kids [20 0 R] >>"
    )
    yield "cyclic-reference.pdf", one_attachment(b"5 0 R", {5: b"6 0 R", 6: b"5 0 R"})
    body = b"<< /Type /EmbeddedFile /Length %s >>\nstream\nshort\nendstream"
    yield "huge-length.pdf", one_attachment(b"5 0 R", {5: body % b"4294967295"})
    yield "overflow-length.pdf", one_attachment(b"5 0 R", {5: body % b"99999999999999999999"})
    yield "cyclic-length.pdf", one_attachment(b"5 0 R", {5: body % b"5 0 R"})
    yield "deep-array.pdf", one_attachment(b"5 0 R", {5: good, 6: b"[" * 200_000 + b"]" * 200_000})
    yield "flate-1gib.pdf", one_attachment(b"5 0 R", {5: stream(flate, bomb)})
    yield "flate-twice.pdf", one_attachment(
        b"5 0 R",
        {5: stream(b"/Type /EmbeddedFile /Filter [/FlateDecode /FlateDecode]", zlib.compress(bomb, 9))},
    )
    yield "object-stream-1gib.pdf", one_attachment(
        b"5 0 R", {5: good, 6: stream(b"/Type /ObjStm /N 1 /First 5 /Filter /FlateDecode", bomb)}
    )
    yield "object-streams-24.pdf", object_streams(24)
    many = {100 + i: b"<< /Type /Filespec /F (f%d) /EF << /F 5 0 R >> >>" % i for i in range(200_000)}
    yield "many-specs.pdf", one_attachment(b"5 0 R", {5: good, **many})
    yield "truncated.pdf", attachments()[:3000]


# PDB containers


def msf7_streams(data):
    page, _fpm, _pages, size, _zero, root = struct.unpack_from("<6I", data, 32)

    def gather(numbers, length):
        return b"".join(data[n * page : (n + 1) * page] for n in numbers)[:length]

    count = -(-size // page)
    directory = gather(struct.unpack_from(f"<{count}I", data, root * page), size)
    (total,) = struct.unpack_from("<I", directory)
    sizes = struct.unpack_from(f"<{total}I", directory, 4)
    at, streams = 4 + 4 * total, []
    for length in sizes:
        pages = 0 if length == 0xFFFFFFFF else -(-length // page)
        streams.append(
            None if length == 0xFFFFFFFF else gather(struct.unpack_from(f"<{pages}I", directory, at), length)
        )
        at += 4 * pages
    return streams


def msf2(streams, page=1024):
    """The container of PDB 2.00: 16-bit page numbers, and the directory's pages listed in page 0."""
    out = [bytes(page), b"\xff" * page]
    sizes, numbers = b"", b""
    for data in streams:
        sizes += struct.pack("<II", 0xFFFFFFFF if data is None else len(data), 0)
        for at in range(0, len(data or b""), page):
            numbers += struct.pack("<H", len(out))
            out.append(data[at : at + page].ljust(page, b"\0"))
    directory = struct.pack("<HH", len(streams), 0) + sizes + numbers
    places = b""
    for at in range(0, len(directory), page):
        places += struct.pack("<H", len(out))
        out.append(directory[at : at + page].ljust(page, b"\0"))
    header = b"Microsoft C/C++ program database 2.00\r\n\x1aJG\0\0"
    header += struct.pack("<IHHII", page, 1, len(out), len(directory), 0) + places
    out[0] = header.ljust(page, b"\0")
    return b"".join(out)


def msfz(streams, span=False):
    """MSFZ version 0. With `span`, a fragment runs on into the next chunk, which the specification allows."""
    body = bytearray(80)
    chunks, directory, pending = [], b"", b""
    limit = 2000
    for number, data in enumerate(streams):
        if data is None:
            directory += struct.pack("<I", 0xFFFFFFFF)
            continue
        if number == 1:
            directory += struct.pack("<IQI", len(data), len(body), 0)
            body += data
            continue
        if data:
            if not span and len(pending) + len(data) > limit:
                chunks.append(pending)
                pending = b""
            location = 1 << 63 | len(chunks) << 32 | len(pending)
            directory += struct.pack("<IQ", len(data), location)
            pending += data
            while span and len(pending) > limit:
                chunks.append(pending[:limit])
                pending = pending[limit:]
        directory += bytes(4)
    chunks.append(pending)
    table = b""
    for chunk in chunks:
        packed = zstd.compress(chunk, 19)
        table += struct.pack("<QIII", len(body), 1, len(packed), len(chunk))
        body += packed
    packed = zstd.compress(directory, 19)
    places = (len(body), len(body) + len(packed))
    body += packed + table
    header = b"Microsoft MSFZ Container\r\n\x1aALD\0\0" + struct.pack(
        "<QQQIIIIII", 0, *places, len(streams), 1, len(packed), len(directory), len(chunks), len(table)
    )
    body[:80] = header
    return bytes(body)


def hostile_pdbs():
    big = b"Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0"
    yield "huge-directory.pdb", (big + struct.pack("<6I", 4096, 1, 0xFFFFFFFF, 0xFFFFFFFC, 0, 3)).ljust(20480, b"\0")
    loop = struct.pack("<IIII", 2, 0, 0xFFFFFFF0, 3)
    yield "stream-beyond-directory.pdb", b"".join(
        part.ljust(4096, b"\0")
        for part in (big + struct.pack("<6I", 4096, 1, 5, len(loop), 0, 3), b"", b"", struct.pack("<I", 4), loop)
    )
    shared = struct.pack("<4I", 3, 0, 4 * 4096, 4 * 4096) + struct.pack("<I", 4) * 8
    yield "aliased-pages.pdb", b"".join(
        part.ljust(4096, b"\0")
        for part in (big + struct.pack("<6I", 4096, 1, 5, len(shared), 0, 3), b"", b"", struct.pack("<I", 4), shared)
    )
    head = b"Microsoft MSFZ Container\r\n\x1aALD\0\0"
    yield "huge-directory.pdz", (head + struct.pack("<QQQIIIIII", 0, 80, 80, 1, 0, 0xFFFFFFFF, 0xFFFFFFFF, 0, 0)).ljust(
        4096, b"\0"
    )
    bomb = zstd.compress(bytes(1 << 30), 3)
    directory = struct.pack("<IIQI", 0, 1 << 30, 1 << 63, 0)
    table = struct.pack("<QIII", 80 + len(directory), 1, len(bomb), 1 << 30)
    yield "chunk-1gib.pdz", head + struct.pack(
        "<QQQIIIIII", 0, 80, 80 + len(directory) + len(bomb), 2, 0, len(directory), len(directory), 1, len(table)
    ) + directory + bomb + table


# SWF


def tag(code, data):
    return struct.pack("<H", code << 6 | min(len(data), 63)) + (struct.pack("<I", len(data)) if len(data) > 62 else b"") + data


def swf(body, kind=b"FWS", version=13, declared=None):
    declared = 8 + len(body) if declared is None else declared
    head = kind + bytes([version]) + struct.pack("<I", declared)
    if kind == b"CWS":
        return head + zlib.compress(body, 9)
    if kind == b"ZWS":
        packed = lzma.compress(body, lzma.FORMAT_ALONE, preset=6)
        return head + struct.pack("<I", len(packed) - 13) + packed[:5] + packed[13:]
    return head + body


SWF_BINARY = b"Binary payload kept as it is.\n"
SWF_ABC = b"\x10\x00\x2e\x00" + bytes(8)
SWF_PCM = struct.pack("<32h", *(1000 * (i % 8 - 4) for i in range(32)))
SWF_ARGB = bytes(v for y in range(4) for x in range(4) for v in (255, x * 60, y * 60, 128))


def swf_body():
    frame = bytes([10 << 3]) + bytes(5)  # an empty RECT with 10-bit sides
    sprite = struct.pack("<HH", 9, 1) + tag(1, b"") + tag(0, b"")
    return b"".join(
        (
            frame,
            struct.pack("<HH", 12 << 8, 1),
            tag(69, struct.pack("<I", 0x18)),  # FileAttributes: ActionScript 3, has metadata
            tag(77, b"<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'/>\0"),
            tag(9, b"\x20\x40\x60"),
            tag(71, b"https://example.invalid/shared.swf\0\x01\x00\x00\x00"),  # ImportAssets2, never fetched
            tag(21, struct.pack("<H", 1) + TINY_JPEG),
            tag(36, struct.pack("<HBHH", 2, 5, 4, 4) + zlib.compress(SWF_ARGB, 9)),
            tag(14, struct.pack("<HBI", 3, 3 << 4 | 1 << 2 | 1 << 1, 32) + SWF_PCM),  # 11 kHz, 16 bit, mono
            tag(87, struct.pack("<HI", 4, 0) + SWF_BINARY),
            tag(39, sprite),
            tag(12, b"\x07\x00"),  # DoAction: stop
            tag(82, struct.pack("<I", 1) + b"frame1\0" + SWF_ABC),
            tag(76, struct.pack("<HH", 1, 4) + b"assets.Payload\0"),
            tag(1, b""),
            tag(0, b""),
        )
    )


def hostile_swfs():
    body = swf_body()
    yield "cws-1gib.swf", b"CWS\x0d" + struct.pack("<I", 0xFFFFFFFF) + zeros(1 << 30)
    packed = lzma.compress(bytes(1 << 30), lzma.FORMAT_ALONE, preset=6)
    small = b"ZWS\x0d" + struct.pack("<II", 1024, len(packed) - 13) + packed[:5] + packed[13:]
    yield "zws-1gib-declares-1kib.swf", small
    yield "truncated.swf", swf(body, b"CWS")[:400]
    yield "damaged.swf", (lambda d: d[:300] + bytes(b ^ 0x55 for b in d[300:320]) + d[320:])(swf(body, b"CWS"))
    yield "tag-beyond-end.swf", swf(body[:-2] + struct.pack("<HI", 87 << 6 | 63, 0x7FFFFFFF) + b"x")
    nested = tag(0, b"")
    for _ in range(2000):
        nested = tag(39, struct.pack("<HH", 9, 1) + nested)
    yield "nested-sprites.swf", swf(body[:-2] + nested + tag(0, b""))
    inner = zeros(1 << 30)
    yield "bitmap-1gib.swf", swf(body[:-2] + tag(36, struct.pack("<HBHH", 8, 5, 65535, 65535) + inner) + tag(0, b""))


def hostile_flvs():
    head = b"FLV\x01\x05" + struct.pack(">II", 9, 0)
    video = b"\x09" + (5).to_bytes(3, "big") + bytes(7) + b"\x17\x01\0\0\0" + struct.pack(">I", 16)
    yield "wrong-back-pointer.flv", head + video[:-4] + struct.pack(">I", 0xFFFFFFFF) + video
    yield "tag-beyond-end.flv", head + b"\x08\xff\xff\xff" + bytes(7) + b"\xaf\x01"
    sequence = b"\x17\0\0\0\0\x01\x42\0\x0a\xff\xe1\xff\xff\x67"
    yield "bad-avc-config.flv", head + b"\x09" + len(sequence).to_bytes(3, "big") + bytes(7) + sequence + struct.pack(
        ">I", 11 + len(sequence)
    )
    unit = b"\x09\0\0\x01" + bytes(7) + b"\x27" + struct.pack(">I", 12)
    yield "many-tags.flv", head + unit * 4_000_000


def write(folder, files):
    folder.mkdir(parents=True, exist_ok=True)
    for name, data in files:
        (folder / name).write_bytes(data)
        print(hashlib.sha256(data).hexdigest(), len(data), name)


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "fixtures":
        streams = msf7_streams(Path(sys.argv[3]).read_bytes())
        body = swf_body()
        write(
            Path(sys.argv[2]),
            [
                ("stored-files.pdf", stored_files()),
                ("attachments.pdf", attachments()),
                ("attachments-only-encryption.pdf", attachments_only_encryption()),
                ("sample-msf2.pdb", msf2(streams)),
                ("sample.pdz", msfz(streams)),
                ("sample-span.pdz", msfz(streams, span=True)),
                ("sample-fws.swf", swf(body)),
                ("sample-cws.swf", swf(body, b"CWS")),
                ("sample-zws.swf", swf(body, b"ZWS")),
            ],
        )
    elif len(sys.argv) == 3 and sys.argv[1] == "hostile":
        for group in (hostile_pdfs(), hostile_pdbs(), hostile_swfs(), hostile_flvs()):
            write(Path(sys.argv[2]), group)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
