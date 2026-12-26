#!/usr/bin/env python3
"""Generate the PDF fixtures in tests/fixtures/pdf (#1072).

`files.pdf` is written here, object by object. It holds one of each thing
that ArcForge lists: attachments with every filter, named by the list of
attachments, by a note on a page and as an associated file; scripts; XMP;
images with a mask; a sound and a 3D stream; and addresses and names of files
outside the document. qpdf, which ArcForge does not use, writes the other
files from it: with object streams, after an update, and encrypted with each
method of the standard. `files.txt` has the SHA-256 and the size of what each
entry must give, computed from the inputs below. `no-images-aes-256.pdf` is
the same document without its images. `page-metadata-*.pdf` have XMP of the
document, which is not encrypted, and XMP of a page, which is.

The files with AES-256 have random salts, so they differ on each run.

Run it on Debian 13 with qpdf 12.2.0 and Pillow:

    python3 -I scripts/generate_pdf_fixtures.py tests/fixtures/pdf
"""

import base64
import hashlib
import io
import pathlib
import subprocess
import sys
import zlib

USER = "open-me"
OWNER = "owner-me"


def lzw(data: bytes) -> bytes:
    """Pack data as the LZW of TIFF and PDF, for data that is short."""
    codes = [256]
    table = {bytes([value]): value for value in range(256)}
    current = b""
    for value in data:
        longer = current + bytes([value])
        if longer in table:
            current = longer
            continue
        codes.append(table[current])
        table[longer] = 258 + len(table) - 256
        current = bytes([value])
    codes += [table[current], 257]
    assert len(table) + 2 < 511, "the codes would need ten bits"
    bits = "".join(f"{code:09b}" for code in codes)
    bits += "0" * (-len(bits) % 8)
    return int(bits, 2).to_bytes(len(bits) // 8, "big")


def runs(data: bytes) -> bytes:
    """Pack data as RunLength, with a copy and with a repeated byte."""
    out = bytearray()
    at = 0
    while at < len(data):
        count = 1
        while at + count < len(data) and data[at + count] == data[at] and count < 128:
            count += 1
        if count > 1:
            out += bytes([257 - count, data[at]])
        else:
            out += bytes([0, data[at]])
        at += count
    return bytes(out) + b"\x80"


def utf16(text: str) -> bytes:
    return b"<" + (b"\xfe\xff" + text.encode("utf-16-be")).hex().encode() + b">"


def stream(entries: str, data: bytes) -> bytes:
    head = f"<< {entries} /Length {len(data)} >>\nstream\n".encode("latin-1")
    return head + data + b"\nendstream"


def attachment(data: bytes, packed: bytes, entries: str = "", more: str = "") -> bytes:
    checksum = hashlib.md5(data).hexdigest()
    parameters = f"/Params << /Size {len(data)} /CheckSum <{checksum}> {more} >>"
    return stream(f"/Type /EmbeddedFile {entries} {parameters}", packed)


NOTES = b"A note.\n" * 40
TABLE = "Name;Wert\nJos\u00e9;1\n".encode() * 20
INVOICE = b"<invoice><total>12.50</total></invoice>\n"
PINNED = bytes(300) + bytes(range(64))
ESCAPE = b"Its name leads out of the folder.\nendstream\nendobj\n"
START = 'app.alert("Hello");'
CLICK = b"this.print();\r\n"
XMP = b'<?xpacket begin=""?><x:xmpmeta xmlns:x="adobe:ns:meta/"/><?xpacket end="r"?>'
SOUND = bytes(range(128, 192))
MODEL = b"U3D\0" + bytes(60)


def jpeg() -> bytes:
    from PIL import Image

    image = Image.new("RGB", (16, 16))
    image.putdata([(16 * x, 16 * y, 128) for y in range(16) for x in range(16)])
    out = io.BytesIO()
    image.save(out, "JPEG", quality=90)
    return out.getvalue()


def written(objects: dict[int, bytes]) -> bytes:
    """A document with these objects, whose catalog is object 1."""
    out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    for number in sorted(objects):
        out += b"%010d 00000 n \n" % offsets[number]
    identifier = hashlib.md5(b"ArcForge PDF fixture").hexdigest().encode()
    out += (
        b"trailer\n<< /Size %d /Root 1 0 R /ID [<%s> <%s>] >>\nstartxref\n%d\n%%%%EOF\n"
        % (len(objects) + 1, identifier, identifier, start)
    )
    return out


def document(images: bool = True) -> tuple[bytes, dict[str, bytes]]:
    photo = jpeg()
    mask = bytes(16 * y + x for y in range(16) for x in range(16))
    rows = bytes(
        value for y in range(6) for x in range(5) for value in (40 * x, 40 * y, 7 * x * y)
    )
    # Each row as the difference to the row above, which PNG calls Up.
    up = b""
    above = bytes(15)
    for at in range(0, len(rows), 15):
        row = rows[at : at + 15]
        up += b"\2" + bytes((a - b) % 256 for a, b in zip(row, above))
        above = row
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R /Metadata 20 0 R /AF [15 0 R]"
        b" /OpenAction 16 0 R /Names << /EmbeddedFiles << /Kids [5 0 R 6 0 R] >>"
        b" /JavaScript << /Names [(Start) 16 0 R] >> >> >>",
        2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] >>",
        3: b"<< /Type /Page /Parent 2 0 R /Resources << /XObject << /Im1 24 0 R >> >>"
        b" /Contents 25 0 R /Annots [13 0 R 26 0 R 27 0 R] /AA << /O 17 0 R >> >>",
        4: b"<< /Type /Page /Parent 2 0 R /Resources << /XObject << /Im2 22 0 R >> >>"
        b" /Contents 28 0 R /Annots [29 0 R 30 0 R 31 0 R] >>",
        5: b"<< /Limits [(a) (b)] /Names [(a) 7 0 R (b) 9 0 R] >>",
        6: b"<< /Limits [(c) (d)] /Names [(c) 11 0 R (d) << /Type /Filespec"
        b" /F (notes copy.txt) /EF << /F 8 0 R >> >>] >>",
        7: b"<< /Type /Filespec /F (notes.txt) /UF (notes.txt) /Desc (Two names)"
        b" /EF << /F 8 0 R /UF 8 0 R >> >>",
        8: attachment(
            NOTES,
            zlib.compress(NOTES, 9),
            "/Subtype /text#2Fplain /Filter /FlateDecode",
            "/ModDate (D:20260102030405+01'00') /CreationDate (D:20260101000000Z)",
        ),
        9: b"<< /Type /Filespec /F (donn\\351es.csv) /UF "
        + utf16("donn\u00e9es.csv")
        + b" /EF << /F 10 0 R >> >>",
        10: attachment(
            TABLE,
            base64.a85encode(zlib.compress(TABLE, 9)) + b"~>",
            "/Filter [/ASCII85Decode /FlateDecode]",
        ),
        11: b"<< /Type /Filespec /UF (../../escape.txt) /EF << /F 12 0 R >> >>",
        12: attachment(ESCAPE, ESCAPE),
        13: b"<< /Type /Annot /Subtype /FileAttachment /Rect [10 10 30 30]"
        b" /FS << /Type /Filespec /F (pinned.bin) /EF << /F 14 0 R >> >> >>",
        14: attachment(PINNED, runs(PINNED), "/Filter /RunLengthDecode"),
        15: b"<< /Type /Filespec /F (invoice.xml) /AFRelationship /Data"
        b" /EF << /F 18 0 R >> >>",
        16: f"<< /S /JavaScript /JS ({START.replace('(', chr(92) + '(').replace(')', chr(92) + ')')}) >>".encode(),
        17: b"<< /S /JavaScript /JS 19 0 R >>",
        18: attachment(INVOICE, lzw(INVOICE).hex().encode() + b">", "/Filter [/ASCIIHexDecode /LZWDecode]"),
        19: stream("", CLICK),
        20: stream("/Type /Metadata /Subtype /XML", XMP),
        21: stream("/Type /3D /Subtype /U3D", MODEL),
        22: stream(
            "/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceRGB"
            " /BitsPerComponent 8 /SMask 23 0 R /Filter /DCTDecode",
            photo,
        ),
        23: stream(
            "/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceGray"
            " /BitsPerComponent 8 /Filter /FlateDecode",
            zlib.compress(mask, 9),
        ),
        24: stream(
            "/Type /XObject /Subtype /Image /Width 5 /Height 6 /ColorSpace /DeviceRGB"
            " /BitsPerComponent 8 /Filter /FlateDecode"
            " /DecodeParms << /Predictor 15 /Colors 3 /Columns 5 >>",
            zlib.compress(up, 9),
        ),
        25: stream("", b"q 100 0 0 100 50 50 cm /Im1 Do Q"),
        26: b"<< /Type /Annot /Subtype /Sound /Rect [40 10 60 30] /Sound 32 0 R >>",
        27: b"<< /Type /Annot /Subtype /3D /Rect [70 10 90 30] /3DD 21 0 R >>",
        28: stream("", b"q 100 0 0 100 50 50 cm /Im2 Do Q"),
        29: b"<< /Type /Annot /Subtype /Link /Rect [10 10 30 30]"
        b" /A << /S /URI /URI (https://example.com/) >> >>",
        30: b"<< /Type /Annot /Subtype /Link /Rect [40 10 60 30]"
        b" /A << /S /Launch /F << /Type /Filespec /F (tools/run.exe) >> >> >>",
        31: b"<< /Type /Annot /Subtype /Link /Rect [70 10 90 30] /A 17 0 R >>",
        32: stream("/Type /Sound /R 8000 /C 1 /B 8 /E /Raw", SOUND),
    }
    if not images:
        objects |= {number: b"null" for number in (22, 23, 24)}
    out = written(objects)
    expected = {
        "notes.txt": NOTES,
        "donn\u00e9es.csv": TABLE,
        "escape.txt": ESCAPE,
        "pinned.bin": PINNED,
        "invoice.xml": INVOICE,
        "Scripts/Start.js": START.encode(),
        "Scripts/script.js": CLICK,
        "Metadata/document.xmp": XMP,
        "Images/0001.samples": rows,
        "Images/0002.jpg": photo,
        "Images/0002-mask.samples": mask,
        "Media/sound.samples": SOUND,
        "Media/model.u3d": MODEL,
    }
    return out, expected


