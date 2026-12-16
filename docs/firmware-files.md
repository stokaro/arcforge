# Intel HEX records and UEFI firmware files

Open a file, choose the entry in the list and use Info to see where its
bytes came from. The desktop and the CLI use the same read-only
`object-views-rs` provider. They never run these bytes, follow names onto
the host, access a device or offer to rewrite an image. Exporting a
selection or all entries leaves the input in place. A successful read
does not authenticate a publisher.

## Intel HEX

**Records** keeps each original line, including its line ending. The names
start at `000001.hex`. **Data** joins adjacent bytes in address order.
A gap starts another file named for its first address. For example, the
[sparse sample](../tests/fixtures/firmware/sparse.ihex) exports two 11-byte
files at `0x00010200` and `0xFFFFFE00`. It never allocates or writes the
gap. The decoded entry identifies its inclusive address range and source
record numbers. The original lines have their input offsets.

ArcForge reads ASCII lines with LF or CRLF and an optional final newline.
It checks each byte count and checksum, requires a final end record and
accepts one address mode per file. The [record definitions](https://www.keil.com/support/docs/1584/_hlp_hexfile.htm)
and [address rules](https://manpages.debian.org/bookworm/srecord/srec_intel.5.en.html)
guide this subset.

| Type | Interpretation |
| --- | --- |
| 00, 01 | Data and end of file. Plain 16-bit spans stay within 64 KiB. |
| 02, 03 | Segment base and optional CS:IP start address. A data record cannot wrap around its segment. |
| 04, 05 | Linear base and optional 32-bit start address. A record can cross a 64 KiB boundary but cannot wrap past 0xFFFFFFFF. |
| Others | Preserve the line and warn. Data following an unknown type needs a new, explicit base. |

Mixed modes, multiple start records, overlapping ranges even with identical
bytes, control records with incorrect lengths or nonzero offsets, and text
after the end record are errors. Start addresses are metadata only.

## UEFI volumes and files

ArcForge reads [PI firmware volumes and files](https://uefi.org/specs/PI/1.9/V3_Code_Definitions.html).
A revision 2 volume needs an FFS2 or FFS3 file system identifier, a valid
block map, a matching length and a checked header. Extended volume headers
are unsupported. The reader accepts both erase polarities, active
data-valid files and alignment padding. File GUIDs must be unique except
on padding files. Header checksums and data checksums when present must
match. Large file headers require FFS3. A standalone file needs a
recognizable small PI file header and must fill the input.

| Entry | What it contains |
| --- | --- |
| `Volume header.bin` | Original volume header and its alignment bytes. |
| `Files/001/File.ffs` | Entire first file. Info gives its type, GUID, checksum status and starting offset. Raw files also have a `Data.bin` entry. |
| `Sections/001/Section.bin` under a file | Complete section, including its header. Leaf types 0x10–0x1C also expose the body as `Data.bin`. |
| `Decoded` under a section | Children of an uncompressed wrapper or an [EDK II LZMA section](https://github.com/tianocore/edk2/blob/master/MdeModulePkg/Include/Guid/LzmaDecompress.h) with processing required and a declared output length. |

For a decoded child, Info distinguishes the physical offset of the outer
compressed section from the offset in the decoded buffer. The original
section stays available. Standard PI compression, other GUID-defined
formats, unrecognized section types and unrecognized file types remain
raw with a warning. A malformed supported section fails the open.
There is no helper fallback.

Inspection accepts up to 64 MiB of input per UEFI volume or file. At most
16 section levels share up to 64 MiB of decoded data. The caller's smaller
metadata, memory, entry, time and read budgets still apply. The reader
checks cancellation throughout listing and decoding. The decoder and
retained buffers share the memory allowance. Preview and export apply
the normal per-entry and cumulative output limits.

## Reproducing the examples

The [generator](../research/firmware-fixtures/generate.py) uses only short
text strings. LLVM 23.1.7 `llvm-objcopy` writes `notes.ihex`. SRecord 1.64
produced `sparse.ihex`. The two PI volumes and standalone file use a
synthetic freeform GUID. The nested sample wraps one text section and
compresses another with Python's LZMA-Alone encoder.

```sh
python3 research/firmware-fixtures/generate.py samples --seven-zip 7zz --srec-cat srec_cat
diff -r tests/fixtures/firmware samples
arcforge-cli list --json samples/sparse.ihex
arcforge-cli list --json samples/nested.fv
cargo test --locked --all-features -p arcforge-core --lib -- provider_tests::firmware::
```

The two optional reader flags only affect fixture verification. 7-Zip
26.06 on macOS and 26.02 on Linux independently matched the small HEX
payload and both children of the nested volume. The 7-Zip check uses the
small contiguous example only. SRecord on Linux extracted each sparse
range separately. The [conformance manifest](../tests/fixtures/conformance-manifest.json)
pins the input and export digests, original section or line and decoded
entry for the packaged checks.
