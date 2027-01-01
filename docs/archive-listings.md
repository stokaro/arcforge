# Archive properties and listing export

ArcForge exposes shared metadata projections through `info --json`, the desktop
inspector and **Archive → Export Listing**. Export is an explicit user operation;
opening an archive does not persist its filenames or comments elsewhere.

`list --csv` retains its eight-column stdout schema:
`entry_id,metadata_revision,kind,size,compressed_size,name_state,path,raw_name_hex`.
It streams all records with lowercase kind/name-state values and no manifest.
The explicit `export listing` command and desktop export use the versioned
26-column schema documented below, including scope/source/view metadata and a
manifest. Their source revalidation and exclusive file-publication guarantees
do not apply to shell redirection of `list --csv`.

## Properties

`archive_properties` separates current-document totals from the exact selected
records. A staged deletion is excluded from that document's totals; a staged
rename keeps its original record ID. Original and compressed sizes are sums over
stored records, each counted once. Inferred folders add no bytes or records;
compressed entry bytes are not the archive file's physical length.

`entry_properties` includes the interpreted name and resolution/provenance, kind,
sizes, timestamp, compression method, original Unix mode, declared content
encryption, payload-read support, stored CRC32 and comment information. Unknown
timestamps, encryption algorithms and cryptographic digests remain `null`.
Payload-read support means the adapter permits preview or extraction of that
record, subject to operation limits and subsequent validation.

The selected provider owns format-dependent details. Its metadata projection
supplies the volume count, header-encryption declaration and comment decoding;
adapters that cannot establish these return unknown values. The shared layer
uses the actual snapshot's provider identity, format, operations and per-entry
access checks. `provider_write_supported` describes the provider's general write
capability; it does not promise an in-place modification operation. Listing an
archive does not imply that its payload codecs or
passwords have been verified.

For ZIP, opened sources are single-volume. Entry comments are decoded strictly
when EFS declares UTF-8, or as ASCII when every byte is ASCII. An unmarked legacy
comment remains undecoded, with its byte length retained. EOCD archive comments
have no EFS declaration. They are decoded as ASCII, or as UTF-8 when the bytes
are strictly valid UTF-8, which is how ArcForge writes an edited comment. Unicode Comment extra-field
reconciliation and an explicit legacy-comment conversion remain separate work.
The inspector retains original comment/name/extra bytes under deliberate
disclosure. A listing exports only known comment text, its encoding and byte
length, not diagnostic raw bytes.

Properties describe metadata, so `crc32_verified` is false and
`payload_integrity` is `not_verified`. The inspector's existing successful
payload preview can separately report its actual CRC verification. A stored
CRC32 is not a cryptographic digest or evidence of the publisher's identity.

## Desktop and CLI scopes

```sh
afc info sample.zip --entry 1 --json
afc export listing sample.zip --output inventory.csv --format csv --json
afc export listing sample.zip --entry 3 --entry 1 --output selected.txt --format text
afc export listing sample.zip --metadata-revision REVISION --output inventory.csv
```

The output filename must be new and its parent must already exist. Native OS
paths remain native through both interfaces. Existing filename-policy options
also apply to these commands; they interpret metadata without rewriting it.

The desktop **Archive → Export Listing** submenu offers **Full archive**, **Current
view** and **Selection**, each with **CSV…** and **Text…**. Choosing a command
prepares that scope in the archive worker and opens the operating system's native
Save dialog directly, with the selected format filter and a suggested filename.
On macOS the panel shows the prepared record count and explains the order
or how selected folders contribute their contents. With pending edits it
also explains that the export uses staged names and omits staged deletions.
Selection export is enabled only when records or folders are selected. Archive
and entry properties remain in the existing Info inspector.

| Scope | Records and order |
| --- | --- |
| `archive` | All retained records in archive order, ignoring search, location and collapsed folders. Staged deletions are excluded and staged names are included. |
| `current_view` | Actual visible record rows in displayed order, with the active filter/location recorded. Inferred folders are omitted because they have no stored record; descendants of collapsed folders are not visible records. |
| `selection` | Selected records plus selected folder descendants, each ID once, in archive order. CLI selection preserves the explicit `--entry` argument order. |

The scope, filter, location, staged-state flag, snapshot ID, metadata revision and
derived view revision accompany the output. The metadata revision binds the
source directory metadata, not every payload byte. The view revision additionally
binds the chosen scope, row order, selected names and their resolution state.
Duplicate filenames stay distinct through their original entry IDs. Invalid,
conflicting and provisional names remain visible with their resolution state;
exporting metadata does not approve those names for filesystem extraction.

