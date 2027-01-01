# Filename decisions, explicit profiles and UTF-8 copies

Filename interpretation changes how ArcForge reads the original name bytes. It
never rewrites an archive or its payloads. The GUI and CLI use the same core
policy, filename preview and conversion planner. Explicit UTF-8 conversion is a
separate edit that is saved through the ordinary validated Save As writer.

## Review a decision before placement

On macOS, Shift-Command-E opens Filename Encoding. The first path is
selected so you can compare its central directory and local header bytes
immediately. When two validated ZIP headers disagree, select the affected
file and choose **Only** that entry in Scope. Choose the specific header
in Encoding. Apply stays disabled for the unchanged conflict. Reopening
the entry scope shows the choice you applied. Switching scopes discards
the pending reading and restores the active choice for the new scope.
Reset proposes Automatic and Cancel preserves the previous interpretation.

**Convert Filenames to UTF-8** shows the proposed bytes, the change to
each UTF-8 flag, and Unicode fields to remove from each header. A legacy
comment can require its own encoding. Stage Conversion is one edit that
you can undo before saving.

`names preview` reports every affected complete path, previous and proposed
interpretations, original validated candidate evidence, overridden declarations,
decoding failures and portable destination collisions. It is read-only. A
successful command means the preview was computed; inspect `can_apply`,
`can_place`, `unresolved_entries` and `collisions` before acting on the proposal.
`can_place` concerns names and paths, not payload integrity or destination access.

```sh
afc list sample.zip --json
afc names preview sample.zip --filename-encoding cp850 --json
afc names preview sample.zip --entry 0 --entry 3 --filename-encoding cp850 --json
afc names preview sample.zip --filename-encoding auto --json
```

The preview starts from Automatic. Without `--entry`, an archive choice applies
to the archive. With `--entry`, that command applies the common choice only to the
selected IDs. For a reusable mixed policy, use the existing revision-bound
per-entry options. Copy `REV` from the `metadata_revision` field returned by
`list` or `info`:

```sh
afc names preview sample.zip --metadata-revision "$REV" \
  --entry-encoding 0=cp850 --entry-encoding 3=cp866 --json
afc names preview sample.zip --metadata-revision "$REV" \
  --entry-name 0=local-unicode:0 --json
```

