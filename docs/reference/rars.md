# rars: ArcForge's copy

ArcForge carries the [rars](https://github.com/bitplane/rars) crate in
[`vendor/rars`](../../vendor/rars) so it can fix what blocks ArcForge without
waiting for a release. Each fix is also offered upstream; when a release
contains it, the copy goes back to the published crate or to a smaller diff.

| | |
| --- | --- |
| Crate | `rars` 0.13.2, as published on crates.io; built as `0.13.2+arcforge` |
| Archive checksum | `1847bb2911a4a532744c10fd7a4eb9c94a287c0e0ae8abb374586993b45cf1e5` (the `Cargo.lock` entry) |
| Upstream commit | [`c5fafb98ffe7655494f2e278dab0bb8ffba410ce`](https://github.com/bitplane/rars/tree/c5fafb98ffe7655494f2e278dab0bb8ffba410ce/crates/rars), path `crates/rars` |
| License | Apache-2.0, full text in [`vendor/rars/COPYING`](../../vendor/rars/COPYING) |
| Fixture licenses | [`vendor/rars/tests/fixtures/LICENSES.md`](../../vendor/rars/tests/fixtures/LICENSES.md) |
| Users | `arcforge-core`'s RAR provider (`crates/core/src/archive/rar`, #83) through the workspace dependency, and `research/rars-eval` through `[patch.crates-io]` |

The first commit that adds the directory holds the unpacked archive
unchanged, so `git diff <that commit> -- vendor/rars` shows every ArcForge
change. `.gitattributes` keeps the directory byte-identical, CRLF fixtures
included. The root workspace excludes it; build and test it from its own
directory:

```sh
cd vendor/rars
cargo test --locked --config 'profile.dev.package."*".opt-level=3' \
  --config 'profile.dev.package.rars.opt-level=1'
```

The two `--config` flags stand in for the profile settings of the upstream
workspace, which a published crate does not carry. Without them the crypto
tests run unoptimized and take very long.

## Modifications

### Edit archives that RAR for Unix wrote

rars 0.13.2 refused to delete or rename members in any RAR 5 archive made by
RAR for macOS or Linux. RAR 7.23 sets the skip-if-unknown header flag
(`0x0004`) on its main header, its quick-open (`QO`) and recovery (`RR`)
service headers and its end header, and records Unix as the host of `QO`,
`RR` and the comment (`CMT`). The preservation preflight accepted only the
values rars writes itself, so it reported "main header metadata",
"unsupported derived service" and "end header flags" for every such archive.

The writer regenerates those headers and records on a rewrite. The flag only
tells an updater what to do with a block it does not know, and the host of a
service record is not metadata a user sees. The preflight now accepts the
flag on the main and end headers and on the three regenerated services, and
a Windows or Unix host on those services. RAR does not set the flag on `CMT`;
accepting it there loses nothing, since the comment is regenerated too. Other
flags and hosts are still refused.

- Files: `src/rar50.rs` (`HFL_SKIP_IF_UNKNOWN`), `src/rewrite.rs`.
- Tests: `tests/rewrite_rar7_sources.rs` with two RAR 7.23 fixtures and
  their provenance note `tests/fixtures/rar50/README-rar723-unix.md`; two
  expectations in `tests/rewrite_settings.rs` now use values that stay
  refused (split-before and host 2).
- Still refused: RAR 5 archives with encrypted headers *and* a quick-open
  record, because the rars writer cannot write quick-open data under header
  encryption, and volume sets.
- Issue: #398.
- Upstream: [bitplane/rars#996](https://github.com/bitplane/rars/pull/996).

### Levels tuned like RAR

rars's levels 3 to 5 pack 3 to 5 percent smaller than RAR at the same level,
in several times RAR's time: the optimal parse searches 32 to 128 tree
candidates. A new `CompressionTuning` setting keeps that ladder as `Rars`,
the default, and adds `RarLike`, where levels 3 to 5 search 4, 8 and 8
candidates with fewer passes and smaller dictionaries (4, 4 and 8 MiB).
With at most 8 candidates those levels also choose filters from byte
statistics instead of trial encodes, as levels 1 and 2 do. Levels 0 to 2 and
the older formats are the same in both. On the benchmark set each `RarLike`
level lands within 0.9 percent of RAR 7.23's size at that level; see the
[evaluation](../verification/rars-evaluation.md#benchmarks).

- Files: `src/filter.rs` (`CompressionTuning`), `src/lib.rs` (export),
  `src/builder.rs` (`Builder::compression_tuning`), `src/rar50/write/mod.rs`
  (`WriterOptions::tuning`), `src/rar50/write/filter_policy.rs` (the
  settings and dictionary caps per tuning), `src/rar50/extract.rs` (test
  constructors).
- Tests: `tuning_tests` in `src/rar50/write/filter_policy.rs` (settings,
  statistics-based filter choice), the dictionary caps in
  `the_cap_on_a_fitted_dictionary_climbs_with_the_level`,
  `tests/builder_tuning.rs` (round trips, and output that differs from the
  `Rars` tuning only at levels 3 to 5), and the `w-rar50-rar-like-*` and
  `w-rar70-rar-like-*` plans of the evaluation harness, which official
  UnRAR reads.
- Issue: #399.
- Upstream: [bitplane/rars#1001](https://github.com/bitplane/rars/pull/1001).
- Later: #403 changed the settings of levels 3 to 5 and the filter choice
  of levels 4 and 5; see
  [Faster RAR-like levels 3 to 5](#faster-rar-like-levels-3-to-5).

### Faster RAR-like levels 3 to 5

The `RarLike` levels 3 to 5 took 1.3 to 2.2 times RAR 7.23's wall and CPU
time on the benchmark set. Most of that time went into the optimal parse:
the binary-tree search, mostly at positions of text whose matches stay
short; pricing every position two or three times; and, on several threads,
seeding each job's tree from the dictionary before it, which costs about as
much as parsing the run. Three changes bring the levels close to RAR's
time at about the same sizes:

- The tree search can give up early (`EncodeOptions::tree_impatience`, the
  `Cut` of `TreeMatchFinder`). At 1, a node that does not lengthen the
  longest match while it is shorter than six bytes counts as four of the
  descent's budget; at 2, a hash collision also ends the descent. On the benchmark set, leaving out
  what the rest of such a descent would find costs little in size. The
  rule depends only on the nodes a descent has visited, so a tree seeded
  for a run still holds what the parse before it built, and the output is
  the same at any thread count. The default, 0, is the old search, and the
  `Rars` levels keep it.
- New `RarLike` settings: level 3 searches 8 candidates at impatience 2,
  level 4 12 candidates and level 5 12 with a nice length of 128, both at
  impatience 1. Levels 3 and 4 price once and level 5 twice, with flat
  prices on the first pass. Level 3 still judges filters from byte
  statistics. Levels 4 and 5 search more than 8 candidates, so they run
  sample encodes again; on the benchmark set that packs 0.13 percent
  smaller for about 4 percent more time.
- A solid archive joins runs into one job while every thread still has a
  job, the windows fit the budget, and the chain still takes at least two
  waves (`solid_runs_per_job`), as independent members already joined runs.
  A job of several runs seeds once and parses straight on. The two waves
  keep the first members reaching the output before the last are read. Each
  run still starts its own filter segment, and a run joins a job only where
  it starts on the job's grid of noise cells, so the archive is the same as
  with one run a job.

On the benchmark set each level now lands within 0.5 percent of RAR's size
and takes 0.73 to 1.17 times its wall time and 0.90 to 1.17 times its CPU
time, except non-solid level 3, which uses 1.25 to 1.36 times RAR's CPU
time over four runs, short of #403's target of 1.2; see the
[evaluation](../verification/rars-evaluation.md#benchmarks).

- Files: `src/codec/match_finder.rs` (`Cut`, the impatient descent),
  `src/codec/rar50/encoder.rs` (`EncodeOptions::tree_impatience`),
  `src/codec/rar20/encoder.rs` (the new cut type),
  `src/rar50/write/filter_policy.rs` (the settings),
  `src/rar50/write/compress.rs` (`solid_runs_per_job`, joined solid jobs).
- Tests: in `src/codec/match_finder.rs`,
  `an_impatient_descent_counts_a_node_that_leaves_the_match_short_as_four`,
  `the_most_impatient_descent_ends_at_a_hash_collision`, and
  `a_seed_tree_hands_each_run_the_tree_it_would_have_seeded` at impatience 0
  to 2; in `src/rar50/write/compress.rs`,
  `solid_runs_are_joined_only_while_every_thread_keeps_a_job` and
  `solid_runs_code_alike_on_any_thread_count` with impatient trees and 1, 2,
  3 and 8 threads; the settings in `tuning_tests` of
  `src/rar50/write/filter_policy.rs`. No golden archive changed: they use
  the `Rars` levels or older formats.
- Issue: #403.
- Upstream: not offered yet.

### Start a solid stream where RAR does

The RAR 5 writer marked every member after the first as a solid
continuation, so a solid archive that began with a directory or an empty file
had its first member with data marked solid. UnRAR accepts that, but
libarchive refuses it ("Declared solid file, but no window buffer initialized
yet"). RAR marks a member solid only once an earlier member has put data into
the stream, and the copy now does the same. The packed data does not change:
nothing came before that member in the stream.

- Files: `src/rar50/write/compress.rs` (the flag, and the hand-off of a member
  packed in place), `src/rar50/write/engine.rs` (the headers of members packed
  in place).
- Tests: `tests/solid_first_member.rs`;
  `an_in_place_member_after_an_empty_one_starts_the_solid_stream` in
  `src/rar50/write/in_place_tests.rs` for a member packed in place;
  `a_solid_volume_set_starts_its_stream_at_the_first_member_with_data` in
  `src/rar50/write/volume_body_tests.rs`; and the four solid plans of the
  evaluation harness, which libarchive now reads.
- Issue: #400.
- Upstream: [bitplane/rars#1000](https://github.com/bitplane/rars/pull/1000).

### Producer record names ArcForge

Every archive rars writes carries a small `RARS` service record naming its
producer, `rars/<version>`. The copy's version is `0.13.2+arcforge`, so
ArcForge's archives say `rars/0.13.2+arcforge`. The record keeps rars's
format, so stock rars still recognizes it and can edit those archives. Its
skip-if-unknown flag now uses the named constant (`src/rar50/producer.rs`).

- Files: `Cargo.toml` and `Cargo.lock` (the version).
- Tests: the existing `producer_marker*` tests, which build the expected
  record from the package version. The record is 9 bytes longer in every
  format, so the golden archives in `tests/fixtures/golden` were regenerated
  with `RARS_BLESS_GOLDEN=1`, and two tests that fix volume sizes in bytes
  were adjusted: `tests/extraction_links.rs` (141 to 150, the same split)
  and `tests/legacy_compressed_volumes.rs` (the last volume, 1610 to 1637).
- Issue: #401.
- Upstream: not offered; the version suffix is ArcForge's own.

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
- Upstream: to be offered with the provider; it adds one constructor and
  changes no behavior.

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
- Upstream: to be offered with the provider; it adds one method around the
  existing private file path and changes no behavior.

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
- Upstream: to be offered.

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
  every reader. The copy follows Windows, where the field matters.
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
  parts).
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
- Upstream: to be offered; upstream `main` at `0158a56` still writes these
  names as bytes alone.

### Keep the host of RAR 1.5 to 4 members a rewrite copies

rars 0.13.2 wrote every RAR 1.5 to 4 member with DOS attributes as made on
MS-DOS (host 0). A rewrite therefore changed the host of every retained
member made on Windows (host 2) or OS/2 (host 1), such as almost every
archive WinRAR made, although its attributes stayed the same. The host shows
in Info and in other tools, and decides how a reader takes the attributes.

The builder now keeps a DOS-family host with the DOS attributes it was given:
`Builder::set_legacy_host_os_by_id` sets MS-DOS, OS/2 or Win32 for a member
of RAR 1.5 to 4 output and refuses any other host, format or Unix
attributes. A rewrite that preserves a RAR 1.5 to 4 archive copies each
member's host with its attributes. New members still get MS-DOS.

- Files: `src/builder.rs` (`BuilderEntry::legacy_host_os`,
  `rar15_host_os`, `set_legacy_host_os_by_id`), `src/rewrite_plan.rs`.
- Tests: ArcForge's RAR edit tests save official RAR 2.50, 3.00 and 4.20
  archives made on Windows and compare each member's host after the save;
  the save's read-back compares the host of every retained member.
- Found by: the review of ArcForge's RAR editing (#83).
- Upstream: to be offered; upstream `main` at `0158a56` writes host 0.

### Refuse a volume set out of order before decoding

rars 0.13.2 checked the volume numbers of a whole RAR 5 set in
`test_volumes_with_options`, `extract_volumes_to` and `volume_members`, but
not in `extract_volumes_with_links`, which `extract_volumes_to_dir` also
uses, nor in `rar50::extract_volumes_to` and
`rar50::extract_volumes_to_with_redirections`. Those decoded across a
missing, swapped or repeated volume, so a deleted volume showed as a
decoding error such as "codec input is truncated" or "stored split file has
mismatched packed and unpacked sizes", depending on the data. RAR 1.5 to 4
sets with numbered end blocks got the right error, but only once extraction
reached the volume, after the members before it had been written.

The typed RAR 5 and RAR 1.5 to 4 volume extractors, which every whole-set
entry point goes through, now check the set before they decode anything and
refuse it with the error `test_volumes_with_options` gives, "in volume N:
volume is out of order". The rules are those of `volume_order`: RAR 5
numbers each volume from the start of the set, and RAR 1.5 to 4 counts on
from the volume before when both record a number. RAR 1.3 and 2.0 volumes,
and RAR 3.00 ones, whose end blocks carry no number, still have nothing to
check. Volumes handed over as they arrive (`Archive::extract_with_volumes`,
`extract_engine::walk_selected_volumes`) are still checked one by one as
they come, so a selection that ends before a gap still extracts.

- Files: `src/volume_order.rs` (`check_rar50_set`, `check_rar15_40_set`),
  `src/rar50/extract.rs`, `src/rar15_40/extract.rs`,
  `src/extraction_links.rs` (documentation).
- Tests: `tests/volume_set_order.rs` copies `htb_multivol` and
  `solid_multivol` (RAR 5) and `rev_newstyle` (RAR 4.20) into a scratch
  directory, deletes the second volume, swaps the second and third, or adds
  a copy of the second, and checks that `extract_volumes_with_links`,
  `extract_volumes_to`, `extract_volumes_to_dir` and the typed extractors
  return the error `test_volumes_with_options` gives without opening a
  member. Before the change `htb_multivol` without its second volume failed
  with "RAR 5 stored split file has mismatched packed and unpacked sizes",
  and the RAR 4 set opened its member before the refusal.
- Issue: #441.
- Upstream: to be offered.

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

Volumes that record no CRC32 and volumes with encrypted headers can be
checked only as far as their headers, and RAR 3.0 recovery volumes not at
all, so damage elsewhere in those still goes into the result undetected.

The layout is the one in the format notes rars names as its specification,
[bitplane/rar-research](https://github.com/bitplane/rar-research) at
`c87266e`, `doc/INTEGRITY_WRITE_SIDE.md` section 3.5, checked byte by byte
against the RAR 3.00 and RAR 4.20 fixtures. Those notes carry no license,
so nothing is copied from them, and no UnRAR source was read.

- API: `repair_rev3_volumes_to(data_volumes, recovery_volumes, write)`
  takes `&[Rev3Volume]`; the separate count of recovery volumes is gone.
- Files: `src/rar15_40/rev3.rs` (new: `Rev3Volume`, the repair and its
  checks, moved out of `src/rar15_40.rs`), `src/rar15_40.rs` (the module,
  and two unit tests on the new API).
- Tests: `tests/rev3_volumes.rs`, on the RAR 4.20 and RAR 3.00 sets in
  `tests/fixtures/rar15_40/rar300`, damaged at test time: the trailer and
  its CRC32; a deleted volume, the short last one included, rebuilt byte for
  byte from a whole recovery volume (before the change the last 7 bytes of
  the second volume came out wrong and the call succeeded); a damaged
  recovery volume left out; damaged packed data and a damaged header in a
  data volume rebuilt; two volumes swapped; damage that leaves too few
  recovery volumes refused without writing; a volume altered and given a
  matching CRC32, whose rebuilt neighbor then fails its own and is refused;
  recovery volumes from different sets, given twice or not at all; RAR 3.0
  volumes taken from their names, and a RAR 3.0 rebuild with broken headers
  refused. In `tests/rar15_40_fixtures.rs` the two repair tests take whole
  recovery volumes, and the test that kept a damaged volume now expects it
  rebuilt and refused. The `rev` check of `research/rars-eval` reads RAR 3
  recovery volumes as it reads RAR 5 ones.
- Evaluation: `rev` run again on macOS arm64 with RAR 6.24 and UnRAR 6.24;
  see [Recovery volumes](../verification/rars-evaluation.md#recovery-volumes).
- Not covered: rars writes no RAR 3 recovery volumes, so the tests use the
  two committed sets, and none has encrypted headers.
- Issue: #442.
- Upstream: to be offered.

### Fit a named RAR 7 dictionary to the input

rars 0.13.2 fitted the dictionary it picked itself to the data, but used a
named one as given. With `Builder::new(Rar70).dictionary_size(4224 MiB)`
the evaluation's 13 KB `notes.txt` was written as a v70 member declaring
4224 MiB, which UnRAR 7.23 and RAR refused to test or extract without
`-md4224m`; RAR fits its `-md` size to the input (its manual: when the
files are at most half the dictionary) and wrote a v50 member with 128 KiB
for the same file (#405). UnRAR 6.24, which has no v70 decoder, reports
"Unknown method" for such an archive.

For the RAR 7 target a named dictionary is now the most the writer uses.
It is checked as before, then fitted as the RAR 5 path fits its own
choice: the smallest power-of-two multiple of 128 KiB that reaches past the
largest member, or the whole archive when it is solid, but without the
level's cap, and never above the named size. A stored member reaches
nothing and gets 128 KiB, and a source of unknown length keeps the named
size. A size fitted below the named one is a power of two, and one of
4 GiB or less is written as a v50 member, as such sizes were before, so a
dictionary over 4 GiB is declared only for data that reaches past 4 GiB. A
size between two powers of two, such as 192 KiB, stands in a v70 member
once the data reaches past the one below it. The RAR 5 target keeps a
named dictionary as given, as upstream's test pins.

A rewrite of a RAR 7 archive asks for the source's dictionary, so its small
members now come out as v50 members, which UnRAR 6 reads too.

- Files: `src/rar50/write/filter_policy.rs` (`dictionary_size_for_options`,
  `named_rar7_dictionary_size`).
- Tests: `tests/rar7_dictionary_fit.rs`: a 64 KiB file with 4224 MiB named
  declares at most what the RAR 5 path picks (128 KiB, v50) and decodes;
  before the change it declared 4429185024 bytes. The window reaches the
  larger member, or the solid stream, and a stored member gets 128 KiB; a
  192 KiB size stands for 160 KiB of input in a v70 member and is fitted to
  128 KiB for 100 KiB; sizes the format cannot take are still refused. A
  unit test in `src/rar50/write/mod.rs` covers the reach up to 4 GiB and
  past it. The tests that write v70 members with 192 KiB
  (`writer_uses_rar7_dictionary_fields_when_size_needs_v1_encoding`, the
  RAR 7 case of `src/rar50/independent_history_tests.rs` and
  `preserving_builder_keeps_rar7_compression_version` in
  `tests/rewrite_settings.rs`) now give them more than 128 KiB of data.
- Evaluation: on macOS arm64 the evaluation harness's `dict-create`
  operation wrote the 64 KiB file with 4224 MiB named. Before the change
  UnRAR 6.24 listed it as `-md=4096M` and `t` failed with "Unknown method"
  (exit code 2); after it, `lta` shows `RAR 5.0(v50) -m3 -md=128K`, `t`
  passes, and `x` gives back the file. UnRAR 7.23 was not run on it.
- Issue: #443.
- Upstream: to be offered.

### Manifest

`Cargo.toml` registers the seven new test targets, since the published
manifest lists its tests explicitly.
