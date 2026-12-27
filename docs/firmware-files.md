# Intel HEX records and UEFI firmware files

Open a file, choose the entry in the list and use Info to see where its
bytes came from. The desktop and the CLI use the same read-only
`object-views-rs` provider. They never run these bytes, follow names onto
the host, access a device or offer to rewrite an image. Exporting a
selection or all entries leaves the input in place. A successful read
does not authenticate a publisher.

## Intel HEX

**Records** keeps each original line, including its line ending. The names
have the number of the line and start at `000001.hex`. A file of more than 1 MiB has
tens of thousands of lines, and then only the data is listed. **Data** joins adjacent
bytes in address order.
A gap starts another file named for its first address. For example, the
[sparse sample](../tests/fixtures/firmware/sparse.ihex) exports two 11-byte
files at `0x00010200` and `0xFFFFFE00`. It never allocates or writes the
gap. The decoded entry identifies its inclusive address range and source
record numbers. The original lines have their input offsets.

The [record definitions](https://www.keil.com/support/docs/1584/_hlp_hexfile.htm)
and [address rules](https://manpages.debian.org/bookworm/srecord/srec_intel.5.en.html)
guide the reader.

| Type | Interpretation |
| --- | --- |
| 00, 01 | Data and end of file. |
| 02, 03 | Segment base and optional CS:IP start address. Data that goes on behind the end of its segment goes on at the start, with a warning. |
| 04, 05 | Linear base and optional 32-bit start address. A record can cross a 64 KiB boundary. |
| Others | Preserve the line and warn. |

A file can have both kinds of addresses (#1107): GNU objcopy uses segments below
1 MiB and 32-bit addresses above that. The last base counts, as in SRecord. objcopy
adds the two, which is the same in its own files; ArcForge warns when it is not.

What is wrong with one line is said there, and the others are read. The data of a
record with a wrong checksum or length is left out, and a test does not pass. The
same holds when the end record is missing. When two records have different data for
one address, the later one counts, as in objcopy, and that is damage as well; the same
data twice is only a warning. Lines that are not records have no data. What comes
after the end record is one entry, `Behind the end record.txt`, and is not read.
Start addresses are metadata only.

## UEFI volumes and files

ArcForge opens the firmware of a PC, a server or a virtual machine: an image with
several volumes, one volume, or one file of a volume (#1102). It reads
[PI firmware volumes and files](https://uefi.org/specs/PI/1.9/V3_Code_Definitions.html)
and the compression of the [UEFI specification](https://uefi.org/specs/UEFI/2.10/19_Compression_Algorithm_Specification.html).

```sh
afc list /usr/share/OVMF/OVMF_CODE_4M.fd
afc extract /usr/share/AAVMF/AAVMF_VARS.ms.fd --output settings
```

An image is searched for volumes. Each volume is a folder that is named for its
place, and what is between the volumes is listed as such. A file that is one
volume shows its files at the top.

| Entry | What it contains |
| --- | --- |
| `0x00084000 Volume/` | A volume that starts there. |
| `0x00000000 Variable storage/` | The settings of a firmware from EDK II. `Variables/` has one file for each of them, with the names that Linux shows under `/sys/firmware/efi/efivars`. `Variables.bin` is the storage itself, with the deleted values, and `Other data.bin` what comes after it. |
| `0x00300000 Empty space.bin`, `0x00000000 Other data.bin` | A part of the image without a volume. |
| `Volume header.bin` | Original volume header with the extended header and its alignment bytes. Info gives the file system and the GUIDs. |
| `Files/001 PlatformPei/File.ffs` | The entire first file. The folder has the name that the file has in a section of its own. Info gives type, GUID and checksum status. Raw files also have a `Data.bin` entry. |
| `Sections/001/Section.bin` under a file | Complete section, including its header. Types 0x10–0x1C also expose the body as `Data.bin`. |
| `Decoded/` under a section | The sections in a section that holds others. |
| `Volume/` under a section | The volume in a volume image section, or in raw data. |

Compressed sections are decoded: the compression of UEFI and its variant from
Tiano, and the GUID-defined LZMA, LZMA with the filter for x86 code, and Brotli
[formats of EDK II](https://github.com/tianocore/edk2/tree/master/MdeModulePkg/Include/Guid).
The checksum of a CRC-32 section is checked. A GUID-defined section that says that
its contents need no work, such as a signed one, is read, too. For a decoded
child, Info distinguishes the physical offset of the outer compressed section from
the offset in the decoded buffer.

What is wrong with one item is said there, and the others are read. A volume whose
end is missing lists its files. When the length of a file is wrong, the rest of its
volume is one entry, `Rest.bin`. Files that are marked as deleted or were never
finished are left out, and a warning gives their number. Checksums say that data did
not change by accident. ArcForge does not check signatures.

Limits:

- An image has to begin with a volume, or with empty space and then a volume at
  4 KiB, 8 KiB and so on up to 8 MiB, as the images for ARM do. A dump of a whole
  flash chip that begins with an Intel descriptor, and a capsule for an update,
  are not recognized.
- Volumes with another file system than FFS2 and FFS3, such as those of the first
  revision, and variable storage of other makers stay original bytes.
- 32 levels of sections and volumes, and up to 1 GiB for one decoded section.
  Decoded sections stay in memory while the image is open, and the memory limit
  of the settings applies.

## Reproducing the examples

The [generator](../research/firmware-fixtures/generate.py) uses only short
text strings. LLVM 23.1.7 `llvm-objcopy` writes `notes.ihex`. SRecord 1.64
produced `sparse.ihex`. The two PI volumes and standalone file use a
synthetic freeform GUID. The nested sample wraps one text section and
compresses another with Python's LZMA-Alone encoder.

`image.fd` has variable storage, empty space, a volume with an extended header and
other data. Its files use each compression. The [writer](../research/firmware-fixtures/tiano.py)
of the UEFI compression follows the specification, and UEFIExtract decodes what it
writes. `--only-image` makes this file alone.

```sh
python3 research/firmware-fixtures/generate.py samples --seven-zip 7zz --srec-cat srec_cat
diff -r tests/fixtures/firmware samples
afc list --json samples/sparse.ihex
afc list --json samples/nested.fv
cargo test --locked --all-features -p arcforge-core --lib -- provider_tests::firmware::
```

The images of Debian's `ovmf` and `qemu-efi-aarch64` packages (edk2 2025.02) are too
large for the repository. All 14 open, and their files and sections, 4,472 in
total, are equal to those of UEFIExtract A71.

The optional reader flags only affect fixture verification. 7-Zip
26.06 on macOS and 26.02 on Linux independently matched the small HEX
payload and both children of the nested volume. The 7-Zip check uses the
small contiguous example only. SRecord on Linux extracted each sparse
range separately. The [conformance manifest](../tests/fixtures/conformance-manifest.json)
pins the input and export digests, original section or line and decoded
entry for the packaged checks.
