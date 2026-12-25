#!/bin/bash
# Make the ARJ, classic ARC and CHM fixtures from files written here, in a
# debian:trixie container with these packages:
#   arj 3.10.22-28, arc 5.21q-15, fp-utils 3.2.2+dfsg-46 (chmcmd), python3
#
#   make_archives.sh OUTPUT_DIRECTORY
set -euo pipefail
export TZ=UTC LC_ALL=C
output=$(mkdir -p "$1" && cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
python3 - <<'P'
# Words from a fixed list, runs and bytes from a fixed generator.
words = "archive fork header stream window offset length table code block name data".split()
state = 12345
def draw():
    global state
    state = (state * 1103515245 + 12345) & 0x7FFFFFFF
    return state >> 16
lines = [" ".join(words[draw() % len(words)] for _ in range(10)) for _ in range(90)]
open("text.txt", "w", newline="\n").write("\n".join(lines) + "\n")
noise = bytes(draw() & 255 for _ in range(1500))
open("noise.bin", "wb").write(noise + b"\x90" * 300 + bytes(range(256)))
open("empty.dat", "wb").close()
page = "\n".join(" ".join(words[draw() % len(words)] for _ in range(12)) for _ in range(1200))
open("long.html", "w", newline="\n").write("<html><body><pre>\n" + page + "\n</pre></body></html>\n")
open("index.html", "w", newline="\n").write('<html><body><a href="sub/long.html">Long page</a></body></html>\n')
P
touch -d '2001-02-03 04:05:06' ./*

for method in 0 1 2 3 4; do
  arj a -y -i -m$method "$output/method$method.arj" text.txt noise.bin empty.dat >/dev/null
done
arj a -y -i -m1 -gsecret "$output/garbled.arj" text.txt >/dev/null
# Two volumes, each at most 12,000 bytes.
cat text.txt text.txt text.txt > three.txt
touch -d '2001-02-03 04:05:06' three.txt
arj a -y -i -m0 -v12000 "$output/volume.arj" three.txt >/dev/null

# Three volumes, of which the last two start with the rest of a file, and two
# volumes with a password.
python3 - <<'P'
state = 54321
def draw():
    global state
    state = (state * 1103515245 + 12345) & 0x7FFFFFFF
    return state >> 16
open("large.bin", "wb").write(bytes(draw() & 255 for _ in range(24000)))
P
touch -d '2001-02-03 04:05:06' large.bin
arj a -y -i -m1 -v12000 "$output/parts.arj" text.txt large.bin noise.bin empty.dat >/dev/null
arj a -y -i -m1 -gsecret -v12000 "$output/locked.arj" noise.bin three.txt large.bin >/dev/null

arc aw "$output/crunched.arc" text.txt noise.bin empty.dat >/dev/null
arc asw "$output/stored.arc" text.txt >/dev/null
arc aqw "$output/squashed.arc" text.txt noise.bin >/dev/null
arc awgsecret "$output/garbled.arc" text.txt >/dev/null

mkdir sub && mv long.html sub/
cat > help.hhp <<P
[OPTIONS]
Compatibility=1.1 or later
Compiled file=$output/pages.chm
Default topic=index.html
Language=0x409 English (United States)
Title=Pages

[FILES]
index.html
sub\\long.html
noise.bin
P
chmcmd help.hhp >/dev/null
sha256sum text.txt noise.bin empty.dat three.txt index.html sub/long.html
cd "$output" && sha256sum ./*
