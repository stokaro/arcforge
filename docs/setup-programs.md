# Install4j, Wise, CreateInstall and makeself installers

Four more programs pack the files of an application behind a setup program.
ArcForge opens them without another program and without running anything from
them:

- [install4j](#install4j), for Windows and Unix
  ([#1019](https://github.com/stokaro/arcforge/issues/1019)),
- [Wise](#wise), from the 1990s and 2000s
  ([#1020](https://github.com/stokaro/arcforge/issues/1020)),
- [CreateInstall](#createinstall), with the GEA archive of the Gentee language
  ([#1021](https://github.com/stokaro/arcforge/issues/1021)),
- [makeself](#makeself), a shell script with a TAR behind it
  ([#1119](https://github.com/stokaro/arcforge/issues/1119)).

The desktop and the CLI use the same read-only `installers-rs` provider. It
works the same on macOS, Windows and Linux. ArcForge does not register file
types for these installers, because `.exe` is a program and `.sh` is a script.
Open the file with **File > Open**, by dropping it on the window, or in the CLI.

The headers of the program say where it ends, and the installer starts there.
ArcForge does not search a file for one. **File > Open As…** switches to the
[program resources](object-files.md). For the other installers, see
[Files in Windows installers](installer-files.md) and
[InstallShield files](installshield.md).

Files that the installer keeps for itself are listed in the folder
`Installer data`, as for NSIS. An archive inside an installer, such as a `.jar`,
opens in place.

## install4j

install4j makes installers for Java applications. The one for Windows is a
program, and the one for Unix is a shell script with the data behind it.
ArcForge reads two lengths from the script as text and never runs it.

- **Files** are listed under the paths that they get when they are installed,
  with sizes and dates. Dates have no time zone: `--preserve-metadata` restores
  them as [local time of this computer](zip-browser.md#restoring-times). A folder that several data files have is listed once.
- **Data that is packed twice.** Newer installers compress the ZIP with the
  files again, with LZMA. ArcForge opens it in place. To list the files it
  decodes all of the data once, with progress, and Cancel stops it. Nothing is
  written to disk for this. A file near the end is reached through the ones
  before it, so Extract All decodes the data once and a single file can take a
  moment.
- **The launcher's own files**, such as `i4jparams.conf`, and the runtime
  archive of a Unix installer are in `Installer data`. The table of a Windows
  launcher can have a license key. ArcForge does not show it.
- **A macOS installer** is a disk image. Its `.dat` files are ZIP files and open
  as those.
- **Checks.** Each installed file has a CRC-32, which is compared when the file
  is read. All data after a Windows launcher has one more, which is compared
  when the installer is opened. If it does not match, a warning says so. The
  launcher's own files have no other checksum, so they are then not read. The
  runtime archive of a Unix installer has no checksum, and Test says so.
- **Not read:** a data file that is not a ZIP, because a password can protect
  it, and files that are packed with pack200 (`.jar.pack`). They are listed and
  named, and the other files can be read.

| Version | Checked with |
| --- | --- |
| 7 | One Windows and one Unix installer |
| 10 | One Windows and one Unix installer, and the `.dat` files of a macOS one |
| 13 | One Windows and one Unix installer, both with LZMA |
| 5, 6, 8, 9, 11, 12 | Nothing. They are read when their tables fit. |
| A password, pack200 | Test files only. No real sample was found. |

## makeself

A `.run` file of makeself is a shell script, and the archive starts behind its last
line. The script says how many lines it has, and ArcForge reads that number as text.
It never runs the script.

- The archive opens as if it were a file of its own: a TAR without compression or in
  gzip, bzip2, XZ, Zstandard, LZ4, lzop or compress. The compressed file is the other
  choice under **File > Open As…**.
- The line that makeself runs after it has unpacked the files is not shown. Open the
  `.run` file in a text editor to read the script.
- **Not read:** an archive in Base64 (`--base64`) or one that is encrypted
  (`--gpg-encrypt`, `--ssl-encrypt`).
- The MD5 and CRC sums in the script are not compared. Test compares the checks of
  the compressed file.

## Wise

Wise Installation System made many installers for Windows in the 1990s and
2000s. ArcForge reads the ones whose files are ZIP entries. Some of them start
with a 16-bit program, which has no other view in ArcForge.

- **Paths.** The files are numbered in the ZIP, and the script of the installer
  says where each one goes. ArcForge finds the records of the files in the
  script and does not run it. A folder that is chosen during the installation
  keeps its name: `%MAINDIR%\Lib\os.py` is listed as `MAINDIR/Lib/os.py`, and
  Info shows the path as it is written.
- **Files without a path** keep their number in `Installer data`. A record
  counts only when its position, size, date and time all agree with the file.
  Most of these files belong to the installer. The script and the bitmap of the
  first window are there, too.
- **Two files with one path** are both listed. Extraction gives the second a
  [new name](zip-browser.md#names-the-destination-cannot-use), as for other
  archives.
- **Names** have no recorded encoding, and the filename encoding can be chosen
  for the installer or one file.
- **Dates** have no time zone: `--preserve-metadata` restores them as
  [local time of this computer](zip-browser.md#restoring-times).
- **Checks.** Each file has a CRC-32 in the ZIP, which is compared when the file
  is read. The script has a CRC-32 for some files, too. ArcForge does not use
  it, because real installers have other values there.
- **Not read:** the older form, whose files are Deflate data without ZIP
  records. ArcForge names it. No sample with clear terms was found.

| Form | Checked with |
| --- | --- |
| ZIP entries behind a 16-bit program | The installer of Python 2.0.1 |
| ZIP entries behind a 32-bit program | The installers of Python 1.5.2, 2.1.3, 2.2.3 and 2.3.5 |
| Without ZIP records | A test file only, which is refused |

## CreateInstall

CreateInstall packs its files in a GEA archive, the format of the Gentee
language. The launcher has a record that says where the archive is.

- **Files** are listed in their folders, with sizes, dates, attributes and
  versions. Attributes are shown and not restored.
- **Names** have no recorded encoding, and the filename encoding can be chosen
  for the setup or one file.
- **Methods**: `stored` and `lzge`, the method of the Gentee language. Several
  files can share a solid block, so that one needs the data before it. ArcForge
  decodes such a block once when more of its files are read in order.
- **Checks.** Each file has a CRC-32, which is compared when the file is read.
- **Not read:** a file with a password and one that is packed with PPMd. They
  are listed and named, and the other files can be read. A setup is refused by
  name when its archive is GEA 1 or has several volumes, or when it is a setup
  of 2003, which has another launcher.

| Form | Checked with |
| --- | --- |
| CreateInstall 8 with GEA 2 | One real setup with 678 files, and a test file |
| A setup of 2003 | One real setup, which is refused |
| GEA 1, PPMd, a password, several volumes | Test files only, which are refused |

## Limits

The number of entries, the size of the tables and the bytes read are bounded
as for the other formats, and so is what a preview decodes. Files are decoded
in pieces, and Cancel works between them. The dictionary of LZMA data and the
window of a GEA archive count against the memory that a decoder may use. A file
that decodes to more or less than its size ends with an error for that file.

The facts about the formats and the list of the real installers are in the
[research](research/installers.md). The reader of GEA archives follows the
sources of the Gentee language under the MIT license; the
[inventory](reference/gentee.md) lists what was taken. The installers of Python
were compared with REWise 0.4.0, which ran as a separate program in the
research. ArcForge has no code from it.
