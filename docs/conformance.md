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
`arcforge.conformance-manifest`, version 1) has five lists.

`fixtures` are reference archives. Each names its provider and format by the
record IDs of `docs/formats.md`, its source (`path`, or `path#member` for one
row of a corpus such as `tests/fixtures/stream-corpus.txt` or one file of a
`.hex` set), the program that wrote it, and the entries an independent reader
found in it: ID, path, kind, size and SHA-256. A fixture can be derived from
another by declared mutations, as `zip-recovered` is cut from a CPython ZIP
before its central directory. `test` is the outcome the format's own checks
allow: `verified`, or `unverified` where the format records no data check
(raw TAR, `.lzma`, Brotli, `.Z`, a scanned ZIP). `unwritten` lists members an
extraction never writes under their own name, with the documented rule.

`negative` cases change a fixture's bytes, or read another reference file,
and name the operation that must refuse the result and how: the `kind` of the
typed error, the open diagnosis the user sees, a test outcome, or `contained`
for damage that must stay inside the destination. Every provider answers six
categories: `truncated`, `corrupt_header`, `wrong_password`,
`path_traversal`, `oversized_entry` and `unsupported_method`. A category that
cannot arise for a provider is listed in `not_applicable` with the reason.

`writes` create an archive from the manifest's `inputs`, or rename and delete
in a fixture and save it as a new file. Each names its independent readers in
order of preference: `python:<module>` (CPython's `zipfile`, `tarfile`,
`gzip`, `zlib`, `bz2`, `lzma`, `compression.zstd`, and `lzip`, which is
CPython's `lzma` with lzip's framing and checks), `tool:<program>` (`7zz`,
`zstd`, `brotli`, `lzip`), or `deferred:<branch>` for a reader that lives
elsewhere. RAR's UnRAR read-back is on `feat/rar-wave3`, so the RAR writes
are deferred until that branch merges.

`exemptions` list operations a record offers that the manifest cannot run,
with the reason and where the evidence is instead.

Mutations: `truncate` (keep N bytes, or drop -N), `cut_at` (cut where some
bytes first or last occur), `flip`, `set`, `insert`, `replace` (a name of the
same length, UTF-8 or UTF-16LE, with the number of occurrences), and `reseal`
(`tar`, `7z` or `rar5`), which recomputes the header checks after a change so
that only the intended damage is left.

### Where the expectations come from

Never from ArcForge. `scripts/update_conformance_manifest.py` fills in each
fixture's `input_sha256`, `expected_by` and `entries`:

| Format | Reader |
| --- | --- |
| zip, zip64 | CPython `zipfile` |
| tar-ustar, tar-pax, tar-gnu | CPython `tarfile` |
| 7z | 7-Zip (`7zz` or `7z`) |
| rar | UnRAR 7 (`ARCFORGE_UNRAR`, or `unrar` on `PATH`) |
| streams | the payload table of the corpus the row comes from |
| zip-recovered | the entries of the fixture it is cut from |

```sh
ARCFORGE_UNRAR=/path/to/unrar python3 -I scripts/update_conformance_manifest.py
python3 -I scripts/update_conformance_manifest.py --check
```

Review the diff after running it: it is the expectation every provider is
held to. The harness fails when a fixture's bytes no longer match its
`input_sha256`.

TAR fixtures come from `tests/fixtures/tar-reference-corpus.txt`, which
`scripts/generate_tar_fixtures.py` writes with GNU tar and bsdtar; the
packaged checks in `docs/release.md` read the same corpus.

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
with the reason on macOS; skipped elsewhere). No record offers
`transformed_export`; the harness fails if one does without a transformed
fixture of that format.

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
  "source": {"revision": "<GITHUB_SHA or HEAD>", "dirty": false},
  "target": "aarch64-apple-darwin",
  "os": "macos",
  "arch": "aarch64",
  "passed": 194,
  "failed": 0,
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
`independent_reader` with `name`, `version`, `outcome` (`passed`, `failed`,
`unavailable` or `deferred`) and `reason`. A failed case lists its
`problems`. `case_sha256` is the hash of the manifest entry the case ran, so
two reports show when an expectation changed.

## Readers in CI

CPython 3 is required in CI (`CI` set), as for the TAR interoperability
tests. A missing program is reported as `unavailable` with the reason, and the
write case still passes on ArcForge's own read-back; the report shows which
targets lacked which reader. On the hosted runners 7-Zip is installed on all
three systems, `zstd` on Linux and macOS, and CPython 3.14 or later reads
Zstandard itself.
