# Reading small members from a large ZIP64

The [Finder](../finder-archive-mount/README.md), [Explorer](../explorer-archive-folder/README.md)
and [Linux](../linux-archive-folder/README.md) studies for
[#1](https://github.com/stokaro/arcforge/issues/1) each need fast lookups and
repeated reads. This measures the shared library. It does not mount a volume
or time a file manager.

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
