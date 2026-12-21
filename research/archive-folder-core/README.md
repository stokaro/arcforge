# Reading small members from a large ZIP64

The [Finder](../finder-archive-mount/README.md), [Explorer](../explorer-archive-folder/README.md)
and [Linux](../linux-archive-folder/README.md) studies for
[#1](https://github.com/stokaro/arcforge/issues/1) each need fast lookups and
repeated reads. This measures the shared library. It does not mount a volume
or time a file manager.

## Name lookup and one read session on Windows

On December 21, 2026, both Windows targets read 1,003 members per trial from
an open session. A new session failed with `LimitExceeded` under the same
4,096-byte limit. Every reused read returned its expected bytes. A repeated
directory scan would have exhausted that budget. This is a library test.
Explorer integration and the Finder provider have their own acceptance tests.

[Windows run](https://github.com/stokaro/arcforge/actions/runs/50810841430) ·
[Individual samples and input hashes](windows-sessions.json) ·
[Driver](measure_profiles.py) · [Reader](check.rs)

| Windows target | Layout | List ZIP | Build index | Start session | 1,000 reads | p50 per read | p95 per read |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Server 2025 x64 | 1,000 × 100 | 634.9 ms | 98.9 ms | 181.8 ms | 551.7 ms | 519.7 µs | 759.1 µs |
| Server 2025 x64 | 1 × 100,000 | 648.4 ms | 103.3 ms | 180.7 ms | 533.7 ms | 510.5 µs | 609.0 µs |
| 11 ARM64 | 1,000 × 100 | 540.7 ms | 45.3 ms | 170.9 ms | 276.3 ms | 272.7 µs | 293.1 µs |
| 11 ARM64 | 1 × 100,000 | 541.7 ms | 52.5 ms | 171.3 ms | 275.6 ms | 272.5 µs | 290.0 µs |

The hosts ran Windows Server 2025 Datacenter (build 26100) and Windows 11
Enterprise (build 26200), with Rust 1.100.1 in release mode. The driver
warms both fixtures once, then alternates the order over three measured
trials. Each cell is the median of those trials. The two rightmost columns
take the median of each trial's percentile. The 1,000-read total includes
content comparisons. Each individual timer covers open and read.

Each process looks up every child in the Windows profile by its displayed
name, uppercase spelling and original entry ID. It starts a single session
with a full directory budget, checks the last, first and middle members
with the smaller budget, drops the snapshot and reads 1,000 more members
in the fixed order `(i × 7919 + 877) mod 100000`. The no-profile command
below for the original Apple silicon comparison also times one-off previews.

Run in a disposable checkout with Python 3.11 or newer. Use the native
Rust toolchain on each Windows host.

```powershell
Copy-Item research/archive-folder-core/check.rs crates/core/examples/check_folder_profile.rs
cargo build --locked --release -p arcforge-core --example check_folder_profile
python -B research/archive-folder-core/measure_profiles.py target/release/examples/check_folder_profile.exe windows
```

### Unicode spelling on disk and in a ZIP

On macOS 27.3, the [APFS comparison](check_names.py) created a directory and
a file for each spelling of ten names, including Korean, Greek, Vietnamese
and reordered combining marks. All 20 paths resolved to the same file on
APFS and to the expected entry ID in the ZIP via the C library. Each pair
was tested in both directions, composing and decomposing both components.
The test volume also folded case. ArcForge's Mac index stays case-sensitive
so that a case change alone does not hide a distinct archive entry.

[The C client](../../crates/ffi/tests/c/arcforge_test.c) puts two UTF-8
spellings of `München.txt` with different contents in the **same** directory.
The Mac profile accepts the opposite spelling for both the original and the
numbered alias. The Windows profile accepts their uppercase spellings. The
Linux profile distinguishes the two original byte strings. All six lookups
must reach the right ordinal and read the matching payload. The C program
runs during package verification. To compare a local APFS volume, set
`TMPDIR` to an existing scratch directory on that volume.

```sh
cargo build --locked -p arcforge-ffi
python3 -IB research/archive-folder-core/check_names.py "${CARGO_TARGET_DIR:-target}/debug/liblibarcforge.dylib"
```

## Results on Apple silicon

On December 20, 2026, the release core at `3e81efaa3` ran on an M3 Pro
with 11 CPU cores and 36 GB RAM, macOS 27.2.1, external APFS, Rust 1.100.1.
Each fixture held 100,000 small files with patterned contents and implicit
directories. Both used the ZIP Stored method. The index used Mac name rules.
All 100,000 entries had to be reachable by both name and original ordinal.
The program also checked the exact contents of every file it read.

| Median duration in milliseconds | 1,000 folders of 100 files | One folder of 100,000 files |
| --- | ---: | ---: |
| Open and list the archive | 289.512 | 290.759 |
| Build the folder index | 35.318 | 39.795 |
| Walk the tree and look up every member | 4.597 | 13.569 |
| Start one reusable read session | 89.171 | 88.346 |
| Open and read one file through an independent preview | 84.851 | 85.106 |
| Open and read one file through the existing session | 0.143 | 0.144 |
| Open and read 1,000 distinct files in the session | 128.789 | 128.873 |

A one-off preview still pays for a directory check. Starting the reusable
session costs about as much as that check. The savings come on subsequent
opens. The session keeps the checked listing and validates the specific
header, descriptor and source on use. A partial read does not check the
whole member's CRC. These measurements do not predict the cost of
decompression, cold storage or crossing a filesystem boundary.

After a warm-up, five trials alternated the order of the layouts. The
single-file rows are medians across 15 reads per layout, of the last, first
and middle members. Each pair used the session first and the independent
preview second. The other rows are medians of five measurements per layout.
The 1,000-file row includes opening, reading, checking contents and dropping
the individual handles. [Raw observations](results.json) include the
one-minute load before and after each trial (6.16 to 6.55). No Cargo, rustc,
xtask or hyperfine process was observed at these checks. This was a warm
filesystem measurement on a shared machine.

## Reproduce

Run from the root of a clean checkout on macOS with Bash or zsh and the
pinned toolchain. Use a new target directory. The explicit search paths
below use Cargo's Rust 1.100.1 build layout.

```bash
set -eu
out=$(mktemp -d)
src=research/archive-folder-core
python3 -B "$src/make_fixtures.py" "$out"
CARGO_TARGET_DIR="$out/target" cargo build --locked --release -p arcforge-core
r="$out/target/release"
search=()
for d in "$r"/build/*/*/out; do
  search+=("-L" "dependency=$d" "-L" "native=$d")
done
rustc "${search[@]}" -C opt-level=3 -C lto=thin -C codegen-units=1 --edition 2024 \
  --extern arcforge_core="$r/libarcforge_core.rlib" "$src/check.rs" -o "$out/read-members"
cd "$out"
./read-members tree.zip
./read-members flat.zip
for n in 1 2 3 4 5; do
  order=(tree flat)
  if (( n % 2 == 0 )); then order=(flat tree); fi
  for layout in "${order[@]}"; do
    /usr/bin/time -lp ./read-members "$layout.zip" >"$layout-$n.txt" 2>&1
  done
done
```

An output label ending in `_us` means microseconds and `_ns` means
nanoseconds. The peak footprint is for the process including the opened
archive, read session and index. It does not isolate index storage.

## Small Deflate reads

A file manager opening a succession of small compressed files can pay for
a directory recheck on every open. The [decoded cache](../../docs/library.md#reading-compressed-members)
checks the listing once. It then verifies the selected member and the
source on each preparation. A read from a prepared copy checks the source
and private file again.

On the same Mac, the release core at `2b24557ac` read the same 136-byte
payload shape at two archive sizes. A ZIP with 100,000 entries took
longer to list and start. After that, preparing a new member took about
2.4 ms at that size, and a repeat read took about 51 microseconds. The
existing independent preview path includes two archive checks. This
comparison measures the API for file managers, not an improvement to
the existing desktop Preview command.

| Median duration in milliseconds | 1,000 files | 100,000 files |
| --- | ---: | ---: |
| Open and list | 3.316 | 298.628 |
| Start the cache | 1.106 | 96.422 |
| Prepare and read an independent preview | 4.036 | 181.595 |
| Prepare and read a new cache entry | 2.224 | 2.409 |
| Repeat read, median within each group | 0.051 | 0.051 |
| Repeat read, 95th percentile within each group | 0.062 | 0.061 |

[Measurements](deflate.json) cover five runs at each size, after one
warm-up per size. Each run uses six different members and a cache limited
to two files and 272 bytes, so it has to evict earlier copies. The first
two rows each have five observations per size. The next two each have 30.
Each of the last two rows is the median of 30 group statistics. Each group
contains 100 reads, ranked from fastest to slowest, with ranks 50 and 95
recorded. The probe checks every byte, verifies the file and byte bounds
after each preparation and requires zero stream bytes on reuse. Preparing
a new entry reported 157 to 160 stream bytes at both sizes. That counter
excludes setup and filesystem metadata.

The one-minute load ranged from 6.18 to 6.59. No Cargo, rustc, xtask or
hyperfine process was observed before or after a timed run. Both inputs
and the private files were on the same external APFS volume. Each process
left the per-user temporary root empty. ZIP64 covers the larger listing.
These results do not predict the cost of seeking inside a solid block.

### Reproduce the Deflate check

From the repository root use the `out`, `src`, `r` and `search` variables
from [Reproduce](#reproduce) after building the release library. Use a
fresh directory on the same volume for the private copies.

```bash
python3 -B "$src/make_deflated.py" "$out"
rustc "${search[@]}" -C opt-level=3 -C lto=thin -C codegen-units=1 --edition 2024 \
  --extern arcforge_core="$r/libarcforge_core.rlib" "$src/read_deflated.rs" -o "$out/read-deflated"
cd "$out"
mkdir -m 700 scratch
export TMPDIR="$PWD/scratch"
for n in 0 1 2 3 4 5; do
  order=(1000 100000)
  if (( n > 0 && n % 2 == 0 )); then order=(100000 1000); fi
  for count in "${order[@]}"; do
    ./read-deflated "deflate-$count.zip" > "trial-$n-$count.log"
    test -z "$(find scratch -type f -print -quit)"
  done
done
```

Each log line gives a metric, an archive size or entry ordinal, and the
value. Trial 0 is the warm-up. In `deflate.json` the arrays within each
sample follow the order of `ids`. Recompressing the synthetic files with
a different zlib release can change the archive digests.