def page_metadata() -> bytes:
    """A document with XMP of its own and XMP of its page."""
    return written(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R >>",
            2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Metadata 5 0 R >>",
            4: stream("/Type /Metadata /Subtype /XML", b"<?xpacket document ?>"),
            5: stream("/Type /Metadata /Subtype /XML", b"<?xpacket page ?>"),
        }
    )


def main() -> None:
    folder = pathlib.Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    data, expected = document()
    plain = folder / "files.pdf"
    plain.write_bytes(data)
    lines = [
        f"{hashlib.sha256(data).hexdigest()} {len(data)} {name}\n"
        for name, data in expected.items()
    ]
    (folder / "files.txt").write_text("".join(lines), encoding="utf-8")

    def qpdf(name: str, *arguments: str, encrypt: tuple[str, ...] = (), source=plain) -> None:
        command = ["qpdf", "--static-id", "--static-aes-iv", "--allow-weak-crypto"]
        command += ["--stream-data=preserve", *arguments, str(source)]
        if encrypt:
            command += ["--encrypt", *encrypt, "--"]
        command.append(str(folder / f"{name}.pdf"))
        subprocess.run(command, check=True)

    both = (USER, OWNER)
    qpdf("object-streams", "--object-streams=generate")
    qpdf("rc4-40", encrypt=(*both, "40"))
    qpdf("rc4-128", encrypt=(*both, "128", "--use-aes=n"))
    qpdf("aes-128", encrypt=(*both, "128", "--use-aes=y"))
    qpdf("aes-128-open-metadata", encrypt=(*both, "128", "--use-aes=y", "--cleartext-metadata"))
    qpdf("aes-256-r5", encrypt=(*both, "256", "--force-R5"))
    qpdf("aes-256", "--object-streams=generate", encrypt=(*both, "256"))
    qpdf("aes-256-permissions", encrypt=("", OWNER, "256", "--print=none"))
    bare = folder / "no-images.pdf"
    bare.write_bytes(document(images=False)[0])
    qpdf(
        "no-images-aes-256", "--object-streams=generate", encrypt=(*both, "256"), source=bare
    )
    bare.write_bytes(page_metadata())
    for bits in (("128", "--use-aes=y"), ("256",)):
        qpdf(
            f"page-metadata-aes-{bits[0]}",
            encrypt=(*both, *bits, "--cleartext-metadata"),
            source=bare,
        )
    bare.unlink()


if __name__ == "__main__":
    main()
