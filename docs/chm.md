# CHM help files

A `.chm` file, Compiled HTML Help, holds the help of a Windows program: its
pages, pictures, style sheets and scripts. ArcForge opens it as a list of
those files
([#995](https://github.com/stokaro/arcforge/issues/995)). The desktop and the
CLI use the same read-only `chm-rs` provider. It works the same on macOS,
Windows and Linux. The file managers offer ArcForge for `.chm` files and leave
the default program as it is. Quick Look and the Explorer preview pane list what
is in them.

A file is recognized by the signature `ITSF` at the start and a version
number after it, whatever its name. ArcForge reads version 3. It also reads
version 2, which has a shorter header and its data right after the directory.
No file of version 2 was found, so only one built for the tests shows that.
Another version is refused by name.

## What is listed

- **Pages, pictures and other files** in their folders, with their sizes.
  They are in the order of their data, so an extraction decodes everything
  once.
- Streams that only the help viewer uses are **not listed**: names that
  start with `#` or `$`, such as `#SYSTEM` and `$OBJINST`, and those that
  describe the compression, such as `::DataSpace`. Info says how many there
  are.

Names are UTF-8. The format has no dates, permissions or comments.

Info shows the title, the first page, the program that wrote the file, the
Windows language ID, the format version and the LZX window. The title is in
the Windows code page of its language. It is left out when the language has none
or the title is not possible in it.

Opening a page shows that page. ArcForge does not follow links between pages
and does not show the table of contents or the index.

## Reading and extraction

A file is either stored or part of one LZX stream, which starts anew at
fixed points (every 64 KiB in the file that the tests use). A file is read
from the last such point in front of it, and not from the start of the
stream. Cancel works after each 32 KiB, and the memory of the decoder counts
as for the other formats.

A backslash in a name separates folders, as on Windows. A file whose name would
lead out of the destination is left out of an extraction. It can still be
previewed.

## Damage

- **The format has no checksum.** Test decodes every file and says that
  nothing checks its data. It finds damage only where the data cannot be
  decoded, or where a size or an offset cannot be right.
- If the list of files is damaged, the file does not open. The list is on pages that
  name the next and the previous one. The header names the first page, but `chmcmd`
  of Free Pascal always writes 1 there, although its list starts on page 0
  ([#1096](https://github.com/stokaro/arcforge/issues/1096)). ArcForge follows the
  pages back to the start. A page with files that no other page leads to is damage.
  Its files are listed, a warning says so, and `afc extract` ends with exit code 11.
- If the end is missing, as after an unfinished download, everything is
  listed with a warning, and files whose data is there can be read. When
  the table that says where the compressed files are is missing or damaged,
  none of the compressed files can be read.
- Damaged LZX data is an error for the files up to the next point where the
  stream starts anew. Files after it can be read.
- A file in a section that ArcForge does not know, or an LZX stream of
  another kind, is refused by name. An extraction leaves such files out and
  reports them.

## Not supported

- **HXS files**, Microsoft Help 2, are another container (`ITOLITLS`). No
  sample with a clear license was found.
- ArcForge does not create or change CHM files.

What is known about both formats is in the
[research](research/legacy-archives.md).

## Tests

`tests/fixtures/chm/pages.chm` was made by `chmcmd` of Free Pascal 3.2.2 from
data that `research/legacy-archives/make_archives.sh` makes. The conformance
tests compare its files with what 7-Zip extracts. Files with hostile names,
wrong lengths, damaged tables and other versions are built in
`crates/core/src/archive/chm/tests.rs`, and one test changes single bytes of
the fixture.

The reader is ported from the crate chm-rs 0.3.0 on top of `lzxd`; the
[inventory](reference/chm-rs-reuse.md) says why it is not a dependency and
lists the changes.
