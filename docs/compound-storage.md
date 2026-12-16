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
shared or out-of-range chains. It does not certify tree color or sort order.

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
an unverified result. Export uses filesystem defaults for properties.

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
