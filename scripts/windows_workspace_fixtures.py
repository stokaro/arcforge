"""Generate #1200 desktop inputs in a NEW directory using only Python 3."""
import argparse
from io import BytesIO
from pathlib import Path
import random
import struct
import warnings
import zipfile
import zlib


def chunk(tag, payload):
    return (struct.pack(">I", len(payload)) + tag + payload
            + struct.pack(">I", zlib.crc32(tag + payload)))


def landscape(index):
    """Four original indexed PNG test images with distinct horizons and palettes."""
    w, h = 2400, 1800
    colors = [
        [(255, 215, 160), (246, 145, 94), (143, 81, 89), (32, 70, 88), (48, 160, 162)],
        [(60, 82, 152), (182, 149, 189), (74, 77, 123), (23, 41, 74), (53, 105, 154)],
        [(255, 175, 140), (254, 220, 156), (208, 122, 102), (98, 68, 96), (223, 148, 106)],
        [(177, 219, 211), (255, 236, 177), (107, 151, 139), (17, 74, 73), (66, 126, 112)],
    ][index]
    rng = random.Random(1200 + index)
    palette = bytes(min(255, max(0, c + t - 8)) for rgb in colors for t in range(16) for c in rgb)
    ridges = []
    for layer in range(3):
        points = [rng.randrange(320, 850) + layer * 180 for _ in range(13)]
        ridges.append([(points[x // 200] * (200 - x % 200)
                        + points[x // 200 + 1] * (x % 200)) // 200
                       + rng.randrange(-8, 9) for x in range(w)])
    pixels = bytearray()
    for y in range(h):
        pixels.append(0)
        if y >= 1310:
            row = bytearray([64]) * w
            for _ in range(20):
                x = rng.randrange(w - 64)
                row[x:x + 64] = bytes([16 if abs(x - 1600) < 165 else 48]) * 64
        else:
            row = bytearray(48 if y >= ridges[2][x] else 32 if y >= ridges[1][x]
                            else 16 if y >= ridges[0][x] else 0 for x in range(w))
            if abs(y - 305) < 140:
                radius = int((140**2 - (y - 305)**2)**0.5)
                row[1600-radius:1600+radius] = bytes([16]) * (2 * radius)
        grain = rng.randbytes(w)
        pixels.extend(a + (b & 15) for a, b in zip(row, grain))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 3, 0, 0, 0))
            + chunk(b"PLTE", palette) + chunk(b"IDAT", zlib.compress(pixels, 3)) + chunk(b"IEND", b""))


def overview():
    stream = b"BT /F1 23 Tf 48 690 Td (Field notes - September) Tj ET\n"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R "
        b"/Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"endstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    doc = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(doc))
        doc.extend(b"%d 0 obj\n" % number + body + b"\nendobj\n")
    start = len(doc)
    doc.extend(b"xref\n0 6\n0000000000 65535 f \n")
    for pos in offsets:
        doc.extend(b"%010d 00000 n \n" % pos)
    return bytes(doc) + b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % start


def archive(target, entries):
    with zipfile.ZipFile(target, "w") as out:
        for i, (name, data) in enumerate(entries):
            item = zipfile.ZipInfo(name, (2026, 9, 14 - i % 12, 10, 30, 0))
            item.create_system = 3
            item.external_attr = 0o100644 << 16
            out.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED)


def generate(root, large):
    root.mkdir(parents=True)
    names = ["Alpine lake.png", "Blue hour.png", "First light.png", "Pine valley.png"]
    archive(root / "Field notes.zip", [
        ("Documents/Itinerary.txt", "Day one, Braies\nDay two, valley\n"),
        *[("Illustrations/" + name, landscape(i)) for i, name in enumerate(names)],
        ("Maps/Trail.csv", "point,elevation\n" + "ridge,1840\n" * 800),
        ("Photos/Captions.txt", "Looking east at sunrise.\n"),
        ("Research/雲.txt", "山と湖\n"),
        ("Locations.csv", "place,latitude,longitude\nBraies,46.69,12.08\n"),
        ("Notes.txt", "At first light the trail was quiet.\n" * 360),
        ("Overview.pdf", overview()), ("README.md", "# Field notes\n"),
    ])
    conflicts = root / "Projects" / "Illustrations"
    conflicts.mkdir(parents=True)
    for name in names[:2]:
        (conflicts / name).write_bytes(b"existing file\n")
    inner = BytesIO()
    archive(inner, [("Lake.txt", "Initial version\n")])
    archive(root / "Nested.zip", [("Child.zip", inner.getvalue())])
    archive(root / "Collisions.zip", [("A/Lake.txt", "a"), ("B/Lake.txt", "b")])
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", message="Duplicate name:")
        archive(root / "Duplicates.zip", [("Lake.txt", "first"), ("Lake.txt", "second")])
    fixtures = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
    for source, target in [("zip-name-evidence", "Names.zip"), ("7zip-26.04-aes-headers", "Protected.7z")]:
        (root / target).write_bytes(bytes.fromhex((fixtures / (source + ".hex")).read_text()))
    if large:
        archive(root / "Large.zip", ((f"Note {i:06}.txt", str(i)) for i in range(100_000)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--large", action="store_true")
    args = parser.parse_args()
    generate(args.directory, args.large)
