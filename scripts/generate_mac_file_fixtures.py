#!/usr/bin/env python3
"""Generate the fixtures for BinHex, MacBinary, AppleSingle and AppleDouble (#984).

Run on macOS:

    python3 -I generate_mac_file_fixtures.py OUTPUT_DIRECTORY

macOS's own binhex, macbinary, applesingle and ditto encode one file with a
data fork, a resource fork, a type, a creator and Finder flags. The script
then decodes every result with the same tools and compares both forks, the
type, the creator and the flags with the input. Nothing comes from ArcForge.

OUTPUT_DIRECTORY/manifest.txt records what the tools decoded:

    file FIXTURE SHA256
    fork data|resource SIZE SHA256
    entry FIXTURE SIZE SHA256 PATH

An entry is an item a reader should list: the data fork under the stored
name, and the ._ item with the resource fork and the Finder information as
ditto writes it, which this script builds.
"""

import hashlib
import io
import os
import pathlib
import platform
import struct
import subprocess
import sys
import tempfile
import zipfile

NAME = "R\u00e9sum\u00e9 1.txt"
# macOS 27's macbinary writes an empty name for a name that is not ASCII. One
# fixture keeps that. The others have an ASCII name, and one is renamed here.
ASCII_NAME = "Resume 1.txt"
# binhex writes an empty name for one with characters outside Mac OS Roman.
CYRILLIC_NAME = "\u041f\u0440\u0438\u0432\u0435\u0442.txt"
DATA = b"Data fork of a classic Mac file.\r" * 12 + b"\x90\x90\x90\x90\x90\x00end\r"
# Type TEXT, creator ttxt, flags 0x2000 (bundle) and 0x0400 (custom icon).
BUNDLE = 0x2000
FLAGS = 0x2400
FINDER_INFO = b"TEXTttxt" + struct.pack(">HhhH", FLAGS, 10, 20, 0) + bytes(16)
RESOURCE_FORK = "com.apple.ResourceFork"
FINDER = "com.apple.FinderInfo"


def resource_fork() -> bytes:
    """One 'STR ' resource with ID 128, as Inside Macintosh lays out a fork."""
    text = b"Resource fork of a classic Mac file."
    body = bytes([len(text)]) + text
    data = struct.pack(">I", len(body)) + body
    types = struct.pack(">H", 0) + b"STR " + struct.pack(">HH", 0, 10)
    reference = struct.pack(">hhI", 128, -1, 0) + bytes(4)
    lists = types + reference
    header = struct.pack(">IIII", 256, 256 + len(data), len(data), 28 + len(lists))
    map_header = header + bytes(8) + struct.pack(">HH", 28, 28 + len(lists))
    return header + bytes(240) + data + map_header + lists


def apple_double(info: bytes, fork: bytes) -> bytes:
    """What ditto writes for a file without extended attributes: an empty
    ATTR header follows the Finder information."""
    header = struct.pack(">II16sH", 0x00051607, 0x00020000, b"Mac OS X        ", 2)
    header += struct.pack(">IIIIII", 9, 50, 70, 2, 120, len(fork))
    attributes = b"ATTR" + struct.pack(">IIII", 0, 120, 120, 0) + bytes(16)
    return header + info + bytes(2) + attributes + fork


def entries(fixture: str, stored: bytes, fork: bytes) -> list:
    """The items to list for a fixture, which is `stored` as a file."""
    name, data, info = NAME, DATA, FINDER_INFO
    if fixture.startswith("binhex"):
        # BinHex keeps the type, the creator and the flags, not the position.
        info = FINDER_INFO[:10] + bytes(22)
        if fixture == "binhex-unnamed.hqx":
            name = fixture.removesuffix(".hqx")
    elif fixture == "macbinary-unnamed.bin":
        name = fixture.removesuffix(".bin")
    elif fixture.startswith("macbinary") and "macroman" not in fixture:
        name = ASCII_NAME
    elif fixture == "appledouble.ad":
        # The data is not in this file, which is the ._ item itself.
        return [("._appledouble", stored)]
    return [(name, data), ("._" + name, apple_double(info, fork))]


def crc16_xmodem(data: bytes) -> int:
    """The CRC of MacBinary II and III headers and of BinHex 4.0."""
    crc = 0
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = (crc << 1) ^ (0x1021 if crc & 0x8000 else 0)
            crc &= 0xFFFF
    return crc


