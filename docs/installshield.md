# InstallShield files

InstallShield made the setup programs of many Windows applications, and it
packs their files in formats of its own. ArcForge opens the `.Z` archive of
InstallShield 3 ([#1018](https://github.com/stokaro/arcforge/issues/1018))
without another program and without running anything from it. The desktop and
the CLI use the same read-only `installshield-rs` provider. It works the same
on macOS, Windows and Linux.

ArcForge does not register file types for these formats: `.Z` belongs to
Unix compress. Open the file with **File > Open**, by dropping it on the
window, or in the CLI.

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
The name of a folder can have up to 1,024 bytes.

## Tests

`tests/fixtures/installshield` holds the samples, and its manifest has their
sources and the checksums of the files in them.

- The three `.Z` archives were made by InstallShield 3. What ArcForge reads
  from them equals what unshieldv3 0.2.2 extracts, and the conformance tests
  hold ArcForge to that list.

Files with hostile names, wrong lengths and unknown flags are built in
`crates/core/src/archive/installshield/tests`, and tests change single bytes of
the samples and cut them.

The layouts come from other open source readers; the
[inventory](reference/installshield.md) lists them. The
[research](research/installers.md) has the facts and the open work.
