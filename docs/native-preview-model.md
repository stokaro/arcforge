# Shared archive preview model

`build_archive_preview` in `arcforge_core::archive` implements the shared metadata
contract for [#95](https://github.com/stokaro/arcforge/issues/95). It builds a
bounded, owned hierarchy from an already opened `ArchiveSnapshot`. The macOS
[Quick Look extension](../crates/quicklook-macos/README.md) (#96) and the
[Explorer preview handler](../crates/preview-windows/README.md) (#97) show it.
Their installation is in the [release contract](release.md) (#98), and both are
held to one corpus of archives (#99, [below](#one-corpus-for-both-hosts)).
This model adds no native extension, payload renderer, filesystem mount, archive
write, extraction, process launch, or remote request.

A host reaches the model through `load_preview` (#94): it opens a path or a
stream the host lends (`PreviewSource`), under the short background budget,
for one request of `PreviewRequests`, and returns the model with that request's
generation and a bounded diagnostic when the archive could not be opened. A
path is never copied; a lent stream is read in place (ZIP) or through a private
copy of at most `PreviewLimits::lent_copy_bytes`. A model of a lent stream has
`payload_preview_supported` false: the stream is gone when the request ends. The
[native preview hosts decision](decisions/native-preview-hosts.md) records the
sources, budgets, threads and isolation of each host. `PreviewFailure` maps a
password the archive needs to `PasswordRequired`; a preview never asks for one.
It maps a volume, or another file the archive needs beside it, that is missing
or may not be read to `VolumesUnavailable`: a sandboxed host such as Quick Look
may read only the previewed file, and the application can ask for the others.
When an archive fails as unsupported or unreadable, `load_preview` reads its
start and end as the application's open alert does (`diagnose_open` for a path,
`diagnose_source` for a lent stream): a ZIP whose end is missing or whose
directory is damaged is `Corrupt`, not `Unsupported`, on every host. A panic in a
provider or a host reader ends the request as `Unavailable(Unreadable)` with a
generic diagnostic, never the panic's message, so a host does not wait on a
worker that is gone.

## Identity and hierarchy

A model carries the source snapshot ID, metadata revision, provider, format and a
host-supplied generation. The host advances its generation when interpretation,
edits, source, provider settings or model limits change. Apply a background
result only to that exact current generation. A metadata revision is not a hash
of all payload bytes. Model construction intentionally does not revalidate or
reopen the source; payload operations perform their own source checks.

Every original record has `PreviewNodeId::Entry(entry_id)`. Inferred folders use
`PreviewNodeId::InferredDirectory(exact_path)`; neither case folding nor Unicode
normalization changes that path. Expansion state belongs to these IDs within the
model identity, not to visible row indices. A hidden-items toggle retains the
same model and IDs. Siblings follow their first occurrence in source record
order, so repeated builds of the same input are deterministic.

Folders are inferred from slash-separated interpreted names. The first explicit
directory record at an exact path owns that folder's children and retains its
own entry ID and metadata. Every further directory record at the same path is a
separate sibling row with its own ID. Duplicate files, identical decoded names,
case/normalization collisions and a file with the same name as a folder also
remain separate rows. No member is chosen by basename.

Names with unresolved conflicts, invalid decoding, an empty component, leading
slash, `.` or `..` components remain individual root rows marked
`unstructured_path`. They are not repaired or normalized. Filename provenance,
resolution state, diagnostics and original-name hex remain available on each
record. Labels escape control, backslash and bidi-control characters using the
shared display rules; exact interpreted names remain in `record.name`. Bytes that
do not decode are spelled `\xNN` and are not escaped again.
Interpreted names are supplied by the existing filename policy: a Shift JIS
continuation byte `0x5c` is already decoded before any hierarchy delimiter check.
Preview hierarchy placement does not authorize extraction.

## Columns, hidden items and totals

Each record exposes its exact original/compressed size, optional modification
time, entry kind, encryption flag and provider-specific compression method.
Missing timestamps remain absent. Inferred folders have no invented archive
record, timestamp or own file size. Their `totals` describe loaded descendants.
Raw-name evidence is for deliberate diagnostic disclosure, not an ordinary
filename column.

The hidden policy is deterministic: any dot-prefixed path component, or a
top-level component exactly named `__MACOSX`, hides the row and its descendants.
The components `.` and `..` hide nothing, so an entry that leaves the archive's
folder, such as `../Escape.txt`, is shown.
It does not inspect the host filesystem or guess unexposed DOS hidden attributes.
`children(parent, show_hidden)` filters rows without deleting their underlying
records. A visible folder can therefore be empty when all its children are
hidden.

`summary(show_hidden)` distinguishes:

- `snapshot_records`: exact input record count, also available after a partial
  model build;
- `loaded`: every retained row, including hidden entries;
- `visible`: retained rows under the selected hidden policy, whether expanded or
  collapsed;
- `archive`: full-archive totals only for `Complete` or `Empty` models.

`items` counts original records plus inferred folders. `records` excludes
inferred folders; `files`, `directory_records`, `symlinks` and `special` partition
those records. `inferred_directories` is separate from directory records.
Original/compressed byte sums count each original record exactly once, including
an unusual directory record that declares nonzero content. Inferred directories
contribute no additional bytes. `unknown_original_sizes` and `unknown_packed_sizes`
count the records that do not record that size, as a gzip stream records no
original size and a compressed TAR no packed size per member; a byte sum with a
nonzero count is a lower bound. Per-folder totals contain the folder record and
its actual subtree; global totals are computed from original records, never by
adding overlapping folder totals. Arithmetic overflow stops the model with an
explicit limit state.

## Metadata and payload availability

`Complete` means that all input metadata records are represented. It makes no
claim about CRC, password validity, decompression or whole-archive integrity.
`payload_preview_supported` comes from the opened document's effective provider
capabilities. Each record calls the provider's metadata-only
`check_entry(EntryAccess::Preview, id)`:

- `RequiresValidation`: the provider permits a separate bounded read; no payload
  has been read or verified;
- `Unavailable(reason)`: the provider rejected that operation, with a bounded
  diagnostic;
- `NoFileContent`: an empty directory record has no file preview.

The model does not infer support from ZIP codec numbers. Encrypted ZIP content
currently remains unsupported, with its encryption flag and provider diagnostic
visible; the model does not suggest that supplying a password would enable an
absent backend. A host may explicitly report `PasswordRequired` when its own
header-loading provider actually distinguishes that state.

## Bounded work and partial states

Default limits are 100,000 records, 110,000 total nodes, 128 path components,
64 MiB of cumulative owned text/string descriptors, 256 MiB of metadata and
ancestor-lookup work units, and five seconds of cooperative execution time.
Node/edge/map counts bound fixed memory independently of text. Diagnostic vectors
charge their string descriptors even for empty messages. Provider error messages
are capped at 1,024 UTF-8 bytes with an ellipsis when truncated. Inferred path
keys borrow input during construction; the completed model owns its data.

Every record is checked against its complete required node/text budget before
adding any folders, so failure does not leave empty scaffolding for an omitted
record. Deep paths, repeated prefixes, large metadata and aggregate overflow
stop at explicit limits. Cancellation and timeout checks run between records,
diagnostic groups, path components and aggregate steps. Provider capability
checks must follow their existing metadata-only contract; an uncooperative
third-party implementation cannot be preempted by this model.

`Loading`, `Empty` and `Complete` are distinct. A build interrupted after accepted
records returns `Partial(reason)` and retains that complete prefix. Failure
before accepting a record returns `Unavailable(reason)`. Reasons distinguish
unsupported, password-required, corrupt, source-changed, limit, cancelled,
unreadable and volumes-unavailable states. Hosts can use `unavailable` before a snapshot exists and
`PreviewFailure::from_archive_error` for existing typed failures.

Partial summaries never invent a complete item/byte total. Subtree totals remain
absent when aggregate preparation did not complete. Changing a budget and
rebuilding is a new host generation, not an in-place continuation of a partial
model.

## One corpus for both hosts

[`tests/fixtures/native-preview-corpus.json`](../tests/fixtures/native-preview-corpus.json)
holds 20 archives and what a preview of each one says: its state, every row
with its depth, size, time and flags, and the totals. They cover nested, empty
and damaged archives, hidden and encrypted entries, unknown times and sizes,
duplicate, Unicode, legacy and invalid names, and declarations the data does
not back. [`scripts/native_preview_corpus.py`](../scripts/native_preview_corpus.py)
builds the archives; `--update` writes their bytes into the file and leaves the
expectations alone.

Five checks read the same file:

- a core test opens each archive as a file, as Quick Look does, and as a lent
  stream, as Explorer does, and expects the same model from both;
- a unit test of each adapter compares the text of every row and of the summary;
- [`check_macos_quicklook.py --corpus`](../scripts/check_macos_quicklook.py)
  previews each archive in Quick Look and compares the state and the number of
  rows with what the extension logged;
- [`check_windows_preview_handler.ps1`](../scripts/check_windows_preview_handler.ps1)
  previews each archive in File Explorer and reads the rows, the summary and the
  messages from the pane's own controls.

The two host checks also compare the SHA-256 of every archive before and after.
To add a case, add its archive to the script, run `--update`, and write the
expected preview by hand: an expectation copied from the program's output
proves nothing.

## Reproducible evidence

`scripts/generate_preview_fixture.py` uses Python's independent ZIP writer to
produce `tests/fixtures/native-preview.hex`. The original fixture contains an
explicit archive folder, an inferred nested folder, duplicate records, Unicode,
hidden content, a `__MACOSX` record and an empty folder. It is available for the
later native adapter scenes without copying reference artwork.

The fixture has 8 original records, 11 total rows, 6 regular files, 2 explicit
directory records and 3 inferred directories. Full original bytes sum to 43;
hiding hidden items shows 6 original records, 7 rows and 26 bytes. The duplicate
`Trip Photos/Beach/readme.txt` records keep IDs 1 and 2.

Focused tests use that independent fixture plus byte-controlled ZIP inputs for
duplicate directory/file collisions, normalization/case distinctions, invalid
and legacy names, zero/missing metadata, provider restrictions, budgets,
cancellation, source/generation identity and overflow. Tests verify the source
bytes and output directory stay unchanged. These are shared-model tests; native
rendering and cross-host comparison belong to the adapter deliveries.
