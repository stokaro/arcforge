# Reading the last file of a solid 7z archive

The [folder study](../README.md#speed) found a 40% gap between
ArcForge and libarchive for one small file at the end of a solid stream.
This follow-up removes the filesystem and the file manager, then removes
the 7z reader as well. On Linux x86-64, almost the entire gap shows up
in the LZMA2 decoder alone.

On ARM64, asking the compiler to inline
[`LengthCoder::decode`](../../../vendor/lzma-rust2/src/decoder.rs)
reduced the median extraction time by 4.9% on Linux and 3.8% on macOS
for this input. The Linux result held in all twelve pairs. Keep the
hint on ARM64. The x86-64 builds keep the compiler's default decision.
The change leaves the decoding algorithm, checksums, dictionary and
memory limits alone.

The [next comparison](decisions.md) tests fixed-size forward trees on
ARM64 and different branches on x86-64, starting with this version of
the decoder. It includes the raw samples and the remaining time gap.

## Results

On December 21, 2026, Rust 1.100.1 built the release CLI twice, from
`32e8abdb638ee1c05bf372fe27d4fe154c774673` and with the inline hint.
The standalone reader uses the same source with only the `std` feature.
The test requests `zz/last.txt`, a 64 KiB file following 100 two-MiB
text files in a single block. Both builds use the same archive on each
machine. The compressed stream has 25,964,122 bytes. It expands to
209,780,736 bytes.

Median elapsed time in milliseconds, including process startup. A pair
is the old build and the new build in the same round. The last column
counts faster extractions of the last file.

| Host and raw observations | Last file, before → after | Raw block, before → after | First file, before → after | Faster pairs |
| --- | ---: | ---: | ---: | ---: |
| [Debian 12 ARM64](linux-arm64.json) | 625.8 → 595.2 | 644.1 → 600.1 | 10.0 → 9.2 | 12/12 |
| [macOS 27.3, M3 Pro](macos-arm64.json) | 869.8 → 836.7 | 944.9 → 928.4 | 21.5 → 21.6 | 8/12 |
| [Debian 13 x86-64](linux-x64.json) | 861.9 → 865.0 | 842.7 → 837.7 | 16.9 → 18.4 | 5/12 |

The Linux hosts ran the trials in containers. The Mac was busy (one-minute
load 15.66 to 18.57). Its median CPU time for the last file went from
851.8 to 811.6 ms, lower in 11 of the 12 pairs. All trials used warm files
and one process at a time, two warm-ups and twelve timed rounds reversing
the order every round. Each JSON pair records wall and child CPU time in
milliseconds. These are measurements of one workload. In particular,
small differences for the first file include the cost of starting a process.

## Where the time goes

| Host | Full archive with `bsdtar` | Raw block with `xz` | Raw block with ArcForge's decoder after the change |
| --- | ---: | ---: | ---: |
| Debian 12 ARM64 | 660.0 | 633.9 | 600.1 |
| macOS 27.3 ARM64 | 828.9 | 876.9 | 928.4 |
| Debian 13 x86-64 | 644.0 | 617.3 | 837.7 |

On x86-64 the raw readers differ by 220 ms. A separate Callgrind 3.24.0
run on the unmodified reader, with line tables and branch simulation,
attributed 67.3% of 8.89 billion simulated instructions to two locations in
[`range_dec.rs`](../../../vendor/lzma-rust2/src/range_dec.rs). One was
inside the length model. Instruction counts identify where to experiment,
but they do not measure elapsed time. In a separate x86-64 trial,
forcing inlining helped one small test executable. The actual CLI went
from 856.0 to 851.0 ms, then 859.9 to 858.8 ms in 16 more pairs, and the
standalone reader slowed down. That result did not justify forcing the
hint there. A faster x86-64 decoder is still an open performance question.

`bsdtar -xOf payload.7z` returned the complete stream correctly on every
host. Asking the installed libarchive 3.6.2 or 3.7.4 for just the last
file failed. The table therefore times a full sequential stream to the
null device. It is a different operation from `afc` verifying and writing
one selected member. The raw comparison uses identical input and output
for both readers. Both standalone programs write every decoded byte to
the null device during timing.

As a cross-check, 7-Zip 26.02 and libarchive 3.8.9 on Linux ARM64 both
returned the correct last file from the ArcForge fixture. With an
independent single-block archive of the same files created by 7-Zip
26.02, libarchive 3.7.4 again failed the selective read while ArcForge
returned the expected file. The study keeps the original archive format.

## Repeat the comparison

Use a clean checkout on Linux or macOS with the pinned Rust compiler, the
[CLI build prerequisites](../../../docs/development.md), Python 3.11 or later
with `lzma`, `bsdtar` and `xz`. Run from the repository root. Build both
pairs on the same host, then let other workloads settle. This script uses
a second source tree to keep the unmodified decoder separate. Set
`BASE` to the checkout of the baseline if it already exists locally.
Allow space for two release builds and at least 1 GiB of scratch space.

```bash
set -euo pipefail
out=$(mktemp -d)
study="$PWD/research/linux-archive-folder/solid"
if test -z "${BASE:-}"; then
    BASE="$out/baseline"
    mkdir "$BASE"
    git archive 32e8abdb638ee1c05bf372fe27d4fe154c774673 | tar xf - -C "$BASE"
fi

build_pair() (
    cd "$1"
    bin="$out/$2"
    mkdir "$bin"
    CARGO_TARGET_DIR="$bin/target" cargo build --release --locked -p arcforge-cli
    cp "$bin/target/release/afc" "$bin/afc"
    rustc --edition 2024 --crate-name lzma_rust2 --crate-type rlib \
        -C opt-level=3 -C codegen-units=1 -C embed-bitcode=yes \
        --cfg 'feature="std"' -o "$bin/liblzma_study.rlib" vendor/lzma-rust2/src/lib.rs
    rustc --edition 2024 -C opt-level=3 -C codegen-units=1 -C lto=thin \
        --extern lzma_rust2="$bin/liblzma_study.rlib" \
        "$study/read_block.rs" -o "$bin/read-block"
)
build_pair "$BASE" before
build_pair "$PWD" after
python3 -IB "$study/measure.py" "$out/after/afc" "$out/after/read-block" \
    "$out/trial.json" --rounds 12 --compare "$out/before/afc" "$out/before/read-block"
echo "$out/trial.json"
```

[measure.py](measure.py) builds a fresh archive with the second CLI from
the [shared fixture](../make_fixtures.py). It locates the end of the raw
stream with Python's LZMA2 decoder, checking the concatenated contents of
all 101 files as it goes. It checks both [standalone readers](read_block.rs),
`xz` and the full `bsdtar` stream against the input before timing them.
Each CLI extraction uses a fresh directory. The script compares the
selected file after every run. Omitting `--compare` measures just one
build. The fixed offset, single stream, 1 MiB dictionary and lack of
other filters are properties of this fixture alone.
