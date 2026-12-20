# Extracting with metadata on Linux x86_64

[Issue #890](https://github.com/stokaro/arcforge/issues/890) asks how much
time and how many system calls it takes to keep file and folder metadata.
These runs use the same Rust 1.65.0 commit, tree inventories and commands
as [the original comparison](../../../ouch-comparison.md#reproduce).
The host is a six-thread Intel Xeon E-2276G with 15 GiB of RAM, Debian 13,
Linux 7.0.0-42-generic and OverlayFS. All afc executables are release builds
from the locked workspace. The reports include the tool versions, binary
digests, input digests, load samples, output checks and timing summaries.

## What changed

| Source | Change | TAR | TAR.GZ | ZIP |
| --- | --- | ---: | ---: | ---: |
| `48054550e` | Baseline | 817,076 | 61,232 | 93,628 |
| `a2db0cd03` | Reuse directory staging and read back fields together | 547,476 | 42,050 | 76,607 |
| `d14f3c2b5` | Borrow the checked parent handle | 528,471 | 39,786 | 68,182 |
| `c67cf5e0d` | Create streamed files by relative path | 454,860 | 35,470 | 68,181 |
| `1c9bbae94` | Combine Linux inheritance checks | 427,703 | 32,218 | 64,941 |
| `000d27624` | Encode ZIP names and check short headers with less work | 427,703 | 32,229 | 64,941 |

[All 36 strace summaries and independent output checks](calls.json) pair
one normal extraction with one preserving extraction for each format and
revision. Each column above counts calls across all threads for the latter.
The ZIP, TAR and gzip bytes stay fixed across revisions in these traces.
The three counts without preservation on the last revision are 346,184, 22,448 and 46,200. A
trace includes process startup and teardown. Wall-time measurements below
run separately without tracing.

The first change borrows the open handle for time and mode changes. One
read-back checks both results and can report either field independently.
A new destination can share a private staging folder for directories on
compatible volumes. Each directory still has its own exclusive publication
and identity check. Existing destinations and incompatible parents stay
on the previous path. On Linux the check reads current mount, group and
inheritance data from both sides on each use.

The streamed TAR path can create a regular file beneath the opened root
in one no-follow operation, including the final exclusive create. This
requires a recorded parent identity. If a partial write needs cleanup,
the named parent and the file must still match. Platforms without the
operation keep the component walk. The ZIP change reuses the byte-to-hex
encoder for names and extra fields and avoids zeroing a 16 KiB block to
check a short header. It checks the same bytes on every pass.

## Time and variation

Hyperfine 2.0.0 used four warmups, no shell and its default sample count.
Each cell gives the mean in milliseconds and the sample coefficient of
variation. The last column compares the two regular, non-quiet commands
with metadata enabled for afc.

| Build and format | afc default | afc with metadata | ouch | afc with metadata / ouch |
| --- | ---: | ---: | ---: | ---: |
| [48054550e · TAR](before/tar-extract.json) | 2097.6 (1.5%) | 3331.5 (2.1%) | 2766.1 (2.6%) | 1.204 |
| [48054550e · TAR.GZ](before/tar.gz-extract.json) | 141.2 (4.0%) | 245.6 (1.6%) | 210.5 (4.2%) | 1.167 |
| [48054550e · ZIP](before/zip-extract.json) | 253.5 (9.4%) | 364.6 (1.1%) | 261.8 (3.7%) | 1.392 |
| [c67cf5e0d · TAR](after-fast/tar-extract.json) | 2200.6 (5.2%) | 2550.5 (1.7%) | 2800.5 (2.4%) | 0.911 |
| [c67cf5e0d · TAR.GZ](after-fast/tar.gz-extract.json) | 141.9 (3.4%) | 184.2 (2.8%) | 215.3 (4.0%) | 0.855 |
| [c67cf5e0d · ZIP](after-fast/zip-extract.json) | 240.9 (1.2%) | 304.1 (1.7%) | 264.1 (3.1%) | 1.151 |
| [1c9bbae94 · TAR](after-fused/tar-extract.json) | 2111.5 (1.3%) | 2485.1 (1.6%) | 2794.1 (2.0%) | 0.889 |
| [1c9bbae94 · TAR.GZ](after-fused/tar.gz-extract.json) | 142.5 (4.2%) | 177.1 (3.3%) | 212.1 (3.0%) | 0.835 |
| [1c9bbae94 · ZIP](after-fused/zip-extract.json) | 243.8 (2.2%) | 294.7 (1.1%) | 269.4 (3.5%) | 1.094 |
| [000d27624 · TAR](after-zip1/tar-extract.json) | 2093.6 (2.3%) | 2450.6 (1.9%) | 2744.2 (1.8%) | 0.893 |
| [000d27624 · TAR.GZ](after-zip1/tar.gz-extract.json) | 140.5 (3.9%) | 173.4 (3.5%) | 209.9 (3.0%) | 0.826 |
| [000d27624 · ZIP](after-zip1/zip-extract.json) | 245.7 (8.9%) | 289.0 (4.4%) | 261.4 (2.5%) | 1.106 |

The last ZIP ratio of 1.106 missed the 1.10 goal. The intermediate
1.094 estimate and the additional fixed-input run below both land
inside the goal. The normal ZIP command had 8.9% variation in the last
run. The TAR and TAR.GZ results both cleared the goal. The driver regenerates the archives
for each invocation. The TAR and TAR.GZ digests match. The Info-ZIP files
can differ byte for byte. All four ZIPs have 6,359,222 bytes, 2,487 entries
and the same contents and compression methods.

- [48054550e report](before/report.json) including the creation baseline
- [c67cf5e0d report](after-fast/report.json)
- [1c9bbae94 report](after-fused/report.json)
- [000d27624 report](after-zip1/report.json)

### One fixed ZIP in every order

The two sets used the same ZIP bytes. For each set, list all permutations
of the four commands in the order shown below. Shuffle the 24 groups with Python
`random.Random(890).shuffle`. Repeat the first four groups once as warmups
before the 24 measured groups. Each elapsed time covers the subprocess
from launch through exit, with both output streams discarded. Clean up
the trial tree outside the timed interval. Check the first and last group
against independent inventories, including afc file and folder metadata.

- `afc extract input.zip -o trial --preserve-metadata` at each of two revisions
- `ouch decompress input.zip --dir trial`
- `ouch decompress --quiet input.zip --dir trial`

| [First set](fixed-zip.json) | Mean, ms | Median, ms | Std. dev., ms |
| --- | ---: | ---: | ---: |
| 48054550e (previous) | 363.44 | 359.85 | 17.07 |
| 1c9bbae94 (fused) | 292.70 | 293.24 | 5.91 |
| ouch | 261.17 | 258.26 | 11.03 |
| ouch quiet | 256.94 | 254.84 | 9.48 |

| [Second set](fixed-zip1.json) | Mean, ms | Median, ms | Std. dev., ms |
| --- | ---: | ---: | ---: |
| 1c9bbae94 (fused) | 298.39 | 293.30 | 17.70 |
| 000d27624 (zip1) | 282.72 | 281.94 | 4.52 |
| ouch | 260.23 | 256.12 | 9.99 |
| ouch quiet | 260.73 | 258.63 | 7.51 |

For a sensitivity check, resample 24 **whole groups** with replacement
10,000 times from each set, using Python's `random.Random(890).choices`.
Sort the ratios of the two summed times. The 250th and 9,750th results
give a descriptive 95% interval. The first regular ratio was 1.121
(1.098 to 1.142). The second was 1.086 (1.069 to 1.102), or 1.084
(1.072 to 1.097) against quiet ouch. These intervals describe variation
between groups on this machine, with no allowance for variation between
machines. Even with the faster path, ZIP pays for metadata and another
check of local headers before and after copying a file.

## What the outputs kept

The driver compares relative names, kinds, link targets and file contents
with the archive. For the new preserving runs it also compares the
permitted modes and UTC modification times of 36,804 files and 2,716
folders in the TAR, plus 2,163 files and 324 folders in each smaller
archive. The two TAR links retain their targets. There were zero mismatches
in these afc checks. The final ouch run kept the checked modes but
differed on all 2,716 and 324 directory times for TAR and TAR.GZ, and
all 2,487 timestamps in ZIP. The default afc path deliberately leaves
these attributes to the host filesystem.

[The native job](../../../../../scripts/verify_extraction_metadata.py)
separately makes three tiny archives with a relative link. It checks
file contents, times on files and folders, supported modes, link outcomes,
a conflict that must stop before any writes, and a skip that must leave the
existing file and its metadata alone. Windows keeps inherited ACLs and can
report a refused link. That outcome is distinct from restoring the link.
These measurements cover Linux. The native job checks each platform separately.

## Repeat the checks

1. Build each revision with `cargo build --release --locked -p arcforge-cli`
   and keep the executables in separate folders as `afc`. With umask 022
   and locale C, run the [comparison driver](../../../../../scripts/benchmark_ouch_comparison.py)
   as in the main report. Supply `--cli` and `--source` for the local build.
   Select `--case tar-extract --case tar.gz-extract --case zip-extract`.
2. To count calls, keep the same three archives across builds. In a fresh
   directory run `strace -c -f -qq -o calls.txt afc extract INPUT -o OUTPUT`
   for each, then repeat with `--preserve-metadata` and a new output.
   Compare the resulting trees with the driver's `archive_details`,
   `extracted_inventory`, `archive_metadata` and `extracted_metadata`.
3. Run [the generated fixture](../../../../../research/extraction-metadata/measure.py)
   with the afc path and `--check` to check the operation counts and
   no-follow creation flags independently of these machine-specific totals.
