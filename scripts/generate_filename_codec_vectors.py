#!/usr/bin/env python3
"""Regenerate independent all-byte filename codec test vectors.

Uses Python's standard codecs, independently of the Rust decoder. WHATWG fills
the historical undefined Windows-1251/1252 bytes with the corresponding C1
controls and KOI8-U adds Belarusian letters; these differences are explicit.
CP850 is also checked against the unchanged Unicode mapping fixture.
Normal builds and tests need no Python or network access.
"""

from pathlib import Path


CODECS = ["cp437", "cp850", "cp866", "windows-1251", "windows-1252", "koi8-r", "koi8-u"]
WHATWG_CODEPOINTS = {
    "windows-1251": {0x98: 0x98},
    "windows-1252": {0x81: 0x81, 0x8D: 0x8D, 0x8F: 0x8F, 0x90: 0x90, 0x9D: 0x9D},
    "koi8-u": {0xAE: 0x045E, 0xBE: 0x040E},
}


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    output = [
        "# Independent Python codec vectors: one Unicode scalar for each byte 00..ff.",
        "# WHATWG differences are explicit in scripts/generate_filename_codec_vectors.py.",
    ]
    for codec in CODECS:
        values = []
        for byte in range(256):
            override = WHATWG_CODEPOINTS.get(codec, {}).get(byte)
            value = chr(override) if override is not None else bytes([byte]).decode(codec, errors="strict")
            assert len(value) == 1
            values.append(f"{ord(value):04x}")
        output.append(f"{codec} " + " ".join(values))
    destination = root / "tests/fixtures/filename-single-byte-vectors.txt"
    destination.write_text("\n".join(output) + "\n", encoding="utf-8")
    print(f"Wrote {destination.relative_to(root)}")


if __name__ == "__main__":
    main()
