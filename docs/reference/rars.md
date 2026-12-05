# rars: ArcForge's build

ArcForge takes the [rars](https://github.com/bitplane/rars) crate from the
[`arcforge` branch of stokaro/rars](https://github.com/stokaro/rars/tree/arcforge),
a fork that carries ArcForge's modifications on top of upstream `master`, one
commit each. The root `Cargo.toml` names it as a Git dependency pinned to one
commit of that branch, and `Cargo.lock` records the commit. ArcForge can fix
what blocks it there without waiting for an upstream release, and pulls
upstream changes in by rebasing the branch.

| | |
| --- | --- |
| Pinned commit | [`c7674ee3ed4153faa9738c267836738277c67ab0`](https://github.com/stokaro/rars/commit/c7674ee3ed4153faa9738c267836738277c67ab0), the head of the `arcforge` branch of stokaro/rars since 5 December 2026; the crate builds as `0.13.2+arcforge` |
| Upstream base | [`98d1ed2614e446fdda86cbc4a3d47a8cd1cfaa01`](https://github.com/bitplane/rars/commit/98d1ed2614e446fdda86cbc4a3d47a8cd1cfaa01), 4 December 2026 (the merge of bitplane/rars#1079), upstream `master` |
| Before | `80900b85214d31ae91f9d047056f7f2c605f9a36`, the head of the `arcforge` branch (4 December 2026), kept reachable by the fork's tag `arcforge-80900b85`; before that `e220217e74c090dc3d7973187d58cd38fffe6b21` on upstream `24db4147` (4 December 2026), kept reachable by the fork's tag `arcforge-e220217e`; before that `52490c6cd225685a533112903c174c338fc0d839` (3 December 2026), copied into `vendor/rars`; before that rars 0.13.2 as published on crates.io |
| License | Apache-2.0, in the branch's [`COPYING`](https://github.com/stokaro/rars/blob/arcforge/COPYING) and in the [dependency notices](../../licenses/dependencies.md) |
| Fixtures | ArcForge's tests read copies of the rars fixtures they use from [`tests/fixtures/rars`](../../tests/fixtures/rars/README.md), which records their licenses |
| Users | `arcforge-core`'s RAR provider (`crates/core/src/archive/rar`, #83) through the workspace dependency, and `research/rars-eval`, which pins the same commit |

The branch's [`ARCFORGE.md`](https://github.com/stokaro/rars/blob/arcforge/ARCFORGE.md)
explains the branch, its policy and the steps of a sync. Its CI runs
upstream's checks and rars's library tests on each of ArcForge's six targets;
ArcForge's own CI runs ArcForge's RAR tests, with official UnRAR where RARLAB
publishes a build (see [development](../development.md#official-unrar-in-ci)).

## Syncing with upstream

A sync rebases the `arcforge` branch onto the new upstream `master`, as
`ARCFORGE.md` describes, and ends in ArcForge:

1. Set `rev` of the `rars` dependency in the root `Cargo.toml` and in
   `research/rars-eval/Cargo.toml` to the new head of the branch. Run
   `cargo fetch` for the root lockfile and `cargo update -p rars` for the
   one in `research/rars-eval`. In the workspace, `cargo update -p rars`
   also moves several packages from `windows-sys` 0.61 to older versions;
   `cargo fetch` changes only the `rars` line.
2. Update this page: the pinned commit, the upstream base, and the fork
   commit of each modification below. A modification upstream merged, or
   replaced with something at least as good, moves to
   [Retired modifications](#retired-modifications) with the upstream commit.
   Keep ArcForge's version over upstream's only when it is measurably
   better, and say why here.
3. Regenerate the dependency license snapshot (`cargo fetch --locked && python3
   scripts/update_dependency_licenses.py`, then `cargo xtask notices`), and
   copy any fixture ArcForge's tests newly use into `tests/fixtures/rars`.
4. Run `cargo xtask rars-pin`, `cargo xtask check`, and the RAR tests with
   `ARCFORGE_UNRAR` set to official UnRAR.

`cargo xtask rars-pin` checks that both manifests pin the same commit of the
fork, that both lockfiles resolve it, that the commit is on the `arcforge`
branch, and that this page names the commit and the upstream base it finds
with `git merge-base`. It fetches the two branches, so it needs Git and
network access and is not part of `cargo xtask check`; `--directory DIR`
reads them from a clone of the fork set up as `ARCFORGE.md` describes.

Each entry gives its upstream status as one of: merged upstream (with the
pull request or commit); superseded by upstream's own version; ArcForge
only, where upstream removed the path on purpose (with the commit); or not
offered yet. ArcForge sends nothing upstream on its own; the owner decides
what to offer.

Two forks have separate jobs. stokaro/rars, an organization fork, holds only
the `arcforge` branch and other ArcForge work that will not go upstream.
Pull requests to bitplane/rars come from the owner's personal fork,
[denisvmedia/rars](https://github.com/denisvmedia/rars), on a branch rebased
onto upstream `master`: GitHub lets upstream's maintainers push to a pull
request's branch only when it comes from a personal fork, so they can adjust
an offer before merging it. bitplane/rars#1096 and #1098, merged on
5 December 2026, were the last offers made from stokaro/rars.

The rebase from `24db4147` onto `98d1ed26` dropped no modification and met
no conflict. The 11 upstream commits in between fold and drop duplicated
tests, move the man page check from a CI step into a test of
`crates/rars-manpages`, run fewer CI jobs, take the umask off directory
modes in the npm package's Node extraction, and remember the last few
full-strength RAR 5 key derivations in test builds only (`#[cfg(test)]`,
with `Rar50Keys::compute` split out of `derive`). None of them changes the
library as ArcForge builds it, and no fixture ArcForge copies changed.

The move from `vendor/rars` at `52490c6c` to the fork dropped no
modification: the 46 upstream commits since then change rars's own
extraction to a directory (Unix modes, directory modes less the umask, RAR 5
backslashes kept for other hosts, names marked with U+FFFE, link targets),
the `unrars` program, and the tests and CI. ArcForge uses none of those
paths: errors, limits, cancellation, passwords, the volume APIs, rewriting
and the packed-data copy are as they were. Two upstream tests assumed
upstream's behavior where a modification changes it on purpose and were
adapted in that modification's commit, and upstream's integration tests now
build as one binary, so each test file a modification adds is a module of
`tests/integration.rs`.

The move from 0.13.2 to `52490c6c` dropped three modifications upstream
merged or replaced and kept the rest. Upstream's own work in those 254
commits that changes what ArcForge sees:

- `rewrite_builder_copying` (bitplane/rars#1005 for RAR 5, #1013 for RAR 1.5
  to 4) copies the packed data of members a rewrite keeps in a non-solid
  archive. ArcForge's RAR save uses it since #448.
- afdc33e6 writes RAR 2.0 protect headers and RAR 2.9 to 4 recovery
  records and keeps them on rewrite, so ArcForge now edits such archives.
- The volume feed checks each volume's number as it hands it out (5ff08930),
  and the generic entry points check a whole set before decoding, which
  covers most of #441.
- `ArchiveReadOptions::with_salvage` reads past damage and delivers what
  decodes before it.
- bc9c9009 made the rar-like levels the only ladder and the default; see
  [Keep rars's own ladder](#keep-rarss-own-ladder).

## Modifications

In the Files and Tests lines, paths are in `crates/rars` of the branch
unless they name another directory.

### Producer record names ArcForge

Every archive rars writes carries a small `RARS` service record naming its
producer, `rars/<version>`. The branch's version is `0.13.2+arcforge`, so
ArcForge's archives say `rars/0.13.2+arcforge`. The record keeps rars's
format, so stock rars still recognizes it and can edit those archives. Its
skip-if-unknown flag now uses the named constant (`src/rar50/producer.rs`).

- Files: `crates/rars/Cargo.toml` and the lockfiles (the version),
  `src/rar50/producer.rs` (the named constant), the golden files and three
  tests below.
- Tests: the existing `producer_marker*` tests, which build the expected
  record from the package version. The record is 9 bytes longer in every
  format, so the golden archives in `tests/fixtures/golden` were regenerated
  with `RARS_BLESS_GOLDEN=1`, and three tests that depend on volume sizes in
  bytes were adjusted: `tests/extraction_links.rs` (141 to 150, the same
  split), `tests/legacy_compressed_volumes.rs` (the last volume, 1610 to
  1637), and the partial volume set fixture of `crates/rars-cli/tests/cli.rs`,
  which now ends with a file larger than a volume: with 9 more bytes in each
  of ten RAR 2.9 volumes, its last volume held only whole members.
- Issue: #401.
- Fork commit: [`cf2b0f9d`](https://github.com/stokaro/rars/commit/cf2b0f9d5c7906f83ea97bdaa030a34288e1e490), "producer: Name ArcForge's build in the producer record".
- Upstream: ArcForge only; the version suffix is ArcForge's own.

### Keep rars's own ladder

rars 0.13.2 had one ladder of levels, whose levels 3 to 5 pack 3 to 5
percent smaller than RAR at several times its time: the optimal parse
searches 32 to 128 tree candidates. ArcForge added `CompressionTuning` with
a `RarLike` ladder next to it (#399), which upstream merged
(bitplane/rars#1001). Upstream then made its own rar-like levels the only
ladder and removed the old one (bc9c9009, "rar50: Make the rar-like levels
the only ladder").

The branch keeps the old ladder as `CompressionTuning::Rars`, with the API
it had: `Builder::compression_tuning` and `WriterOptions::tuning`. The
default is not the one rars 0.13.2 had: there the old ladder was the only
one, and since bc9c9009 upstream's default is `RarLike`, which the branch
keeps. A caller that names no tuning gets the rar-like levels, so ArcForge
names one wherever the ladder matters: "Smallest (slower than RAR)" packs
RAR 5 at level 5 with `Rars`, and the evaluation harness names its tuning
for every archive whose size or time it records. Levels 3 to 5 search 32, 128 and 128 candidates with
nice lengths of 64, 256 and 512 and 2, 3 and 5 passes, fit their
dictionaries up to 4, 8 and 16 MiB, never give up a tree descent early, and
choose filters by trial encodes. Levels 0 to 2 and the older formats are
the same in both tunings. `RarLike` is upstream's ladder with the settings
of [Faster RAR-like levels 3 to 5](#faster-rar-like-levels-3-to-5).

- Files: `src/filter.rs` (`CompressionTuning`), `src/lib.rs` (export),
  `src/builder.rs` (`Builder::compression_tuning`), `src/rar50/write/mod.rs`
  (`WriterOptions::tuning`), `src/rar50/write/filter_policy.rs` (the
  settings and dictionary caps per tuning), `src/rar50/extract.rs` (test
  constructors), `tests/integration.rs` (the test module).
- Tests: `tests/builder_tuning.rs`.
  `the_rars_ladder_writes_what_it_wrote_before_the_move_to_upstream` writes
  RAR 5 and RAR 7 archives at levels 3 to 5, solid and not, and compares
  their sizes and BLAKE2s with what the copy at ArcForge commit `b05f4eb`
  (rars 0.13.2) wrote. Round trips at every level in both tunings, and
  older formats that ignore the tuning.
- Issue: #399.
- Fork commit: [`e96b48a5`](https://github.com/stokaro/rars/commit/e96b48a55cf414b61ed972a0eb3c1b1c091abf10), "write: Keep rars's own ladder as CompressionTuning::Rars".
- Upstream: ArcForge only, upstream removed this on purpose in bc9c9009.

### Faster RAR-like levels 3 to 5

The `RarLike` levels 3 to 5 took 1.3 to 2.2 times RAR 7.23's wall and CPU
time on the benchmark set. Most of that time went into the optimal parse:
the binary-tree search, mostly at positions of text whose matches stay
short; pricing every position two or three times; and, on several threads,
seeding each job's tree from the dictionary before it, which costs about as
much as parsing the run. Three changes bring the levels close to RAR's
time at about the same sizes:

- The tree search can give up early (`EncodeOptions::tree_impatience`, the
  `Cut` of `TreeMatchFinder`). At 1, a node that does not lengthen the longest
  match while it is shorter than six bytes counts as four of the descent's
  budget; at 2, a hash collision also ends the descent. On the benchmark set,
  leaving out what the rest of such a descent would find costs little in size.
  The rule depends only on the nodes a descent has visited, so a tree seeded
  for a run still holds what the parse before it built, and the output is the
  same at any thread count. The default, 0, is the old search, and the `Rars`
  levels keep it.
- New `RarLike` settings: level 3 searches 8 candidates at impatience 2,
  level 4 12 candidates and level 5 12 with a nice length of 128, both at
  impatience 1. Levels 3 and 4 price once and level 5 twice, with flat
  prices on the first pass. Level 3 still judges filters from byte
  statistics. Levels 4 and 5 search more than 8 candidates, so they run
  sample encodes again; on the benchmark set that packs 0.13 percent
  smaller for about 4 percent more time.
- Pricing once takes upstream's single-pass parse, which no upstream level
  uses. Under a memory ceiling (`WriterResources`) it grew its token buffer
  with `grow_in_place`, which counts only the new storage and is meant for
  budgets without a ceiling; debug builds stopped on its assertion. It now
  grows with `grow_exact`, which counts the old and new storage while both
  may be alive, as the rest of the bounded parse does. The output is the
  same.
- A solid archive joins runs into one job while every thread still has a
  job, the windows fit the budget, and the chain still takes at least two
  waves (`solid_runs_per_job`), as independent members already joined runs.
  A job of several runs seeds once and parses straight on. The two waves
  keep the first members reaching the output before the last are read. Each
  run still starts its own filter segment, and a run joins a job only where
  it starts on the job's grid of noise cells, so the archive is the same as
  with one run a job.

Upstream's rar-like ladder, which the branch starts from, searches 8,
32 and 128 candidates at levels 3 to 5, with 2, 2 and 5 passes and no
early give-up. These settings stay on top of it because they are
measurably faster at the same sizes; see
[Upstream's levels and these](#upstreams-levels-and-these) below.

In #403's runs against RAR 7.23 on Linux, each level landed within 0.5
percent of RAR's size and took 0.73 to 1.17 times its wall time and 0.90 to
1.17 times its CPU time, except non-solid level 3, which used 1.25 to 1.36
times RAR's CPU time over four runs, short of #403's target of 1.2; see the
[evaluation](../verification/rars-evaluation.md#benchmarks).

- Files: `src/codec/match_finder.rs` (`Cut`, the impatient descent),
  `src/codec/rar50/encoder.rs` (`EncodeOptions::tree_impatience`, the
  single-pass parse's token growth),
  `src/codec/rar20/encoder.rs` (the new cut type),
  `src/rar50/write/filter_policy.rs` (the settings),
  `src/rar50/write/compress.rs` (`solid_runs_per_job`, joined solid jobs),
  `src/rar50/write/plan.rs` and `src/rar50/write/mod.rs` (the job and
  dictionary sizes of the new settings), `tests/builder_tuning.rs`.
- Tests: in `src/codec/match_finder.rs`,
  `an_impatient_descent_counts_a_node_that_leaves_the_match_short_as_four`,
  `the_most_impatient_descent_ends_at_a_hash_collision`, and
  `a_seed_tree_hands_each_run_the_tree_it_would_have_seeded` at impatience 0
  to 2; in `src/rar50/write/compress.rs`,
  `solid_runs_are_joined_only_while_every_thread_keeps_a_job` and
  `solid_runs_code_alike_on_any_thread_count` with impatient trees and 1, 2,
  3 and 8 threads; the settings in `tuning_tests` of
  `src/rar50/write/filter_policy.rs`;
  `the_rar_like_levels_write_what_they_wrote_before_the_move_to_upstream`
  in `tests/builder_tuning.rs`, which compares sizes and BLAKE2s with the
  copy at `b05f4eb`. Upstream's tests that pinned its own level 3 to 5
  settings now pin these. Upstream's `tests/encoder_memory_regression.rs`
  writes the default level under memory ceilings; three of its tests
  failed on the assertion above before the single-pass parse grew with
  `grow_exact`.
- Issue: #403.
- Fork commit: [`0ef51bdb`](https://github.com/stokaro/rars/commit/0ef51bdb20312a6052eed4308b988fbdcc96a01b), "write: Bring the rar-like levels 3 to 5 close to rar's time".
- Upstream: not offered yet.

#### Upstream's levels and these

The benchmark set of the
[evaluation](../verification/rars-evaluation.md#benchmarks) (71.2 MB) packed as
RAR 5 by upstream at `52490c6c` and by ArcForge's build (then the copy in
`vendor/rars`, with the same code as the branch), with each one's default
tuning, on the Apple M3 Pro of the evaluation, shared with other work (load
average 13 to 17 on 11 cores), on 4 December 2026. Medians of three runs; CPU
is user plus system time. RAR 6.24 for macOS, from the evaluation's benchmark
run the same hour, for comparison.

| Level | Upstream | ArcForge | RAR 6.24 |
| --- | --- | --- | --- |
| 3 | 5.02 s, 28.9 s CPU, 36,828,087 B | 1.64 s, 11.6 s CPU, 37,672,544 B | 1.28 s, 6.5 s CPU, 37,534,170 B |
| 4 | 9.75 s, 64.2 s CPU, 35,614,135 B | 2.81 s, 20.3 s CPU, 36,877,655 B | 1.58 s, 8.9 s CPU, 37,223,116 B |
| 5 | 13.5 s, 98.4 s CPU, 35,439,034 B | 3.72 s, 25.5 s CPU, 36,669,307 B | 1.82 s, 11.4 s CPU, 37,119,827 B |
| 3 solid | 5.85 s, 32.6 s CPU, 36,251,441 B | 2.11 s, 12.3 s CPU, 37,081,934 B | 1.28 s, 7.6 s CPU, 36,931,613 B |

Upstream's levels pack 2 to 5 percent smaller than RAR 6.24 and take 4.3
to 8.6 times its CPU time; at levels 4 and 5 they come close to the old
ladder in size and time. ArcForge's levels stay within 1.2 percent of RAR's
size and take 2.5 to 3.9 times less CPU time than upstream's. On this loaded
machine they took 1.3 to 2.0 times RAR 6.24's wall time and 1.6 to 2.3
times its CPU time, more than against RAR 7.23 on the quiet Linux machine
of #403. Staying close to RAR's time is what the RAR-like levels are for, so
the branch keeps these settings; Smallest offers the slow, small end.

### Observe the application's cancellation flag

ArcForge cancels work through its own token, a shared `AtomicBool`. rars
cancels through `ReadCancellation`, whose flag is private, so the provider
would need a thread that waits on ArcForge's token and forwards it.
`ReadCancellation::from_flag(Arc<AtomicBool>)` observes a flag the caller
already owns instead; storing `true` in it is the same as `cancel()`, and
`child()` still gives a token that one stream can cancel alone.

- Files: `src/read_control.rs`.
- Tests: `crates/core/src/archive/rar/tests.rs::cancellation_stops_a_stream`
  in ArcForge.
- Issue: #83.
- Fork commit: [`958fd147`](https://github.com/stokaro/rars/commit/958fd1479816036279cf48f49b12a3ae4b1ae39d), "read_control: Let a cancellation token observe the caller's flag".
- Upstream: not offered yet.

### Write into a file the caller publishes

`Builder::write_to_path` stages, renames and replaces the output itself.
ArcForge publishes new archives through its own stage, which it verifies and
then links to the chosen name without replacing anything, so it needs rars to
write into a file it already created. `Builder::write_to` takes any writer,
but then rars cannot seek back to fill in headers: stored members are read
twice and large legacy members go through a spool. `Builder::write_to_file`
takes an open file and writes exactly as `write_to_path` does, without the
staging and rename.

- Files: `src/builder.rs`.
- Tests: the RAR creation tests in ArcForge's
  `crates/core/src/archive/rar/tests.rs`, and official UnRAR 6.24 testing and
  extracting archives written in every level, format and solid mode.
- Issue: #83.
- Fork commit: [`a95a7df6`](https://github.com/stokaro/rars/commit/a95a7df68e24f48ac5b7056b59e7753617af41b3), "builder: Write into a file the caller publishes".
- Upstream: not offered yet.

### List without reading the members between headers

rars walked the headers of a RAR 1.5 to 4 or RAR 5 archive through a reader
that filled a 16 KiB window whenever a read missed the last one. Where members
are small, several headers share a window and the walk takes few reads. Over
members of 16 KiB or more, every header cost a whole window of the member
data after it, which the walk then skipped: listing a non-solid archive of 64
members of 64 KiB read 1.0 MiB of its 4.0 MiB.

The reader now fills 256 bytes, enough for most headers, after a skip of
16 KiB or more, on its first read and after a step back. Each miss after a
shorter skip doubles the window, up to 16 KiB as before. A header past a
large member costs one read of 256 bytes; a longer header takes a second
read of 512. Extraction reads members through other readers and is
unchanged. The evaluation harness (`run --only adapter`) counts:

| Archive | Size | Listing read before | After | Last member read |
| --- | --- | --- | --- | --- |
| Non-solid, 64 members | 4.0 MiB | 1,048,600 B | 16,408 B | 65,536 B, unchanged |
| Solid, 64 members | 4.0 MiB | 1,048,600 B | 16,408 B | 4,195,200 B, unchanged |
| Non-solid, 512 members | 64 MiB | 8,388,632 B | 131,096 B | 131,072 B, unchanged |

The headers of the non-solid 4 MiB archive take 2,259 bytes. RAR 1.5, 2.0
and 2.9 archives of 64 stored members of 64 KiB read 1,048,584 bytes before
and 16,392 after. Archives of small members keep their windows: in RAR 5,
1,000 stored members of 1,500 bytes take 98 reads instead of 93, and read
about the same 1.5 MB as before, since their windows hold the data between
headers too.

RAR 1.3 archives, which rars writes as `ArchiveVersion::Rar14`, are not
changed. Their walk reads the headers alone already, but the signature scan
reads up to `SFX_SCAN_LIMIT` (8 MiB), since a RAR 1.5 or RAR 5 signature in
that range takes precedence over a RAR 1.3 one at the start. Stopping
earlier would change which archive opens.

- Files: `src/io_util.rs` (`ReadAhead`).
- Tests: `read_ahead_reads_little_past_headers_a_window_apart` in
  `src/io_util.rs`; `parsing_reads_headers_and_not_the_members_between_them`
  in `tests/reader_source.rs`, which failed before the change (RAR 1.5 read
  524,296 bytes for 32 headers).
- Issue: #406.
- Fork commit: [`f80d3b89`](https://github.com/stokaro/rars/commit/f80d3b892c2f56ae108799883e2df252b5ce90a1), "read: List archives without reading the members between headers".
- Upstream: not offered yet.

### Unicode names in RAR 2.9 to 4 archives

rars 0.13.2 wrote the name of a new RAR 2.9 to 4 member, or of a renamed one
that had no Unicode name, as its bytes alone, without the Unicode name field
(`FHD_UNICODE`) the format has. Readers
on Windows take such a name in the OEM code page, so 7-Zip and `tar.exe`
showed `Привет, мир.txt` as `╨ƒ╤Ç╨╕╨▓╨╡╤é, ╨╝╨╕╤Ç.txt`; see the
[evaluation](../verification/rars-evaluation.md#writing).

The builder now writes every UTF-8 name outside ASCII with the field, for
added and renamed members and in every part of a volume set. Names with
control characters and names that are not UTF-8 stay bytes alone, as
before.

- Legacy name: the UTF-8 bytes, as RAR for Unix writes it (checked with
  RAR 6.24 for Linux). A reader that ignores the field, such as bsdtar or
  UnRAR on macOS and Linux, still gets the right name; readers on Windows
  use the field.
- Field coding: RAR 3's, the reverse of the decoder rars already had. Copy
  runs are used only where the name's UTF-16 units equal the legacy bytes,
  so a run never depends on how the legacy name was chosen. The high byte is
  the nonzero one most units have, the first on a tie, or 1 if none. The
  fields match RAR 3.93 (two fixtures), WinRAR 4.20 (one fixture, given the
  same legacy name) and RAR 6.24 for Linux (Latin-1, Cyrillic and CJK names)
  byte for byte.
- Characters outside the BMP: written as UTF-16 surrogate pairs, as WinRAR
  writes them on Windows. rars, 7-Zip and libarchive read them back. UnRAR
  7.23 for Linux does not join the pair: it lists `😀 smile.txt` as
  `?? smile.txt` and cannot create the file (exit 9). RAR 6.24 for Linux
  writes U+1F600 as U+F600, which no reader can repair, so no coding serves
  every reader. The branch follows Windows, where the field matters.
- Editing: members copied from the source keep their name bytes and their
  field, or lack of one, unchanged. Only a renamed member gets a new name.
- RAR 1.3, 1.5 and 2.0 have no Unicode name field. The builder writes such
  names as given and reports them instead of refusing them:
  `Builder::non_ascii_legacy_names()` lists every name of an older format
  that is not ASCII, and every RAR 2.9 to 4 name outside ASCII that stays
  bytes alone. These formats exist for old readers, which read UTF-8 names
  correctly on the system that wrote them, so a refusal would block a
  working archive; a caller can show the list and let the user decide.
  ArcForge only reads RAR archives so far; a writer for these formats must
  show it.

- Files: `src/filename.rs` (`needs_legacy_unicode`, the encoder),
  `src/builder.rs` (`push`, `rename_by_id`, `non_ascii_legacy_names`,
  `keep_legacy_name_bytes_by_id`, and the volume-size check that refused
  Unicode names in volume output), `src/rewrite_plan.rs` (copied members
  without a field), `src/rar15_40/write/volumes.rs` (the field in volume
  parts), `src/rar15_40.rs` (a test), `tests/integration.rs` (the test
  module).
  Upstream's `Member::from_builder_entry` now sets the flag for volume
  parts itself, so that part of the change is gone.
- Tests: `tests/legacy_unicode_names.rs` (round trips of Cyrillic, CJK, Greek
  and U+1F600 names in RAR 2.9, 3 and 4 archives, fields compared with two
  RAR 3.93 fixtures, volume sets, renames, the list for the older formats,
  and an edit that keeps copied names); the encoder tests in
  `src/filename.rs` (WinRAR 4.20 and RAR 6.24 bytes, surrogates, the header
  length limit). One test in `src/rar15_40.rs` now builds its field by
  hand: it checks a field that does not depend on the legacy name, and the
  encoder's copy runs now do.
- Evaluation: the `names` section of `research/rars-eval` and a Windows step
  in `.github/workflows/rars-eval.yml` that requires 7-Zip and `tar.exe` to
  give back those names; see the
  [evaluation](../verification/rars-evaluation.md#writing).
- Issue: #410.
- Fork commit: [`7547eb4b`](https://github.com/stokaro/rars/commit/7547eb4b40ce7e6cae860c0675364750058d5e99), "rar15_40: Write Unicode names in RAR 2.9-4.x archives".
- Upstream: not offered yet; upstream at `98d1ed26` still writes these
  names as bytes alone.

### Refuse a volume set out of order before decoding

rars 0.13.2 checked the volume numbers of a whole RAR 5 set in
`test_volumes_with_options`, `extract_volumes_to` and `volume_members`, but
not in `extract_volumes_with_links`, which `extract_volumes_to_dir` also
uses, nor in `rar50::extract_volumes_to` and
`rar50::extract_volumes_to_with_redirections`. Those decoded across a
missing, swapped or repeated volume, so a deleted volume showed as a
decoding error such as "codec input is truncated" or "stored split file has
mismatched packed and unpacked sizes", depending on the data.

Upstream now checks each volume's number as the volume feed hands it out,
and its generic entry points (`extract_volumes_to`,
`extract_volumes_with_links`, `extract_volumes_to_dir`,
`test_volumes_with_options`) check a whole set before they decode
anything. The typed `rar50::extract_volumes_to`,
`rar50::extract_volumes_to_with_redirections` and
`rar15_40::extract_volumes_to` still decode the members before a gap and
fail when the feed reaches it, so with a volume missing they open a member
first. The branch checks the set in those as well, before they start, with
upstream's `volume_order::check_set`, made generic over `PlacedVolume`. The
rules are upstream's: RAR 5 numbers each volume from the start of the set,
and RAR 1.5 to 4 counts on from the volume before when both record a
number. RAR 1.3 and 2.0 volumes, and RAR 3.00 ones, whose end blocks carry
no number, still have nothing to check.

A review found two more problems, both now fixed for every entry point:

- A RAR 5 first volume records no number, and the order check took it as
  following any volume. The branch counts it as volume 0, so the first volume
  given again later is out of order: `[part1, part1, part2]` is refused at
  the second volume rather than the third, and `[part1, part1]` no longer
  passes.
- Salvaging (`ArchiveReadOptions::with_salvage`), a member split across a
  missing volume is promised what decodes from the volumes before it, but
  the check before decoding refused the set before anything was opened.
  When salvaging, no entry point checks the set first; the feed reports the
  gap when it reaches it, to the member error handler or as the call's
  error.

- Files: `src/volume_order.rs` (`check_set`), `src/volume_extract.rs` (the
  RAR 5 first volume's number), `src/lib.rs` (no check first when
  salvaging), `src/rar50/extract.rs`, `src/rar15_40/extract.rs`,
  `tests/integration.rs` (the test module).
- Tests: `tests/volume_set_order.rs` copies `htb_multivol` and `solid_multivol`
  (RAR 5) and `rev_newstyle` (RAR 4.20) into a scratch directory, deletes the
  second volume, swaps the second and third, or adds a copy of the second, and
  checks that every whole-set entry point, generic and typed, returns the error
  `test_volumes_with_options` gives without opening a member.
  `a_rar5_first_volume_given_again_later_is_out_of_order` gives the first
  volume twice, and `salvaging_a_set_with_a_volume_missing_reads_up_to_the_gap`
  checks that a salvaging extraction opens the split member, delivers the bytes
  before the gap and reports it.
- Issue: #441.
- Fork commit: [`cde91121`](https://github.com/stokaro/rars/commit/cde911217274c9459cdd6cbf2134c15144eb931e), "volumes: Refuse a typed volume set out of order before decoding".
- Upstream: not offered yet. Upstream's feed and generic checks superseded
  the rest of the change the copy of 0.13.2 carried.

### Check RAR 3 recovery volumes before rebuilding from them

rars 0.13.2 took a RAR 3 recovery volume (`.rev`) as recovery data from its
first byte to its last, with its number and the set's count of recovery
volumes from the caller. A recovery volume that RAR 3.10 or later writes
ends in a 7-byte trailer, so that trailer went into the parity and a volume
rebuilt from whole files came out with its last bytes wrong; rars's own test
zeroed the trailer first. Nothing checked the inputs either: a damaged
recovery volume, or a damaged data volume given as present, went into the
result, and the function returned success with wrong volumes. The
evaluation found this with RAR 6.24 `-ma4` sets (#405).

`Rev3Volume::parse` now reads the trailer: the number of data volumes less
one, the number of recovery volumes less one, the volume's place from 0,
and a CRC32 of every byte before the CRC32. It checks the CRC32 and refuses
a damaged recovery volume with a checksum error, so the caller leaves it
out. `Rev3Volume::old_style` takes a RAR 3.0 recovery volume, which has no
trailer, with the numbers its name gives (`name_V_R_F.rev`), and refuses a
volume whose trailer checks out. `repair_rev3_volumes_to` takes these in
place of raw bytes and numbers. It checks each data volume given against
its end block, which records the volume's number and the CRC32 of the bytes
before the block (RAR 4.20 and 6.24 write both; the RAR 3.00 fixtures
neither). A volume that does not match, or whose headers are damaged, is
rebuilt like a missing one, and when too few recovery volumes remain the
repair is refused. Every rebuilt volume is checked the same way before
anything is written, and one that fails refuses the repair. Volumes given
that check out are written as given.

A review of that first version found that it still returned bytes it had
not checked. Volumes with encrypted headers (`-hp`) passed every check, so
a RAR 6.24 `-ma4 -v100k -hp -rv2` set with its last volume deleted came
back with a last volume of 102,400 bytes instead of 33,416, and success; a
forged `.rev` with a recomputed CRC32 gave a wrong volume, and a damaged
volume given as present was written back unchanged. The repair now refuses
a set with encrypted headers, since without the password none of its
volumes can be checked, and finds the archive in a first volume after a
self-extracting program. In a set whose recovery volumes end in a trailer,
every data volume ends in an end block that records its number and CRC32,
so a volume without one, such as one cut exactly where its end block
starts, is damaged and rebuilt; before, it passed, and with another volume
missing the repair failed as too short. `Rev3Volume`'s fields are private
behind accessors and the repair checks its numbers again, so an index or
count its constructors refuse no longer panics or aborts on an allocation.
The decoder allocates for the missing volumes only, so a set of many small
volumes given with one large recovery volume no longer takes a recovery
volume's length for each, and the caller sets a limit on what the repair
holds.

RAR 3.00 writes neither a CRC32 nor a number in its end blocks, so its
volumes are checked only as far as their headers, and RAR 3.0 recovery
volumes not at all; damage elsewhere in those still goes into the result
undetected.

The layout is the one in the format notes rars names as its specification,
[bitplane/rar-research](https://github.com/bitplane/rar-research) at
`c87266e`, `doc/INTEGRITY_WRITE_SIDE.md` section 3.5, checked byte by byte
against the RAR 3.00 and RAR 4.20 fixtures. Those notes carry no license,
so nothing is copied from them, and no UnRAR source was read.

- API: `repair_rev3_volumes_to(data_volumes, recovery_volumes,
  max_rebuilt_bytes, write)` takes `&[Rev3Volume]`, whose numbers are read
  through methods, and refuses with `TotalOutputLimitExceeded` when the
  rebuilt volumes would take more than `max_rebuilt_bytes`; the separate
  count of recovery volumes is gone.
- Files: `src/rar15_40/rev3.rs` (new: `Rev3Volume`, the repair and its
  checks, moved out of `src/rar15_40.rs`), `src/rar15_40.rs` (the module,
  and two unit tests on the new API), `src/recovery/rar3/implementation.rs`
  (`reconstruct_missing_data_volumes`), the `rev_header_encrypted` set in
  `tests/fixtures/rar15_40/encrypted` with its README row,
  `tests/integration.rs` (the test module); in `crates/rars-cli`,
  `src/repair.rs` and `src/volumes.rs`, which build `Rev3Volume`s for
  `rars repair`; the `rar3_recovery` fuzz target; and the reader-consumer
  test that calls the repair.
- Tests: `tests/rev3_volumes.rs`, on the RAR 4.20 and RAR 3.00 sets in
  `tests/fixtures/rar15_40/rar300`, damaged at test time: the trailer and its
  CRC32; a deleted volume, the short last one included, rebuilt byte for byte
  from a whole recovery volume (before the change the last 7 bytes of the
  second volume came out wrong and the call succeeded); a damaged recovery
  volume left out; damaged packed data and a damaged header in a data volume
  rebuilt; two volumes swapped; damage that leaves too few recovery volumes
  refused without writing; a volume altered and given a matching CRC32, whose
  rebuilt neighbor then fails its own and is refused; recovery volumes from
  different sets, given twice or not at all; RAR 3.0 volumes taken from their
  names, and a RAR 3.0 rebuild with broken headers refused; a set with
  encrypted headers refused with a volume missing, with a damaged one given,
  whole, and after a self-extracting program; a volume cut at its end block
  rebuilt, alone and with another missing; the caller's limit. In the crate,
  numbers the constructors refuse, and memory for the missing volumes only. In
  `tests/rar15_40_fixtures.rs` the two repair tests take whole recovery
  volumes, and the test that kept a damaged volume now expects it rebuilt and
  refused. The `rev` check of `research/rars-eval` reads RAR 3 recovery volumes
  as it reads RAR 5 ones.
- Evaluation: `rev` run again on macOS arm64 with RAR 6.24 and UnRAR 6.24;
  see [Recovery volumes](../verification/rars-evaluation.md#recovery-volumes).
- Not covered: rars writes no RAR 3 recovery volumes, so the tests use
  committed sets: the two older ones and a small RAR 6.24 set with
  encrypted headers made for these tests.
- Issue: #442.
- Fork commit: [`2c3491c9`](https://github.com/stokaro/rars/commit/2c3491c993248d25a3d271dd1c815b246f299828), "rar15_40: Check RAR 3 recovery volumes before rebuilding from them".
- Upstream: not offered yet.

### Fit a named RAR 7 dictionary to the input

rars 0.13.2 fitted the dictionary it picked itself to the data, but used a
named one as given. With `Builder::new(Rar70).dictionary_size(4224 MiB)`
the evaluation's 13 KB `notes.txt` was written as a v70 member declaring
4224 MiB, which UnRAR 7.23 and RAR refused to test or extract without
`-md4224m`; RAR fits its `-md` size to the input (its manual: when the
files are at most half the dictionary) and wrote a v50 member with 128 KiB
for the same file (#405). UnRAR 6.24, which has no v70 decoder, reports
"Unknown method" for such an archive.

For the RAR 7 target a named dictionary is now the most the writer uses. It is
checked as before, then fitted to the smallest power-of-two multiple of 128 KiB
that holds the largest member, or the whole stream when the archive is solid,
without the level's cap, and never above the named size. A stored member
reaches nothing and gets 128 KiB, and a source of unknown length keeps the
named size. A size fitted below the named one is a power of two, and one of 4
GiB or less is written as a v50 member, as such sizes were before, so a
dictionary over 4 GiB is declared only for data larger than 4 GiB. A size
between two powers of two, such as 192 KiB, stands in a v70 member once the
data is larger than the one below it. The first version took a size equal to
the data as too small, so a review found data of exactly 4 GiB declaring 4224
MiB in a v70 member; it now gets 4 GiB in a v50 member. The RAR 5 target keeps
a named dictionary as given, as upstream's test pins.

A rewrite of a RAR 7 archive asks for the source's dictionary, so its small
members now come out as v50 members, which UnRAR 6 reads too.

- Files: `src/rar50/write/filter_policy.rs` (`dictionary_size_for_options`,
  `named_rar7_dictionary_size`), `src/rar50/write/mod.rs` (a unit test),
  `src/rar50/independent_history_tests.rs` and `tests/rewrite_settings.rs`
  (more data, below), `tests/integration.rs` (the test module).
- Tests: `tests/rar7_dictionary_fit.rs`: a 64 KiB file with 4224 MiB named
  declares at most what the RAR 5 path picks (128 KiB, v50) and decodes;
  before the change it declared 4429185024 bytes. The window reaches the
  larger member, or the solid stream, and a stored member gets 128 KiB; a
  192 KiB size stands for 160 KiB of input in a v70 member and is fitted to
  128 KiB for 100 KiB; sizes the format cannot take are still refused. A
  unit test in `src/rar50/write/mod.rs` covers sizes below 4 GiB, data of
  exactly 4 GiB and data past it. The tests that write v70 members with 192 KiB
  (`writer_uses_rar7_dictionary_fields_when_size_needs_v1_encoding`, the
  RAR 7 case of `src/rar50/independent_history_tests.rs`,
  `preserving_builder_keeps_rar7_compression_version` in
  `tests/rewrite_settings.rs`, and `accepts_rar70_v1_dictionary_size` in
  `crates/rars-cli/tests/cli.rs`) now give them more than 128 KiB of data.
- Evaluation: on macOS arm64 the evaluation harness's `dict-create`
  operation wrote the 64 KiB file with 4224 MiB named. Before the change
  UnRAR 6.24 listed it as `-md=4096M` and `t` failed with "Unknown method"
  (exit code 2); after it, `lta` shows `RAR 5.0(v50) -m3 -md=128K`, `t`
  passes, and `x` gives back the file. UnRAR 7.23 was not run on it.
- Issue: #443.
- Fork commit: [`8109fae6`](https://github.com/stokaro/rars/commit/8109fae6a79d89cfde9d628b996150ad57f34112), "rar50: Fit a named RAR 7 dictionary to the input".
- Upstream: not offered yet.

### Quick-open data under header encryption

The RAR 5 writer refused a quick-open record together with header
encryption, and the rewrite preflight refused an archive that had both, so
ArcForge could not edit an archive RAR made with `-hp -qo+` (#402). RAR
encrypts the quick-open data under the header key with an IV of its own,
padded with zeros to the cipher block; the padded length is its unpacked
size. The writer now does the same, with an encryption record holding the
header key's salt and the record's IV and a CRC32 that is a MAC, and the
preflight accepts an encrypted quick-open service behind encrypted headers.
A rewrite writes the record anew instead of reading it, because RAR 7.23 can
give it a password check value that does not match the password.

Behind encrypted headers UnRAR 7.23 takes headers from the quick-open record
only when a file comes right after the main header. With the first file
header damaged, it tests RAR's own `-hp -qo+` archive but not one whose
first block is the producer record. With both features the producer block
now goes after the files, and the preflight accepts it there as long as no
file follows it. An archive comment stays before the files, where RAR writes
it, and UnRAR does not use the record of such an archive, RAR's own included.

- Files: `src/rar50/write/engine.rs` (the encrypted record, the producer
  after the files), `src/rar50/write/headers.rs` (`quick_open_parts`),
  `src/rar50/write/layout.rs` (`quick_open_block_len`),
  `src/rar50/write/mod.rs` and `src/write_plan.rs` (the refusal removed),
  `src/rewrite.rs` (the preflight), `src/builder.rs` (the documentation).
- Tests: `tests/rewrite_header_encrypted_quick_open.rs` renames and deletes
  in `rar723_unix_hp_qo_rr.rar`, which RAR 7.23 for macOS made with
  `rar a -ma5 -m3 -hprars -qo+ -rr5%`, and rewrites the result again; the
  record repeats every header, a file follows the main header, and a
  producer block with a file after it fails the preflight.
  `tests/rar50_write_order.rs` now covers both features together in every
  layout, and the in-place and stored-member unit tests decrypt the record.
  `tests/rewrite_settings.rs` no longer expects the refusal.
- Issue: #402.
- Fork commit: [`b8b5e470`](https://github.com/stokaro/rars/commit/b8b5e4709f7dff37d011ab198de7c6f89ed88d55), "rar50: Write quick-open data under header encryption".
- Upstream: not offered yet.

### Check, rebuild and write recovery volumes a stripe at a time

rars 0.13.2 rebuilt a volume set from its recovery volumes in memory: every
volume and recovery volume whole, so a set of 4 GB volumes needed that much
memory and more, and it wrote no recovery volumes. `volume_recovery` checks
a set against its recovery volumes, rebuilds its missing and damaged volumes
and writes RAR 5 recovery volumes through traits the caller implements
(`VolumeReader` for the volumes, `RecoveryOutput` for the files written,
`RecoveryProgress` for progress and cancellation), reading and writing a
stripe of every file at a time. Memory grows with the stripe and the number
of files, not with their size. `check_recovery_set` says which volumes are
intact, missing or damaged, from a RAR 5 recovery volume's lengths and
CRC32s or a RAR 3 volume's end block, and which recovery volumes can be used;
`rebuild_volumes` writes the missing and damaged ones and checks each against
the same records; `write_rev5_volumes` writes the recovery volumes of a RAR 5
set as RAR's `-rv` does. A damaged recovery volume is left out, more volumes
to rebuild than usable recovery volumes are refused before anything is
written, and a RAR 3 set with encrypted headers is refused, as before.

- Files: `src/volume_recovery.rs` (new), `src/lib.rs` (the module),
  `src/rar50.rs`, `src/recovery/rar5.rs`, `src/recovery/rar5/implementation.rs`
  and `src/recovery/rar3/implementation.rs` (helpers made visible to the
  module), `tests/volume_recovery.rs` and `tests/integration.rs`.
- Tests: `tests/volume_recovery.rs`: the RAR 5 recovery volumes written for
  the volumes of `multivol_rev` equal the ones RAR wrote for them, byte for
  byte, and rebuild through both repairs; RAR 5 and RAR 3 sets
  rebuild their missing and damaged volumes as the in-memory repair does,
  RAR 3.0 sets from the numbers in their names; a damaged recovery volume,
  too many volumes to rebuild, recovery volumes of different sets and a RAR 3
  set with encrypted headers are refused.
- Evaluation: in ArcForge, RAR 7.23's `rc` rebuilt a deleted volume of an
  ArcForge set from ArcForge's recovery volumes byte for byte, and ArcForge
  rebuilt RAR 6.24's sets byte for byte (`crates/core/src/archive/rar/recovery_tests.rs`).
- Issue: #83.
- Fork commit: [`520beec4`](https://github.com/stokaro/rars/commit/520beec475d10ed6b6279231785161528997d778), "volume_recovery: Check, rebuild and write recovery volumes in stripes".
- Upstream: not offered yet.

### Give headers the flags RAR gives them

RAR 7.23 gives the main header, the Quick Open and recovery record service
headers and the end header of a RAR 5 archive the skip-if-unknown flag
(`0x0004`); rars gave it to its producer record only. Readers ignore the
flag on these headers, but RAR's repair writes the end header again in its
own form, so RAR's `r` returned an archive rars wrote with its last 8 bytes
changed. The writer now sets the flag where RAR does, and the repair's end
header has it too. Each flag still fits in one byte, so no header, volume or
recovery record changes length; only the headers' CRC32s and the recovery
data computed over them change. The archive comment, file and encryption
headers keep no flag, as RAR writes them.

- Files: `src/rar50/write/headers.rs` (`main_header_flags`,
  `END_HEADER_FLAGS`), `src/rar50/write/layout.rs`, `src/rar50/write/engine.rs`
  (the recovery record and Quick Open headers, the end header and the
  fingerprints below), `src/rar50.rs` (the end header a repair writes).
- Tests: the golden archives in `tests/fixtures/golden` were regenerated
  with `RARS_BLESS_GOLDEN=1`; each keeps its length, and every byte that
  changed is a flag, its header's CRC32 or recovery data. The fingerprints
  of `stored_pipe_tests` in `src/rar50/write/engine.rs` and the BLAKE2s of
  the RAR 5 and RAR 7 rows of `tests/builder_tuning.rs` were taken again;
  every length is the same.
- Evaluation: in ArcForge, RAR 7.23's `r` repaired damaged RAR 5 and RAR 4
  archives that ArcForge wrote with a recovery record into the archives
  before the damage, byte for byte, and RAR's own archives repair the same
  way (`a_new_archive_with_a_recovery_record_is_repaired_from_it`).
- Issue: #83.
- Fork commit: [`e7921346`](https://github.com/stokaro/rars/commit/e7921346406627c39f49f754840486366b16e485), "rar50: Give headers the flags RAR gives them".
- Upstream: not offered yet.

### Fit a body into a volume just past a recovery shard step

A recovery record's shard count grows with every 1 KiB of the archive, and
the record over a volume just past a multiple of 8 KiB is shorter than the
one just below it. The volume writer found its body budget by taking the
overhead of the largest body off the volume size; at such a size the body
that leaves still did not fit with its own, longer, record, and the writer
gave up with a budget of 0 and "volume size is too small". A 20 KB file at
5% in volumes of 8,192 to 8,264 or 16,384 bytes was refused, and a 150 KB one
at 8, 16 and 32 KiB, which RAR writes. The budget now steps down by what the
body is over until one fits, then searches upward as before.

- Files: `src/rar50/write/engine.rs` (`body_budget`),
  `src/rar50/write/volume_body_tests.rs`.
- Tests: `a_volume_just_past_a_recovery_shard_step_still_holds_a_body`
  writes a 20 KB member at 5% into every volume size from 8,000 to 8,400
  bytes in steps of 8, and 16, 24 and 32 KiB, and extracts some of the sets.
  The existing `small_recovery_volumes_stay_within_the_volume_size` accepts
  a refusal for any size and missed this.
- Evaluation: in ArcForge, sets of a 150 KB file at 5% in 8, 16 and 32 KiB
  volumes, stored and at level 3, write and pass RAR 7.23's `t`, with as
  many volumes as RAR writes, or one fewer at 16 KiB.
- Issue: #83.
- Fork commit: [`d7d1e22c`](https://github.com/stokaro/rars/commit/d7d1e22cbe9f6353095548bb769b897304334acf), "rar50: Fit a body into a volume just past a recovery shard step".
- Upstream: not offered yet.

### Plain checksums behind encrypted headers

RAR 7.23 writes the CRC32 and BLAKE2sp of an encrypted file plain when the
headers are encrypted (`-hp`), since the encrypted headers already hide
them, and as MACs keyed by the password only with `-p`, where the headers
are readable. rars always wrote MACs, so a file it packed again behind
encrypted headers changed from `CRC32` to `CRC32 MAC` in UnRAR's technical
listing (#505). The writer now takes the form from the headers, as RAR does,
for a member packed into a spool or straight into the file, a volume set's
last fragment, and a member re-encrypted as its fragments are written. A
fragment that a later volume continues keeps its plain CRC32 of the packed
bytes either way, as before, and a copied member keeps its source's
checksums and flags. The encryption record's flag says which form a header
has, so readers, rars included, check both.

- Files: `src/rar50/write/engine.rs` (`MemberEncryption::hash_mac`,
  `Enciphered`, `VolumeInPlace`, `prepare_volume_member`, `fragment_header`),
  `tests/encrypted_checksums.rs` and `tests/integration.rs`.
- Tests: `tests/encrypted_checksums.rs` writes RAR 5 and RAR 7 archives with
  and without header encryption, stored, packed, solid and with BLAKE2sp,
  into memory, into a file and as 16 KiB volumes. Behind encrypted headers
  every member's CRC32 is the CRC32 of its data and its BLAKE2sp the one an
  archive without a password records; with readable headers both are keyed
  and the flag says so; a continued fragment is never keyed. All three tests
  fail on the writer before the change.
- Evaluation: on macOS arm64 UnRAR 7.23 lists `CRC32` for the files of a
  solid archive and for the last fragment of a volume set that ArcForge's
  CLI wrote with `--encrypt-names`, the same values as RAR's `-hp` archive
  of the same files, and `CRC32 MAC` without it; `t` passes for all. The
  evaluation harness's `edit-rar723-encrypted-headers` case passes again.
- Issue: #505.
- Fork commit: [`3785f346`](https://github.com/stokaro/rars/commit/3785f346f63f777d45d5e5b0c419304372d5d016), "rar50: Write plain checksums behind encrypted headers".
- Upstream: not offered yet.

## Retired modifications

These were part of ArcForge's copy of 0.13.2 and are no longer applied.

### Edit archives that RAR for Unix wrote

rars 0.13.2 refused to delete or rename members in RAR 5 archives that RAR
for macOS or Linux wrote, because RAR sets the skip-if-unknown flag on
several headers and records a Unix host on its service records (#398).

- Upstream: merged upstream, bitplane/rars#996 (bf3fa131 and f8c49dee).

### Start a solid stream where RAR does

The RAR 5 writer marked the first member with data as solid when a
directory or an empty file came first, which libarchive refuses (#400).

- Upstream: merged upstream, bitplane/rars#1000 (d7ad5ce8).

### Levels tuned like RAR

`CompressionTuning::RarLike` (#399).

- Upstream: merged upstream, bitplane/rars#1001 (857576c7); bc9c9009 then
  made it the only ladder, and the branch keeps the old one as
  [Keep rars's own ladder](#keep-rarss-own-ladder).

### Keep the host of RAR 1.5 to 4 members a rewrite copies

rars 0.13.2 wrote every RAR 1.5 to 4 member a rewrite copied with host 0,
MS-DOS, so a save changed the host of members made on Windows (#83).

- Upstream: superseded by upstream's own version, 0f084f5e ("rewrite: Keep
  each legacy member's host when preserving"). It keeps the host on the
  paths ArcForge uses, the packed-data copy of #448 included, so the branch
  takes upstream's. ArcForge's RAR edit tests still compare each member's
  host after a save of RAR 2.50, 3.00 and 4.20 archives made on Windows.
