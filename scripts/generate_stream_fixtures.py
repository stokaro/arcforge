#!/usr/bin/env python3
"""Generate the independent single-file stream corpus (#80).

Run inside the pinned Debian image named in docs/streams.md, with gzip,
bzip2, xz-utils, lzip, zstd, brotli and ncompress installed. Every fixture
comes from the reference command-line tool, or from CPython's zlib for zlib
streams, never from ArcForge's own writers. The manifest goes to standard
output:

    # comment lines: the tools and their versions
    <fixture> <payload> <expected> <hex>

<payload> names a payload below; its size and SHA-256 are listed in the
header. <expected> is "ok" or the failure kind the decoder must report.
Normal tests read the committed tests/fixtures/stream-corpus.txt; this
script only regenerates it.
"""

import hashlib
import os
import struct
import subprocess
import sys
import tempfile
import zlib


def text_payload() -> bytes:
    lines = [
        f"{i:04d} ArcForge single-file stream fixture: the quick brown fox jumps over the lazy dog."
        for i in range(120)
    ]
    return ("\n".join(lines) + "\n").encode()


def varied_payload(size: int) -> bytes:
    """Deterministic words from a linear congruential generator, so LZW
    fills its table and clears it."""
    words = [b"arc", b"forge", b"stream", b"lzw", b"code", b"table", b"clear", b"width",
             b"group", b"bit", b"entry", b"frame", b"member", b"check", b"zip", b"tar"]
    state = 12345
    out = bytearray()
    while len(out) < size:
        state = (state * 1103515245 + 12345) & 0x7FFFFFFF
        out += words[state % len(words)]
        out += b" " if state & 0x100 else b"\n"
        out += str(state % 997).encode()
    return bytes(out[:size])


PAYLOADS = {
    "text": text_payload(),
    "text2": text_payload() * 2,
    "empty": b"",
    "zeros": bytes(8 * 1024 * 1024),
    "varied": varied_payload(24 * 1024),
}

FIXED_TIME = 1_700_000_000


def run(command, data=None, cwd=None):
    return subprocess.run(command, input=data, stdout=subprocess.PIPE, check=True, cwd=cwd).stdout


def version(command):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    return result.stdout.decode(errors="replace").strip().splitlines()[0]


def raw_streams(add):
    # Raw streams can only be opened by choosing the format. No wrapper
    # supplies a checksum, dictionary size, or original file name.
    for payload in ("text", "empty", "zeros"):
        data = PAYLOADS[payload]
        compressor = zlib.compressobj(9, zlib.DEFLATED, -15)
        add(f"deflate-raw/{payload}.deflate", payload,
            compressor.compress(data) + compressor.flush())
        add(f"lzma2-raw/{payload}.lzma2", payload,
            run(["xz", "--format=raw", "--lzma2=dict=8MiB", "-c"], data))


