#!/usr/bin/env python3
"""Generate the damaged files in tests/fixtures/previews (#1122, #1129).

`harbor-cut.jpg` is a drawn picture of a harbor in the evening. The file ends
where two thirds of its rows are there, as after a download that broke off.
`boarding-passes.pdf` has three pages, and the list of pages names an object
for the second one that is not in the file. The pages are low, so that more
than one fits into the Inspector.

The native captures show both, see docs/native-captures.md. Run it with
Pillow:

    python3 -I scripts/generate_preview_fixtures.py tests/fixtures/previews
"""

import io
import pathlib
import sys

from PIL import Image, ImageDraw, ImageFile

WIDTH, HEIGHT = 480, 320


def harbor() -> Image.Image:
    # Drawn in twice the size, so that the edges become smooth.
    width, height = 2 * WIDTH, 2 * HEIGHT
    image = Image.new("RGB", (width, height))
    draw = ImageDraw.Draw(image)
    top, low = (38, 54, 104), (250, 170, 96)
    sea = height * 45 // 100
    for y in range(sea):
        part = y / sea
        draw.line([(0, y), (width, y)], fill=tuple(round(a + (b - a) * part) for a, b in zip(top, low)))
    for y in range(sea, height):
        part = (y - sea) / (height - sea)
        draw.line([(0, y), (width, y)], fill=tuple(round(a + (b - a) * part) for a, b in zip((196, 122, 92), (24, 44, 84))))
    draw.ellipse([200, sea - 70, 340, sea + 70], fill=(255, 226, 150))
    draw.rectangle([0, sea, width, sea + 72], fill=(178, 108, 90))
    for row in range(6):
        half = 66 - 9 * row
        y = sea + 10 + 11 * row
        draw.line([(270 - half, y), (270 + half, y)], fill=(255, 214, 140), width=4)
    # The lighthouse with its light.
    draw.polygon([(700, 96), (0, 30), (0, 116)], fill=(150, 130, 128))
    draw.polygon([(660, sea + 60), (676, 120), (724, 120), (740, sea + 60)], fill=(244, 240, 232))
    for y in (150, 214, 278):
        draw.polygon([(672 - (y - 150) // 20, y + 30), (674 - (y - 150) // 20, y), (726 + (y - 150) // 20, y), (728 + (y - 150) // 20, y + 30)], fill=(196, 52, 48))
    draw.rectangle([680, 84, 720, 120], fill=(255, 240, 170))
    draw.polygon([(672, 84), (700, 56), (728, 84)], fill=(196, 52, 48))
    draw.polygon([(560, sea + 60), (610, sea + 26), (860, sea + 30), (width, sea + 60), (width, sea + 90), (560, sea + 90)], fill=(58, 48, 60))
    # A boat, and buoys down to the last row.
    draw.polygon([(396, sea + 84), (520, sea + 84), (496, sea + 116), (416, sea + 116)], fill=(40, 46, 78))
    draw.polygon([(456, sea + 78), (456, sea - 40), (512, sea + 78)], fill=(248, 244, 236))
    for x, y in ((120, 440), (300, 500), (620, 470), (840, 540), (200, 590), (520, 600)):
        draw.ellipse([x - 16, y - 16, x + 16, y + 16], fill=(230, 96, 60))
    return image.resize((WIDTH, HEIGHT), Image.LANCZOS)


def cut(jpeg: bytes) -> bytes:
    """The start of the file, with two thirds of its rows."""
    ImageFile.LOAD_TRUNCATED_IMAGES = True
    empty = (128, 128, 128)

    def rows(length: int) -> int:
        image = Image.open(io.BytesIO(jpeg[:length])).convert("RGB")
        last = (y for y in reversed(range(HEIGHT)) if image.getpixel((WIDTH - 1, y)) != empty)
        return next(last, -1) + 1

    low, high = len(jpeg) // 4, len(jpeg)
    while high - low > 1:
        middle = (low + high) // 2
        low, high = (middle, high) if rows(middle) < HEIGHT * 2 // 3 else (low, middle)
    return jpeg[:high]


def boarding_passes() -> bytes:
    def page(color: str, words: list[str]) -> bytes:
        lines = [f"{color} rg 0 0 14 44 re f", "0.2 g"]
        for index, line in enumerate(words):
            size = 15 if index == 0 else 9
            lines.append(f"BT /F {size} Tf 26 {25 - 15 * index} Td ({line}) Tj ET")
        text = "\n".join(lines).encode()
        return b"<< /Length %d >>\nstream\n%s\nendstream" % (len(text), text)

    head = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 44] /Contents %d 0 R /Resources << /Font << /F 7 0 R >> >> >>"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        # There is no object 40.
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 40 0 R 5 0 R] >>",
        (head % 4).encode(),
        page("0.15 0.45 0.75", ["Ferry to the island", "Monday, 9:30, pier 4, seat 12"]),
        (head % 6).encode(),
        page("0.8 0.35 0.2", ["Ferry back home", "Sunday, 17:10, pier 1, seat 3"]),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    pdf, places = b"%PDF-1.4\n", []
    for number, content in enumerate(objects, 1):
        places.append(len(pdf))
        pdf += b"%d 0 obj\n%s\nendobj\n" % (number, content)
    table = b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    table += b"".join(b"%010d 00000 n \n" % place for place in places)
    return pdf + table + b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, len(pdf))


def main() -> None:
    folder = pathlib.Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    jpeg = io.BytesIO()
    harbor().save(jpeg, "JPEG", quality=82, subsampling=0)
    (folder / "harbor-cut.jpg").write_bytes(cut(jpeg.getvalue()))
    (folder / "boarding-passes.pdf").write_bytes(boarding_passes())


if __name__ == "__main__":
    main()
