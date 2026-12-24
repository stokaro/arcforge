# Game archives

Many games keep their files in archives of their own. ArcForge opens these
without another program:

- [Valve VPK](#valve-vpk) of the Source and Source 2 engines
  ([#1023](https://github.com/stokaro/arcforge/issues/1023)).

The desktop and the CLI use the same read-only `game-archives-rs` provider. It
works the same on macOS, Windows and Linux. The contents of a file decide its
format, and the extension alone never does. Quake PAK and WAD files have a reader
of their own, described in the [research](research/game-archives.md#stored-resources-in-arcforge).

ArcForge gives the files as they are in the archive. A texture, a sound or a
model of a game is not converted. An archive inside one of these, such as a ZIP
in a package, opens in place, and a game archive inside a ZIP or another archive
opens the same way.

## Valve VPK

A package is one file with a list, and often more files with the data:
`pak01_dir.vpk` has the list, and `pak01_000.vpk`, `pak01_001.vpk` and so on have
the data. Open the one with `_dir` in its name. A package can also be one file.

- **Files** are listed in their folders. The format records no dates or
  attributes. Names have no recorded encoding, and the filename encoding can be
  chosen for the package or one file.
- **Numbered files** are found in the folder of the opened file, by its name. A
  package without `_dir` in its name can have them, too. Inside another archive
  they are found in the same folder there. ArcForge then copies the ones that
  the list needs, because a file can lie anywhere in them.
- **A missing numbered file** does not stop the list. Its files are listed, and
  the details of each one, Test and the report of an extraction name what is
  missing. The other files can be read. Put the missing file in the folder and
  open the package again.
- **Damage.** When the list is damaged, the files before the damage are shown,
  with a warning.
- **Checks.** Each file has a CRC-32, which is compared when the file is read.
  Version 2 has more. Opening compares the MD5 of the list and of the table of
  checksums. A test of the whole package compares the MD5 of each block of data
  and of the file with the list, too. A signature, and blocks with a hash that is
  not MD5 (newer packages have BLAKE3), are not compared, and Test says so.
- **Not read:** other versions. They are refused by name.

| Version | Checked with |
| --- | --- |
| 1 | One real package with a numbered file, one with a damaged list, and test files |
| 2, with numbered files | Two real packages, and test files |
| 2, in one file | Five real packages, one of them signed and one with BLAKE3 hashes, and a test file |
| 2, with a wrong checksum | Three packages that were changed for this: the MD5 of the list, of the table and of the file |

The real packages are the test files of
[ValvePak](https://github.com/ValveResourceFormat/ValvePak) at `c3add494`. The
contents of every file were compared with the Python packages `vpk` 1.4.0 and
`srctools` 2.7.0.

## Limits

The number of files and the size of the list are bounded as for the other
formats, and so is what a preview decodes. Extraction has no limit of its own.
Files are read in pieces, and Cancel works between them. A place that lies
outside its file is reported as damage of that file, and the others can be read.
Names go through the [usual placement and collision rules](zip-browser.md): a
name that would lead out of the folder is refused before anything is written,
and two files with one name are both listed.

The facts about the formats are in the [research](research/game-archives.md).
The readers are ArcForge's own. HLLib, which is under the LGPL, was only run as a
separate program in the research.
