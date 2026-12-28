# Compound storage

Open a Compound File Binary (CFB) document to browse its storages as folders
and its streams as files. Select a stream to preview, hash or extract its exact
bytes. Unknown streams stay available. Opening the document does not start
its authoring application, interpret macros, decrypt Office documents, check
signatures or offer to rewrite them.

## Reading a document

ArcForge's `compound-rs` reader recognizes the eight-byte signature without a
filename suffix. It supports the little-endian [MS-CFB layout](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/)
with 512-byte sectors in version 3 and 4,096-byte sectors in version 4. Both
use 64-byte mini sectors for nonempty streams shorter than 4,096 bytes.
The reader checks the sector counts and links, including additional DIFAT
pages, and tracks ownership across the directory, the FAT, the mini FAT, the
root mini stream and the individual streams. It rejects truncated, cyclic,
shared or out-of-range chains. Some Windows Installer packages end immediately
after the last byte of a stream. The reader accepts a short final sector only
when a single stream claims it as the end of its chain and all declared bytes
are present. Metadata sectors must be complete. It does not certify tree
color or sort order.

The inspector records the directory ID, original UTF-16LE component bytes,
class and state information, and stored times where available. Control
characters appear as decimal codes such as `[5]`. Unpaired UTF-16 units appear
as `[U+D800]` and similar labels. Separators, embedded nulls and relative
components are invalid. Equal display paths keep different entry IDs and a
warning. Select by ID to distinguish them. Extraction uses the same destination
checks and collision choices as other formats.

Listing reads the directory and allocation tables. Adjacent fragments share
a range in the index. Selecting a stream reads only its ranges, including the
correct portion of a shared mini-stream sector. The index respects the memory
limit, and the directory and paths count against the metadata budget. Paths
are limited to 256 components and 16 KiB of displayed UTF-8. An operation
stops on cancellation, timeout, an exceeded read or output limit, or a
changed source. Test can check structure and length and compute a digest.
CFB contains no expected payload checksum, so a successful read alone gives
an unverified result. Exported files get the time and permissions of any new file.

## Windows Installer

Open an MSI package or an MSM merge module to inspect it without installing
anything. The reader runs on the same core as the CLI. It never calls Windows
Installer, starts a program in the package or applies a registry entry. The
database class ID selects this view. The filename alone does not.