Use only candidate IDs actually reported by `list --json` or a preview for the
same revision. Normal fallback choices preserve reliable Unicode declarations.
`--recover-entry ID=ENCODING` and archive
`--filename-encoding-mode force` deliberately decode the original raw bytes
instead of following those declarations. Recovery requires an explicit codec.
`auto` restores Automatic. An extraction
[uses the names as they are shown](zip-browser.md#names-in-an-unknown-encoding)
and lists the guessed ones in `guessed_names`. Explicit CP437 accepts the current
provisional CP437 interpretation, so nothing is guessed any more.

A conversion or a rename with an unresolved name fails with exit code 4 before
creating output, and so does an extraction with `--names stop`. JSON stderr retains the typed archive error and adds
`filename_resolution`: affected entry IDs, the metadata revision, valid codec
names, candidate evidence and the relevant option forms. The CLI never reads
stdin or opens a prompt. Listing, metadata inspection and safe ID-addressed
content preview remain available while names are unresolved.

## Remembering in the GUI

Remembering is an explicit opt-in action for the current document's accepted
policy. Opening or previewing an archive does not create a preference file.
The desktop worker loads only an exact matching record, applies it through the
normal interpretation path and exposes whether remembered choices are active.
Reset changes the interpretation to Automatic; Forget removes the remembered
record. These operations do not make the archive dirty, change entry IDs or
modify staged archive edits.

The desktop host supplies the native per-user path:
`dirs::config_dir()/ArcForge/filename-decisions.json`. The core never discovers
this path. The directories selected by the operating system and the `dirs`
crate therefore remain authoritative; the CLI does not depend on that crate or
consult the GUI store. Capture/test controllers use an explicit isolated path.
There is no global remembered fallback.

### Identity and invalidation

A record is bound to all of:

- Provider identity and format variant.
- The verified `metadata_revision`.
- Entry count and explicit snapshot-local entry IDs.

For the built-in ZIP provider, the revision binds source length, original central
directory/footer bytes and every local header, name and extra field. A local-only
Unicode Path change invalidates a prior candidate selection, even when all
central metadata stays the same. Changed or reordered duplicate records cannot
reuse the old ordinal mapping.

A byte-identical copy, rename or move can restore the same policy: paths,
basenames, filesystem inode numbers and per-open snapshot IDs are deliberately
absent from the persisted identity. A replacement at the same pathname matches
only if this metadata identity matches. A payload-only change of identical
length that leaves all bound metadata unchanged can also match. This is a bounded
**filename-decision identity, not a whole-file hash or payload-integrity
assertion**. Run `test` or `hash` when payload verification is required.

### Privacy, limits and errors

Schema version 1 stores provider/format/revision/count, a retention timestamp,
the archive choice and per-entry choices. Choices contain only canonical codec
names, recovery booleans and header-qualified candidate IDs. It stores no source
path, archive basename, interpreted path, password or recovered payload content.
Encrypted entries and archives with encrypted headers remain session-only,
and so does an archive opened from inside an encrypted one (#54), at every
level below it, since it was decrypted to be read; remembering or exporting
their decisions returns `private_archive`.

The private GUI history is limited to 64 archives, 4,096 per-entry overrides in
each record and 2 MiB of serialized JSON. Reads and serialization stop at the byte
budget. Records expire after 180 days from the last explicit Remember action;
reads do not extend retention. Future timestamps, including after a clock moves
backwards, are not restored. A write prunes expired records and evicts the oldest
record when the archive-count limit is reached. A byte-limit failure preserves
the previous valid file and reports the limit; Forget older records to make room.

On Unix, the owned preferences directory is created with mode 0700 and files
with mode 0600. An existing non-private directory is rejected with a diagnostic.
On Windows, privacy relies on the inherited ACL of the operating system's
per-user configuration directory. Do not select a shared directory for GUI
history. Explicitly exported profiles are private files on Unix, but users can
choose to share them intentionally.

Store updates hold a nonblocking OS file lock and write/sync a sibling staging
file before atomic replacement. One reserved `.pending` name bounds leftovers
from an interrupted store update; the next lock owner discards an interrupted
partial write. Ordinary cancellation/error cleans up staging and leaves the old
file intact. Writers verify the parent directory and reread the expected target
before publication, then re-open the staging file without following symlinks and
verify its original identity and intended bytes in bounded chunks. These checks coordinate ArcForge writers in a private
owned directory; they do not promise isolation against a malicious process
running as the same user. Publication is the commit point: cancellation arriving
after publication cannot turn a saved decision into a reported failure.

Corrupt, oversized, unsupported-version or unreadable GUI history is ignored
with a diagnostic, so browsing still works. Writes do not silently replace
unrecognized data. To clear all history, close other ArcForge instances and
remove `filename-decisions.json` through the operating system. The adjacent
empty `.lock` file stores no decisions and may remain. Forget clears the matching
record; deleting the history clears all records. Neither action removes copies
that the user explicitly exported elsewhere.

The implementation uses the stable
[`File::try_lock`](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock)
contract (stable since Rust 1.89; nonblocking contention; release on handle drop)
and same-directory
[`rename`](https://doc.rust-lang.org/std/fs/fn.rename.html) replacement. It does
not implement a general settings framework or claim power-loss recovery for the
entire filesystem.

## Explicit headless profiles

The GUI history is not a CLI input. Export a standalone profile from the exact
policy intended for headless use, then pass it explicitly:

```sh
afc names export-profile sample.zip --filename-encoding cp850 \
  --output sample-filenames.json --json
afc names export-profile sample.zip --metadata-revision "$REV" \
  --entry-encoding 0=cp850 --recover-entry 3=cp866 \
  --output mixed-filenames.json --json
afc list sample.zip --filename-profile sample-filenames.json --json
afc names preview sample.zip --filename-profile sample-filenames.json --json
afc extract sample.zip --filename-profile sample-filenames.json \
  --output extracted --json
```

Profile paths remain native OS paths without lossy conversion. Unicode paths
are supported on all target OSes. Non-UTF-8 Unix path bytes work only when the
selected filesystem permits them; the Unix `OsString` type does not imply that
all filesystems accept arbitrary byte sequences. If the filesystem rejects a
name (for example, with EILSEQ on the macOS APFS runners), export returns a
structured profile I/O error. It preserves the source and any distinct Unicode
filename, and leaves no output or staging file.
The path tests always exercise Unicode round trips and probe raw-byte support;
unsupported names exercise the rejection and preservation assertions.

A profile must be an individual `arcforge-filename-profile` document, not the
GUI store.
The CLI accepts exactly the same decoded policy as the GUI. It rejects combining
`--filename-profile` with raw filename policy flags; export another profile or
supply explicit flags instead of silently merging competing choices.

An explicitly selected file does not expire according to GUI retention, but
identity validation is always strict. A stale file returns exit code 4 and the
structured error `filename_profile` with detail `stale`, including expected and
actual revisions. Corrupt/unknown documents and unsupported versions have their
own typed details. No output is placed on these failures. Export creates a new
file and refuses existing files, including source aliases; it never updates GUI
history. Atomic no-clobber publication uses the existing parent directory.

## Preview and save UTF-8 representations

Conversion requires resolved affected filenames and independently resolved
entry comments. Empty/ASCII comments and reliable Unicode comment declarations
need no extra flag. Legacy non-ASCII entry comments require an explicit
`--comment-encoding`; replacing invalid/conflicting comment declarations also
requires `--comment-recovery`. The EOCD archive comment remains a separate raw
preserved field. No payload text is transcoded.

```sh
afc names convert sample.zip --filename-profile sample-filenames.json \
  --metadata-revision "$REV" --dry-run --json
afc names convert sample.zip --filename-encoding cp850 \
  --comment-encoding cp850 --entry 0 --metadata-revision "$REV" --dry-run --json
afc names convert sample.zip --filename-encoding cp850 \
  --comment-encoding cp850 --entry 0 --metadata-revision "$REV" \
  --output sample-utf8.zip --json
```

`--dry-run` returns the complete selected conversion plan: before/after names,
raw and interpreted comments, local/central flag changes, removed Unicode extra
fields and whether each representation actually changes. It creates no output.
The actual operation returns this plan with the writer's report, including
`entries_converted` and retained-payload CRC verification. Selected conversion
requires the revision guard. Whole-archive conversion accepts an optional guard,
which is recommended when reviewing a plan in a separate process.

Entries outside the conversion set retain their original raw representation,
including unresolved names that the writer can safely preserve. The same writer
checks paths/collisions, encoded lengths, source identity, supported metadata,
compression and encryption restrictions, destination no-clobber rules and
payload CRCs before publication. The original archive is preserved on failure,
cancellation and success. The resulting copy can be reopened under Automatic;
its converted filenames are declared UTF-8 in both headers, and converted entry
comments in the central record share that declaration. If every selected
representation already satisfies the conversion, the preview marks all rows
unchanged. The save operation then reports that there is no edit to save and
creates no redundant copy.

## Focused verification

```sh
cargo test -p arcforge-core filename_profiles --lib
cargo test -p arcforge-cli --test filename_workflows
```

The profile tests exercise private permissions, OS-lock contention, interrupted
writes, cancellation, concurrent target replacement, version/corrupt/size
errors, retention/forget, copy/rename matching, reordered duplicates, local-only
Unicode metadata edits and the intentionally metadata-only identity. The CLI
suite runs independent processes without displays/stdin, verifies exact names,
policies, flags, comments, payload hashes and output paths, plants GUI history
that must be ignored, and varies locale. Writer fixtures and native GUI evidence
are recorded separately in the filename acceptance matrix and PR verification.
