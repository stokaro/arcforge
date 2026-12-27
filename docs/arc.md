# ARC archives

ARC was the common archive format on MS-DOS before ZIP. ArcForge opens the
archives of ARC, PKARC, PKPAK and PAK without another program
([#1048](https://github.com/stokaro/arcforge/issues/1048)). The desktop and the
CLI use the same read-only `arc-rs` provider. It works the same on macOS,
Windows and Linux.

FreeArc and several games also use the name `.arc`. Their files are not taken
for this format, and ArcForge does not register `.arc` with the system.

## How an archive is recognized

An ARC archive has no signature: it starts with the byte `1A` and the number
of a method. So every other format is tried first. Then ArcForge checks the
first header (the method, the name and the sizes) and looks at the place where
the first file ends. Another header, the end mark or the end of the file must
be there.

An archive that is damaged or cut off in its first file fails that check. It
opens when its name ends in `.arc`, `.ark` or `.pak` and the first header is
right.

## What is read

| Method | ID | |
| --- | --- | --- |
| 1, 2 | `stored` | Not compressed. Method 1 has a shorter header |
| 3 | `packed` | Runs of one byte |
| 4 | `squeezed` | Runs, then Huffman codes |
| 5, 6, 7 | `crunched` | LZW with codes of 12 bits; 6 and 7 with runs |
| 8 | `crunched` | Runs, then LZW with codes of 9 to 12 bits |
| 9 | `squashed` | LZW with codes of 9 to 13 bits |

- **Names** have up to 12 bytes and no recorded encoding. ArcForge guesses as
  it does for ZIP, and the filename encoding can be chosen for the archive or
  one file.
- **Dates** have no time zone. They are shown as written, and
  `--preserve-metadata` restores them as [local time of this computer](zip-browser.md#restoring-times).
- **Comments** that PKPAK and PAK add to an archive or a file are shown as
  text when they are ASCII or UTF-8. In another encoding, only their bytes are
  given. The folders that PAK records for its files are read too, one for each
  file.
- **Files with a password.** ARC does not mark them. A file that does not
  match its CRC-16 is reported as damaged or with a password, and the preview
  offers to enter one. The next Extract or Test asks too. `afc` takes the
  password with `--ask-password` or `--password-stdin`. ArcForge then tries
  each file with the password and without it, so an archive can have both
  kinds. As the old programs do, it uses the password in capitals. A CRC-16
  that matches by chance lets one wrong password in 65,536 pass.
- **Folders** of ARC 6 are read. The other records that ARC 6 and later add
  are counted, and Info says how many there are.

## What is not read

- **Methods 10 and 11.** PAK calls them Crushed and Distilled, and ARC 7
  uses 10 for Trimmed. Such a file is named with its method, and the
  other files are read. The only description that was found comes from
  taking the PAK program apart, so ArcForge does not use it.
- **Passwords with letters outside ASCII** can fail. ArcForge uses them as
  UTF-8, and old programs used the code page of their system.
- **Spark and ArcMac**, the variants of Acorn computers and the Mac.

ArcForge does not create or change ARC archives.

## Self-extracting archives

A DOS program with an ARC archive after it opens as the archive. Nothing in
the program is run. Info shows **Self-extracting** and **Archive starts at**.
How the archive is found is in
[archives after a program](zip-browser.md#archives-after-a-program).

Two were checked: PKARC 3.61, whose 11 files equal what nomarch 1.4 gives for
the archive in it, and PAK 2.51, whose 9 files use PAK's own methods and are
named only. No self-extracting file of ARC itself was found.

## Damage

- Headers have no checksum. When a header is not possible, or a file goes on
  past the end, the files before it are listed with a warning, and Test
  reports the archive as damaged. In a folder of ARC 6 the same holds for the
  rest of that folder, and what follows it is read.
- An archive without its end mark is reported the same way, as files can be
  missing. Bytes after the end are named in a warning, unless they only fill
  up a block.
- Each file is compared with its size and CRC-16 when it is read. A wrong one
  is an error for that file only. An extraction
  [leaves it out](zip-browser.md#damaged-files) and goes on with the others.
  When no file is right, it says that the archive is damaged or needs a
  password. A CRC-16 is weak: one damaged file in 65,536 passes.

## Limits

The number of entries, the size of the headers and the bytes read are bounded
as for the other formats, and so is what a preview decodes. A file is decoded
in pieces with tables of a fixed size, and Cancel works between them. A file
that declares more data than it has ends with an error where the data ends.

## Tests

`tests/fixtures/arc` holds archives that
`research/legacy-archives/make_arc.sh` makes. Its manifest has the checksums of
the archives and of the files in them.

| Archive | Written by | Compared with |
| --- | --- | --- |
| `stored.arc`, `squashed.arc` | arc 5.21q | arc 5.21q and nomarch 1.4 |
| `crunched.arc`, with methods 2, 3, 4 and 8 | arc 5.21q | nomarch 1.4. This arc crashes on the file that it squeezed |
| `method1.arc`, `method5.arc`, `method6.arc` | `make_old_arc.py` | arc 5.21q and nomarch 1.4 |
| `method7.arc` | `make_old_arc.py` | arc 5.21q |
| `garbled.arc`, where one of two files has a password | arc 5.21q | arc 5.21q |

No archive that an old program wrote with method 1, 5, 6 or 7 was found with a
license for the tests. The comments of PKPAK and PAK, the folders of ARC 6,
hostile names and wrong lengths are built in
`crates/core/src/archive/arc/tests.rs`, and one test changes single bytes of
each fixture. Another test gives every fixture of every other format to this
reader.

The layout and most decoders follow deark; the
[inventory](reference/deark.md) lists what was taken and how method 7 was
found.
