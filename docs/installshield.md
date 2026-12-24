# InstallShield files

InstallShield made the setup programs of many Windows applications, and it
packs their files in formats of its own. ArcForge opens these without another
program and without running anything from them:

- [InstallShield cabinets](#installshield-cabinets), `data1.hdr` with
  `data1.cab` and more volumes
  ([#1016](https://github.com/stokaro/arcforge/issues/1016)),
- the `.Z` archive of [InstallShield 3](#installshield-3-archives)
  ([#1018](https://github.com/stokaro/arcforge/issues/1018)).

The desktop and the CLI use the same read-only `installshield-rs` provider. It
works the same on macOS, Windows and Linux.

ArcForge does not register file types for these formats: `.cab` is already
there for Microsoft cabinets, and `.Z` belongs to Unix compress. Open the file
with **File > Open**, by dropping it on the window, or in the CLI. The contents
decide which of the formats it is.

## InstallShield cabinets

A setup folder has the list of its files in `data1.hdr` and the files
themselves in `data1.cab`, `data2.cab` and so on. All of them start with
`ISc(`. Sets from before version 5 have the list in `data1.cab`. A Microsoft
cabinet has the same extension, starts with `MSCF`, and is
[another format](cab.md).

- **Open any file of the set.** ArcForge finds the others in the same folder,
  without regard to case. If one is missing, it is named, and it can be given
  with **Choose File…** or `--sidecar`. Links are not followed.
- **Inside another archive** the other files are taken from the same folder of
  that archive. There is nothing to choose there, so a set without one of its
  volumes opens with a warning, and only the files in that volume are not read.
- **Files** are listed in their file groups and folders, with sizes, dates and
  DOS attributes. The name of a group becomes a folder. Characters that a folder
  of Windows cannot have become `_`, and Info shows the name as it is written.
  Dates have no time zone: they are shown and not restored.
- **Names** before version 17 have no recorded encoding, and the filename
  encoding can be chosen for the set or one file. Later names are UTF-16.
- **Files beside the cabinet.** Some old media have the files of the set as
  loose files next to `data1.cab`, still compressed. They are listed and read
  like the others, and Info says where each one is. ArcForge never moves or
  deletes them.
- **Checks.** Version 5 and later record an MD5 for each file, and it is compared
  when the file is read. Older sets have none: only the size is compared, and
  Test says that the data was not verified.
- **Encrypted files.** A file with a flag that ArcForge does not know is listed
  and named, and not read. InstallShield can encrypt files, but no sample of one
  was found.

| Version | Checked with |
| --- | --- |
| Before 5 | Four real sets, one of them with five volumes and one with loose files |
| 5 | Three real sets and a test file |
| 7 | One real set of two volumes and a test file |
| 17 | A test file only. No real set was found. |
| 6, 8 to 16, 18 and later | Nothing. They are read when their records fit. |

## InstallShield 3 archives

Setup folders from the middle of the 1990s hold files such as `DATA.Z` and
`_SETUP.LIB`. They start with the signature `13 5D 65 8C 3A 01 02 00`. A file of
Unix compress has the same extension and starts with `1F 9D`, so the contents
decide and not the name.

- **Files** are listed in their folders, with sizes, dates and DOS attributes.
  An empty folder is listed too. Dates have no time zone: they are shown as
  written and not restored.
- **Names** have no recorded encoding. ArcForge guesses as it does for ZIP,
  and the filename encoding can be chosen for the archive or one file.
- **Methods**: `stored`, and `pkware-dcl`, which is the implode method of the
  PKWARE Data Compression Library. It is not the Implode method of ZIP.
- **No checksum.** The format has none. ArcForge compares the size of each
  file with the one in the archive, and Test says that the data was not
  verified.
- **Several volumes.** An archive that was split over several disks is
  refused by name. No sample of one was found, so ArcForge does not join
  volumes that it cannot check. An archive that says it is volume 1 of 1
  opens.

The table of files is at the end of the archive. If a file was cut, the table
is missing and the archive does not open. If a record in the table is damaged,
the files before it are listed with a warning, and Test reports the archive as
damaged. Bytes after the end of the archive are named in a warning.

## Limits

The number of entries, the size of the tables and the bytes read are bounded
as for the other formats, and so is what a preview decodes. A file is decoded
in pieces with a window of 64 KiB, and Cancel works between them. A file that
decodes to more or less than its size ends with an error for that file only.
A name can have up to 1,024 bytes. A cabinet can have up to 4,096 volumes and
4,096 file groups.

## Tests

`tests/fixtures/installshield` holds the samples, and its manifest has their
sources and the checksums of the files in them.

- The three `.Z` archives were made by InstallShield 3. What ArcForge reads
  from them equals what unshieldv3 0.2.2 extracts, and the conformance tests
  hold ArcForge to that list.

- The cabinets in `v5`, `v7` and `v17` are written by
  `research/installers/make_fixtures.py`. What ArcForge reads from them equals
  what unshield 1.5.1 extracts, and the conformance tests hold ArcForge to that
  list.
- The real sets in the table above are not in the repository. For each of them,
  the files that ArcForge extracted had the same paths and SHA-256 as those of
  unshield 1.5.1, which writes `_` in place of some characters in names.

Files with hostile names, wrong lengths and unknown flags are built in
`crates/core/src/archive/installshield/tests`, and tests change single bytes of
the samples and cut them.

The layouts come from other open source readers; the
[inventory](reference/installshield.md) lists them. The
[research](research/installers.md) has the facts and the open work.
