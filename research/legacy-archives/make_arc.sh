#!/bin/bash
# Make the classic ARC fixtures of the reader from files written here, in a
# debian:trixie container with arc 5.21q-15, nomarch 1.4-7 and python3.
#
#   make_arc.sh OUTPUT_DIRECTORY
#
# arc writes methods 2, 3, 4, 8 and 9. The others come from make_old_arc.py,
# and arc and nomarch check them here.
set -euo pipefail
export TZ=UTC LC_ALL=C
scripts=$(cd "$(dirname "$0")" && pwd)
output=$(mkdir -p "$1" && cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
python3 - <<'P'
words = "archive fork header stream window offset length table code block name data".split()
state = 12345
def draw():
    global state
    state = (state * 1103515245 + 12345) & 0x7FFFFFFF
    return state >> 16
def text(count):
    lines = (" ".join(words[draw() % len(words)] for _ in range(10)) for _ in range(count))
    return "\n".join(lines).encode() + b"\n"
def write(name, data):
    with open(name, "wb") as file:
        file.write(data)
# The same text as in the other fixtures.
write("text.txt", text(90))
# Runs, which are shorter packed than as codes.
write("runs.bin", b"".join(bytes([draw() & 255]) * (4 + draw() % 200) for _ in range(40)))
# Few values without repeats, where a code for each byte is the shortest.
def rare():
    bits = draw()
    ones = 0
    while bits & 1 and ones < 12:
        bits >>= 1
        ones += 1
    return 65 + ones
write("skew.bin", bytes(rare() for _ in range(3000)))
# Data that changes, so that methods 8 and 9 clear their tables, and that is
# long enough to fill the tables of methods 5 to 7.
write("mixed.txt", text(500) + bytes(97 + draw() % 26 for _ in range(12000)) + text(300))
write("noise.bin", bytes(draw() & 255 for _ in range(1500)) + b"\x90" * 300 + bytes(range(256)))
write("empty.dat", b"")
P
touch -d '2001-02-03 04:05:06' ./*

arc aw "$output/crunched.arc" text.txt runs.bin skew.bin mixed.txt noise.bin empty.dat >/dev/null
arc aqw "$output/squashed.arc" text.txt mixed.txt >/dev/null
arc asw "$output/stored.arc" text.txt empty.dat >/dev/null
# One file with a password beside one without.
arc aw "$output/garbled.arc" text.txt >/dev/null
arc awgsecret "$output/garbled.arc" mixed.txt >/dev/null
python3 "$scripts/make_old_arc.py" "$output" text.txt noise.bin mixed.txt

# This arc crashes on what it wrote with method 4, and nomarch has no method 7.
for name in squashed stored method1 method5 method6 method7; do
  arc t "$output/$name.arc" >/dev/null
done
for name in crunched squashed stored method1 method5 method6; do
  nomarch -t "$output/$name.arc" >/dev/null
done
chmod 644 "$output"/*.arc
arc v "$output/crunched.arc"
sha256sum text.txt runs.bin skew.bin mixed.txt noise.bin empty.dat
cd "$output" && sha256sum ./*.arc
