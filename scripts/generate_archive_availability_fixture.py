"""Generate read-only and mixed-method ZIP fixtures for native desktop checks."""

from pathlib import Path
import struct
import sys
import zipfile
import zlib

SPLIT_PARTS = ("Field.z01", "Field.z02", "Field.zip")
MIXED = "Mixed methods.zip"
READABLE = "Stored marker.txt"
UNSUPPORTED = "Unsupported member.txt"
MARKER = "The stored member can still be previewed."
METHOD = 1  # ZIP Shrink, which ArcForge does not decode.


def generate(output):
    output.mkdir()
    corpus = Path(__file__).resolve().parents[1] / "tests" / "fixtures" / "split-zip-sets.hex"
    parts = {name: [] for name in SPLIT_PARTS}
    part = None
    for line in corpus.read_text(encoding="ascii").splitlines():
        if "." in line:
            part = parts.get(line)
        elif part is not None:
            part.append(line)
    for name, lines in parts.items():
        (output / name).write_bytes(zlib.decompress(bytes.fromhex("".join(lines)), -15))

    mixed = output / MIXED
    with zipfile.ZipFile(mixed, "x") as archive:
        archive.writestr(zipfile.ZipInfo(READABLE), MARKER.encode("ascii"))
        # An empty payload requires no Shrink encoder. Only this entry's two
        # method fields differ from the standard library's Stored output.
        archive.writestr(zipfile.ZipInfo(UNSUPPORTED), b"")
    data = bytearray(mixed.read_bytes())
    footer = len(data) - 22
    assert data[footer:footer + 4] == b"PK\x05\x06"
    directory = struct.unpack_from("<I", data, footer + 16)[0]
    first_name_size = len(READABLE.encode("ascii"))
    last = directory + 46 + first_name_size
    assert data[last:last + 4] == b"PK\x01\x02"
    local = struct.unpack_from("<I", data, last + 42)[0]
    assert data[local:local + 4] == b"PK\x03\x04"
    struct.pack_into("<H", data, local + 8, METHOD)
    struct.pack_into("<H", data, last + 10, METHOD)
    mixed.write_bytes(data)
    with zipfile.ZipFile(mixed) as archive:
        assert archive.read(READABLE) == MARKER.encode("ascii")
        assert archive.getinfo(UNSUPPORTED).compress_type == METHOD


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
