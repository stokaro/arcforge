# RAR provider evaluation: rars

This is the evidence behind the [RAR provider decision](../decisions/rar-provider.md)
(#5, #81, #82). It checks the [rars](https://github.com/bitplane/rars) crate
against official RAR, UnRAR and libarchive: reading, writing, editing,
repair, dictionaries over 4 GiB, recovery volumes, faults, resource limits,
cancellation, random access and speed.

The candidate is rars as ArcForge builds it: the `arcforge` branch of
[stokaro/rars](https://github.com/stokaro/rars/tree/arcforge), upstream
`master` with ArcForge's modifications, at the commit the product pins. The
[rars inventory](../reference/rars.md) names the commit and lists the
modifications; the stock 0.13.2 results are kept for comparison in
`research/rars-eval/results/stock-0.13.2/`.

Most results here were recorded with ArcForge's copy of rars 0.13.2, in
`vendor/rars`, before the copy moved to upstream `master` (`52490c6c`) on
4 December 2026; the move from that copy to the fork's branch, the same day,
changed none of the library code these checks use. Sections measured again
after the move say so. After the move,
`run --check results/summary.json` with official RAR and UnRAR turned off
(`RAR= UNRAR=`) reproduced all 369 recorded results the machine produced
without them on macOS arm64, among them reading, editing, faults, limits,
cancellation and random access, and did so again with the fork's branch at
the pinned commit. The checks that need RAR 7.23 or UnRAR 7.23 were not run
again then. At rars `fda3ff61`, whose level 3 writes new bytes, the same
check with UnRAR 7.23 for macOS arm64 and RAR still off reproduced 625 of
the 627 recorded results, UnRAR's verdict on every archive of the write
plans among them; the two left are official RAR's repairs. At rars
`53fd0ca2`, whose key cache reports and stops RAR 5 key derivations and
drops a refused password's key (#566) and which changes no writer or codec
path, the same check on 6 December 2026 reproduced the same 625 results.
At rars `74f75a1e`, which adds level 5's side-by-side search (#403) and
writes the same bytes, it reproduced them again the same day.
At rars `56a1b6c3`, which decodes RAR5-compat files as RAR 5 (#590) and
changes no writer, it reproduced them again the same day.
At rars `927def83`, whose level 5 prices each block once and packs smaller
(#403) and whose levels 3 and 4 write the same bytes, it reproduced them
again on 7 December 2026.
At rars `50c83466`, whose levels 2 and 4 take less CPU time on many threads
and write the same bytes (#605), it reproduced them again the same day.

## How to reproduce

The harness is a standalone crate, `research/rars-eval`, outside the product
workspace. Its manifest pins the same rars commit as the product's, which
`cargo xtask rars-pin` checks. Where it records a size or a time it
writes with ArcForge's levels, which it takes from
`crates/core/src/archive/rar/levels.rs` (#629), or names rars's ladder.
Results recorded before #629 as rars's "own ladder" measured rars 0.13.2's
ladder, which the fork kept until then; "rars (ladder)" since is
upstream's, which searches fewer candidates at levels 3 and 4.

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

Two checks generate large or damaged inputs and run apart from `run`:

```sh
RAR=/path/to/rar UNRAR=/path/to/unrar ARCFORGE_CLI=/path/to/arcforge-cli \
  cargo run --release --locked -- dict --out target/report   # dict.json
RAR=/path/to/rar UNRAR=/path/to/unrar RAR4=/path/to/rar-6.24 \
  cargo run --release --locked -- rev --out target/report    # rev.json
```

`dict` needs about 13 GiB of disk and 11 GiB of memory; see
[RAR 7 dictionaries over 4 GiB](#rar-7-dictionaries-over-4-gib). `rev` needs
a few hundred MiB; `RAR4` names RAR 6.x, the last version that creates RAR 4
archives. See [Recovery volumes](#recovery-volumes). Neither commits its
inputs or archives: both are generated from fixed seeds.

| Recorded run | Value |
| --- | --- |
| Machine | Apple M3 Pro (Mac15,6), 11 cores, 36 GiB, macOS 27.2.1, arm64 |
| Tools | RAR 7.23 and UnRAR 7.23 for macOS arm64 (27 Jun 2026, from rarlab.com); bsdtar 3.5.3 with libarchive 3.7.4 (system) |
| Toolchain | Rust 1.100.1 |
| Results | `research/rars-eval/results/summary.json` (627 results), `results/bench-macos-arm64.json` |
| Benchmark machine | Intel Xeon E-2276G, 6 logical CPUs, 15 GiB, Ubuntu 24.04.4; RAR and UnRAR 7.23 for Linux x64; `results/bench-linux-x86_64.json`; see [Benchmarks](#benchmarks) |
| Dictionary and recovery volume machine | Linux VM on an Apple host, 18 CPUs and 23.5 GiB; Docker `rust:1.100-bookworm` for linux/amd64 under Rosetta, Rust 1.100.1; 3 December 2026. RAR and UnRAR 7.23 for Linux x64 (`rarlinux-x64-723.tar.gz`, the SHA-256 CI pins) and RAR 6.24 for Linux x64 (`rarlinux-x64-624.tar.gz`, SHA-256 `88e22a8e84125c947637bbf28c746e338a0a63279d80f9f9d7373603875db1eb`), from rarlab.com. `results/dict-linux-x86_64.json`, `results/rev-linux-x86_64.json` |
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
| Read RAR 7 archives with dictionaries over 4 GiB (`v70`) | verified, 4224 MiB; patched headers to 64 GiB | rars lists, tests and extracts RAR 7.23's archive as UnRAR does with `-md4224m`. ArcForge read it only up to 4 GiB until #583; it now reads by the window's need and asks past 4 GiB. See [RAR 7 dictionaries over 4 GiB](#rar-7-dictionaries-over-4-gib) |
| Solid, PPMd, all RAR 3 and RAR 5 filters | verified | 12 solid, 3 PPMd and 9 filter archives agree |
| Passwords and encrypted headers, RAR 3 and RAR 5 | verified | All 20 encrypted archives agree; wrong and missing passwords fail cleanly |
| Volumes, including solid volumes | verified | 11 volume sets agree; a missing or out-of-order volume is an error. rars 0.13.2's `extract_volumes_with_links` reported a RAR 5 gap only as a decoding error; upstream now checks the set first in its generic entry points, and ArcForge's copy in the typed ones too (#441, [Recovery volumes](#recovery-volumes)) |
| Symbolic links, hard links, file copies | verified | Read and resolved; one crafted link differs, below |
| Comments, quick open, recovery records, BLAKE2, times, owners | verified | Read and compared with UnRAR's listing |
| SFX archives | verified | 2 agree |
| Malformed archives | verified, stricter | 30 agree with UnRAR; 3 that UnRAR reads, rars refuses |
| Create RAR 5 and RAR 7, all levels, solid, volumes, passwords, encrypted headers, comments, BLAKE2, lock, quick open, recovery records | verified | 36 plans; UnRAR 7.23 reads all, matching the source tree |
| Create RAR 1.4, 1.5, 2.0 and 2.9 | verified | 30 plans; UnRAR 7.23 reads all. Official RAR 7 no longer creates these formats |
| Create with ArcForge's levels (the rar-like ladder until #629) | verified | 6 plans; UnRAR reads all. Since the move, upstream's ladder with ArcForge's level 3 to 5 settings (#403), and since #629 ArcForge's own rows, which write the same bytes; the benchmark archives were the same size to the byte as before it until rars `fda3ff61`, whose level 3, lazy where that packs smaller or codes faster, packs the benchmark set 1.3 percent smaller than RAR 7.23 (see [Benchmarks](#benchmarks)). Levels 4 and 5 still write the same bytes |
| Create with rars's own ladder, ArcForge's Smallest | verified | Writes what the copy of 0.13.2 wrote at level 5, byte for byte (`tests/builder_tuning.rs` until #629; ArcForge's `levels_tests` pins it since); the ladder itself left rars in #629; UnRAR 6.24 tests ArcForge's Smallest archives, solid and not. See [Benchmarks](#benchmarks) |
| Create RAR 7 archives with dictionaries over 4 GiB | unsupported in practice | rars asks for 72 GiB of working memory for 4224 MiB, where RAR uses 10.2 GiB |
| Edit (rename, delete) archives rars made | verified | RAR 5, solid, encrypted, RAR 2.9 and RAR 2.9 encrypted |
| Edit archives RAR 7.23 made | verified | 11 cases edited; stock 0.13.2 refused them, and upstream merged ArcForge's fix (bitplane/rars#996) |
| Edit RAR 2 to 4 archives with a recovery record or protect header | verified | Upstream keeps the RAR 2.0 protect header and the RAR 2.9 to 4 recovery record on rewrite since afdc33e6. ArcForge's tests rename and delete in RAR 2.50, RAR 3.00 and rars RAR 4 archives with one; UnRAR 6.24 tests each result and its record still repairs a damaged byte. A RAR 1.5 record still blocks a save |
| Save a non-solid archive without decoding the files it keeps | verified | Deleting one of 12 files from a 177 MB RAR 5 or RAR 4 archive reads and writes about 171 MB once and decodes nothing (#448); see [Editing](#editing) |
| Edit RAR 5 archives with encrypted headers and a quick-open record | verified | Edited since #402, and UnRAR 7.23 tests the result and reads headers from its quick-open record. A file packed again gets plain checksums behind encrypted headers, as RAR writes them, since #505; ArcForge keeps the packed data and checksums of a non-solid archive's files |
| Edit volume sets | unsupported | #84 |
| Repair from a recovery record | verified | rars repairs archives from rars and from RAR 7.23; official RAR repairs archives from rars |
| Rebuild volumes from RAR 5 recovery volumes (`.rev`) | verified | rars rebuilds damaged and deleted volumes byte for byte, from RAR 7.23 sets and from a rars set; see [Recovery volumes](#recovery-volumes) |
| Rebuild volumes from RAR 3 recovery volumes (RAR 4 sets) | verified with ArcForge's fix | rars rebuilds damaged and deleted volumes byte for byte from a RAR 6.24 set and leaves out a damaged `.rev`; stock 0.13.2 needed each trailer stripped and the damaged volumes named, and trusted a damaged `.rev` (#442). A set with encrypted headers is refused, since none of its volumes can be checked without the password |
| Create recovery volumes | verified with ArcForge's fix | RAR 5 recovery volumes, written a stripe at a time, equal the ones RAR wrote for the same volumes byte for byte; RAR 7.23's `rc` rebuilt a deleted volume of an ArcForge set from ArcForge's recovery volumes (#83). RAR 3 recovery volumes for RAR 4 sets are not written |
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
record, quick open, solid). All 22 cases pass. Before #505 the
header-encrypted case failed on the form of its checksums. For #402 and
#505 the edit and convert cases were run again on macOS arm64, at rars
`3a6f0c5c` and then `c7674ee3`, with RAR and UnRAR 7.23 for macOS
(`run --only rewrite`): all 19 agree with the summary. The refusal cases
need the corpus `fetch` downloads and were not run again; neither change
reaches them.

| Group | Cases | Result |
| --- | --- | --- |
| Archives rars made | 5 | Edited in place |
| Archives RAR 7.23 made, preserve mode | 11 | Edited: plain, BLAKE2, comment, 128 KiB dictionary, password, quick open, recovery record, solid, stored, times, and encrypted headers with a quick-open record (#402). In the last, every file is packed again, with plain checksums as RAR 7.23 wrote them (#505); UnRAR tests the result and gives back every file |
| Convert mode (re-encode everything) | 3 | Written; encryption is dropped unless a password is set again, so the adapter must ask for one |
| Refusals | 2 | An unknown extra record and an SFX prefix are refused before anything is written |
| Source changed during the edit | 1 | The edit fails (rars finds the member's stream running past its declared size) and leaves no output |

Stock 0.13.2 refused every archive RAR for macOS or Linux writes, because
RAR for Unix sets the skip-if-unknown header flag and a Unix host on its
service records; see the
[inventory](../reference/rars.md#edit-archives-that-rar-for-unix-wrote). The
stock run in `results/stock-0.13.2/rewrite-macos-arm64.json` shows the
refusal for the two RAR 7.23 cases the harness had then. Upstream merged
the fix (bitplane/rars#996).

### Saving without decoding the kept files

Until #448 ArcForge's RAR save decoded every file it kept, staged the
decoded bytes and packed them again. It now saves a non-solid archive with
upstream's `rewrite_builder_copying`: each kept file keeps its packed data
behind a header written again. The read-back before publication still
runs. Without decoding a copied file, it compares the file's size, CRC32,
packed size, method and dictionary with the source's, then how the header
says the data is coded (RAR 5's compression information with its solid
flag and algorithm version; RAR 1.5 to 4's version, method, dictionary and
solid flags), then its packed bytes with the source's, byte for byte. A
solid archive is still packed again, as RAR packs it again, and so a solid
archive holding files packed with RAR 7 compression is not edited; a
non-solid one is, and its RAR 7 files are copied.

A copied file is not decoded, and the saved archive gets a recovery record
of its own when the source had one, so damage in a kept file must not pass
into the new archive under a new record. When the source has a recovery
record, the save first checks the archive against it, in one sequential
read. If the record finds damage, the save decodes every file it would
copy and checks each against its checksum: a damaged one stops the save,
which asks for a repair with the recovery record first; damage only in the
files being removed lets it go on. Without a recovery record the copied
files are not checked, as `rar d` does not check them either, and the save
reports how many kept files it copied unchecked; Test decodes them.

Measured after the move to upstream, on the Apple M3 Pro shared with other
work, with `arcforge-cli` built in release mode before and after the
change: delete the first of 12 files (384 MiB of generated text, noise and
code, packed by RAR 6.24 at `-m3`) and save to a new file. A library
loaded with `DYLD_INSERT_LIBRARIES` counted the bytes read and written on
regular files. Times are two runs each.

| Archive | Source | Before: time, CPU, read, written | After: time, CPU, read, written | `rar d` |
| --- | --- | --- | --- | --- |
| RAR 5 | 176,664,862 B | 8.9 to 9.1 s, 64 to 65 s, 888 MB, 717 MB | 0.13 to 0.19 s, 0.07 to 0.11 s, 171.4 MB, 171.4 MB | 0.11 s |
| RAR 4 | 176,650,743 B | 11.4 to 11.7 s, 44 to 46 s, 831 MB, 660 MB | 0.07 to 0.11 s, 0.06 s, 171.4 MB, 171.3 MB | 0.11 s |

After the change the save spends no user CPU time; what remains is the
system time of copying. These runs predate the byte comparison of the
read-back, which reads the copied files' packed bytes once more in the
source and in the stage, about twice the archive's size, and were not
repeated; these archives have no recovery record, so no check against one
ran. UnRAR 6.24 tests every result. The saved archives
are 171,359,045 and 171,346,591 bytes, 64 and 73 bytes more than `rar d`
leaves. Before the change the saves packed every file again at rars's
settings, to 173,921,552 and 156,373,119 bytes.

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

## RAR 7 dictionaries over 4 GiB

RAR 7.23 writes its v70 member format only for a dictionary over 4 GiB; up
to 4 GiB it writes v50, and it has no switch that asks for v70. Only data
that repeats more than 4 GiB back gains from such a dictionary. `dict`
writes that data: `long-repeat.bin` holds 64 MiB of noise (xorshift, seed
405), 4096 MiB of zeros and the same 64 MiB again, 4224 MiB in all, so the
second copy starts 4160 MiB after the first. The zeros are a hole in the
file, so it takes 128 MiB of disk. Beside it, `notes.txt` holds 64 KiB of
generated words. RAR packs both at level 3 with a 4224 MiB dictionary, the
smallest RAR 7 size above 4 GiB, and again with 4 GiB:

| Archive | Command | Size | Member format | Wall | CPU | Peak memory |
| --- | --- | --- | --- | --- | --- | --- |
| `rar-4224m` | `rar a -m3 -md4224m` | 67,691,373 bytes | v70, 4224 MiB | 29.1 s | 85.9 s | 10,492 MiB |
| `rar-4g` | `rar a -m3 -md4g` | 134,658,701 bytes | v50, 4 GiB | 26.8 s | 90.9 s | 10,050 MiB |

The larger dictionary halves the archive because it reaches the first copy,
so RAR did use it. RAR declares the archive's dictionary for `notes.txt`
too. RAR used 2.5 times the dictionary in memory, inside its manual's
estimate of 1.5 to 7 times.

Reading `rar-4224m`, each operation in its own process:

| Operation | rars | UnRAR 7.23 |
| --- | --- | --- |
| List | 13 ms, 6.3 MiB | 23 ms, 5.5 MiB; `lt` shows `RAR 5.0(v70) -m3 -md=4224m` |
| Test | 2.26 s, 4,252 MiB, with no dictionary limit | Refused without a switch (exit code 2); `-md4224m`: 2.28 s, 4,237 MiB; `-mdx5g`: 2.10 s, 4,237 MiB |
| Extract | 4.96 s, 4,257 MiB | `-md4224m`: 4.15 s, 4,237 MiB |
| Test with a 4 GiB dictionary limit | Refused in 34 ms, 9.6 MiB | |

Both extracted trees have the source's names, sizes and SHA-256, and RAR
7.23's own `t -md4224m` passes (2.24 s, 4,238 MiB). Both readers hold the
whole dictionary: rars peaks 28 MiB above it, UnRAR 13 MiB. UnRAR refuses
with "5 GB dictionary exceeds 4 GB limit and needs more than 5 GB memory to
unpack. Use -md5g or -mdx5g switches to extract anyway."; it rounds 4224
MiB up to 5 GB, and its help does not list `-md`, which it accepts. rars
with `with_max_rar50_dictionary_bytes(4 GiB)` (named
`with_rar50_dictionary_size_limit` before 0.13.3) refuses before it allocates:
"RAR 5 member declares a 4429185024-byte dictionary, above the configured
limit of 4294967296 bytes" (`ResourceLimit`). On `rar-4g`, exactly 4 GiB
passes that limit (0.82 s, 4,125 MiB).

Until #583 the provider read up to `DICTIONARY_LIMIT`, 4 GiB, as RAR does
by default. `arcforge-cli` on `rar-4224m` then:

| Command | Result |
| --- | --- |
| `info` | Exit 0; "Version: RAR 7", "Dictionary: 4224 MiB" |
| `test` | Exit 11 in 20 ms, 9 MiB; each entry "Unsupported … the entry needs a 4224 MiB dictionary; ArcForge reads up to 4 GiB, as RAR does by default (#405)", then "Not verified: 2 of 2 entries could not be checked; 0 verified." |
| `extract --output` | Exit 4 in 19 ms; "unsupported archive operation: the entry needs a 4224 MiB dictionary; …"; the output directory stays empty |

The refusal names the size, the limit and the reason, comes before any
decoding, and leaves no partial output. `notes.txt` is refused too, since
its header declares the same dictionary. On `rar-4g` the CLI verifies both
entries (4,429,250,560 bytes) in 0.84 s and 4,135 MiB.

Since #583 the provider gives rars RAR 7's 64 GiB maximum and checks each
read's window itself, by the [decoder memory rule](../decisions/decoder-memory.md):
the smaller of the dictionary and the data the window reaches, asked about
past 4 GiB. On `rar-4224m` that need is 4224 MiB for `long-repeat.bin` and
64 KiB for `notes.txt`. `rar-4224m` was not run again for #583. A smaller
archive was, on 2026-12-06: RAR 7.23 for Linux x86-64 packed a sparse
4100 MiB file of zeros with two text files of 10 MiB and 64 MiB words
(`rar a -m1 -md4224m`), which kept v70 and 4224 MiB, and `rar d` then
removed the large file (10,993,074 bytes; SHA-256 `dfe1189e…172ba`). Its
file headers were also patched to 4 GiB and to 64 GiB, with the CRC32 of
each rewritten; RAR's quick-open record still holds the original headers,
and `arcforge-cli info` shows the patched 64 GiB, since rars reads the
file headers. Each operation in its own process, peak resident memory, in a
Linux arm64 container (Debian 12, Rust 1.100) on Apple silicon:

| Archive | Before #583 (`test`) | After #583 (`test`) |
| --- | --- | --- |
| v70, 4 GiB (patched) | Verified, 0.05 to 0.06 s, 94 to 95 MiB | Verified, 0.05 to 0.06 s, 93 to 97 MiB |
| v70, 4224 MiB (RAR's) | Refused: "the entry needs a 4224 MiB dictionary; ArcForge reads up to 4 GiB" | Verified, 0.05 to 0.06 s, 93 to 96 MiB |
| v70, 64 GiB (patched) | Refused the same way | Verified, 0.05 to 0.06 s, 94 to 96 MiB |

Five runs each, interleaved. Extracting the 64 GiB copy's files one at a
time peaks at 32 MiB for the 10 MiB file, which rars decodes in one buffer,
and 93 MiB for the 64 MiB one, which it streams; both match the sources'
SHA-256. `--max-memory-bytes 67108863` refuses the 64 MiB file with
"decoding needs 64 MiB of memory" and exit 4, and `67108864` verifies it.
UnRAR 7.23 refuses the archive without a switch ("Use -md5g or -mdx5g
switches"), and with `-md4224m` tests it in 0.19 s with 75 MiB resident,
on the same host as RAR (Linux x86-64): it reserves the declared 4224 MiB
but touches only the pages the data reaches. RAR 7.23 used
9.2 GiB to write it.

rars writing, with `Builder::new(ArchiveVersion::Rar70)`,
`dictionary_size(4224 MiB)`, level 3 and the RAR-like tuning:

- Both files: refused at once with "compression needs at least
  77421608960 bytes of working memory for a 4429185024-byte dictionary,
  above the configured limit of 3120562176 bytes". That is 72 GiB where RAR
  used 10.2 GiB, more than the machine has, so raising the limit would not
  help.
- `notes.txt` alone: written, 13,075 bytes, with v70 and 4224 MiB declared.
  UnRAR 7.23 refuses it without a switch, extracts it with `-md4224m`
  matching the source, and RAR 7.23 `t -md4224m` passes. rars declares the
  dictionary it was given. RAR fits the dictionary to the input instead:
  `rar a -m3 -md4224m` on a 13 KB file writes `RAR 5.0(v50) -md=128k`. A
  rars archive with a large dictionary and small files therefore needs
  `-md` in RAR and UnRAR, where RAR's own does not.

ArcForge's copy now fits a dictionary named for the RAR 7 target to the
input as RAR does, and writes a v50 member when the fitted size is 4 GiB or
less (#443, see the
[copy's modifications](../reference/rars.md#fit-a-named-rar-7-dictionary-to-the-input)).
A 64 KiB file written with 4224 MiB named now declares 128 KiB in a v50
member, and UnRAR 6.24 tests and extracts it on macOS arm64; before, it
failed with "Unknown method". The `dict` check was not run again, so the
`notes.txt` result above is from before the change. The memory need for
both files is unchanged.

## Recovery volumes

`rev` packs 6 MiB (3 MiB of noise, seed 4051, and 3 MiB of generated
words, seed 4052) into sets of 512 KiB volumes with three recovery
volumes:

| Set | Made by | Volumes | Recovery volumes |
| --- | --- | --- | --- |
| RAR 5 | RAR 7.23: `rar a -m3 -v512k -rv3` | 8: 7 of 524,288 bytes and one of 36,719 | 3 of 524,411 bytes |
| RAR 4 | RAR 6.24: `rar a -ma4 -m3 -v512k -rv3`; RAR 7 no longer creates RAR 4 | 8: 7 of 524,288 bytes and one of 38,285 | 3 of 524,288 bytes |
| rars | rars writes the RAR 5 volumes (level 3, RAR-like, 512 KiB); RAR 7.23 `rar rv3` adds the recovery volumes | 8 | 3 |

When this run was recorded rars had no API that wrote recovery volumes in
either format, which is why RAR adds them to the rars set. Since #83
ArcForge's copy writes RAR 5 recovery volumes a stripe at a time
(`volume_recovery::write_rev5_volumes`), and its test finds them equal to the
ones RAR wrote for the same volumes, byte for byte (see the
[copy's modifications](../reference/rars.md#check-rebuild-and-write-recovery-volumes-a-stripe-at-a-time));
the `rev` check has not been run again with them. UnRAR extracts the rars set
as written.
rars parses RAR 5 recovery volumes (`rar50::Rev5Volume::parse`, which
checks each one's CRC32): "8 data and 3 recovery volumes", numbers 8 to 10.
It had no parser for RAR 3 recovery volumes; ArcForge's copy has one since
#442 (below).

Each scenario works on its own copy of the set:

| Scenario | Damage |
| --- | --- |
| One deleted | `part06` deleted |
| One damaged, one deleted | 4096 bytes inverted in the middle of `part03`; `part06` deleted |
| And a damaged `.rev` | The same, and 64 bytes inverted in `part01.rev` |
| Four deleted | Parts 2, 4, 6 and 8: one more than three recovery volumes can rebuild |

rars rebuilds with `rar50::repair_rev5_volumes_to` into a new directory;
"8 of 8" means every volume is byte for byte the original. UnRAR's `t` and
`x` and RAR's `rc` run on separate copies, in place, as they work. RAR 5 set:

| Scenario | rars rebuild | UnRAR `t` and `x` | RAR `rc` |
| --- | --- | --- | --- |
| One deleted | 8 of 8 in 29 ms | Rebuilds `part06` in place and passes, exit 0 | 8 of 8 in 72 ms |
| One damaged, one deleted | 8 of 8 | Rebuilds both in place, keeping the damaged one as `part03.rar.bad`, but the first run still reports the checksum error and exits 3, and `x` leaves `noise.bin` out; a second run passes | 8 of 8 |
| And a damaged `.rev` | 8 of 8: refuses `part01.rev` on its CRC32 and uses the other two | As above; `t` keeps failing on `part01.rev`, `x` passes on the second run | 8 of 8 |
| Four deleted | Refused: "RAR 5 recovery data cannot repair this many damaged shards" | Exit 6, "Cannot find volume" | "Reconstruction impossible", but exit 0 |

The rars set gives the same rars and UnRAR results. rars and UnRAR read
every set rars rebuilt as the source tree, and the damaged copy rars
rebuilt from stayed unchanged in every case.

rars refuses every damaged set, but with two different messages.
`test_volumes_with_options` checks the volume numbers first and reports "in
volume 6: volume is out of order": the sixth volume given, `part07`,
follows `part05`. `extract_volumes_with_links`, which the harness reads
with, skips that check for RAR 5 and decodes across the gap,
so the error is a decoding one: "codec input is truncated", "RAR 5 block
header checksum mismatch", or, for the rars set's stored data, "stored
split file has mismatched packed and unpacked sizes". RAR 4 sets get "in
volume 6: volume is out of order" from both.

ArcForge's copy now checks the numbers of a whole set before it decodes
anything, in `extract_volumes_with_links` and every other entry point that
extracts a whole set, so these sets get "in volume 6: volume is out of
order" from both functions (#441, see the
[copy's modifications](../reference/rars.md#refuse-a-volume-set-out-of-order-before-decoding)).
Upstream has since added the same check to its generic entry points; the
copy keeps it in the typed ones. The messages above were recorded before
either change.

RAR 4 set, rebuilt with `rar15_40::repair_rev3_volumes_to`. The function
takes each recovery volume's data and number, and the number of recovery
volumes, from the caller:

| Scenario | rars, whole `.rev` files | rars, `.rev` trailers zeroed | rars, zeroed, damaged volume given as missing | RAR `rc` |
| --- | --- | --- | --- | --- |
| One deleted | 7 of 8: `part06` wrong in its last 7 bytes | 8 of 8 in 28 ms | | 8 of 8 in 61 ms |
| One damaged, one deleted | 6 of 8 | 6 of 8: `part03` kept damaged, `part06` rebuilt wrong from it | 8 of 8 | 8 of 8 |
| And a damaged `.rev` | 6 of 8 | 6 of 8 | 6 of 8: 64 wrong bytes in `part03` and `part06`, from the damaged `.rev` | 8 of 8 |
| Four deleted | Refused: "RAR 3 recovery data cannot repair this many erasures" | Refused | | "Reconstruction impossible", exit 0 |

A RAR 3 recovery volume ends in 7 bytes that are not recovery data; rars
does not read them, and given whole it rebuilds them into the end of each
volume. Its own test zeroes them first. It also trusts every data volume
and recovery volume it is given, so damage in either goes into the result,
and it returns success in every case above but the last. Each wrong result
fails rars's checksum check on reading, and UnRAR's in all but the first
case, where only the end-of-archive block is wrong. UnRAR and RAR handle the
RAR 4 scenarios as they do the RAR 5 ones.

ArcForge's copy now reads the trailer and checks its CRC32, finds a damaged
data volume from the CRC32 in its end block, and checks every volume it
rebuilds (#442, see the
[copy's modifications](../reference/rars.md#check-rar-3-recovery-volumes-before-rebuilding-from-them)).
The `rev` check now hands rars the whole recovery volumes and names no
damaged volume. It ran again on macOS arm64 with RAR 6.24 making both sets
(`rar a -ma4 -m3 -v512k -rv3` for RAR 4, the same without `-ma4` for RAR 5)
and UnRAR 6.24 checking; that run is not among the committed results. The
RAR 4 set:

| Scenario | rars rebuild | UnRAR extracts what rars rebuilt | RAR `rc` |
| --- | --- | --- | --- |
| One deleted | 8 of 8 in 11 ms | Yes | 8 of 8 in 32 ms |
| One damaged, one deleted | 8 of 8: `part03` fails its CRC32 and is rebuilt | Yes | 8 of 8 |
| And a damaged `.rev` | 8 of 8: refuses `part01.rev` on its CRC32 and uses the other two | Yes | 8 of 8 |
| Four deleted | Refused: "RAR 3 recovery data cannot repair this many erasures" | | "Reconstruction impossible", exit 0 |

In the same run the RAR 5 set from RAR 6.24 and the rars set gave the rars
results of the RAR 5 table above, and every damaged copy stayed unchanged.

## Faults, limits and cancellation

| Case | Observed |
| --- | --- |
| Wrong password, RAR 5 data / headers / RAR 2.9 data | `BadPassword`, before any output for RAR 5 |
| Missing password, RAR 5 data / headers | `PasswordRequired` |
| Missing middle volume / only the first volume | `InvalidArchive` naming volume 2 (`extract_volumes_to`) |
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
level 3 took 8.8 times RAR's wall time. Upstream later dropped that ladder
(bc9c9009); the copy keeps it as `CompressionTuning::Rars`, and ArcForge
offers its level 5 as Smallest. Its level 3, level 4 and solid level 3
rows are kept for history.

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

Level 3 has changed since. From rars `fda3ff61` it parses lazily over
twelve-byte chains where that packs smaller or codes faster, and keeps the
shortest path of `c7674ee3` elsewhere; levels 4 and 5 write the same bytes
as before. On 5 December 2026 the #403 bench packed this data set with the
harness's `bench-op` on 6 CPUs of a shared Linux host, each run started at
a load of 5 to 8, against `c7674ee3`, which writes the level 3 archives of
the table above to the byte. Medians of 5 runs taken in turn; RAR 7.23's
figures come from earlier runs on the same machine at a load of 5 to 6.5:

| Create | Tool | Wall | CPU | Size | vs RAR size |
| --- | --- | --- | --- | --- | --- |
| m3 | RAR 7.23 | 3.10 s | 10.31 s | 37,524,082 B | |
| m3 | rars `c7674ee3` | 3.34 s | 13.23 s | 37,678,648 B | +0.4 % |
| m3 | rars `fda3ff61` | 2.29 s | 8.48 s | 37,024,966 B | −1.3 % |
| m3 solid | RAR 7.23 | 3.40 s | 12.53 s | 36,922,628 B | |
| m3 solid | rars `c7674ee3` | 4.05 s | 14.09 s | 37,088,038 B | +0.4 % |
| m3 solid | rars `fda3ff61` | 2.44 s | 7.90 s | 36,408,979 B | −1.4 % |

In these runs, on a machine that was not quiet, non-solid level 3 took 0.74
times RAR's wall time and 0.82 times its CPU time, inside #403's target of
1.2. The archives are the same on 1, 2, 3 and 6 threads, and UnRAR 7.23
tests each. The [reference](../reference/rars.md#lazy-rar-like-level-3)
gives the word text, source code and executables corpora and how members
of each size fare: together, those of one size pack no larger than at
`c7674ee3`.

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

### After the move to upstream

The benchmark ran again on 4 December 2026, after the move to upstream
`52490c6c`, on the Apple M3 Pro of the recorded run with RAR 6.24 and
UnRAR 6.24 for macOS arm64 (3 October 2023). The machine was shared with
other work (load average 13 to 24 on 11 cores), so the times are rough.
Report: `research/rars-eval/results/bench-macos-arm64-rar624.json`. The
harness used to print "RAR 7.23" for whichever RAR it ran; it now prints
the version it found, and the report's rows carry the names it prints
now, matching its `rar` and `unrar` fields.

| Create | Tool | Wall | CPU | Size | vs RAR size | Peak memory |
| --- | --- | --- | --- | --- | --- | --- |
| m1 | RAR 6.24 | 0.39 s | 1.3 s | 39.67 MB | | 415 MiB |
| m1 | rars | 0.26 s | 1.2 s | 40.19 MB | +1.3 % | 105 MiB |
| m2 | RAR 6.24 | 0.88 s | 4.7 s | 38.08 MB | | 444 MiB |
| m2 | rars | 0.82 s | 5.7 s | 38.44 MB | +1.0 % | 113 MiB |
| m3 | RAR 6.24 | 1.28 s | 6.5 s | 37.53 MB | | 444 MiB |
| m3 | rars, RAR-like | 1.70 s | 11.3 s | 37.68 MB | +0.4 % | 571 MiB |
| m3 | rars, own ladder | 8.96 s | 66.6 s | 35.62 MB | −5.1 % | 680 MiB |
| m4 | RAR 6.24 | 1.58 s | 8.9 s | 37.22 MB | | 444 MiB |
| m4 | rars, RAR-like | 2.82 s | 19.6 s | 36.88 MB | −0.9 % | 605 MiB |
| m4 | rars, own ladder | 11.1 s | 77.4 s | 35.50 MB | −4.6 % | 819 MiB |
| m5 | RAR 6.24 | 1.82 s | 11.4 s | 37.12 MB | | 444 MiB |
| m5 | rars, RAR-like | 3.06 s | 23.3 s | 36.68 MB | −1.2 % | 771 MiB |
| m5 | rars, own ladder (Smallest) | 12.7 s | 95.9 s | 35.45 MB | −4.5 % | 986 MiB |
| m3 solid | RAR 6.24 | 1.28 s | 7.6 s | 36.93 MB | | 443 MiB |
| m3 solid | rars, RAR-like | 1.78 s | 11.5 s | 37.09 MB | +0.4 % | 542 MiB |
| m3 solid | rars, own ladder | 9.31 s | 58.7 s | 34.99 MB | −5.3 % | 588 MiB |

Every rars archive is the same size, to the byte, as in the Linux run
before the move. RAR 6.24 packs levels 4 and 5 larger than RAR 7.23 does,
so against it the RAR-like levels 4 and 5 come out smaller. On this loaded
machine they took 1.3 to 1.8 times RAR 6.24's wall time and 1.5 to 2.2
times its CPU time at levels 3 to 5, more than against RAR 7.23 on the
quiet Linux machine. The own ladder took about 7 times RAR's wall time and
7.7 to 10.2 times its CPU time.

| Read | Tool | Wall | CPU | Peak memory |
| --- | --- | --- | --- | --- |
| List (m3) | rars / UnRAR | 3.0 / 4.8 ms | 2 / 4 ms | 3.5 / 2.6 MiB |
| Test (m3) | rars / UnRAR | 113 / 159 ms | 200 / 326 ms | 86 / 44 MiB |
| Extract all (m3) | rars / UnRAR | 262 / 325 ms | 277 / 444 ms | 103 / 44 MiB |
| Extract one file (m3) | rars / UnRAR | 3.6 / 6.9 ms | 3 / 6 ms | 4.4 / 39 MiB |
| List (m3 solid) | rars / UnRAR | 2.6 / 4.6 ms | 2 / 4 ms | 3.5 / 2.5 MiB |
| Test (m3 solid) | rars / UnRAR | 93 / 176 ms | 266 / 434 ms | 169 / 43 MiB |
| Extract all (m3 solid) | rars / UnRAR | 227 / 291 ms | 374 / 547 ms | 166 / 43 MiB |
| Extract one file (m3 solid) | rars / UnRAR | 49 / 108 ms | 187 / 325 ms | 147 / 41 MiB |

rars was faster than UnRAR 6.24 in wall and CPU time in every read
operation. It used more memory in all but one: extracting one file from
the non-solid archive.

#### Smallest

ArcForge's Smallest packs RAR 5 at rars's level 5 with its own ladder.
Measured through `arcforge-cli create --format rar` on the same data, in
release mode, three runs each, against RAR 6.24 at `-m5` (`rar a -ma5 -m5
-r`, with `-s` for solid). The load average rose from 21 to 41 during the
run.

| Archive | Tool | Wall | CPU | Size | vs RAR size |
| --- | --- | --- | --- | --- | --- |
| Non-solid | RAR 6.24 `-m5` | 2.75 s | 14.9 s | 37,119,827 B | |
| Non-solid | ArcForge, Best (`--level 5`) | 4.40 s | 27.0 s | 36,688,526 B | −1.2 % |
| Non-solid | ArcForge, Smallest | 16.4 s | 103 s | 35,458,262 B | −4.5 % |
| Solid | RAR 6.24 `-m5 -s` | 2.79 s | 16.4 s | 36,494,058 B | |
| Solid | ArcForge, Best | 4.48 s | 27.6 s | 36,100,728 B | −1.1 % |
| Solid | ArcForge, Smallest | 24.0 s | 79.5 s | 34,933,222 B | −4.3 % |

Smallest packs 4.5 and 4.3 percent smaller than RAR and 3.4 and 3.2
percent smaller than Best, at 5.9 and 8.6 times RAR's wall time and 6.9
and 4.9 times its CPU time. UnRAR 6.24 tests all six archives.

### Final comparison with RAR 7.23

This is the comparison the project keeps. From 6 December 2026 the speed
target is RAR 7.23 on this data set, not later RAR versions: RAR is closed
source and may change its settings in any release. Levels 1, 2, 4, 5 and
solid level 3 are recorded here as they are. Non-solid level 3 had a
target of 1.2 times RAR 7.23's wall and CPU time at a size within 1 percent
(#603), and meets it on both machines below.

The harness was built against rars `927def83` in ArcForge's release profile
(`lto = "thin"`, `codegen-units = 1`, see the
[reference](../reference/rars.md#faster-rar-like-levels-3-to-5)), with RAR
and UnRAR 7.23 for Linux x64 (`rarlinux-x64-723.tar.gz`, the SHA-256 CI
pins), in Docker `rust:1.100-bookworm` with Rust 1.100.1; three runs a
row, medians, as above.

On the Xeon E-2276G above (6 logical CPUs), on 6 December 2026. The host
was not quiet: the 1-minute load rose from 0.56 to 10.8, another container
used about a third of a core, and RAR's own times were 15 to 25 percent
above its quiet run of 3 December. Report:
`research/rars-eval/results/bench-linux-x86_64-927def83.json`.

| Create | rars wall / CPU | RAR wall / CPU | Wall vs RAR | CPU vs RAR | Size vs RAR | Peak memory, rars / RAR |
| --- | --- | --- | --- | --- | --- | --- |
| m1 | 0.68 s / 2.0 s | 1.04 s / 2.4 s | 0.65 | 0.84 | +0.87 % | 68 / 268 MiB |
| m2 | 1.98 s / 8.3 s | 2.25 s / 7.1 s | 0.88 | 1.17 | +0.27 % | 60 / 295 MiB |
| m3 | 2.29 s / 8.2 s | 3.10 s / 10.2 s | 0.74 | 0.81 | −1.35 % | 262 / 295 MiB |
| m4 | 4.58 s / 21.0 s | 6.43 s / 23.3 s | 0.71 | 0.90 | +0.39 % | 395 / 569 MiB |
| m5 | 4.84 s / 20.7 s | 7.59 s / 28.7 s | 0.64 | 0.72 | −0.57 % | 271 / 569 MiB |
| m3 solid | 2.23 s / 7.6 s | 3.42 s / 12.2 s | 0.65 | 0.62 | −1.41 % | 297 / 291 MiB |

On an AMD Ryzen 7 PRO 8840HS (8 cores, 16 threads, 62.9 GB, Ubuntu
24.04.5, Linux 7.0), on 7 December 2026. The 1-minute load was 0.47 when
the run started; other containers on the host used 14 to 38 percent of one
core throughout. Report:
`research/rars-eval/results/bench-linux-x86_64-ryzen-927def83.json`.

| Create | rars wall / CPU | RAR wall / CPU | Wall vs RAR | CPU vs RAR | Size vs RAR | Peak memory, rars / RAR |
| --- | --- | --- | --- | --- | --- | --- |
| m1 | 0.34 s / 2.2 s | 0.48 s / 2.8 s | 0.72 | 0.80 | +0.87 % | 129 / 284 MiB |
| m2 | 0.98 s / 11.3 s | 0.92 s / 6.4 s | 1.06 | 1.77 | +0.27 % | 132 / 314 MiB |
| m3 | 1.01 s / 7.2 s | 1.25 s / 8.8 s | 0.81 | 0.82 | −1.35 % | 343 / 313 MiB |
| m4 | 2.44 s / 27.9 s | 2.69 s / 21.0 s | 0.91 | 1.33 | +0.39 % | 553 / 590 MiB |
| m5 | 1.94 s / 22.1 s | 3.16 s / 26.8 s | 0.61 | 0.82 | −0.57 % | 282 / 589 MiB |
| m3 solid | 1.26 s / 7.6 s | 1.36 s / 10.7 s | 0.92 | 0.70 | −1.41 % | 469 / 311 MiB |

Non-solid level 3 takes 0.74 and 0.81 times RAR's wall time and 0.81 and
0.82 times its CPU time on the two machines, and packs 1.35 percent
smaller. Every level but level 2 on 16 threads finishes faster than RAR.
With 16 threads rars spends more CPU time than RAR at levels 2 (1.77
times) and 4 (1.33 times), against 1.17 and 0.90 times on 6 threads, and
more memory at level 3 (1.10 times) and solid level 3 (1.51 times). Sizes
are the same on both machines.

Levels 2 and 4 changed after this comparison and write the same bytes. At
rars `50c83466`, on the Ryzen's 16 threads, they take 0.96 and 0.88 times
RAR 7.23's CPU time, and 0.59 s and 1.73 s against RAR's 0.90 s and 2.60 s
of wall time (#605). The
[reference](../reference/rars.md#levels-2-and-4-on-many-threads) compares
them with `927def83`.

## CI evidence

The `RAR provider evaluation` workflow builds the harness on the six release
targets, fetches the corpus and runs `run --check results/summary.json`. It
runs when started by hand (`workflow_dispatch`), for example after a change
of the rars pin; until 4 December 2026 it also ran on every pull request
that changed `vendor/rars` or the harness. rars's own tests now run on the
same six targets in the CI of the `arcforge` branch of stokaro/rars, and
ArcForge's RAR tests run in ArcForge's CI with official UnRAR. The
fetched corpus is cached per runner OS under a key made from
`corpus/cases.json`, and `fetch` checks every restored file like a downloaded
one, so a run with a warm cache makes no corpus requests. A run on `main`
saves a cache that runs on other branches can use. The fetch step has a 10-minute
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

A PR that changes the pin or the harness records a run for its final commit.
