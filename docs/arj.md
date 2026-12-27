# ARJ archives

ARJ was a common archive format on MS-DOS in the 1990s. ArcForge opens `.arj`
archives without another program
([#994](https://github.com/stokaro/arcforge/issues/994)). The desktop and the
CLI use the same read-only `arj-rs` provider. It works the same on macOS,
Windows and Linux. The file managers offer ArcForge for `.arj` files, and Quick
Look and the Explorer preview pane show what is in them.

An archive is recognized by its main header: the signature `60 EA` at the
start, a size the format allows, and the right CRC-32. The two bytes alone
are not enough, and the name does not matter. When a long archive comment
puts the CRC-32 outside the first 512 bytes, any other signature counts
more, and the header is checked when the archive opens.

## What is read

| Method | ID | |
| --- | --- | --- |
| 0 | `stored` | Not compressed |
| 1, 2, 3 | `arj1`, `arj2`, `arj3` | Huffman codes; the three differ in how well the program that packed them searched |
| 4 | `arj4` | The fastest method, without Huffman codes |

- **Names** have no recorded encoding. ArcForge guesses as it does for ZIP,
  and the filename encoding can be chosen for the archive or one file. A
  backslash separates folders, except in an archive from Unix that says that
  its paths use `/`.
- **Dates** from DOS, OS/2 and Windows have no time zone: they are shown as
  written, and `--preserve-metadata` restores them as
  [local time of this computer](zip-browser.md#restoring-times). ARJ on Unix stores
  UTC, which is restored as it is.
- **Attributes** are shown for files from DOS, OS/2 and Windows. For files
  from Unix, Info shows the permissions, and they can be restored.
- **Comments** of the archive and of its files are shown as text when they
  are ASCII or UTF-8. In another encoding, only their bytes are given.
- A **text file**, which ARJ marks as such, keeps the line ends it was stored
  with. The `arj` program would change them to those of its system.
- **Files with a password**, which ARJ calls garbled. They are listed as
  encrypted. ArcForge asks for the password when it reads the first one and
  keeps it until the archive closes; `afc` takes it with `--ask-password` or
  `--password-stdin`. ARJ has no value to check a password with. A wrong one
  shows as a file that does not match its CRC-32, so the message says that the
  password is wrong or the file is damaged. The encryption is weak: it repeats
  the password over the data.
- Info also shows the host system, the method, and the version of ARJ that
  wrote the archive and that a file needs. Extended headers are counted and
  skipped.

## Volumes

ARJ can write an archive in several files: `name.arj`, `name.a01` to
`name.a99`, then `name.100` and so on
([#1050](https://github.com/stokaro/arcforge/issues/1050)). Open any of them,
and ArcForge finds the others beside it, in a folder or in another archive.
The case of the names does not matter. The set opens as one archive: Info
names the volumes, and for a file the volumes that it is in.

- ARJ packs each part of a split file on its own and stores a CRC-32 for each
  part. ArcForge compares each one and says which volume a damaged part is in.
  There is no checksum of the whole file. The one that ArcForge shows is
  computed from those of the parts.
- A volume says whether another one follows, and not to which set it belongs.
  When a file is split, its name, date and position have to match in the next
  volume. If they do not, the volume is named as one of another set and left
  out. Volumes that end with a whole file are told apart by their names alone.
- When a volume is missing, a warning names it. The files in the other
  volumes are listed. A file with a part in the missing volume cannot be read,
  and its size is not known. If no file is whole, ArcForge asks for the
  missing volume; `afc` takes it with `--sidecar NAME=PATH`.
- Test does not call a set complete while a volume is missing.
- A preview in Quick Look or the Explorer preview pane can see only one file,
  so it shows the files of that volume and says so.

## Self-extracting archives

A DOS or Windows program with an ARJ archive after it opens as the archive.
Nothing in the program is run. Info shows **Self-extracting** and **Archive
starts at**. How the archive is found is in
[archives after a program](zip-browser.md#archives-after-a-program). A set can
start with a program: `name.exe`, `name.e01`, `name.e02`.

## What is not read

- **Files encrypted with GOST**, which later versions of ARJ offer beside
  garbling. Such a file is named and left out, and the others are read. ARJ
  3.10 crashed when it was asked to write one, and no other archive was found
  to test a reader with.
- **Passwords with letters outside ASCII** can fail. ArcForge uses them as
  UTF-8, and old programs used the code page of their system.
- **Files that need more** than ArcForge knows: an unknown method or type, or
  a version of ARJ above 11. Each is refused by name and the others are read.
- **Chapters.** An archive with chapters opens, and a warning says that the
  files of all chapters are in one list.
- The **security envelope** at the end of an archive is named and not
  checked. Recovery data (ARJ-PROTECT) is not used.

ArcForge does not create or change ARJ archives.

## Damage

- Each header has a CRC-32, which is compared when the archive opens. If the
  main header is damaged, the archive does not open. If a later header is
  damaged or cut off, or a file goes on past the end, the files before it are
  listed with a warning, and Test reports the archive as damaged.
- An archive without its end mark is reported the same way, as files can be
  missing. Bytes after the end mark are named in a warning.
- Each file is compared with its size and CRC-32 when it is read. A wrong one
  is an error for that file only. An extraction
  [leaves it out](zip-browser.md#damaged-files) and goes on with the others.

## Limits

The number of entries, the size of the headers and the bytes read are bounded
as for the other formats, and so is what a preview decodes. One header can
have up to 4,096 extended headers. A file is decoded in pieces with a window
of 64 KiB, and Cancel works between them. A file that declares more data than
it has ends with an error where the data ends.

## Tests

`tests/fixtures/arj` holds archives that ARJ 3.10.22 of Debian wrote from
data that `research/legacy-archives/make_archives.sh` makes. Its manifest has
the checksums of the archives and of the files in them. They equal what `arj`
and 7-Zip 25.01 extract; `garbled.arj` and the sets in volumes were compared
with `arj` alone, because 7-Zip takes no password for ARJ and does not join
volumes. `parts.arj` has three volumes, and `locked.arj` has three with a
password. The conformance tests hold ArcForge to the same list. Archives with
hostile names, wrong lengths and other methods are built in
`crates/core/src/archive/arj/tests.rs`, and sets with 104 volumes, with parts
that do not fit and with foreign volumes in `tests/volumes.rs` beside it. One
test changes single bytes of each fixture.

The decoders are ported from the crate unretro 0.3.0; the
[inventory](reference/unretro.md) lists the changes.
