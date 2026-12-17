#!/usr/bin/env python3
"""Generate the Zstandard dictionary fixtures (#380).

Run inside the pinned Debian image named in docs/streams.md, with zstd
installed. The reference tool trains the dictionary the stream corpus's
zstd/dictionary.zst names, from the same samples with the same settings,
and a second one with another ID, and compresses a payload with the first.
Nothing comes from ArcForge's own writers. The manifest goes to standard
output, in the stream corpus's form:

    # comment lines: the tool and its version
    <fixture> <payload> <expected> <hex>

<expected> is "dictionary:<id>" for a dictionary and "ok" for a frame that
decodes with zstd/dictionary.dict. Normal tests read the committed
tests/fixtures/zstd-dictionary.txt; this script only regenerates it.
"""

import hashlib
import os
import struct
import subprocess
import sys
import tempfile


def text_payload() -> bytes:
    lines = [
        f"{i:04d} ArcForge single-file stream fixture: the quick brown fox jumps over the lazy dog."
        for i in range(120)
    ]
    return ("\n".join(lines) + "\n").encode()


def varied_payload(size: int) -> bytes:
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


def run(command, data=None):
    return subprocess.run(command, input=data, stdout=subprocess.PIPE, check=True).stdout


def train(work, name, maxdict):
    """Train on the samples generate_stream_fixtures.py uses."""
    samples = os.path.join(work, "samples")
    if not os.path.isdir(samples):
        os.mkdir(samples)
        for index in range(300):
            with open(os.path.join(samples, f"{index}.txt"), "wb") as handle:
                handle.write(varied_payload(256 + index)[index % 64:])
    path = os.path.join(work, name)
    subprocess.run(["zstd", "-q", "--train", f"--maxdict={maxdict}", "-o", path]
                   + [os.path.join(samples, entry) for entry in sorted(os.listdir(samples))],
                   check=True)
    with open(path, "rb") as handle:
        data = handle.read()
    return path, data, struct.unpack("<I", data[4:8])[0]


def main():
    text = text_payload()
    with tempfile.TemporaryDirectory() as work:
        path, dictionary, dictionary_id = train(work, "dictionary", 4096)
        _, other, other_id = train(work, "other", 2048)
        assert other_id != dictionary_id
        frame = run(["zstd", "-q", "--check", "-D", path, "-c"], text)
    out = sys.stdout
    out.write("# Zstandard dictionary fixtures for #380.\n")
    out.write("# Regenerate with scripts/generate_zstd_dictionary_fixtures.py; see docs/streams.md.\n")
    version = subprocess.run(["zstd", "--version"], stdout=subprocess.PIPE, check=True)
    out.write(f"# tool zstd: {version.stdout.decode().strip()}\n")
    out.write(f"# payload text {len(text)} {hashlib.sha256(text).hexdigest()}\n")
    out.write(f"zstd/dictionary.dict - dictionary:{dictionary_id} {dictionary.hex()}\n")
    out.write(f"zstd/other.dict - dictionary:{other_id} {other.hex()}\n")
    out.write(f"zstd/with-dictionary.zst text ok {frame.hex()}\n")


if __name__ == "__main__":
    main()
