#!/usr/bin/env python3
"""Regenerate independent all-byte filename codec test vectors.

Uses Python's standard codecs, independently of the Rust decoder. WHATWG fills
the historical undefined bytes 80..9f of the Windows pages with the
corresponding C1 controls, Windows-1255 has U+05BA at CA, and KOI8-U adds
Belarusian letters; these differences are explicit. A byte that stays undefined
is written as "----".
CP850 is also checked against the unchanged Unicode mapping fixture.

The lookup tables of the other DOS pages in names/dos_pages.rs come from the
same codecs, so their vectors are not independent of them. --compare-iconv
compares the vectors of all DOS pages with the iconv program, whose tables are
its own.
Normal builds and tests need no Python or network access.
"""

import argparse
from pathlib import Path
import subprocess


DOS_TABLES = ["cp737", "cp775", "cp852", "cp857", "cp862"]
CODECS = [
    "cp437", "cp737", "cp775", "cp850", "cp852", "cp857", "cp862", "cp866",
    "windows-874", "windows-1250", "windows-1251", "windows-1252", "windows-1253",
    "windows-1254", "windows-1255", "windows-1256", "windows-1257", "windows-1258",
    "koi8-r", "koi8-u",
]
WHATWG_CODEPOINTS = {
    "windows-1255": {0xCA: 0x05BA},
    "koi8-u": {0xAE: 0x045E, 0xBE: 0x040E},
}


def scalar(codec: str, byte: int) -> int | None:
    override = WHATWG_CODEPOINTS.get(codec, {}).get(byte)
    if override is not None:
        return override
    try:
        value = bytes([byte]).decode(codec.replace("windows-", "cp"), errors="strict")
    except UnicodeDecodeError:
        return byte if codec.startswith("windows-") and byte < 0xA0 else None
    assert len(value) == 1
    return ord(value)


def vectors() -> str:
    output = [
        "# Independent Python codec vectors: one Unicode scalar for each byte 00..ff.",
        "# An undefined byte is ----.",
        "# WHATWG differences are explicit in scripts/generate_filename_codec_vectors.py.",
    ]
    for codec in CODECS:
        values = [scalar(codec, byte) for byte in range(256)]
        output.append(" ".join([codec, *("----" if value is None else f"{value:04x}" for value in values)]))
    return "\n".join(output) + "\n"


def tables() -> str:
    output = [
        "//! The high bytes of DOS code pages that `encoding_rs` does not have.",
        "//! Written by scripts/generate_filename_codec_vectors.py from the codecs of",
        "//! Python, which are made from the mapping files that Unicode distributes.",
        "",
        "/// A byte that the page does not define.",
        "pub(super) const UNDEFINED: char = char::REPLACEMENT_CHARACTER;",
    ]
    for codec in DOS_TABLES:
        output += ["", f"pub(super) const {codec.upper()}_HIGH: [char; 128] = ["]
        cells = []
        for byte in range(0x80, 0x100):
            value = scalar(codec, byte)
            cells.append("UNDEFINED" if value is None else f"'\\u{{{value:04x}}}'")
        for row in range(0, 128, 8):
            output.append("    " + ", ".join(cells[row:row + 8]) + ",")
        output.append("];")
    return "\n".join(output) + "\n"


def compare_iconv() -> None:
    for codec in (codec for codec in CODECS if codec.startswith("cp")):
        for byte in range(256):
            result = subprocess.run(
                ["iconv", "-f", codec.upper(), "-t", "UTF-32BE"],
                input=bytes([byte]), capture_output=True, check=False,
            )
            actual = int.from_bytes(result.stdout, "big") if result.returncode == 0 else None
            expected = scalar(codec, byte)
            if actual != expected:
                raise SystemExit(f"{codec} {byte:02x}: iconv has {actual}, Python has {expected}")
        print(f"{codec}: 256 bytes agree with iconv")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--compare-iconv", action="store_true")
    if parser.parse_args().compare_iconv:
        compare_iconv()
        return
    root = Path(__file__).resolve().parent.parent
    for name, text in {
        "tests/fixtures/filename-single-byte-vectors.txt": vectors(),
        "crates/core/src/archive/names/dos_pages.rs": tables(),
    }.items():
        destination = root / name
        destination.parent.mkdir(exist_ok=True)
        destination.write_text(text, encoding="utf-8")
        print(f"Wrote {name}")


if __name__ == "__main__":
    main()
