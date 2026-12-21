# ZIP read-ahead and extraction costs on Linux

On this host afc restored modification times and modes within 10% of
ouch's wall time on all three inputs. **ZIP was still 3.1% slower.**
The fastest command depends on the format and the metadata requested.

[Final source](https://github.com/stokaro/arcforge/tree/83224c202da705383167d2d1627d8744aebe0fc2)
· [Full report](report.json)
· [Comparison](../../../ouch-comparison.md#extracting-with-read-ahead)

## Six warm-cache cases

The [driver](../../../../../scripts/benchmark_ouch_comparison.py) ran
399 measurements across 33 commands with four warmups per command.
Times are means in milliseconds. The ratio compares afc to ordinary ouch.
For extraction it uses the preserving afc column. Neither a quiet ouch
command nor a system command is the denominator.

| Case | afc | afc preserving | ouch | ouch quiet | System | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | 1551.3 | — | 1580.1 | 1544.2 | tar 791.3 | 0.982 |
| tar-extract | 2205.0 | 2577.5 | 2852.3 | 2802.0 | tar 1694.3 | 0.904 |
| tar.gz-create | 161.3 | — | 110.7 | 108.8 | tar 585.3 | 1.457 |
| tar.gz-extract | 142.8 | 177.8 | 212.3 | 211.0 | tar 150.0 | 0.838 |
| zip-create | 254.9 | — | 390.3 | 389.3 | zip 585.3 | 0.653 |
| zip-extract | 207.9 | 278.0 | 269.5 | 267.4 | unzip 267.2 | 1.031 |

The host exposed six logical CPUs on an Intel Xeon E-2276G to a Debian 13
container with an overlay filesystem. All six timed cases began at a
one-minute load below 3. The highest relative standard deviation was 8.22%.
The report records the tool versions, executable digests, inputs, archive
sizes, command lines and pre-timing checks. Each command passed content,
name and link checks against the same Rust 1.65.0 inventory. For TAR the
inventory includes two symlinks.

The preserving afc run restored the supported modes and modification
times of all 36,804 files and 2,716 directories for TAR, and 2,163 files
and 324 directories each for TAR.GZ and ZIP. The default afc run does
not request those attributes. For these inputs, ouch differed on the
directory times for TAR and TAR.GZ and on both file and directory times
for ZIP. These times compare the commands as users run them.

## Filesystem calls

[The counts](calls.json) use separate runs of `strace -c -f -qq`
on the same fixed fixtures as the [earlier study](../preserved/README.md).
They include thread startup, synchronization, unsuccessful calls and all
output operations. The timing runs used no tracer.

| Format | Entries | Default | With metadata | With metadata per entry |
| --- | ---: | ---: | ---: | ---: |
| TAR | 39,522 | 346,194 | 427,699 | 10.82 |
| TAR.GZ | 2,487 | 22,573 | 32,241 | 12.96 |
| ZIP | 2,487 | 48,662 | 67,412 | 27.11 |

ZIP uses 28.0% fewer calls than the 93,634 in #882. Read-ahead trades
some extra reads and thread synchronization for lower wall time. It
adds roughly 2,500 calls to the 64,941 in the first metadata change.
A second trace measured [67,421 calls](fixed-zip-calls.json). Counts
vary slightly with scheduling.

## Isolating the ZIP worker

Compare [the preceding build](https://github.com/stokaro/arcforge/tree/60715a070d6a51c25202a7df4ff517887155dcbc)
with the final executable. Both are release builds. Their executable digests match those recorded
in [the paired run](fixed-zip.json). The [earlier extraction
rows](reference/report.json) averaged 2,131.5, 140.7 and 232.4 ms without
metadata for TAR, TAR.GZ and ZIP. The new means changed by +3.5%, +1.5%
and −10.6%. TAR and TAR.GZ do not schedule ZIP work. Separate runs can
see different load. The [TAR](reference/tar-extract.json),
[TAR.GZ](reference/tar.gz-extract.json) and [ZIP](reference/zip-extract.json)
samples are included. The two full suites generated their own archives,
so the following paired comparison fixes a single ZIP for every process.

[All 72 groups](fixed-zip.json) used one 6,359,222-byte Info-ZIP archive
with 2,155 deflated and 332 stored entries. Each command occupied each
position equally often. Four warmup groups preceded three independently
shuffled blocks of all 24 permutations. Wall time in milliseconds covers
process start through exit. Tree cleanup and inspection are outside the
timer. The last column gives the new afc mean divided by that row's mean,
with a 95% percentile interval from 10,000 resamples of whole groups.
The first and last groups passed content checks for all four commands
and metadata checks for both afc builds.

| Command | Mean | Median | SD | afc after / command (95% interval) |
| --- | ---: | ---: | ---: | ---: |
| afc before | 289.13 | 285.58 | 14.36 | 0.930 (0.916–0.944) |
| afc after | 268.89 | 261.78 | 17.57 | — |
| ouch | 268.18 | 261.82 | 17.84 | 1.003 (0.987–1.019) |
| ouch quiet | 268.20 | 263.04 | 16.96 | 1.003 (0.990–1.015) |

The one-minute load was 2.94 before and 2.40 after the paired run.
The [corrected driver at a83c35655](https://github.com/stokaro/arcforge/blob/a83c3565509bb245537e4203dc920ca8559491d3/research/extraction-metadata/ordered.py)
uses blocking process waits. An earlier trial used a Python 3.13
subprocess timeout that polled for exit in intervals of up to 50 ms.
It is excluded from the timing results here. The timeout on the entire
experiment is outside the measurement.

## Reproduce

Build the two revisions in separate checkouts with
`cargo build --locked --release -p arcforge-cli`. Use the Rust checkout,
tools and warm-cache settings in the [main protocol](../../../ouch-comparison.md#reproduce).
The [packaging fix](https://github.com/stokaro/arcforge/commit/842b30b3db327ffa53b4a9660202902055035a4a) changes the fork version without changing
the measured compression or extraction code. Use a fresh output directory
and a private work directory. The fixed ZIP is from
`zip -q -r input.zip compiler`. Keep that file for both binaries.

```sh
umask 022
python3 scripts/benchmark_ouch_comparison.py --cli "$AFTER" \
  --source 83224c202da705383167d2d1627d8744aebe0fc2 \
  --ouch "$OUCH" --hyperfine "$HYPERFINE" --rust-clone "$RUST_TREE" \
  --output "$RESULTS" --max-load 3 --poll 30
timeout 20m python3 research/extraction-metadata/ordered.py \
  --before "$BEFORE" --after "$AFTER" --ouch "$OUCH" \
  --archive "$ZIP" --work "$WORK" --blocks 3
```

Append `--calls` to the last command to count system calls. Use the
corrected timing script from this PR with both executable revisions.
Run `python3 scripts/verify_extraction_metadata.py --cli "$AFTER"`
for the separate collision and link fixture.

## All commands

All times are milliseconds. User and system times are means. The last two
columns give maximum resident memory in MiB and the size of the archive
in bytes. For creation this is the output checked before timing. Each
extraction command for a format reads the same input archive.

| Case | Command | Runs | Mean | Median | SD | Min | Max | CV | User | System | Peak RSS | Archive |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | afc | 10 | 1551.3 | 1540.1 | 60.0 | 1486.3 | 1708.0 | 3.9% | 569.6 | 844.7 | 21.5 | 120,248,320 |
| tar-create | ouch | 10 | 1580.1 | 1549.5 | 84.9 | 1466.7 | 1684.3 | 5.4% | 361.0 | 1344.8 | 10.1 | 120,519,168 |
| tar-create | ouch --quiet | 10 | 1544.2 | 1527.4 | 60.5 | 1483.2 | 1700.9 | 3.9% | 359.3 | 1332.6 | 7.7 | 120,519,168 |
| tar-create | tar | 10 | 791.3 | 793.1 | 16.8 | 763.8 | 820.8 | 2.1% | 142.7 | 648.2 | 3.0 | 120,524,800 |
| tar-create | tar quiet | 10 | 761.1 | 752.9 | 20.8 | 737.4 | 800.5 | 2.7% | 118.2 | 640.4 | 3.0 | 120,524,800 |
| tar-extract | afc | 10 | 2205.0 | 2197.0 | 53.1 | 2140.6 | 2292.8 | 2.4% | 514.7 | 1678.4 | 32.2 | 120,524,800 |
| tar-extract | afc --preserve-metadata | 10 | 2577.5 | 2554.3 | 81.1 | 2486.7 | 2743.8 | 3.1% | 564.8 | 2002.8 | 32.9 | 120,524,800 |
| tar-extract | ouch | 10 | 2852.3 | 2835.6 | 105.6 | 2708.9 | 3028.3 | 3.7% | 582.6 | 2459.6 | 10.3 | 120,524,800 |
| tar-extract | ouch --quiet | 10 | 2802.0 | 2742.9 | 123.0 | 2682.7 | 3043.3 | 4.4% | 565.9 | 2394.7 | 7.2 | 120,524,800 |
| tar-extract | tar | 10 | 1694.3 | 1681.4 | 48.7 | 1658.1 | 1823.8 | 2.9% | 203.3 | 1485.5 | 3.0 | 120,524,800 |
| tar-extract | tar quiet | 10 | 1628.1 | 1612.0 | 59.3 | 1592.4 | 1790.4 | 3.6% | 170.3 | 1451.1 | 3.0 | 120,524,800 |
| tar.gz-create | afc | 18 | 161.3 | 160.0 | 7.8 | 148.0 | 178.8 | 4.8% | 416.8 | 66.5 | 24.8 | 5,267,127 |
| tar.gz-create | ouch | 24 | 110.7 | 109.8 | 5.9 | 99.9 | 120.9 | 5.3% | 336.8 | 88.7 | 14.6 | 5,447,337 |
| tar.gz-create | ouch --quiet | 27 | 108.8 | 107.2 | 6.8 | 100.5 | 124.8 | 6.2% | 326.2 | 89.0 | 14.5 | 5,447,337 |
| tar.gz-create | tar | 10 | 585.3 | 580.3 | 15.9 | 567.4 | 618.9 | 2.7% | 587.5 | 69.7 | 3.0 | 5,285,074 |
| tar.gz-create | tar quiet | 10 | 573.1 | 569.1 | 11.9 | 559.0 | 596.2 | 2.1% | 573.1 | 65.5 | 3.0 | 5,285,074 |
| tar.gz-extract | afc | 17 | 142.8 | 140.3 | 5.8 | 137.0 | 154.5 | 4.1% | 64.9 | 109.0 | 16.8 | 5,285,074 |
| tar.gz-extract | afc --preserve-metadata | 14 | 177.8 | 174.2 | 8.5 | 169.1 | 193.9 | 4.8% | 71.1 | 140.2 | 17.2 | 5,285,074 |
| tar.gz-extract | ouch | 12 | 212.3 | 211.8 | 5.4 | 206.5 | 227.2 | 2.5% | 72.1 | 152.1 | 7.5 | 5,285,074 |
| tar.gz-extract | ouch --quiet | 12 | 211.0 | 208.1 | 9.8 | 202.0 | 240.3 | 4.6% | 73.3 | 148.6 | 7.5 | 5,285,074 |
| tar.gz-extract | tar | 15 | 150.0 | 149.0 | 4.4 | 144.8 | 160.1 | 2.9% | 113.7 | 111.6 | 3.0 | 5,285,074 |
| tar.gz-extract | tar quiet | 16 | 153.1 | 148.1 | 10.0 | 142.1 | 167.4 | 6.5% | 117.6 | 112.9 | 3.0 | 5,285,074 |
| zip-create | afc | 12 | 254.9 | 255.7 | 5.8 | 247.1 | 268.9 | 2.3% | 440.3 | 111.4 | 21.9 | 6,307,906 |
| zip-create | ouch | 10 | 390.3 | 388.1 | 9.6 | 380.8 | 411.4 | 2.5% | 316.5 | 88.0 | 15.5 | 6,315,881 |
| zip-create | ouch --quiet | 10 | 389.3 | 389.6 | 8.0 | 374.2 | 402.9 | 2.0% | 313.7 | 88.4 | 15.5 | 6,315,881 |
| zip-create | zip | 10 | 585.3 | 569.5 | 34.2 | 559.1 | 660.0 | 5.8% | 502.1 | 83.1 | 3.5 | 6,359,222 |
| zip-create | zip quiet | 10 | 567.0 | 567.4 | 6.4 | 556.5 | 574.7 | 1.1% | 488.6 | 78.2 | 3.4 | 6,359,222 |
| zip-extract | afc | 12 | 207.9 | 207.1 | 3.9 | 203.9 | 219.1 | 1.9% | 108.0 | 134.5 | 20.0 | 6,359,222 |
| zip-extract | afc --preserve-metadata | 10 | 278.0 | 265.3 | 22.8 | 256.3 | 312.2 | 8.2% | 127.4 | 187.9 | 20.2 | 6,359,222 |
| zip-extract | ouch | 10 | 269.5 | 264.5 | 14.2 | 257.3 | 304.2 | 5.3% | 87.4 | 196.0 | 8.9 | 6,359,222 |
| zip-extract | ouch --quiet | 10 | 267.4 | 267.2 | 8.6 | 253.5 | 281.9 | 3.2% | 84.1 | 196.2 | 9.0 | 6,359,222 |
| zip-extract | unzip | 10 | 267.2 | 267.8 | 4.4 | 261.2 | 277.2 | 1.6% | 134.4 | 132.4 | 3.0 | 6,359,222 |
| zip-extract | unzip quiet | 10 | 259.5 | 258.8 | 2.6 | 256.3 | 264.0 | 1.0% | 131.2 | 127.8 | 3.0 | 6,359,222 |

## Raw measurements

Links contain the individual hyperfine samples, including exit codes.
Start is UTC on December 21, 2026. Load is the one-minute average at
the start and end of timing. JSON whitespace is compacted for review.

| Case | Start | Load before | Load after |
| --- | --- | ---: | ---: |
| [tar-create](raw/tar-create.json) | 02:07:39 | 2.90 | 3.83 |
| [tar-extract](raw/tar-extract.json) | 02:10:45 | 2.30 | 1.42 |
| [tar.gz-create](raw/tar.gz-create.json) | 02:14:46 | 1.42 | 2.08 |
| [tar.gz-extract](raw/tar.gz-extract.json) | 02:15:16 | 2.08 | 1.86 |
| [zip-create](raw/zip-create.json) | 02:15:43 | 1.79 | 1.73 |
| [zip-extract](raw/zip-extract.json) | 02:16:17 | 1.73 | 1.44 |