def run(*arguments: str) -> None:
    subprocess.run(arguments, check=True, capture_output=True)


def attribute(path: pathlib.Path, name: str) -> bytes:
    shown = subprocess.run(
        ["/usr/bin/xattr", "-px", name, str(path)], check=True, capture_output=True
    )
    return bytes.fromhex(shown.stdout.decode().replace("\n", " "))


def check(back: pathlib.Path, fork: bytes, bundle_kept: bool) -> None:
    assert back.read_bytes() == DATA, back
    assert attribute(back, RESOURCE_FORK) == fork, back
    info = attribute(back, FINDER)
    assert info[:8] == FINDER_INFO[:8], back
    flags = struct.unpack(">H", info[8:10])[0]
    assert flags == (FLAGS if bundle_kept else FLAGS & ~BUNDLE), (back, flags)


def main() -> None:
    output = pathlib.Path(sys.argv[1])
    output.mkdir(parents=True, exist_ok=True)
    fork = resource_fork()
    with tempfile.TemporaryDirectory() as folder:
        for name in (NAME, ASCII_NAME, CYRILLIC_NAME):
            source = pathlib.Path(folder, name)
            source.write_bytes(DATA)
            for key, value in ((RESOURCE_FORK, fork), (FINDER, FINDER_INFO)):
                run("/usr/bin/xattr", "-wx", key, value.hex(), str(source))
            os.utime(source, (981173106, 981173106))
        # The options are those of --help; the manual page's -c and -f are
        # refused. macOS's MacBinary decoder clears the bundle flag.
        for target, tool, options, name, bundle_kept in (
            ("macbinary1.bin", "macbinary", ["-t", "1"], ASCII_NAME, False),
            ("macbinary2.bin", "macbinary", ["-t", "2"], ASCII_NAME, False),
            ("macbinary3.bin", "macbinary", ["-t", "3"], ASCII_NAME, False),
            ("macbinary-unnamed.bin", "macbinary", ["-t", "3"], NAME, False),
            ("binhex.hqx", "binhex", [], NAME, True),
            ("binhex-no-rle.hqx", "binhex", ["-R"], NAME, True),
            ("binhex-unnamed.hqx", "binhex", [], CYRILLIC_NAME, True),
            ("applesingle.as", "applesingle", [], NAME, True),
        ):
            tool = "/usr/bin/" + tool
            source = str(pathlib.Path(folder, name))
            run(tool, "encode", *options, "-n", "-C", str(output), "-o", target, source)
            back = pathlib.Path(folder, "back-" + target)
            run(tool, "decode", "-C", folder, "-o", back.name, str(output / target))
            check(back, fork, bundle_kept)
        # The same file with the name in Mac OS Roman, as classic Mac OS wrote it.
        renamed = bytearray((output / "macbinary3.bin").read_bytes())
        roman = NAME.encode("mac_roman")
        renamed[1:65] = bytes([len(roman)]) + roman.ljust(63, b"\0")
        renamed[124:126] = struct.pack(">H", crc16_xmodem(bytes(renamed[:124])))
        (output / "macbinary3-macroman.bin").write_bytes(renamed)
        packed = pathlib.Path(folder, "a.zip")
        source = str(pathlib.Path(folder, NAME))
        run("/usr/bin/ditto", "-c", "-k", "--sequesterRsrc", source, str(packed))
        with zipfile.ZipFile(io.BytesIO(packed.read_bytes())) as archive:
            sidecars = [name for name in archive.namelist() if "._" in name]
            assert len(sidecars) == 1, sidecars
            (output / "appledouble.ad").write_bytes(archive.read(sidecars[0]))
    listed = []
    lines = [
        "# scripts/generate_mac_file_fixtures.py, checked with the tools of"
        f" macOS {platform.mac_ver()[0]}"
    ]
    for file in sorted(output.iterdir()):
        if file.name != "manifest.txt":
            stored = file.read_bytes()
            lines.append(f"file {file.name} {hashlib.sha256(stored).hexdigest()}")
            for path, value in entries(file.name, stored, fork):
                digest = hashlib.sha256(value).hexdigest()
                listed.append(f"entry {file.name} {len(value)} {digest} {path}")
    for name, value in (("data", DATA), ("resource", fork)):
        lines.append(f"fork {name} {len(value)} {hashlib.sha256(value).hexdigest()}")
    text = "\n".join(lines + listed) + "\n"
    (output / "manifest.txt").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