- **Files** shows the target paths recorded by the package. A file's
  [Component](https://learn.microsoft.com/en-us/windows/win32/msi/component-table)
  identifies the directory. ArcForge walks its parents to `TARGETDIR`, chooses
  the long target names, and joins the
  [File](https://learn.microsoft.com/en-us/windows/win32/msi/file-table)
  sequence to the first [Media](https://learn.microsoft.com/en-us/windows/win32/msi/media-table)
  range that covers it. A folder here is relative to that root. The view
  cannot predict a destination set by an installation action or property.
  Two records mapping to the same path keep separate entry IDs. The normal
  extraction collision check still applies.
- **Tables** contains generated JSON for nonempty `Registry`, `ServiceInstall`,
  `ServiceControl`, `Environment`, `Shortcut` and `CustomAction` tables. Each
  view labels itself as synthetic and names its source. Strings are data,
  including command lines.
- **Raw storage** retains the original compound streams. A leading `!` marks
  a decoded table name. The stored name bytes remain in entry metadata.
  Choose a stream here for a byte-for-byte export, including an embedded
  cabinet. No signature is verified or rewritten.

### Following an installer file

An explicit compression flag on a file overrides the package summary. For a
compressed file, the file key identifies its cabinet member. A leading `#`
in Media selects an embedded stream. Merge modules use
[`MergeModule.CABinet`](https://learn.microsoft.com/en-us/windows/win32/msi/mergemodule-cabinet).
A plain cabinet name can select a file beside the package. The reader reuses
the [CAB decoder](cab.md) for stored, MSZIP, LZX and Quantum folders.
Files spanning linked cabinets and administrative images are outside this
subset. A loose file at the source root needs individual
approval. A source subfolder is never searched by basename.

If media is missing, select the affected file and choose **Preview** to open
the system file picker. A selection change alone never opens the picker.
Canceling or choosing a file that cannot supply the entry keeps the original
document open. In the CLI, supply `--sidecar NAME=PATH` for the expected name.
For example, to supply a cabinet saved under another name, run
`afc list external.msi --sidecar notes.cab=media/part.cab`.
An approved loose file must have the declared length. That does not establish
authenticity. ArcForge protects external inputs from output placement and
refuses to automatically move or trash an installer with shared inputs.

The reader accepts two- or three-byte string references, code page 0
(Windows-1252), 65001 (UTF-8), and the DOS, Windows, KOI8 and East Asian code
pages of the [filename encodings](filename-codecs.md). Unrecognized
schemas and encodings leave the raw streams available with a diagnostic.
A malformed directory chain or broken table reference makes the whole
archive test report damage even if each raw stream is readable. Unknown
features alone do not mark a document as damaged.

The open charges the compound index, database, generated views and cabinet
metadata against shared budgets. Reading an entry charges whole cabinet
blocks, including earlier blocks needed by a solid folder. Before extraction,
the reader accounts for the shared blocks in selection order. Contiguous
entries share one read. A rewind pays for the same blocks again. Skipping
an uncompressed range costs physical input only, while decoding an MSZIP or
LZX prefix also spends the output budget. A canceled or failed read cannot
substitute empty data. Open files and their names are
checked again before export.

## Reproducing the reference files

The development-only [writer](../research/compound-fixtures/src/main.rs)
uses `cfb` 0.14.0 in a separate locked workspace. The reader in ArcForge
keeps its own sector index so it can meter metadata reads, cap allocation
before building each table, cancel chain traversal and serve selected streams
through the same open source. Neither the writer nor a command-line archive
utility is a runtime dependency.

Run these commands from the repository root with a new output directory.

```sh
out=$(mktemp -d)
cargo run --locked --manifest-path research/compound-fixtures/Cargo.toml -- "$out"
for name in empty-v3 empty-v4 storage-v3 storage-v4; do
    cmp "$out/$name.cfb" "tests/fixtures/compound/$name.cfb"
    7zz t "$out/$name.cfb"
done
gzip -dc tests/fixtures/compound/difat.cfb.gz | cmp - "$out/difat.cfb"
7zz t "$out/difat.cfb"
cargo test --locked --all-features -p arcforge-core --lib -- provider_tests::compound::
```

The two populated documents exercise empty streams and folders, duplicate
leaf names in different storages, non-ASCII and control characters, the
mini-stream boundary and a stream crossing several sectors. 7-Zip 26.06
extracted the files used for the path, length and SHA-256 checks in the
[conformance manifest](../tests/fixtures/conformance-manifest.json).
The gzip fixture holds a 15 MiB stream and two additional DIFAT pages.
The corruption tests change copies in memory.

### Installer fixtures

Run `python3 research/compound-fixtures/generate_installers.py NEW_FOLDER`
with `wixl`, `msibuild`, `msiinfo` and `msiextract` from msitools 0.106,
gcab 1.6 and cabextract 1.11. The [source](../research/compound-fixtures/notes.wxs)
contains two short text files and inert sample table records. Generated
identifiers and creation times can vary. Compare extracted names and bytes
with the committed [fixtures](../tests/fixtures/compound), not whole
regenerated installers.

`msiextract` lists the target names and extracts both texts from the
embedded and external cabinets. The merge module has the same relative
names. Use `msiinfo extract module.msm MergeModule.CABinet` to export its
cabinet and `cabextract` to compare the files by key. To check a stored
cabinet, put `stored.cab` next to a copy of `external.msi` under the name
`notes.cab`. The uncompressed case uses `loose.msi` and the selected
`Read me.txt` source. The tests mutate copies for missing references, a
directory cycle, duplicate names, an unavailable code page and a cabinet
outside the directory. All tests read these files as data.
