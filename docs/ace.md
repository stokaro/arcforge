# ACE archives

ACE was the archive format of ACE for DOS and WinACE for Windows, common around
2000. ArcForge opens archives of ACE 1 and 2 without another program
([#1052](https://github.com/stokaro/arcforge/issues/1052)). The desktop and the
CLI use the same read-only `ace-rs` provider. It works the same on macOS,
Windows and Linux.

A train simulator and its tools use the name `.ace` for pictures. So ArcForge
shows such files in its list and opens an archive by its content, but does not
register `.ace` with the system.

## What is read

| Method | ID | |
| --- | --- | --- |
| 0 | `stored` | Not compressed |
| 1 | `ace1` | Matches with Huffman codes |
| 2 | `ace2` | The same, and blocks for differences between bytes, for programs, for sound and for pictures |

- **Recognition.** An archive has the signature `**ACE**` in a main header
  with the right CRC. If only the CRC is wrong, the file is called a damaged
  ACE archive.
- **Names** have no recorded encoding. ArcForge guesses as it does for ZIP, and
  the filename encoding can be chosen for the archive or one file.
- **Dates** have no time zone. They are shown as written, and
  `--preserve-metadata` restores them as [local time of this computer](zip-browser.md#restoring-times).
  The DOS attributes are shown.
- **Comments** of the archive and of a file are shown as text when they are
  ASCII or UTF-8. In another encoding, only their bytes are given. The bytes
  of a file's comment are those in the archive, where it is packed.
- **The note** in an archive of an unregistered ACE, `*UNREGISTERED VERSION*`, is
  shown in Info.
- **Solid archives.** A file needs the ones before it. ArcForge decodes them and
  goes on from there when the files are read in order. When a file in front is
  damaged, the later ones are still tried, and the CRC-32 of each says whether
  it is right.
- **Files with a password** are marked. The preview asks for it, and `afc` takes
  it with `--ask-password` or `--password-stdin`. ACE stores no value to check a
  password with. A file that does not match its CRC-32 after decryption is
  reported as one with a wrong password, and it can also be damaged.
- **Files over 4 GiB**, which ACE 2 stores with sizes of 64 bits, are read.

## Dangerous names

A name with a drive, a leading separator or `..` is listed and not extracted.
The library `unacev2.dll` followed such names out of the chosen folder
(CVE-2018-20250), and WinRAR stopped reading ACE for that reason. ArcForge does
not use that library.

## Volumes

A set is named `name.ace`, `name.c00` to `name.c99`, then `name.100` and so on.
Open any of them, and ArcForge finds the others beside it, in a folder or in
another archive. The set opens as one archive. Info names the volumes, and for
a file the volumes that it is in.

- No header says which volume is the last. When the last file goes on, the
  next volume is missing, and a warning names it. When it does not, ArcForge
  cannot know that more volumes exist.
- A volume with the number of another place, or with another file where a split
  one must go on, is named as one of another set and left out.
- When a volume is missing, the files that do not need it are read. If no file
  is whole, ArcForge asks for the missing volume; `afc` takes it with
  `--sidecar NAME=PATH`.
- A preview in Quick Look or the Explorer preview pane can see only one file,
  so it shows the files of that volume and says so.

## Self-extracting archives

A DOS, Windows or OS/2 program with an ACE archive after it opens as the
archive. Nothing in the program is run. Info shows **Self-extracting** and
**Archive starts at**. How the archive is found is in
[archives after a program](zip-browser.md#archives-after-a-program). A set can
start with a program: `name.exe`, `name.c00`, `name.c01`.

## What is not read

- **Recovery records** are named and not used to repair an archive.
- **Windows access rights** are named and not restored.
- **Passwords with letters outside ASCII** can fail. ArcForge uses them as
  UTF-8, and old programs used the code page of their system. ACE uses the first
  50 bytes of a password.
- **Methods above 2**, which no known version writes. Such a file is refused by
  name and the others are read.

ArcForge does not create or change ACE archives.

## Damage

- Each header has 16 bits of a CRC-32, which are compared when the archive
  opens. If a later header is damaged or cut off, or a file goes on past the
  end, the files before it are listed with a warning, and Test reports the
  archive as damaged.
- ACE has no end mark. An archive cut exactly between two files looks whole.
  Padding of `00` or `1A` bytes after the last file is no damage.
- Each file is compared with its size and CRC-32 when it is read. A wrong one is
  an error for that file, and in a solid archive also for later files that
  refer to it. An extraction [leaves them out](zip-browser.md#damaged-files)
  and goes on with the others.

## Limits

A header can declare a dictionary of any size. ArcForge does not use that
number: matches refer back at most 4 MiB, and the memory for them grows with
the data that is there. A row of a picture has at most 1 MiB. The number of
entries, the size of the headers and the bytes read are bounded as for the
other formats, and so is what a preview decodes. A file is decoded in pieces,
and Cancel works between them, also in the files that a solid one needs.

## Tests

`tests/fixtures/ace` holds archives that `research/legacy-archives/make_ace.py`
writes: every kind of block (`blocks.ace`), a solid archive with comments
(`solid.ace`), files with a password (`locked.ace`), and two sets of three
volumes, one of them with a password (`parts.ace`, `safe.ace`). ACE 2.0 for DOS,
run in an emulator, and acefile unpacked each to the checksums in the manifest.

These were compared by hand and are not in the repository, because they have no
license for it:

| Files | Compared with |
| --- | --- |
| 20 archives that ACE 2.0 wrote: ACE 1 and 2, solid, stored, volumes, solid volumes, comments, a recovery record, passwords, and programs for DOS, Windows and OS/2 | the files that were packed |
| 7 archives and 2 self-extracting programs from CDs of the 1990s, the 2 archives and the set of 3 volumes from unarc-rs's tests, an archive with 247 files | acefile |

Hostile names, wrong lengths, sizes of 64 bits, sets with more than 256
volumes and volumes of another set are built in
`crates/core/src/archive/ace/tests.rs` and the files in `tests` beside it. No
real file with a size of 64 bits was found. One test changes single bytes of
each fixture. Another gives every fixture of every other format to this
reader.

The reader is a port of acefile. The [inventory](reference/acefile.md) lists what
was taken and where ACE 2.0 showed that acefile is wrong.
