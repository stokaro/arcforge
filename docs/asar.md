# ASAR archives of Electron apps

An app made with [Electron](https://www.electronjs.org) keeps its own files,
such as scripts, pages and pictures, in an `.asar` archive. On macOS it is
`Contents/Resources/app.asar` in the app, and on Windows and Linux
`resources/app.asar` in its folder. ArcForge opens it as a list of those files
([#1039](https://github.com/stokaro/arcforge/issues/1039)) and runs nothing
from it. The desktop and the CLI use the same read-only `asar-rs` provider. It
works the same on macOS, Windows and Linux.

ArcForge does not register the file type. These files are inside installed
apps, and a double-click on one should not start an editor for it. Open the
file from ArcForge's own Files list, with **File > Open**, by dropping it on the
window, or in the CLI.

An ASAR archive has no signature. A file is one when the four lengths at its
start fit each other and a JSON object follows, whatever its name.

## What is listed

- **Folders, files and links**, in the order of the list in the archive.
- **Programs.** The list says which files are programs. Extraction restores
  that permission when you ask for it, as for other formats.
- **Files with shared data.** Files with the same contents can have their data
  in one place. Each of them is shown with its size, and Info says how many
  there are.
- **Links.** The archive has the place that a link leads to from its top.
  ArcForge shows it and makes the link from the folder that the link is in. A
  link that would lead out of the destination is not made. Old versions of the
  asar program list the files behind a link to a folder once more. They are left
  out, because Electron does not use them, and the link says how many there are.

Names are UTF-8. The format has no dates, comments or encryption, and it does
not compress.

## Files beside the archive

A file can be left out of the archive. It then lies in a folder with the name of
the archive and `.unpacked`, such as `app.asar.unpacked`. Programs and libraries
are kept like this, because the system cannot start them from an archive.
ArcForge shows such a file with the others and reads it from that folder.

- If the folder or a file in it is missing, the file is named with the reason
  and the others can be read.
- ArcForge does not follow a link in the folder, in place of a file or of the
  folder itself, and does not read a file that has a second name on the disk
  (a hard link). So the list cannot make it read a file from somewhere else.
- Signing an app changes its programs after the list was written. The size on
  the disk is then another than the one in the list. ArcForge shows the size on
  the disk, does not compare the SHA-256, and the details of the file say so. If
  the size is the same and the SHA-256 is not, the file is damaged.
- The folder is not looked for when the archive is inside another archive.

## Checks

A file can have a SHA-256 of all of it and one of each block of 4 MiB. ArcForge
compares both when it reads the file, and Test does it for all files. Archives
that the asar program wrote before version 3.1 have none. Test then says that
nothing was compared.

A file with a checksum that is not SHA-256 is read, and its details name the
algorithm.

- If the list is cut or damaged, the archive does not open. The message says
  where the list is wrong.
- If the end of the data is missing, everything is listed with a warning, and
  the files whose data is there can be read.
- Bytes that belong to no file are reported.
- Folders can be 61 deep. A path can have 4,095 bytes.

The checksum of the list itself is not in the archive. The app can have it, and
ArcForge does not look for it.

## Not supported

- Changing an ASAR archive is planned.
- ArcForge does not make new ASAR archives.

## Tests

`research/asar/make_fixtures.mjs` packs a small folder with three versions of
the asar program and records what `@electron/asar` 4.3.4 reads from the
archives. The tests compare every file with that record. Damaged and hostile
lists are built in `crates/core/src/archive/asar/tests.rs`, and one test changes
each byte of an archive.

| Archive | Checked with |
| --- | --- |
| `@electron/asar` 4.3.4 | Test files, and the archives of installed apps |
| `asar` 3.2.0 | A test file, and files of exactly one and two blocks |
| `asar` 3.0.3, without SHA-256 | A test file |
| With files beside it | A test file, and the archives of installed apps |
| Made on Windows, with `\` in links | Built in a test only |
| A checksum other than SHA-256 | Built in a test only |

No code of `@electron/asar` is in ArcForge. The program was used to write and
read the files above, and its source to learn the layout.
