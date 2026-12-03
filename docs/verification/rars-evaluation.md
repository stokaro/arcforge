# RAR provider evaluation: rars

This is the evidence behind the [RAR provider decision](../decisions/rar-provider.md)
(#5, #81, #82). It checks the [rars](https://github.com/bitplane/rars) crate
against official RAR, UnRAR and libarchive: reading, writing, editing,
repair, faults, resource limits, cancellation, random access and speed.

The candidate is rars 0.13.2 with ArcForge's changes, built from
[`vendor/rars`](../../vendor/rars). The [rars inventory](../reference/rars.md)
lists the changes; the stock 0.13.2 results are kept for comparison in
`research/rars-eval/results/stock-0.13.2/`.

## How to reproduce

The harness is a standalone crate, `research/rars-eval`, outside the product
workspace. It uses rars through `[patch.crates-io]`, so the product's
dependency graph does not change until the adapter (#83) adopts it.

```sh
cd research/rars-eval
cargo run --release --locked -- fetch      # third-party corpus at pinned commits
RAR=/path/to/rar UNRAR=/path/to/unrar \
  cargo run --release --locked -- run --check results/summary.json
RAR=/path/to/rar UNRAR=/path/to/unrar \
  cargo run --release --locked -- bench    # writes target/report/bench.json
```

`reference` regenerates the RAR 7.23 archives and `expect` re-records what
UnRAR and libarchive give back for the corpus (`corpus/expected.json`); both
need official RAR. `run --save` replaces the recorded summary. Without `RAR`
or `UNRAR` the checks that need them are skipped, and `--check` compares only
the results the machine produced.
`run --only names` runs just the names check of [Writing](#writing);
`--require-names 7z,bsdtar` makes it fail unless those readers give back
the names. The section's unit tests run with `cargo test --release --locked`.

| Recorded run | Value |
| --- | --- |
| Machine | Apple M3 Pro (Mac15,6), 11 cores, 36 GiB, macOS 27.2.1, arm64 |
| Tools | RAR 7.23 and UnRAR 7.23 for macOS arm64 (27 Jun 2026, from rarlab.com); bsdtar 3.5.3 with libarchive 3.7.4 (system) |
| Toolchain | Rust 1.100.1 |
| Results | `research/rars-eval/results/summary.json` (627 results), `results/bench-macos-arm64.json` |
| Benchmark machine | Intel Xeon E-2276G, 6 logical CPUs, 15 GiB, Ubuntu 24.04.4; RAR and UnRAR 7.23 for Linux x64; `results/bench-linux-x86_64.json`; see [Benchmarks](#benchmarks) |
| CI | `.github/workflows/rars-eval.yml` on the six release targets; see [CI evidence](#ci-evidence) |

## Corpus

137 archives, none of them made by rars:

| Source | Archives | Made by | License |
| --- | --- | --- | --- |
| libarchive test fixtures, commit `03036ffa409a` | 86 | RAR versions and hand-crafted malformed archives | BSD-2-Clause |
| rars legacy fixtures, commit `c5fafb98ffe7` | 36 | RAR 1.402 (DOS), WinRAR 1.54 (DOS), RAR 2.50 (DOS), WinRAR 2.90, 3.00, 4.20 | Apache-2.0 |
| ArcForge references, `corpus/reference` | 15 | RAR 7.23 from data the harness generates; the commands are in `commands.json` | ArcForge |

`fetch` downloads the first two by commit into `target/corpus` and checks each
file's SHA-256 from `corpus/cases.json`. A file already there is downloaded
again only when its hash differs, so a second `fetch` makes no requests. On a
dead network curl gives up within about a minute and `fetch` stops with
`download failed`.

The references cover levels 0, 1, 3 and 5, a 128 KiB dictionary, solid,
volumes, solid volumes, a password, encrypted headers, BLAKE2, a comment,
quick open, a recovery record and high-precision times.

## Capability matrix

"Verified" means an independent tool agreed on the results recorded here.
"Untested" means rars may handle it, but there is no evidence here.

| Area | Status | Evidence |
| --- | --- | --- |
| Read RAR 1.3, 1.5, 2.0, 2.9/3.x/4.x archives | verified | 11, 5, 5 and 15 archives from real RAR versions, and 32 RAR 4 libarchive fixtures; all agree with UnRAR except one that only UnRAR cannot read |
| Read RAR 5 archives | verified | 64 of 69 agree; the 5 exceptions are below |
| Read RAR 7 archives with dictionaries over 4 GiB (`v70`) | untested | Needs over 4 GiB of input; no fixture |
| Solid, PPMd, all RAR 3 and RAR 5 filters | verified | 12 solid, 3 PPMd and 9 filter archives agree |
| Passwords and encrypted headers, RAR 3 and RAR 5 | verified | All 20 encrypted archives agree; wrong and missing passwords fail cleanly |
| Volumes, including solid volumes | verified | 11 volume sets agree; a missing or out-of-order volume is an error |
| Symbolic links, hard links, file copies | verified | Read and resolved; one crafted link differs, below |
| Comments, quick open, recovery records, BLAKE2, times, owners | verified | Read and compared with UnRAR's listing |
| SFX archives | verified | 2 agree |
| Malformed archives | verified, stricter | 30 agree with UnRAR; 3 that UnRAR reads, rars refuses |
| Create RAR 5 and RAR 7, all levels, solid, volumes, passwords, encrypted headers, comments, BLAKE2, lock, quick open, recovery records | verified | 36 plans; UnRAR 7.23 reads all, matching the source tree |
| Create RAR 1.4, 1.5, 2.0 and 2.9 | verified | 30 plans; UnRAR 7.23 reads all. Official RAR 7 no longer creates these formats |
| Create with RAR-like levels (`CompressionTuning::RarLike`) | verified | 6 plans; UnRAR reads all |
| Edit (rename, delete) archives rars made | verified | RAR 5, solid, encrypted, RAR 2.9 and RAR 2.9 encrypted |
| Edit archives RAR 7.23 made | verified with ArcForge's fix | 10 cases edited, 1 refused as expected; stock 0.13.2 refused them |
| Edit RAR 5 archives with encrypted headers and a quick-open record | unsupported | Refused before writing; the writer cannot add quick-open data under header encryption |
| Edit volume sets | unsupported | #84 |
| Repair from a recovery record | verified | rars repairs archives from rars and from RAR 7.23; official RAR repairs archives from rars |
| Recovery volumes (`.rev`) | untested | No fixture |
| Resource limits, cancellation, full disk | verified | 17 fault cases |

## Reading

131 of 137 archives give back the same tree as UnRAR: the same names, kinds,
sizes, SHA-256 of contents and link targets, or both refuse the archive.

| Archive | Result | Cause | ArcForge's handling |
| --- | --- | --- | --- |
| `la-rar5-extra-field-version` | differs | rars names an older file version `bin/2to3;1`, as RAR's `-ver` does; UnRAR without `-ver` shows `bin/2to3` | The adapter shows UnRAR's name and the version number separately (#83) |
| `la-rar5-redir-varint-2byte` | rars refuses | A crafted Unix symlink whose mode has no file-type bits; rars's `supported_redirection()` requires the symlink bits, UnRAR follows the redirection record. RAR itself always sets them | Kept strict; listed for #83 |
| `la-rar5-bad-tables` | rars refuses | Oversubscribed Huffman table. UnRAR decodes 34 bytes; libarchive refuses too | Kept strict: a refused member, never wrong bytes |
| `la-rar5-extra-field-underflow` | rars refuses | A stored member whose packed and unpacked sizes differ | Kept strict |
| `la-rar5-loop-bug` | rars refuses | Truncated codec input. libarchive times out after 30 s | Kept strict ([rars#44](https://github.com/bitplane/rars/issues/44)) |
| `la-rar-newsub-rr-over-1m` | rars reads | A RAR 4 recovery sub-block over 1 MiB. UnRAR exits with code 10 (no files); libarchive reads it like rars | Nothing to do |

## Writing

Each of 66 plans writes the same generated tree: text, random and x86-like
data, an empty file, an empty directory, a long and a Unicode name and, where
the format allows, a symbolic link. rars reads each archive back, UnRAR 7.23
extracts it, and `unrar lta` confirms the format, method, dictionary,
comment, lock, recovery record and service records.

| Reader | Agrees | Cannot read | Not applicable |
| --- | --- | --- | --- |
| rars | 66 | 0 | 0 |
| UnRAR 7.23 | 66 | 0 | 0 |
| libarchive 3.7.4 | 35 | 14 | 17 (volumes and passwords, which the harness does not give bsdtar) |

libarchive's 14 failures are its own limits. It does not decode RAR 1.4, 1.5
or 2.0 compression (13 plans; only stored members read), and it refuses every
RAR 4 member marked solid (`w-rar29-solid`), including members of solid RAR 4
archives that official RAR made. ArcForge has offered solid RAR 4 support
to libarchive in
[libarchive/libarchive#3936](https://github.com/libarchive/libarchive/pull/3936);
the results above are for the released 3.7.4.

rars marked the first member with data in a solid RAR 5 archive as solid
whenever a directory or empty file came first. UnRAR accepted it; libarchive
refused it ("Declared solid file, but no window buffer initialized yet").
ArcForge's copy now marks members the way RAR does, and libarchive reads all
four solid RAR 5 and RAR 7 plans.

Every archive rars writes carries a small `RARS` service record naming the
producer; ArcForge's copy writes `rars/0.13.2+arcforge`. UnRAR and libarchive
ignore it, and official RAR 7.23 drops it when it updates the archive, as the
record's skip-if-unknown flag asks. Official RAR writes no such record.

Readers on Windows see names differently. In the CI run on windows-2025
([run 47125943321](https://github.com/stokaro/arcforge/actions/runs/47125943321)),
the plans were read by 7-Zip 26.06 and the system `tar.exe` (bsdtar 3.8.9):

- In RAR 1.5, 2.0 and 2.9 archives, both readers showed non-ASCII names in
  the OEM code page: `names/Привет, мир.txt` became
  `names/╨ƒ╤Ç╨╕╨▓╨╡╤é, ╨╝╨╕╤Ç.txt`. rars wrote these names as UTF-8 bytes
  without the Unicode name field that RAR 2.9 has, and RAR 1.5 and 2.0 have
  no such field. On macOS and Linux, UnRAR and bsdtar take the bytes as
  UTF-8 and agree.
- `tar.exe` skips RAR 5 members whose names it cannot convert to the system
  code page ("Archive entry has empty or unreadable filename") and exits
  with an error. 7-Zip reads those names correctly. This is a limit of that
  reader.

The recorded summary keeps the libarchive results from macOS, so CI does not
compare `tar.exe` with them.

ArcForge's copy now writes the Unicode name field for these names in RAR 2.9
to 4 archives (#410, see the
[copy's modifications](../reference/rars.md#unicode-names-in-rar-29-to-4-archives)).
The plans above contain a link, which 7-Zip on Windows reports as an extra
file, so the `names` section checks names on their own: one stored archive
per format (RAR 1.5, 2.0, 2.9, 5 and 7) holding four files and no links,
named `Straße £½.txt`, `Привет, мир.txt`, `日本語の名前.txt` and
`😀 smile.txt`. Each reader's names go to `names.json` and to the
`names/<id>/<reader>` summary keys: `same`, `garbled` (a name not in the
source), `missing`, `differ` (other contents) or `fails`. On the Windows
legs a separate step runs it with `tar.exe` and `--require-names 7z,bsdtar`:
the step fails unless 7-Zip gives back every name of RAR 2.9, 5 and 7, and
`tar.exe` every name except those it also leaves out of the RAR 5 archive.
RAR 1.5 and 2.0 results are recorded only; the builder lists those names
through `Builder::non_ascii_legacy_names()`.

Before CI, on December 3, 2026, the archives this section writes were read
on these systems:

| Reader | RAR 1.5, 2.0 | RAR 2.9 | RAR 5, 7 |
| --- | --- | --- | --- |
| 7-Zip 26.06 x64, Windows Server 2022 container (ACP 1252, OEM 437) | code page 437: `Stra├ƒe ┬ú┬╜.txt` | all four | all four |
| `tar.exe`, bsdtar 3.8.4, same container | code page 437 | all four | all four |
| bsdtar 3.5.3 (libarchive 3.7.4), macOS, through the harness | all four | all four | all four |
| UnRAR 7.23 for Linux, Ubuntu 24.04 container | all four | three; `😀 smile.txt` fails | all four |

UnRAR for Unix does not join the UTF-16 surrogate pair of the RAR 2.9
field: it lists `?? smile.txt` and cannot create it ("Cannot create ??
smile.txt", exit 9). The reference explains why the copy writes the pair
anyway. Only the CI step runs the harness itself on Windows, with the
runner's `tar.exe` 3.8.9, which treated RAR 5 names differently from 3.8.4
above.

## Editing

Editing deletes `empty.txt` and renames `text/words.txt`, then checks the
result with UnRAR: the remaining members must keep their bytes, times,
attributes, encryption and archive properties (comment, lock, recovery
record, quick open, solid). 22 of 22 cases pass.

| Group | Cases | Result |
| --- | --- | --- |
| Archives rars made | 5 | Edited in place |
| Archives RAR 7.23 made, preserve mode | 11 | Edited: plain, BLAKE2, comment, 128 KiB dictionary, password, quick open, recovery record, solid, stored, times. Encrypted headers with a quick-open record: refused as expected |
| Convert mode (re-encode everything) | 3 | Written; encryption is dropped unless a password is set again, so the adapter must ask for one |
| Refusals | 2 | An unknown extra record and an SFX prefix are refused before anything is written |
| Source changed during the edit | 1 | The edit fails (rars finds the member's stream running past its declared size) and leaves no output |

Stock 0.13.2 refused every archive RAR for macOS or Linux writes, because
RAR for Unix sets the skip-if-unknown header flag and a Unix host on its
service records; see the
[inventory](../reference/rars.md#edit-archives-that-rar-for-unix-wrote). The
stock run in `results/stock-0.13.2/rewrite-macos-arm64.json` shows the
refusal for the two RAR 7.23 cases the harness had then.

## Repair

Repair inverts a run of bytes in an archive with a 10 percent recovery record,
repairs it into a new file, and has UnRAR test and extract the result. The
damaged input must stay unchanged.

| Archive | Damage | Repaired by | Result |
| --- | --- | --- | --- |
| rars RAR 5 | 2048 bytes | rars | Repaired; UnRAR agrees |
| rars RAR 5 | 2048 bytes | official RAR | Repaired; UnRAR agrees |
| rars RAR 7 | 2048 bytes | rars | Repaired; UnRAR agrees |
| rars RAR 7 | 2048 bytes | official RAR | Repaired; UnRAR agrees |
| RAR 7.23 | 2048 bytes | rars | Repaired; UnRAR agrees |
| rars RAR 5, rars RAR 7, RAR 7.23 | 36 KiB, over the record's capacity | rars | Refused: "recovery data cannot repair this many damaged shards" |

In all 8 cases the input was unchanged. Creating a recovery record is not
repair; both are checked here separately.

## Faults, limits and cancellation

| Case | Observed |
| --- | --- |
| Wrong password, RAR 5 data / headers / RAR 2.9 data | `BadPassword`, before any output for RAR 5 |
| Missing password, RAR 5 data / headers | `PasswordRequired` |
| Missing middle volume / only the first volume | `InvalidArchive` naming volume 2 |
| Archive cut at 60 percent | `InvalidArchive`: input is too short |
| Corrupt file header / corrupt packed data | `ChecksumMismatch`; no wrong bytes |
| 128 KiB dictionary with a 64 KiB limit | `ResourceLimit` before decoding |
| Member over a 1 KiB output limit | `ResourceLimit` |
| More than 3 headers with a limit of 3 | `ResourceLimit` while opening |
| Cancel extraction 16 MiB into a 256 MiB member | `Cancelled` 2.9 ms after the token is set (whole member: 544 ms) |
| Drop a member reader after 1 MiB | Returns in 0.3 ms |
| Cancel creation of a 64 MiB archive at level 3 | `Cancelled` after 4.7 s, no archive or temporary file left (whole write: 25.6 s on the loaded machine) |
| Write to a full disk | `Io`: no space left on device; no panic |

Write cancellation is checked between encoder blocks, so its latency grows
with the level's block cost. It is the slowest response measured here and
the first thing to watch in the adapter's progress UI.

## Random access

The adapter reads through `std::io::Read + Seek`. The harness counts the bytes
rars reads from the archive file:

| Archive | Size | Listing reads | Last member reads |
| --- | --- | --- | --- |
| Non-solid, 64 members | 4.0 MiB | 16 KiB | 64 KiB, the member itself |
| Non-solid, 512 members | 64 MiB | 128 KiB | 128 KiB, the member itself |
| Solid, 64 members | 4.0 MiB | 16 KiB | 4.0 MiB: a solid member needs the whole stream before it |

Extracted bytes match in all three. Listing reads 256 bytes for each header.
Before #406 the header walk filled a 16 KiB window for each one, so listing
read 1 MiB and 8 MiB of these archives; see the
[inventory](../reference/rars.md#list-without-reading-the-members-between-headers).

## Benchmarks

The data set is 32 MiB of generated text, 16 MiB of random data, 16 MiB of
x86-like code and 1,000 text files of 4 KiB (71.2 MB). Each operation runs
three times in its own process; the tables show medians. Wall time is taken
around the process for every tool, so each pays one process start. CPU time
is user plus system time; peak memory is the process's resident high-water
mark. RAR ran as `rar a -ma5 -r -m<level> [-s]` with its other defaults (all
cores); rars used its defaults (rayon on all cores) and the tuning named in
the table.

The run below was on a quiet Linux machine: Intel Xeon E-2276G, 6 logical
CPUs, 15 GiB, Ubuntu 24.04.4 (Linux 7.0), in a Debian 12 container
(`rust:1.100-bookworm` with Rust 1.100.1), with RAR 7.23 and UnRAR 7.23 for
Linux x64 from rarlab.com, on 3 December 2026 with no other work on the
machine. The copy with #403 ran twice back to back; the load average was
0.9 when the first run started, and the rest is the benchmark's own
threads. The table is the first of those runs. Report:
`research/rars-eval/results/bench-linux-x86_64.json`.

| Create | Tool | Wall | CPU | Size | vs RAR size | Peak memory |
| --- | --- | --- | --- | --- | --- | --- |
| m1 | RAR 7.23 | 0.93 s | 2.4 s | 39.84 MB | | 268 MiB |
| m1 | rars | 0.61 s | 1.9 s | 40.19 MB | +0.9 % | 68 MiB |
| m2 | RAR 7.23 | 1.92 s | 6.7 s | 38.34 MB | | 295 MiB |
| m2 | rars | 1.69 s | 7.6 s | 38.44 MB | +0.3 % | 63 MiB |
| m3 | RAR 7.23 | 2.55 s | 9.1 s | 37.53 MB | | 295 MiB |
| m3 | rars, RAR-like | 2.39 s | 11.8 s | 37.68 MB | +0.4 % | 374 MiB |
| m3 | rars, own ladder | 9.63 s | 51.2 s | 35.62 MB | −5.1 % | 497 MiB |
| m4 | RAR 7.23 | 5.10 s | 20.8 s | 36.74 MB | | 569 MiB |
| m4 | rars, RAR-like | 3.74 s | 18.8 s | 36.88 MB | +0.4 % | 406 MiB |
| m4 | rars, own ladder | 16.7 s | 71.2 s | 35.50 MB | −3.4 % | 530 MiB |
| m5 | RAR 7.23 | 6.03 s | 25.7 s | 36.70 MB | | 569 MiB |
| m5 | rars, RAR-like | 6.56 s | 27.6 s | 36.68 MB | −0.1 % | 523 MiB |
| m5 | rars, own ladder | 21.2 s | 99.0 s | 35.45 MB | −3.4 % | 577 MiB |
| m3 solid | RAR 7.23 | 2.86 s | 10.9 s | 36.93 MB | | 291 MiB |
| m3 solid | rars, RAR-like | 3.34 s | 12.7 s | 37.09 MB | +0.4 % | 313 MiB |
| m3 solid | rars, own ladder | 13.8 s | 51.7 s | 34.99 MB | −5.3 % | 387 MiB |

Levels 1 and 2 are the same in both tunings. With the RAR-like tuning each
level packs within 0.9 percent of RAR's size at that level, and levels 3 to
5 within 0.5 percent. rars is faster than RAR in wall time at levels 1 to
4, 9 percent slower at level 5 and 17 percent slower at solid level 3. It
uses 0.8 to 1.16 times RAR's CPU time at every level but non-solid level 3,
where it uses 1.3 times. It uses less memory than RAR except at level 3,
solid or not.
rars's own ladder packs 3 to 5 percent smaller than RAR at 3.4 to 5.6 times
its CPU time. Stock 0.13.2 had only its own ladder; in its recorded run,
level 3 took 8.8 times RAR's wall time.

#403 set a target of 1.2 times RAR's wall and CPU time for levels 3 to 5
and solid level 3, at sizes within 1 percent of RAR's. The ratios to RAR,
wall / CPU, before #403 (one run of the copy at the parent commit, the same
day) and in both runs with it:

| Level | Before #403 | With #403, run 1 | With #403, run 2 |
| --- | --- | --- | --- |
| m3 | 1.61 / 2.01 | 0.94 / 1.30 | 1.00 / 1.36 |
| m4 | 1.30 / 1.24 | 0.73 / 0.90 | 0.78 / 0.91 |
| m5 | 1.56 / 1.34 | 1.09 / 1.08 | 1.09 / 1.07 |
| m3 solid | 2.18 / 2.22 | 1.17 / 1.16 | 1.17 / 1.17 |

Every case but non-solid level 3 meets it. Non-solid level 3 is as fast as
RAR in wall time but uses 1.3 times its CPU time; in two earlier runs of the
same non-solid code it used 1.25 times, so the miss is not noise. rars
spends that time on the 32 MiB of text: 8.0 s against RAR's 3.2 s when the
subsets are packed one at a time, while RAR spends 2.6 s on the random data
that rars stores almost for free. Of rars's 8.0 s, 1.5 s seed the trees of
the jobs that run side by side, which a single thread does not need
(6.1 s); the rest is the tree search and pricing. The 1,000 small files cost
1.1 s against RAR's 0.4 s; on one thread they cost 0.84 s, so 0.3 s goes
into coding them in groups of six across the threads. Official UnRAR 7.23
tests every archive rars made in the second run without an error. The
RAR-like archives of levels 3 to 5 and solid level 3 come out byte for byte
the same on 1, 2 and 3 threads as on 6, and those of level 3, solid or not,
on 4 and 5 threads too.

| Read | Tool | Wall | CPU | Peak memory |
| --- | --- | --- | --- | --- |
| List (m3) | rars / UnRAR | 2.6 / 5.2 ms | 2 / 5 ms | 6.5 / 3.7 MiB |
| Test (m3) | rars / UnRAR | 172 / 221 ms | 309 / 373 ms | 68 / 43 MiB |
| Extract all (m3) | rars / UnRAR | 279 / 282 ms | 339 / 432 ms | 69 / 43 MiB |
| Extract one file (m3) | rars / UnRAR | 2.8 / 6.7 ms | 3 / 7 ms | 8.3 / 7.6 MiB |
| List (m3 solid) | rars / UnRAR | 2.0 / 5.4 ms | 2 / 5 ms | 6.3 / 3.8 MiB |
| Test (m3 solid) | rars / UnRAR | 156 / 242 ms | 392 / 462 ms | 126 / 43 MiB |
| Extract all (m3 solid) | rars / UnRAR | 218 / 303 ms | 528 / 517 ms | 129 / 42 MiB |
| Extract one file (m3 solid) | rars / UnRAR | 145 / 172 ms | 299 / 321 ms | 120 / 41 MiB |

rars is faster than UnRAR in wall time in every read operation but one:
extracting the whole non-solid archive takes about as long in both, and
rars took up to 5 percent longer there in other runs. It uses more memory,
up to 129 MiB against UnRAR's 42 MiB on the solid archive. The archives
read here were made by RAR.

The same benchmark ran on the Apple M3 Pro of the recorded run
(`results/bench-macos-arm64.json`) while that machine was shared with other
work (load average above 50 on 11 cores), so only its sizes and CPU times
are worth comparing. That run predates #403. rars's archives had the same
sizes as on Linux. Against RAR 7.23 for macOS, the RAR-like tuning used 0.7
times RAR's CPU time at level 1 and 1.3 to 2.8 times at levels 2 to 5, and
the own ladder 3.8 to 9.1 times. rars was faster than UnRAR in wall time in
every read operation there.

## CI evidence

The `RAR provider evaluation` workflow builds the harness on the six release
targets, fetches the corpus and runs `run --check results/summary.json`. The
fetched corpus is cached per runner OS under a key made from
`corpus/cases.json`, and `fetch` checks every restored file like a downloaded
one, so a run with a warm cache makes no corpus requests. A PR's later runs
and reruns use the cache its first run saved; a `workflow_dispatch` run on
`main` saves one that every PR can use. The fetch step has a 10-minute
timeout, well inside the job's 40 minutes. On
Linux x86-64 it installs official RAR and UnRAR 7.23 for Linux from
rarlab.com, pinned by SHA-256, and 7-Zip and bsdtar from Ubuntu's archive,
so the writing, editing and repair checks run against official tools there
too. The recorded results come from 7.23; RAR 7.00 from Ubuntu describes
RAR 1.5 to 4 archives as "RAR 4" where 7.23 says "RAR 1.5". On the other
targets the checks that need official RAR are skipped, and the reading,
fault and random-access checks run in full. Other readers a runner has,
such as 7-Zip on Windows, appear in the uploaded report but are not compared
with the recorded summary. On the Windows targets a second step runs the
`names` section with `tar.exe` and requires its names (see
[Writing](#writing)); its report is uploaded under `names-windows/`.
`workflow_dispatch` with `bench` runs the benchmarks on Linux x86-64.

The PR records the run for its final commit.