The desktop prepares properties and selection expansion on its bounded archive
worker. The chosen document, scope and format are frozen during preparation and
while the native Save dialog is active;
generation checks reject a stale chooser or document. Export runs on the same
worker and supports cancellation. A successful publication remains successful
if cancellation arrives after its commit point.

## CSV schema, version 1

CSV is UTF-8 without a BOM, with CRLF record separators. Every field is quoted;
embedded quotes are doubled, and embedded CR/LF are retained inside quoted
fields. Readers must use CSV parsing, not split physical lines.

The header names are:

```text
row_type,schema_version,snapshot_id,metadata_revision,view_revision,scope,filter,folder,staged_changes,entry_id,path,name_state,name_provenance,kind,size,compressed_size,modified,compression_method,content_encrypted,payload_read_supported,stored_crc32,crc32_verified,cryptographic_hash,comment,comment_encoding,comment_bytes
```

The first data record has `row_type=listing` and carries the schema/version and
view metadata through `staged_changes`; entry fields are empty. Every following
record has `row_type=entry`, with identity/path/properties in the entry fields;
the manifest fields are empty. Even an empty archive produces the header and
manifest record. `entry_id` is a decimal unsigned integer, `size` and
`compressed_size` are byte counts, `stored_crc32` is eight lowercase hex digits,
and booleans are `true` or `false`.

`name_state` is `Resolved`, `Provisional`, `Conflict` or `Invalid`.
`name_provenance` uses the core's named representation (`DeclaredUtf8`,
`UnicodePath`, `UserFallback`, `Ascii`, `ProvisionalCp437`, `Recovery`,
`StagedRename`, `EscapedBytes`). `kind` is `File`, `Directory`, `Symlink` or
`Special`. Unknown timestamps/digests are empty fields; `comment_encoding=unknown`
distinguishes unavailable comment decoding from a known empty comment.

The schema preserves strings verbatim, including formula-like filenames. A
spreadsheet importer should import path/comment columns as text to retain those
strings. ArcForge does not prefix or mutate names to suit spreadsheet software.

## Escaped text schema, version 1

Text output uses the same header, manifest and fields, tab separated with LF
record separators. It escapes backslash as `\\`, tab as `\t`, CR as `\r`, LF as
`\n`, and other control characters as `\u{hex}`. Bidirectional formatting
controls U+202A–U+202E and U+2066–U+2069 also use `\u{hex}` so text readers retain
an unambiguous filename display. Other Unicode is unchanged.
There is exactly one physical line per record. Decode these escapes once after
splitting tabs; a literal backslash followed by `n` remains distinct from LF.
Empty/unknown-field rules are the same as CSV.

## Publication and limits

An export the user starts (the desktop's Export Listing and `afc
export-listing`) has no record, output, read or time limit: it reports how far
it has come, and Stop or Ctrl+C ends it. `ListingLimits::default()` keeps
100,000 source/output records, 128 MiB of serialized output, the default
archive read limit for rechecking entry headers and 30 seconds for a caller
that sets them. A script's `--max-entries`, `--max-read-bytes` and
`--time-limit-seconds` bound `export listing` with what the open left. Filter and location text each have a 64 KiB bound. Writes and source checks observe cancellation; an OS-blocked
read/flush cannot be interrupted by cooperative checks.

The provider validates the retained source metadata before and after streaming
and once more immediately before publication. This uses its dedicated
`verify_metadata` hook and does not require extraction capability. A provider
without this guard returns an explicit unsupported error.

The writer creates a uniquely named staging directory under the chosen parent
(mode 0700 on Unix), then streams into an exclusively created file (with the
permissions of any new file) with a bounded buffer, flushes it,
checks source and directory/file identities, then publishes through an exclusive
hard link. The publication is atomic and refuses an existing file, symlink or
hardlink. On a file system without hard links, such as FAT and exFAT, it is an
exclusive rename where the system has one (Linux and Windows), and otherwise
(macOS) a rename over an empty placeholder created exclusively under the name,
once the name is checked to still be that placeholder; no file of that name is
ever replaced. Failure/cancellation before publication
cleans owned staging work and leaves the requested destination absent. A competing
writer's destination is preserved. The source archive is never modified.

On Unix, if the CLI has to end an interrupted export before it returns, the
signal handler removes the staged file through its original directory handle
and removes the directory only if its identity still matches and it is empty.
The process ends by the signal without a JSON report in this case.

The lower-level `write_listing` API writes to a caller-owned sink and may leave
partial bytes on error; only `export_listing` provides the final-file publication
contract. Source metadata checks are not a whole-file cryptographic hash.
