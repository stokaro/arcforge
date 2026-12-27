# Provider conformance

Every archive provider runs through one shared harness (#43). It reads the
fixture manifest, runs each provider over reference archives that other
programs wrote, refuses the same damaged and hostile inputs in every format,
and reads what ArcForge writes back with a reader that is not ArcForge. The
per-provider tests stay; the harness makes sure no provider skips a check the
others pass.

The harness lives in `crates/core/src/archive/conformance` and runs with the
core tests:

```sh
cargo test -p arcforge-core --lib conformance
```

## The manifest

`tests/fixtures/conformance-manifest.json` (schema
`arcforge.conformance-manifest`, version 1) has the shared `inputs` of the
write cases and six lists.

`fixtures` are reference archives. Each names its provider and format by the
record IDs of `docs/formats.md`, its source (`path`, or `path#member` for one
row of a corpus such as `tests/fixtures/stream-corpus.txt` or one file of a
`.hex` set), the program that wrote it, and the entries an independent reader
found in it: ID, path, kind, size and SHA-256. A fixture can be derived from
another by declared mutations, as `zip-recovered` is cut from a CPython ZIP
before its central directory. `test` is the outcome the format's own checks
allow: `verified`, or `unverified` where the format records no data check
(raw TAR, raw Deflate, raw LZMA2, `.lzma`, Brotli, `.Z`, a scanned ZIP).
A format with no Test operation uses `not_offered` and has no `test` case.
LHA checks member sizes and CRC-16 again in its `test` case.
The `explicit` entry point passes the fixture's format through Open As.
These cases exercise listing and reading without claiming automatic detection.
`unwritten` lists members an
extraction never writes under their own name, with the documented rule.
`password` is the password of a fixture that has one. The packaged checks
give it to `afc` on standard input.
`sidecars` lists the files a fixture names and needs beside it, such as the
BIN file of a CUE sheet: each has a source, the name it is written under
and its SHA-256, and a sidecar whose bytes differ fails the fixture. A
negative case derived from such a fixture gets its sidecars too, unless it
reads a `source` of its own.

`negative` cases change a fixture's bytes, or read another reference file
(`source`, pinned by `source_sha256`), and name the operation that must refuse
the result and how: the `kind` of the typed error, the open diagnosis the user
sees, a test outcome, or `contained` for damage that must stay inside the
destination. `name` gives the file another name than the fixture's, as for
one volume of a set. Every provider answers eight categories: `truncated`,
`corrupt_header`, `wrong_password`, `path_traversal`, `oversized_entry`,
`unsupported_method`, `duplicate_name` (two entries with one path) and
`missing_volume` (one file of a set, alone). A category that cannot arise for
a provider is listed in `not_applicable` with the reason.

An extraction gives a new name to the second of two entries with one path. A
`duplicate_name` case asks for the strict one (`extract --names stop`), which
must refuse and write nothing. The runner then extracts again without the
option. That must not fail for the name, and when it completes, the report
must have the new name. A `path_traversal` case works the same way: the strict
extraction refuses the path, and the other one leaves the entry out and reports it
as `unsafe_path`.

A negative case also says what must still work:

- `fails` names the files that a `read_stream` or `test` case must fail.
  Every other file must still read as the fixture's bytes, or not be damaged.
  A `test` case that names none expects damage after the last entry.
- `written` names every file that a `contained` extraction writes, and the
  fixture's file whose bytes it has.
- `listed` is the number of entries the archive lists.

`writes` create an archive from the manifest's `inputs`, or rename and delete
in a fixture and save it as a new file. Each names its independent readers in
order of preference: `python:<module>` (CPython's `zipfile`, `tarfile`,
`gzip`, `zlib`, `bz2`, `lzma`, `compression.zstd`, `lzip`, which is
CPython's `lzma` with lzip's framing and checks, and `asar`, which is CPython's
`json` with the layout of ASAR and its checksums), or `tool:<program>` (`7zz`,
`zstd`, `brotli`, `lzip`, and `unrar`, the UnRAR that `ARCFORGE_UNRAR` names
and never one found on `PATH`).

`reader_exceptions` list the release targets that have no independent reader
for a written format, with the reason. There is one: RARLAB publishes no UnRAR
for Linux on ARM64. Everywhere else every write needs a reader that passed
(see [Readers in CI](#readers-in-ci)).

`exemptions` list operations a record offers that the manifest cannot run,
with the reason and where the evidence is instead.

Mutations: `truncate` (keep N bytes, or drop -N), `drop_first` (drop N bytes
from the start), `cut_at` (cut where some bytes first or last occur), `flip`,
`set`, `insert`, `replace` (a name of the same length, UTF-8 or UTF-16LE, with
the number of occurrences), `inflate` (unpack the raw DEFLATE that
`split-zip-sets.hex` keeps its files in), and `reseal` (`tar`, `7z` or
`rar5`), which recomputes the header checks after a change so that only the
intended damage is left.

### Where the expectations come from

Never from ArcForge. `scripts/update_conformance_manifest.py` fills in each
fixture's `input_sha256`, `expected_by` and `entries`, and the
`source_sha256` of a negative case with its own reference file:

| Format | Reader |
| --- | --- |
| zip, zip64 | CPython `zipfile` |
| tar-ustar, tar-pax, tar-gnu | CPython `tarfile` |
| 7z | 7-Zip (`7zz` or `7z`) |
| CAB | 7-Zip (`7zz` or `7z`), extracting the files and their implicit parent directories |
| WIM | `wimlib-imagex` 1.14.4 lists the images, and the generator hashed each tree before it made them |
| rar | UnRAR 7 (`ARCFORGE_UNRAR`, or `unrar` on `PATH`) |
| pe, object-files | 7-Zip checks the ELF sections and bitmap exports against LLVM inputs |
| aar | Python checks the lengths and SHA-256 fields of the plain Apple Archive sample |
| ihex, uefi | 7-Zip checks the contiguous HEX data and both nested section payloads. Python reads the original lines and sections. |
| ole-cfb | 7-Zip lists and extracts the directory objects and streams of both sector sizes |
| msi | 7-Zip exports the raw streams, `msiextract -l` lists the target paths, and `cabextract` extracts the files by key |
| inno | innoextract 1.9 reads the three files under the application folder in the solid zlib fixture and in the encrypted one |
| nsis | 7-Zip extracts the three files, and Python checks the envelope CRC32 and decodes the header with LZMA |
| streams, including explicit raw Deflate and LZMA2 | the payload table of the corpus the row comes from |
| zip-recovered | the entries of the fixture it is cut from |
| eml, mht, mbox | CPython `email` and `mailbox` decode the parts; the script names them by the rules in [Mail](mail.md) |
| tnef | what Debian's `tnef` 1.4.18 extracted, recorded with the fixture's SHA-256 in `tests/fixtures/mail/manifest.txt` |
| tbb | the messages at the places that `TheBat::Read_TBB` 0.02 found, recorded in `tests/fixtures/thebat/manifest.txt`, with CPython `email` for their parts |
| arj | the files that ARJ 3.10 packed, and what `arj` and 7-Zip extracted, recorded with the fixture's SHA-256 in `tests/fixtures/arj/manifest.txt` |
| arc | the files that arc 5.21q and `research/legacy-archives/make_old_arc.py` packed, and what arc and nomarch extracted, recorded with the fixture's SHA-256 in `tests/fixtures/arc/manifest.txt` |
| ace | the files that ACE 2.0 and acefile unpacked from archives of `research/legacy-archives/make_ace.py`, recorded with the fixture's SHA-256 in `tests/fixtures/ace/manifest.txt` |
| chm | the files that `chmcmd` packed, and what 7-Zip extracted, recorded with the fixture's SHA-256 in `tests/fixtures/chm/manifest.txt` |
| installshield-cab | what unshield extracted, recorded with the fixture's SHA-256 in `tests/fixtures/installshield/manifest.txt` |
| installshield-setup | the files that `research/installers/make_fixtures.py` packed, recorded with the fixture's SHA-256 in `tests/fixtures/installshield/manifest.txt` |
| install4j, wise, createinstall | the files that `research/installers/make_fixtures.py` packed, recorded with the fixture's SHA-256 in `tests/fixtures/installers/manifest.txt` |
| bsp | the lumps that CPython's `struct` and `lzma` read by the table of the map |
| quake-pak, vpk, freespace-vp | the inputs of `research/game-archives/make_fixtures.py`, which vgio 1.3.0, the Python package `vpk` 1.4.0 and [vp](https://github.com/daftmugi/vp) `8712319` read back |
| homeworld-big, relic-sga, zanzarah | the same inputs. [python-naabal](https://github.com/aheadley/python-naabal) `1ff7b7f`, relic-tool-sga-v2 2.1.0 and [zanzapack](https://github.com/kabbi/zanzarah-tools) `c1862c4` read them back; the last one leaves out four bytes of each file |
| egosoft-cat, egosoft-pck | the same inputs. [x3kc](https://github.com/DIMOSUS/x3kc) `1fdadcc` read the catalog of X3 and the packed file back, and [x4cat](https://github.com/meethune/x4cat) `62148b0` the catalog of X4 |
| godot-pck | what GodotPckTool 2.3 extracted from packages that Godot wrote, recorded with the fixture's SHA-256 in `tests/fixtures/game-engines/manifest.txt` |
| renpy | what Ren'Py 8.3.4 read from archives of its own archiver, of rpatool and of this repository, recorded with the fixture's SHA-256 in `tests/fixtures/game-engines/manifest.txt` |
| rpg-maker | what rpgmad-lib 8.1.0 decoded, recorded with the fixture's SHA-256 in `tests/fixtures/game-engines/manifest.txt` |
| mpq | what StormLib `d60b7e6` read, recorded with the fixture's SHA-256 in `tests/fixtures/game-engines/manifest.txt` |
| unity | what UnityPy 1.25.4 unpacked, recorded with the fixture's SHA-256 in `tests/fixtures/game-engines/manifest.txt` |
| asar | what `@electron/asar` 4.3.4 read, recorded with the fixture's SHA-256 in `tests/fixtures/asar/manifest.txt` |
| pst, pst-ansi, ost, ost-2013 | what `pffexport` of libpff 20180714 extracted, recorded with the fixture's SHA-256 in `tests/fixtures/outlook/manifest.txt` |
| installshield-z | what unshieldv3 extracted, recorded with the fixture's SHA-256 in `tests/fixtures/installshield/manifest.txt` |
| binhex, macbinary, applesingle, appledouble | what macOS's `binhex`, `macbinary`, `applesingle` and `ditto` decoded, recorded with the fixture's SHA-256 in `tests/fixtures/mac-files/manifest.txt` |
| lha | the contents that libarchive's own test asserts, and what lhasa 0.6.0 extracts, recorded with the fixture's SHA-256 in `tests/fixtures/lhasa-lha/manifest.txt` |
| stuffit | the forks that `unar` decoded, recorded with the fixture's SHA-256 in `tests/fixtures/stuffit/manifest.txt` |

Install `msitools`, `cabextract` and `innoextract` alongside 7-Zip and UnRAR before running the check.

```sh
ARCFORGE_UNRAR=/path/to/unrar python3 -I scripts/update_conformance_manifest.py
python3 -I scripts/update_conformance_manifest.py --check
```

Review the diff after running it: it is the expectation every provider is
held to. The harness fails when a fixture's bytes no longer match its
`input_sha256`. `--check` reads every fixture again and fails when a reader
finds something else than the manifest says. It does not compare the readers'
versions. CI runs it on Linux in the stream interoperability job.

TAR fixtures come from `tests/fixtures/tar-reference-corpus.txt`, which
`scripts/generate_tar_fixtures.py` writes with GNU tar and bsdtar; the
packaged checks in `docs/release.md` read the same corpus.

AR, CPIO, XAR, DEB, RPM and PKG fixtures come from
`tests/fixtures/package-corpus.txt` ([docs/packages.md](packages.md)). The
script reads them with small readers of its own, in Python, and holds every
file they find to the digests of what the format's own tool extracted when
the corpus was made; the readers give the order and the package's own data,
which no tool lists the way ArcForge does.

## What the harness checks

For each fixture, each operation is its own case, `<format>/<label>/<operation>`:

- `detect`: the open picks the fixture's provider and format, and an open
  canceled before it starts fails as canceled.
- `list`: IDs, paths and kinds in order, and every size the format records.
- `metadata`: Info's file count, total size and format, each entry's
  properties, and the inventory.
- `read_stream`: Preview of each file within the preview limit, and Hash of
  every file.
- `raw_extract`: Extract All with AppleDouble members kept, compared with the
  reader's tree by byte hashes, and Export of each file to a new name. A
  canceled extraction leaves no destination.
- `test`: the outcome above.

Every case also checks that the source file is unchanged.

### Raw and transformed exports

Byte hashes prove a raw export and nothing else. Where an extraction turns a
member into something else, the case `<fixture>/raw_extract/transformed`
checks the result's structure and where it came from instead. For AppleDouble
members (`tar-pax/bsdtar-3.5.3-appledouble`) that means: no `._` file is
written, the item each member describes keeps its own bytes, and the
extraction report names the member by its listing ID and path, the item it
went to, and what happened to each piece of metadata (applied, or not applied
with the reason on macOS; skipped elsewhere). The PE case (`pe/bitmap`) pairs each raw resource
with a BMP entry. It checks the BMP header, the source bitmap bytes after
the header, the transformation label and the original entry ID and offset.
The `object_views` tests use four PE images and compare the extracted ICO
directory and bitmap, all numbered strings and both version fields with
their original resources. The icon points back to the group and the
separate icon image. Each original entry keeps its source bytes and has
no transformation label. Run
`cargo test --locked -p arcforge-core --lib object_views::` to check the
pairs and the [stored game files and lumps](research/game-archives.md#stored-resources-in-arcforge).
The [PDF cases](pdf.md#evidence) read stored attachments and a document
encrypted with AES-256.
The [firmware examples](firmware-files.md) connect each converted HEX range
to the source lines and each LZMA child to the original section and offset
in the decoded stream. Both original and decoded exports must also match
the expected bytes.
The Outlook cases (`pst/unicode-permute` and the other layouts) export the
messages as EML files. Each file must have the bytes that Python's `email`
package read (`tests/fixtures/outlook/eml.txt` has what it found), and the
report must name the folder of the message that the file was built from.
The harness requires a transformed fixture for each format offering
`transformed_export`.

### Coverage

The harness fails when a registered provider or format has no fixture, when
a provider leaves a negative category unanswered, or when a record offers an
operation that no case runs and no exemption explains. An exemption for an
operation that is not offered fails too.

## The report

With `ARCFORGE_CONFORMANCE_REPORT=<file>`, the run writes one JSON document
(schema `arcforge.conformance-report`, version 1):

```json
{
  "schema": "arcforge.conformance-report",
  "version": 1,
  "manifest": "tests/fixtures/conformance-manifest.json",
  "manifest_sha256": "…",
  "source": {"revision": "<HEAD, or GITHUB_SHA without git>", "dirty": false},
  "target": "aarch64-apple-darwin",
  "os": "macos",
  "arch": "aarch64",
  "passed": 211,
  "failed": 0,
  "recording": false,
  "evidence": [
    {"id": "zip", "inputs_sha256": "…", "cases": ["zip/cpython-zipfile/detect", "…"]}
  ],
  "cases": [
    {
      "id": "tar-pax/pax.tar/list",
      "provider": "tar-rs",
      "format": "tar-pax",
      "operation": "list",
      "fixture": "tests/fixtures/tar-reference-corpus.txt#pax.tar",
      "input_sha256": "…",
      "creator": "bsdtar 3.5.3",
      "case_sha256": "…",
      "outcome": "passed"
    }
  ]
}
```

Case fields match the packaged evidence that `cargo xtask verify-package`
writes (see `docs/release.md`), so one reader handles both. `operation` is
always a record operation name. Negative cases add `category`; extraction
cases add `assertion` (`raw` or `transformed`); writes add
`independent_reader` with `name`, `version`, `outcome` (`passed`, `failed` or
`unavailable`) and `reason`. A failed case lists its `problems`.
`case_sha256` is the hash of what defines the case: its manifest entry, and
for a write that creates an archive also the shared `inputs` it archives. Two
reports therefore show when an expectation changed. `evidence` has the inputs
digest of each support evidence set in this checkout and the cases the set
names, and `recording` is set when `ARCFORGE_RECORDING_EVIDENCE` was (see
below).

`translation` is `rosetta-2` when an x86_64 macOS build ran on Apple silicon,
as it does in CI, and is left out when a build ran on its own hardware.

## Readers in CI

A reader that is not installed is reported as `unavailable` with the reason,
and the case passes on ArcForge's own read-back, so the harness runs on a
developer's machine without every program. A report that counts is held to
more: every write needs an independent reader that passed, unless
`reader_exceptions` names the format and the target. Two places check it:

- the harness itself, when it writes a report in CI (`CI` set), so the leg
  that lacks a reader fails;
- `cargo xtask verify-release --conformance-reports` (see
  [Provider conformance reports](release.md#provider-conformance-reports)).

Both also fail when a reader passes on an excepted target: then the exception
is no longer needed and must be removed.

CPython 3 is required in CI, as for the TAR interoperability tests. On the
hosted runners 7-Zip is installed on all three systems, `zstd` on Linux and
macOS, and CPython 3.14 or later reads Zstandard itself. CI installs the
official UnRAR and sets `ARCFORGE_UNRAR`
([Official UnRAR in CI](development.md#official-unrar-in-ci)). A variable that
names something else than UnRAR is an error, not a missing reader.

## Support evidence

A claim in `docs/formats.md` names an evidence set in
`crates/core/src/archive/support/records.rs`: fixtures, tests as
`path::function`, and conformance cases by ID or by a prefix ending in `/`.
`crates/core/src/archive/support/evidence.json` (schema
`arcforge.support-evidence`, version 1) holds what CI recorded for each set:
the source `revision` the run built, the `targets` whose reports passed, the
targets among them that ran `translated` with the translator, the
`inputs_sha256` of the set at that revision, and the run's address in `runs`.
Nobody types these values; `scripts/update_support_evidence.py` writes them
from the conformance reports.

The inputs digest covers each named fixture's bytes, each named test's
source (its attributes and body, found by its `#[test]` attribute) and what
defines each named case: its manifest entry, and the shared `inputs` for a
write that creates an archive. Line endings do not count. When any of them
changes, the record no longer describes what CI ran: the evidence is stale.

A test that some target skips is refused as evidence. An `ignore`, or a `cfg`
other than `cfg(test)`, counts on the function, on a module around it, on the
`mod` line of its file or of a file above it, and at the top of a file.

What fails and what only warns:

| Claim | No CI record, or not for every target of the provider | Stale record |
| --- | --- | --- |
| `verified` | `shipped_records_are_complete_and_match_the_compiled_providers` fails | `recorded_evidence_is_current` fails |
| `partial`, `experimental` | the page says "not recorded by CI", or names the targets | a warning in the test output; the page says "stale since `<revision>`" |

`docs/formats.md` and `crates/core/src/archive/support/stale-evidence.json`
list the stale sets as the last regeneration found them, and
`format_support_page` fails until they are regenerated, so a stale set
behind a partial claim shows in the diff of the change that made it stale.
The recorded revision may be a commit of a pull request that was squashed
into main; the digest, not the history, ties the record to its inputs.

### Telling that evidence is stale

```sh
cargo test -p arcforge-core --lib support
```

A stale set behind a verified claim fails `recorded_evidence_is_current`
with the set, the revision it was recorded at, and the old and new digests.
`--nocapture` shows the warnings for other claims, and
`git diff docs/formats.md` after regenerating shows "stale since".

### Recording evidence again

1. Commit the change and push the branch; any branch works, including a pull
   request's. `docs/formats.md` and `stale-evidence.json` do not need the
   "stale since" markers first: a recording run does not ask for them. It
   still fails when the page is out of date in another way.
2. Start the CI run that records evidence on that branch:

   ```sh
   gh workflow run ci.yml --ref <branch> -f record_evidence=true
   ```

   It runs the gate on every release target with
   `ARCFORGE_RECORDING_EVIDENCE=1` and `ARCFORGE_CONFORMANCE_REPORT`, so a
   stale or missing record does not fail it, and uploads each target's report
   as the `conformance-<target>` artifact only when that target's gate
   passed. Ordinary CI never sets `ARCFORGE_RECORDING_EVIDENCE`.
3. When the run has passed, record its reports and regenerate the page:

   ```sh
   python3 -I scripts/update_support_evidence.py --from-run <run-id>
   ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core --lib format_support_page
   ```

   The script refuses a run that did not end in success. It needs a report
   for every target in `release/targets.json`, all from one clean revision
   and one manifest, without a failed case, and with the same digest for each
   set. Every case that a set names must be in every report, and every write
   among them must have an independent reader that passed. The script keeps
   sets the run did not report.

   The run's `support-evidence` job does the same with the six reports and
   uploads the result as the `support-evidence` artifact. It starts when the
   native legs and the bundles have passed, so the artifact is there also when
   another job of the run failed. `--from-run` refuses such a run; commit the
   artifact's `evidence.json` instead.
4. Commit `evidence.json`, `stale-evidence.json` and `docs/formats.md`. That
   commit changes no input, so the evidence stays current.

`python3 -I scripts/update_support_evidence.py --check <report>...` fails
when `evidence.json` does not say what the reports say.

## Codec library self-checks

`crates/core/src/archive/backends.rs` checks each codec library once per
process, on first use: `flate2` (Deflate), `bzip2`, `lzma-rust2` (LZMA and
LZMA2), `ruzstd` (Zstandard) and `brotli`. Each check decodes rows of
`tests/fixtures/stream-corpus.txt` that reference tools wrote and compares
the result with the payload's SHA-256, then encodes a payload at the lowest
level ArcForge writes and decodes it again. `lz4_flex` only reads, and decodes
a row of the corpus and a block of an Apple Archive. `deflate64` and
`ppmd-rust`, which only read ZIP entries, decode an entry that 7-Zip wrote
(`tests/fixtures/zip-method-corpus.hex`). Unix compress is ArcForge's own
code and is covered by the stream tests.

A library that fails, whether absent from the build, giving wrong bytes or
panicking, is reported and refused early:

- `doctor --json` lists `backends` with `state` `ok` or `failed` and the
  reason, and `ready_for_archive_operations` is false, so the packaged checks
  in `docs/release.md` stop at the first `doctor` run of a broken bundle.
  The text form has a `Codec libraries` line.
- `formats --json` has the same `backends` list. A format whose every
  offered codec failed, such as `zstd` without `ruzstd`, lists each offered
  operation in `unavailable_here`; a format with another codec left, such as
  ZIP without `flate2` or TAR without `ruzstd`, lists the failed codec in
  `unavailable_codecs` and stays offered.
- Opening a stream, or a TAR inside one, whose codec failed, and writing one,
  fail with `provider_unavailable` and the reason before any work, and leave
  the source and destination untouched.
- ZIP, 7z and RAR archives open, read and write without running the checks. A
  broken library shows there as a failed entry, or as a failed check of the
  written archive before it is published.

`cargo test -p arcforge-core --lib backends` injects an absent, a broken
and a panicking library and checks each of these results.

## Searching for a panic

A reader that slices data of a file at a fixed place ends the program when the
data is shorter ([#1137](https://github.com/stokaro/arcforge/issues/1137)). A search
reads every sample many times with a few changed bytes:

```sh
ARCFORGE_ROUNDS=1000 cargo test -p arcforge-core --lib --all-features search_for_a_panic -- --ignored --nocapture
```

It is not part of the usual tests. `ARCFORGE_SEED` starts it with other changes, and
`ARCFORGE_FORMAT` takes one format alone. Half of the copies of 7z, RAR 5, TAR, DEB,
LHA, ARJ and WIM get the right checksums again. For the other formats a change
behind a checksum ends there, so the search does not replace a test of such a field.
