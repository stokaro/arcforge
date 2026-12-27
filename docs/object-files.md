# Program resources and object files

Open a program in ArcForge to browse the bytes it stores. ArcForge reads the
file as data. It never loads a library or starts the program. These views are
read-only and leave the original in place, even after Extract All.

See [firmware files](firmware-files.md) for UEFI volumes, standalone
firmware files and Intel HEX records.

## Choosing what to export

A Windows program can have several views of the same bytes. In a PE file,
`Sections` holds the section data as stored on disk, including padding.
`Overlay.bin` holds any bytes after the last stored section. A certificate table
can be part of the overlay. ArcForge checks its range but makes no claim about
a signature or trust. Exporting a resource does not transfer a signature.

- Under `Resources`, choose a type, name or numeric ID, then a language.
  Each entry is the exact raw payload without an added file header.
  Menu, dialog, manifest, RCDATA and unknown types remain available here.
- Under `Converted`, a generated file is a second entry. Info identifies
  the transformation and the original entry by ID and offset. Group icons
  and cursors also identify their image entries. These views can repeat
  data already counted under Sections and Resources.
- A recognized [Windows installer](installer-files.md) opens as its files.
  Choose the program to see its sections, resources and overlay.
- A game made with Godot can have its files at the end of the program. It opens
  as [those files](game-engines.md#godot-pck).
- To open a checked archive appended to a program, use **File > Open As…**.
  Return to the outer view with the same command. In the CLI, `info` gives
  the interpretation IDs. A filename extension alone cannot select a view.

For example, the small [bitmap sample](../tests/fixtures/object-views/bitmap.bin)
contains two resources. Use the ID printed by `list` for the item you want.

```sh
afc list --json --open-as pe@0 tests/fixtures/object-views/bitmap.bin
afc extract --open-as pe@0 --entry 1 --output raw tests/fixtures/object-views/bitmap.bin
```

Names in an object become individual path components. Long labels get a
digest suffix and reserved names are escaped. Repeated names keep separate
entry IDs. Extraction follows the [usual collision and placement rules](zip-browser.md).
Files get the permissions of any new file. Test reads the data and checks lengths.
It reports unverified data when the format supplies no payload checksum.

## Supported views and boundaries

| Input | Readable data | Limits |
| --- | --- | --- |
| [PE32 and PE32+](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format) | EXE, DLL and SYS layouts, sections, overlay, certificate range and resources | Standard optional headers. No memory image, relocation processing or recreation of source files. |
| [Windows resources](https://learn.microsoft.com/en-us/windows/win32/menurc/resource-file-formats) | Type, name or ID, language, code page, raw bytes and the conversions below | Three directory levels. A cycle, partial overlap or unmapped range fails the read. Two leaves can refer to the same complete payload. |
| [ELF32 and ELF64](https://gabi.xinuos.com/elf/03-sheader.html) | Stored sections, including string and symbol tables as bytes | Any number of sections and names of any length, as compilers of C++ make them (#1107). No sectionless images, synthesized NOBITS contents or decompression. |
| [Mach-O](https://developer.apple.com/documentation/kernel/segment_command_64) and [universal files](https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/fat.h) | Sections of 32-bit and 64-bit segments, with each architecture's own offsets | Aligned, nonoverlapping Mach-O slices. No zero-fill data, relocations or archive slices. |
| COFF | Section data of standard objects and of those with many sections (`/bigobj`), including long names in the string table | No import header variants. Uninitialized data has no bytes. |
| [PI terse images](https://uefi.org/specs/PI/1.8A/V1_TE_Image.html) | Stored sections at the offsets adjusted for the stripped header | No expansion to PE or interpretation of firmware behavior. |

The bitmap conversion adds a BMP header for uncompressed or supported
bitfield DIBs. ICO and CUR files combine a group with unambiguous image IDs
in its language. A cursor's hotspot goes into its directory entry. STRING
blocks yield numbered UTF-8 lines with quoted values. VERSION gives the fixed
file and product versions. Other fields stay in the original resource.
When a layout cannot be converted, use the raw entry. These views do not
recover an author's resource script.

## Reader and limits

The [reader](../crates/core/src/archive/views) checks each table against its
enclosing span before reading records. Sections can share their bytes, and their
memory can overlap, as in EFI programs of iPXE. A section whose data is behind the
end of a cut file is **Not read**, and the others are listed. Resources that cannot
be read as a whole are damage that a test reports. The reader
checks resource addresses against physical section bytes and counts retained
metadata and generated data against the open budget. Preview and export share
the same entries. Stored pieces refer to the open file by offset and length.
Generated headers and text stay separate. Streaming checks source identity,
cancellation, elapsed time and byte limits.

We evaluated [object 0.41.1](https://docs.rs/object/0.41.1/object/read/trait.ReadRef.html)
for section access. Its borrowed slices would need a backing buffer or a
cache with lifetimes covering the parse. ArcForge's positional reader charges
each read and keeps only the records needed after opening. The same small
range reader covers TE and the resource conversions. No object library,
system loader or command-line reader is required at runtime.

## Reproducing the samples

The [generator](../research/object-fixtures/generate.py) uses LLVM 23.1.7
with `llvm-rc`, `lld-link`, `llvm-mc`, `llvm-lipo` and
[`llvm-readobj`](https://llvm.org/docs/CommandGuide/llvm-readobj.html)
on PATH. Run it from the repository root with a fresh output folder.

```sh
python3 -I research/object-fixtures/generate.py samples
diff -r tests/fixtures/object-views samples
cargo test --locked --all-features -p arcforge-core object_views
cargo test --locked --all-features -p arcforge-ui-egui pe_resource_views
cargo test --locked --all-features -p arcforge-cli --test archive pe_resource_views
```

- The [resource script](../research/object-fixtures/sample.rc) and generated
  images contain original test data. The DLLs have no entry point. The
  program and driver layouts change the flags and subsystem of that sample.
  The TE sample replaces the PE headers and keeps the original section
  offsets. A unit test adds a synthetic certificate range. These are layout
  tests without a live program or a signed binary.
- The other objects contain a data string. LLVM reports the stored bytes and
  checks both architectures in the universal file. The tests compare the
  exported data with the corresponding ranges in each source.
- [long_names.py](../research/object-fixtures/long_names.py) assembles the
  objects with long names with binutils 2.44, for ELF and with MinGW for COFF, and
  reads the names back with `objdump`.
- 7-Zip 26.06 independently reads the ELF and BMP samples in the
  [conformance corpus](conformance.md#raw-and-transformed-exports).
  For the full DLLs, the reconstructed BMP matches the input image. The ICO
  image bytes agree with 7-Zip, which writes zero in the plane and bit depth
  fields where ArcForge preserves the group's values. Its raw cursor entry
  holds the two hotspot coordinates followed by the same image bytes.
