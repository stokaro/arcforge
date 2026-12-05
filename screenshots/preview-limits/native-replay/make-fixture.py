"""Generate the original archive for the native preview limits replay."""

import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

MIB = 1024 * 1024
AT_LIMIT = "At 25 MiB.txt"
OVER_LIMIT = "Over 25 MiB.txt"
PDF = "Preview pages.pdf"
TOO_LARGE = "Too large.bin"
TAIL = "Final verified café line.\n".encode()
PAGE_COLORS = [(29, 61, 126), (24, 95, 79), (130, 72, 21), (112, 32, 118)]


def text_payload(size):
    line = b"ArcForge native preview replay. " + b"Complete UTF-8 content. " * 12 + b"\n"
    body_size = size - len(TAIL) - 1
    whole, remaining = divmod(body_size, len(line))
    return line * whole + line[:remaining] + b"\n" + TAIL


def pdf_payload():
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 4 /Kids [4 0 R 6 0 R 8 0 R 10 0 R] >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    for page, color in enumerate(PAGE_COLORS, start=1):
        content_object = len(objects) + 2
        objects.append(
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 360 260] "
            f"/Resources << /Font << /F1 3 0 R >> >> /Contents {content_object} 0 R >>".encode()
        )
        rgb = " ".join(f"{channel / 255:.6f}" for channel in color)
        content = (
            f"{rgb} rg 0 172 360 88 re f 24 30 312 32 re f\n"
            f"1 1 1 rg BT /F1 25 Tf 25 204 Td (Preview page {page}) Tj ET\n"
            f"{rgb} rg BT /F1 17 Tf 25 123 Td (Archive preview fixture) Tj ET\n"
        ).encode()
        objects.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content))

    pdf = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, obj in enumerate(objects, start=1):
        offsets.append(len(pdf))
        pdf.extend(b"%d 0 obj\n%s\nendobj\n" % (number, obj))
    xref = len(pdf)
    size = len(objects) + 1
    pdf.extend(b"xref\n0 %d\n0000000000 65535 f \n" % size)
    for offset in offsets:
        pdf.extend(b"%010d 00000 n \n" % offset)
    pdf.extend(b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref))
    return pdf


def write_fixture(path):
    def info(name):
        entry = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
        entry.compress_type = ZIP_DEFLATED
        return entry

    with ZipFile(path, "x") as archive:
        archive.writestr(info(AT_LIMIT), text_payload(25 * MIB))
        archive.writestr(info(OVER_LIMIT), text_payload(25 * MIB + 1))
        archive.writestr(info(PDF), pdf_payload())
        block = bytes(MIB)
        with archive.open(info(TOO_LARGE), "w") as member:
            for _ in range(64):
                member.write(block)
            member.write(b"!")


if __name__ == "__main__":
    write_fixture(Path(sys.argv[1]))
