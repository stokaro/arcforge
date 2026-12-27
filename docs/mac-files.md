# Classic Mac files

A file on a classic Mac has two parts, a data fork and a resource fork, and
Finder information such as its type and creator. To send one through systems
that know only plain files, people wrapped it in BinHex, MacBinary or
AppleSingle. Old software archives and mail are full of them. ArcForge opens
such a file as the one file inside it
([#984](https://github.com/stokaro/arcforge/issues/984)). The desktop and the
CLI use the same read-only `mac-files-rs` provider. It works the same on
macOS, Windows and Linux.

The file managers offer ArcForge for `.hqx` files, and Quick Look and the
Explorer preview pane show the file inside. macOS gives every `.bin` file the
MacBinary type. Finder therefore offers ArcForge for `.bin` files, but Quick
Look leaves them alone, because most of them are something else, such as
firmware. Linux knows the MacBinary III type by its content, whatever the name.
AppleSingle's `.as` is not offered: it is far more often ActionScript. Every
one of these files opens with File > Open.

| Format | ID | Recognized by |
| --- | --- | --- |
| BinHex 4.0 | `binhex` | a line that starts with `(This file must be converted with BinHex` in the first 512 bytes, or a `.hqx` or `.hcx` name when that line is missing or further down. The text must start in the first 64 KiB |
| MacBinary I, II and III | `macbinary` | the header checksum of versions II and III. Version I has none, so every rule for its header must hold and both forks must end inside the file |
| AppleSingle | `applesingle` | the signature `00 05 16 00` and version 1 or 2 |
| AppleDouble | `appledouble` | the signature `00 05 16 07` and version 1 or 2 |

The name does not matter for the last three. Most MacBinary files are called
`.bin`, and so are many files that are not MacBinary. In a scan of 967,323
files on a Mac, no other file was taken for MacBinary.

Any other signature counts more than BinHex text: a message with BinHex in
it opens as [mail](mail.md), and an archive that stores a `.hqx` file near
its start opens as that archive. The `.hqx` file opens from there. A
MacBinary or AppleSingle file always opens first and shows the disk image or
archive inside as its file.

## What is listed

- **The file**, under the name stored in the envelope, with its data fork.
  Names are Mac OS Roman, or UTF-8 when macOS wrote them. A `/` in a name is
  shown as `:`, as macOS does, so a name never makes a folder.
- **`._` and the name**, when the file has a resource fork, Finder
  information or extended attributes. It is an AppleDouble file as `ditto`
  writes it, the same as for files on [HFS disk images](disk-images.md).
  [StuffIt archives](stuffit.md) and the [LHA archives of
  MacLHA](lha.md#mac-files) list their files the same way.

An envelope without a stored name, or with one that cannot be a file name,
shows the file under the envelope's own name without its extension. The
tools of macOS write no name, or a garbled one, for a file whose name has
characters outside Mac OS Roman.

Info shows the type, creator, Finder flags, dates, Finder comment, and the
locked and protected marks, as far as the format keeps them. MacBinary and
BinHex have no time zone: a MacBinary date is shown as written, and BinHex
has no date. `--preserve-metadata` restores the modification date, as
[local time of this computer](zip-browser.md#restoring-times) when it has no zone.

**An AppleDouble file opened on its own** holds everything but the data,
which is in the file beside it. ArcForge lists the metadata as the `._` file
and names the file it belongs to. It does not list an empty file under that
name, which could replace the real one on extraction. Inside an archive such
files are handled as [macOS metadata](apple-double.md).

## Extraction

On macOS the extracted file gets its resource fork, type, creator and Finder
flags with the usual choice, **Apply to Files**. The other choices keep the
`._` file or leave it out ([macOS metadata](apple-double.md)). On Windows and
Linux, which have no resource forks, the `._` file can be kept or left out.
Dates and Finder comments are shown and not written.

## Damage

- **Test** reads both forks to the end. BinHex has a checksum for its header
  and each fork, and a wrong one is an error for that fork. MacBinary and
  AppleSingle have no checksum for the forks, so Test says that nothing
  checks their data.
  An empty resource fork is not listed, and its checksum is not compared.
- A MacBinary II or III, AppleSingle or AppleDouble file that is cut short
  still opens. The fork that is complete can be extracted. The other one keeps
  its size in the list and says that the file ends before it does. MacBinary I
  needs both forks to be recognized, so a file cut short is not.
- BinHex text with a character that does not belong to it, or that ends
  early, is an error where it happens. The data fork of a file whose resource
  fork is damaged can still be extracted.
- Records of AppleSingle and AppleDouble that overlap or repeat are refused.
- A MacBinary file that needs a later version than III is refused by name.

## Limits

- The parts of a BinHex file that was posted in several messages are not
  joined.
- ArcForge does not create these files.
- A StuffIt archive inside opens from the list, as [StuffIt
  archives](stuffit.md) says. A StuffIt X archive (`.sitx`) inside does not
  open. Extract it and use another program for it.

## Tests

`scripts/generate_mac_file_fixtures.py` makes the fixtures in
`tests/fixtures/mac-files` on macOS with `binhex`, `macbinary`, `applesingle`
and `ditto`, and decodes each with the same tools. Its manifest has the
checksums of what they decoded, and the conformance tests hold ArcForge to
them.
