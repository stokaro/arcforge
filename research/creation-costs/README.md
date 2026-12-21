# Verified archive creation

[Results](../../docs/verification/ouch-comparison.md#creating-archives-with-verification) · [Storage and worker limits](../../docs/architecture.md#creating-zip-and-tar-archives)

The CLI reads the completed archive and publishes it only after verification.
These experiments isolate two changes. A text report for a TAR no longer
needs a second pass to open a browsable document. A ZIP can compress several
files at once. All measurements include the CLI's normal verification and
publication work. The separate reader checks run outside the timers.

| Measurement | Linux x86-64 | macOS ARM64 |
| --- | --- | --- |
| Reference inventory and independent reader versions | [readers-baseline.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/readers-baseline.json) | [readers-baseline.json](../../docs/verification/ouch-comparison/creation/macos-arm64/readers-baseline.json) |
| Serial writer comparison | [compare-c5.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/compare-c5.json) | [compare-c5.json](../../docs/verification/ouch-comparison/creation/macos-arm64/compare-c5.json) |
| Instrumented builds | [phases-c5.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/phases-c5.json) | [phases-c5.json](../../docs/verification/ouch-comparison/creation/macos-arm64/phases-c5.json) |
| Two blocks with ouch | [direct-c5.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/direct-c5.json) | [direct-c5.json](../../docs/verification/ouch-comparison/creation/macos-arm64/direct-c5.json) |
| TAR, 3,214 entries | [scale-c3-3214.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/scale-c3-3214.json) | [scale-c3-3214.json](../../docs/verification/ouch-comparison/creation/macos-arm64/scale-c3-3214.json) |
| TAR, 100,000 entries | [scale-c3-100000.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/scale-c3-100000.json) | [scale-c3-100000.json](../../docs/verification/ouch-comparison/creation/macos-arm64/scale-c3-100000.json) |
| TAR, 1,000,000 entries | [scale-c3-1000000.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/scale-c3-1000000.json) | [scale-c3-1000000.json](../../docs/verification/ouch-comparison/creation/macos-arm64/scale-c3-1000000.json) |
| ZIP worker limits | [zp-stable.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/zp-stable.json) | [zp-stable.json](../../docs/verification/ouch-comparison/creation/macos-arm64/zp-stable.json) |
| ZIP, 100 short trials | [zp-tiny-100.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/zp-tiny-100.json) | [zp-tiny-100.json](../../docs/verification/ouch-comparison/creation/macos-arm64/zp-tiny-100.json) |
| ZIP64 count boundary | [zp-zip64.json](../../docs/verification/ouch-comparison/creation/linux-x86_64/zp-zip64.json) | [zp-zip64.json](../../docs/verification/ouch-comparison/creation/macos-arm64/zp-zip64.json) |

## Inputs and revisions

Use the [Rust fixture and comparison tools](../../docs/verification/ouch-comparison.md#reproduce).
The public Rust 1.65.0 tree comes from commit
`897e37553bba8b42751c67658967889d11ecd120`. Prepare `rust/` from the
clean checkout without `.git`, and `compiler/` from its compiler subtree. The inventories
in [validate.py](validate.py) pin the contents, names, link targets and
entry types. The reference archives record the timestamps and modes on
each run's own volume. A fresh export can have different timestamps.
Use a case-sensitive directory for the original full tree if needed.

Both hosts ran native release builds with Rust 1.100.1, the committed lockfile
and default CLI features. Linux used an x86-64 Xeon E-2276G with six CPUs
available to a Debian 13 container. macOS 27.2.1 used an M3 Pro with 11 CPU
cores, 36 GB of RAM and an external APFS volume. Use Python 3, GNU tar,
bsdtar, Info-ZIP unzip and ouch 0.8.3. On macOS GNU tar is `gtar`. These
are single-machine comparisons, with other load present. The 1-minute load
averages in the ZIP files bracket each series.

| Variable | Release | Purpose |
| --- | --- | --- |
| `OLD` | `3e3953325` | Before the creation changes. The Linux timing baseline used `1c9bbae94`, which differs in extraction only. |
| `PAGED` | `102867073` | First paging implementation. The three synthetic TAR pairs use this revision. |
| `SERIAL` | `ba72c3f7a` | Includes the root exclusion fix, empty-page release, buffered writer and smaller read buffers. Used for the serial and phase comparisons. |
| `ORDERED` | `f04e27aaf` | ZIP worker change, tested on Linux from an export with the same production sources. macOS used `7538167bb`, which adds tests and these drivers. |

The large synthetic pairs predate the final small-buffer change. In particular,
the million-entry pair is evidence for paging. Use the same drivers with
the latest executable to check later changes. For the 1,000,000-entry Linux
pair, seven attempts to observe the old process's file descriptors at startup
were unavailable. The raw sample count records this gap. The two archive
writes and reader checks finished before a later pause during cleanup.

## Build the CLIs

Start from the repository root. Set `WORK` to a fresh absolute scratch
directory with adequate space on the measurement volume. Set `RUST_CLONE` to
the clean Rust 1.65.0 checkout used by the comparison driver. Run each build in its own export so a probe or
a stale build cannot affect the neighboring executable.

```sh
set -eu
S="$PWD/research/creation-costs"
D="$WORK/fixtures"
mkdir "$D"
python3 -B - "$D" "$RUST_CLONE" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "scripts")
from benchmark_ouch_comparison import make_inputs
make_inputs(Path(sys.argv[1]), Path(sys.argv[2]))
PY
build() {
  src="$WORK/$1-source"
  mkdir "$src"
  git archive "$2" > "$WORK/$1.tar"
  tar -xf "$WORK/$1.tar" -C "$src"
  (
    cd "$src"
    if test "$3" = markers; then python3 -B "$S/observe.py"; fi
    CARGO_TARGET_DIR="$src/target" cargo build --locked --release -p arcforge-cli
    cp target/release/afc "$WORK/$1"
  )
}
build old 3e3953325 ordinary
build paged 102867073 ordinary
build serial ba72c3f7a ordinary
build ordered f04e27aaf ordinary
build old-markers 3e3953325 markers
build serial-markers ba72c3f7a markers
OLD="$WORK/old"
PAGED="$WORK/paged"
SERIAL="$WORK/serial"
ORDERED="$WORK/ordered"
OUCH="$(command -v ouch)"
```

## Verify and measure

Run with the same permissions, time zone and volume for all commands.
Archive checks fail if the reference changes or an input does not match.
Set `TMPDIR` to a private directory outside the input trees. An output
redirection creates a new file for each completed series.

```sh
unset ARCFORGE_ZIP_THREADS
(
  cd "$D"
  "$OLD" create baseline.tar rust
  "$OLD" create baseline.tar.gz compiler
  "$OLD" create baseline.zip compiler
)
python3 -B "$S/validate.py" --root "$D" > "$WORK/readers-baseline.json"
python3 -B "$S/compare.py" --root "$D" --old "$OLD" --new "$SERIAL" > "$WORK/compare-c5.json"
python3 -B "$S/compare.py" --root "$D" --old "$WORK/old-markers" --new "$WORK/serial-markers" \
  --rounds 6 --phases > "$WORK/phases-c5.json"
python3 -B "$S/direct.py" --root "$D" --old "$OLD" --new "$SERIAL" --ouch "$OUCH" > "$WORK/direct-c5.json"
for n in 3214 100000 1000000; do
  python3 -B "$S/scale.py" --root "$D" --before "$OLD" --cli "$PAGED" \
    --entries "$n" --output "$WORK/scale-c3-$n.json"
done
python3 -B "$S/edge_cases.py" --root "$D" --cli "$SERIAL"
python3 -B "$S/parallel.py" --root "$D" --before "$SERIAL" --cli "$ORDERED" \
  --ouch "$OUCH" > "$WORK/zp-stable.json"
python3 -B "$S/parallel.py" --root "$D" --before "$SERIAL" --cli "$ORDERED" \
  --ouch "$OUCH" --case tiny --rounds 100 > "$WORK/zp-tiny-100.json"
python3 -B "$S/zip64_count.py" --root "$D" --before "$SERIAL" --cli "$ORDERED" > "$WORK/zp-zip64.json"
```

The scale driver creates up to a million directory entries, two complete
archives and independent extraction trees. Check available disk space and
inodes first. Each run uses a private temporary directory. The edge cases
include a wide directory, a large link set, and creation from a directory
that contains the configured scratch root.

## Read the measurements

- [compare.py](compare.py) alternates two executables. [direct.py](direct.py)
  shuffles all six orders for three commands in each block. Both read the
  CLI's child process usage through `wait4`. Each output is compared with the
  reference before the next trial. The competitor's output is compared by
  inventory, since the archive encoding can differ.
- [observe.py](observe.py) changes only the exported Rust sources for the two
  marker builds. A phase holds elapsed nanoseconds since the previous marker,
  resident KiB and peak KiB when available. macOS uses the RSS reported by
  `ps` and leaves the last field zero. `sync_ns` is the sequence of observed
  storage sync durations. The private byte counters track live bytes,
  high-water bytes and cumulative writes. The instrumentation adds overhead.
  Use the unmodified pair for end-to-end comparisons.
- [scale.py](scale.py) compares serial outputs byte for byte and validates
  every entry with Python, GNU tar and bsdtar. The Linux private-file sample
  includes open files even after unlink. It can miss short-lived files.
  `scratch_items_left` counts payloads, symlinks and sessions after exit.
- [parallel.py](parallel.py) checks the source tree, records exact order,
  runs a separate disk-sampling and reader pass and requires every `afc`
  output to equal the first serial output by digest. The synthetic cases are
  a mix of small files with two streaming members, 64 incompressible files,
  one 12 MiB file and five tiny text files. Named files are sampled every
  2 ms and deduplicated by device and inode.
- [zip64_count.py](zip64_count.py) checks the ZIP64 locator and both entry
  counts directly, reads every file with Python and runs `unzip -tqq`.
  It also checks that forcing classic size mode refuses publication and
  leaves no stage or session. The test crosses the entry-count limit only.