def main():
    fixtures = []

    def add(name, payload, data, expected="ok"):
        fixtures.append((name, payload, expected, data))

    work = tempfile.mkdtemp()
    text_path = os.path.join(work, "text.txt")
    with open(text_path, "wb") as handle:
        handle.write(PAYLOADS["text"])
    os.utime(text_path, (FIXED_TIME, FIXED_TIME))

    # gzip: a stored name and time, -n without them, two members, edge sizes.
    add("gzip/named.gz", "text", run(["gzip", "-9", "-c", "text.txt"], cwd=work))
    add("gzip/no-name.gz", "text", run(["gzip", "-n", "-c"], PAYLOADS["text"]))
    single = run(["gzip", "-n", "-c"], PAYLOADS["text"])
    add("gzip/two-members.gz", "text2", single + single)
    add("gzip/empty.gz", "empty", run(["gzip", "-n", "-c"], b""))
    add("gzip/zeros.gz", "zeros", run(["gzip", "-n", "-9", "-c"], PAYLOADS["zeros"]))

    # zlib from CPython's zlib, which links the reference C library.
    add("zlib/text.zz", "text", zlib.compress(PAYLOADS["text"], 9))
    add("zlib/empty.zz", "empty", zlib.compress(b"", 9))
    compressor = zlib.compressobj(9, zlib.DEFLATED, 15, 9, zlib.Z_DEFAULT_STRATEGY, b"preset dictionary")
    add("zlib/dictionary.zz", "text",
        compressor.compress(PAYLOADS["text"]) + compressor.flush(),
        f"needs_dictionary:{zlib.adler32(b'preset dictionary')}")

    raw_streams(add)

    # bzip2
    add("bzip2/text.bz2", "text", run(["bzip2", "-9", "-c"], PAYLOADS["text"]))
    one = run(["bzip2", "-c"], PAYLOADS["text"])
    add("bzip2/two-streams.bz2", "text2", one + one)
    add("bzip2/empty.bz2", "empty", run(["bzip2", "-c"], b""))
    add("bzip2/zeros.bz2", "zeros", run(["bzip2", "-c"], PAYLOADS["zeros"]))

    # XZ: each check type, two streams, stream padding.
    add("xz/crc64.xz", "text", run(["xz", "-c"], PAYLOADS["text"]))
    add("xz/no-check.xz", "text", run(["xz", "--check=none", "-c"], PAYLOADS["text"]))
    add("xz/crc32.xz", "text", run(["xz", "--check=crc32", "-c"], PAYLOADS["text"]))
    add("xz/sha256.xz", "text", run(["xz", "--check=sha256", "-c"], PAYLOADS["text"]))
    stream = run(["xz", "-c"], PAYLOADS["text"])
    add("xz/two-streams.xz", "text2", stream + stream)
    add("xz/padded.xz", "text", stream + bytes(4))
    add("xz/empty.xz", "empty", run(["xz", "-c"], b""))
    add("xz/zeros.xz", "zeros", run(["xz", "-c"], PAYLOADS["zeros"]))

    # LZMA alone, as xz writes it: unknown size and an end marker.
    add("lzma/text.lzma", "text", run(["xz", "--format=lzma", "-c"], PAYLOADS["text"]))
    add("lzma/empty.lzma", "empty", run(["xz", "--format=lzma", "-c"], b""))
    add("lzma/zeros.lzma", "zeros", run(["xz", "--format=lzma", "-c"], PAYLOADS["zeros"]))

    # lzip
    add("lzip/text.lz", "text", run(["lzip", "-c"], PAYLOADS["text"]))
    member = run(["lzip", "-c"], PAYLOADS["text"])
    add("lzip/two-members.lz", "text2", member + member)
    add("lzip/empty.lz", "empty", run(["lzip", "-c"], b""))
    add("lzip/zeros.lz", "zeros", run(["lzip", "-c"], PAYLOADS["zeros"]))

    # Zstandard: with and without the content checksum, two frames, a
    # skippable frame, and a frame that needs a dictionary.
    add("zstd/checksum.zst", "text", run(["zstd", "-q", "--check", "-c"], PAYLOADS["text"]))
    add("zstd/no-checksum.zst", "text", run(["zstd", "-q", "--no-check", "-c"], PAYLOADS["text"]))
    frame = run(["zstd", "-q", "-c"], PAYLOADS["text"])
    add("zstd/two-frames.zst", "text2", frame + frame)
    skippable = struct.pack("<II", 0x184D2A5A, 5) + b"skip!"
    add("zstd/skippable.zst", "text", skippable + frame)
    add("zstd/empty.zst", "empty", run(["zstd", "-q", "-c"], b""))
    add("zstd/zeros.zst", "zeros", run(["zstd", "-q", "-c"], PAYLOADS["zeros"]))
    samples = os.path.join(work, "samples")
    os.mkdir(samples)
    for index in range(300):
        with open(os.path.join(samples, f"{index}.txt"), "wb") as handle:
            handle.write(varied_payload(256 + index)[index % 64:])
    dictionary = os.path.join(work, "dictionary")
    subprocess.run(["zstd", "-q", "--train", "--maxdict=4096", "-o", dictionary]
                   + [os.path.join(samples, name) for name in sorted(os.listdir(samples))],
                   check=True)
    with open(dictionary, "rb") as handle:
        dictionary_id = struct.unpack("<I", handle.read(8)[4:8])[0]
    add("zstd/dictionary.zst", "text",
        run(["zstd", "-q", "-D", dictionary, "-c"], PAYLOADS["text"]),
        f"needs_dictionary:{dictionary_id}")

    # Brotli has no signature; tests open these by their suffix.
    add("brotli/text.br", "text", run(["brotli", "-c"], PAYLOADS["text"]))
    add("brotli/empty.br", "empty", run(["brotli", "-c"], b""))
    add("brotli/zeros.br", "zeros", run(["brotli", "-c"], PAYLOADS["zeros"]))

    # Unix compress: default 16 bits, small tables that fill and clear.
    # Not -b 9: ncompress 5.0 writes 9-bit files that neither it nor gzip
    # decodes, because its encoder and decoder disagree on when a 9-bit
    # table is full.
    add("compress/text.Z", "text", run(["compress", "-c"], PAYLOADS["text"]))
    add("compress/varied-10.Z", "varied", run(["compress", "-b", "10", "-c"], PAYLOADS["varied"]))
    add("compress/varied-12.Z", "varied", run(["compress", "-b", "12", "-c"], PAYLOADS["varied"]))
    add("compress/varied-16.Z", "varied", run(["compress", "-c"], PAYLOADS["varied"]))
    add("compress/zeros.Z", "zeros", run(["compress", "-c"], PAYLOADS["zeros"]))

    out = sys.stdout
    out.write("# Independent single-file stream corpus for #80.\n")
    out.write("# Regenerate with scripts/generate_stream_fixtures.py; see docs/streams.md.\n")
    for command in (["gzip", "--version"], ["bzip2", "--help"], ["xz", "--version"],
                    ["lzip", "--version"], ["zstd", "--version"], ["brotli", "--version"],
                    ["compress", "-V"], ["python3", "--version"]):
        out.write(f"# tool {command[0]}: {version(command)}\n")
    out.write(f"# tool zlib (CPython): {zlib.ZLIB_RUNTIME_VERSION}\n")
    for name, data in PAYLOADS.items():
        out.write(f"# payload {name} {len(data)} {hashlib.sha256(data).hexdigest()}\n")
    for name, payload, expected, data in fixtures:
        out.write(f"{name} {payload} {expected} {data.hex()}\n")


if __name__ == "__main__":
    main()
