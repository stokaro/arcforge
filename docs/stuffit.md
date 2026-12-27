# StuffIt archives

StuffIt was the usual archive program of the classic Mac OS. Its `.sit` files
hold folders and files with both forks, the type, the creator and the Finder
flags. ArcForge opens them read-only
([#993](https://github.com/stokaro/arcforge/issues/993)). The desktop and the
CLI use the same `stuffit-rs` provider. It needs no other program and works
the same on macOS, Windows and Linux. The file managers offer ArcForge for
`.sit` files, and Quick Look and the Explorer preview pane show what is in them.

| Archive of | Recognized by |
| --- | --- |
| StuffIt 1.5 to 4.5 | `SIT!` or one of the other signatures of that time at 0, and `rLau` at 10 |
| StuffIt 5 to 7 | the text `StuffIt (c)1997-` and what follows it, and version 5 at byte 82 |

Both have the format ID `stuffit`. The name does not matter. An archive also
opens from inside [BinHex or MacBinary](mac-files.md), the way most of them
were sent, and from inside another archive.

## What is listed

- **Files and folders** under their stored names. The names are Mac OS Roman,
  or UTF-8 when a later StuffIt wrote them. A `/` in a name is shown as `:`, as
  macOS does, so a name never makes a folder. An item whose name cannot be a
  file name is called "Unnamed file" or "Unnamed folder" and has a warning.
- **`._` and the name**, for an item with a resource fork or Finder
  information. It is an AppleDouble file, the same as for
  [classic Mac files](mac-files.md#what-is-listed). A file that has only a
  resource fork is listed as an empty file with its `._` item.

Info shows the type, creator, Finder flags, the dates, and the comment of a
file in StuffIt 5. The dates have no time zone and are shown as written, and
`--preserve-metadata` restores them as
[local time of this computer](zip-browser.md#restoring-times). An
archive that StuffIt for Windows made has no types; Info shows the Windows
attributes of its files.

## Compression

| Method | Name | Checked with |
| --- | --- | --- |
| 0 | stored | archives of StuffIt 4.5 and 6.5.1 |
| 1 | RLE90 | streams made for the tests |
| 2 | LZW | streams made for the tests |
| 3 | Huffman | streams made for the tests |
| 5 | LZAH | not read |
| 6 | Fixed Huffman | not read |
| 8 | MW | not read |
| 13 | LZ+Huffman | archives of StuffIt 4.5 |
| 14 | Deflate | streams made for the tests |
| 15 | Arsenic | archives of StuffIt 6.5.1 and of StuffIt 7 for Windows |

**Methods 1, 2, 3 and 14 were not checked against a real file.** No archive
that StuffIt wrote with them was at hand. They follow the description that
[unretro](reference/unretro.md) gives and pass its examples.

A fork in a method that ArcForge does not read stays in the list. Opening it
names the method and the fork. The other fork and the other files stay usable.

## Extraction

The same as for [classic Mac files](mac-files.md#extraction). On macOS an
extracted file gets its resource fork, type, creator and Finder flags with the
usual choice, **Apply to Files**. On Windows and Linux the `._` file can be
kept or left out. Dates and comments are shown and not written.

## Damage

- **Test** reads both forks of every file and checks each against its CRC-16.
  Arsenic has a CRC-32 in its own data, which counts instead.
- A fork that does not match, or that cannot be decoded, is an error that
  names the fork and the reason. The other fork can still be extracted.
- An archive that is cut off lists the files up to there and has a warning. A
  file that is cut off keeps its place in the list, and the fork that is
  complete stays readable. Test reports the archive as damaged, and an extraction
  says that [files may be missing](zip-browser.md#damaged-files). The same holds
  for the damaged headers and links below.
- StuffIt 1.5 to 4.5: after a damaged header it is not known where the next
  item starts. The items before it are listed, with a warning. A header of zeros
  with more data behind it is damaged too, and not the end of the archive.
- StuffIt 5: entries lead to each other by their place in the file. A link that
  leads back, to no entry, or into another entry ends the list of that folder
  with a warning. An entry whose header does not match its checksum is listed
  with a warning.

## Self-extracting archives

A `.sea` file is a program of the classic Mac OS. Its code is in the resource
fork, and its data fork is the archive. So it opens like a `.sit` file, on its
own or in [BinHex or MacBinary](mac-files.md). Nothing in it is run.

Three files of the time were checked, all in MacBinary: SuperClock and
LightWayText 2.1.2, which StuffIt 1.5 to 4.5 wrote, and one of StuffIt 5. Every
fork in them matches its checksum. They are not in the repository, as their
license is not clear. Other programs wrote `.sea` files too: those of Compact
Pro and DiskDoubler do not open.

## Limits

- **Passwords.** Encrypted forks are listed. Opening one says that it is
  encrypted, and ArcForge does not ask for the password. No description of the
  encryption was found that ArcForge can use: a post in a forum says how
  StuffIt 5 turns the password into a key, and not what the key is used for.
  `unar` reads some of these archives, but its license (LGPL) does not allow
  its code here.
- Archives in several segments do not open.
- A self-extracting `.exe` that StuffIt for Windows wrote is not searched for
  its archive. None was at hand.
- StuffIt X (`.sitx`) is another format. ArcForge names it and does not open
  it. The [research](research/legacy-archives.md) says why.
- The comment of an archive is not shown. Where it is stored is not known.
- The positions of icons and windows are not kept.
- Folders are listed up to 64 deep, and paths up to 4095 bytes.
- Reading a fork takes at most 80 MiB of memory for Arsenic, whose blocks have
  up to 16 MiB. StuffIt writes blocks of 512 KiB, which take less than 3 MiB. The other
  methods take less than 256 KiB.
- ArcForge does not create StuffIt archives.

## Tests

`tests/fixtures/stuffit` has five archives that StuffIt 4.5, 6.5.1 and 7 for
Windows wrote. Its manifest has the checksums of the forks that another
program decoded, and the conformance tests hold ArcForge to them. The archives
for the other methods, for comments, damage, names, links and limits are built
by the tests in `crates/core/src/archive/source/tests/stuffit`. No archive of
StuffIt with a comment or a folder of a Mac was at hand.
