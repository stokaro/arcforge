# ASAR archives of Electron apps

An app made with [Electron](https://www.electronjs.org) keeps its own files,
such as scripts, pages and pictures, in an `.asar` archive. On macOS it is
`Contents/Resources/app.asar` in the app, and on Windows and Linux
`resources/app.asar` in its folder. ArcForge opens it as a list of those files
([#1039](https://github.com/stokaro/arcforge/issues/1039)) and runs nothing
from it. You can also change the files and save the archive, but read about
[the check that an app can have](#the-app-can-refuse-a-changed-archive) first.
The desktop and the CLI use the same `asar-rs` provider. It works the same on
macOS, Windows and Linux. The format itself is in a library of its own,
[`arcforge-asar`](../crates/asar/README.md), which other programs can use.

ArcForge does not register the file type, for three reasons:

- These files are parts of installed apps. A double-click on one should not
  start an editor for it.
- ArcForge could become the default program for a file whose change can stop an
  app from opening.
- Quick Look on macOS and the preview of File Explorer give a program only the
  file itself. They could not show what is in the `.unpacked` folder.

Open the file from ArcForge's own Files list, with **File > Open**, by dropping
it on the window, or in the CLI.

An ASAR archive has no signature. A file is one when the four lengths at its
start fit each other and a JSON object follows, whatever its name. The list can
have less or more padding after it than the asar program writes, because
Electron does not check that either. A save writes the usual padding.

## What is listed

- **Folders, files and links**, in the order of the list in the archive.
- **Programs.** The list says which files are programs. Extraction restores
  that permission when you ask for it, as for other formats, also from an
  archive without checksums.
- **Files with shared data.** Files with the same contents can have their data
  in one place. Each of them is shown with its size, and Info says how many
  there are.
- **Links.** The archive has the place that a link leads to from its top.
  ArcForge shows it and makes the link from the folder that the link is in. A
  link that would lead out of the destination is not made. Old versions of the
  asar program list what is behind a link to a folder once more. These entries
  are left out, because Electron does not use them, and the link says how many
  there are. A save keeps them.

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

- If the list is cut or is no list of files in JSON, the archive does not open.
  The message says where the list is wrong.
- If the list does not say how large a file is or where its data is, only this
  file is damaged. Its details say why, and the others can be read.
- If the end of the data is missing, everything is listed with a warning, and
  the files whose data is there can be read.
- Bytes that belong to no file are reported.
- Folders can be 61 deep. A path can have 4,095 bytes.

The checksum of the list itself is not in the archive. The app can have it, and
ArcForge does not look for it.

### Lists that other programs write

`@electron/asar` always writes the size of a file as a number and the place of
its data as text. ArcForge reads more than that:

| In the list | What ArcForge does |
| --- | --- |
| A size as text or as `3.0`, a place as a number | Reads the file. A save keeps the field as it is, and writes a place that changes as text |
| `null` for `unpacked` or `executable` | The same as no field |
| An empty file without a place | An empty file |
| No size, no place, or one that is not a whole number | The file is damaged, and the archive is read-only |
| A name twice in the same folder | Shows the last one, as JavaScript and Electron use only that. A warning says that there are others, and the archive is read-only |
| A damaged entry below a link, or one whose data is missing | The entry is not shown, like all entries there, and the archive is read-only |
| A name that is not Unicode, for example half of a surrogate pair, which JavaScript writes for some names of Windows | Shows “�” in place of what is not Unicode, with a warning. Extraction uses that name too. The archive is read-only |

Electron is stricter. It finds no file in the archive whose size is text or
`3.0`, or whose place is a number or missing.

## Edit and save

Rename, delete, move, add and replace files, and make folders. Undo and Redo
work until you save. Save replaces the archive, Save As writes a copy, and
[Direct Mode](zip-browser.md#direct-mode) saves each change at once.

What a save does:

- It writes the SHA-256 of a new or replaced file, and one for each block of
  4 MiB, as the asar program does.
- It keeps the data of the other files as it is, the order of the list, and the
  fields of the list that ArcForge does not know.
- When files share data and one of them changes, the others keep theirs. Data is
  left out only when the last file that uses it is gone. Data that belonged to
  no file before stays.
- What the list has below a link stays with the link: the data of files there
  is kept, and their places in the list are changed when the data moves. When
  the link is deleted, they go with it.
- A replaced file keeps its place in the list and its mark as a program. A new
  file is marked as a program when it is one on the disk. On Windows a new file
  is never marked, because Windows has no such mark.
- A link keeps the place it leads to, also when the file there is renamed, moved
  or deleted.
- It opens the new archive, compares the list with the edits, and reads all
  files before the new archive takes the place of the old one. A kept file
  without a SHA-256 has nothing to compare with, and the result says how many of
  those there are. A file that did not match its SHA-256 before is copied as it
  is and named.

Before a save that adds or replaces a file of 2 GiB or more, ArcForge says that
an Electron app will probably not find it: Electron reads the size of a file as
a signed number of 32 bits. The app asks in its review of the save, `afc` prints
a warning before it writes, and neither refuses the file. This is how these
files were on 24 December 2026, and older versions were not checked:

- Electron, commit `54b8578b4db6`: `shell/common/asar/archive.cc`
  (`FillFileInfoWithNode` takes the size with `FindInt`).
- Chromium, commit `9634207bf302`: `base/values.cc`,
  `base/json/json_reader.cc` and
  `third_party/rust/serde_json_lenient/v0_2/wrapper/visitor.rs`, which make a
  larger number a floating-point value that `FindInt` does not give.

`@electron/asar` (commit `41df55fdda06`, `src/filesystem.ts`) adds no file above
4,294,967,295 bytes.

A save that fails, is canceled, finds the disk full or finds the file changed by
another program leaves the original as it was and removes its unfinished copy.
Details of saving are in [the save rules](zip-browser.md).

These changes are refused with a reason, before anything is written:

- Any change of a file beside the archive, and renaming, moving or deleting a
  folder that has such a file in it. ArcForge does not change the `.unpacked`
  folder, and Electron would look for the file in the wrong place.
- Adding to a folder that the list marks as `unpacked`.
- A name that the list cannot hold safely: `__proto__`, an empty name, `.`, `..`,
  or a name with a separator.
- Copying a file inside the archive.
- A comment or a password. The format has neither.

An archive stays read-only, and the window and `afc` say why, when it is inside
another archive or a larger file, when the end of its data is missing, or when
its list has something that ArcForge could not write again: a damaged entry, a
name twice in the same folder, an empty name or one with a separator, or text
that is not Unicode.

**Save As** writes only the archive. It does not copy the `.unpacked` folder. If
the list names files that are there, copy the folder too, and give it the name
of the new archive with `.unpacked` at the end.

## The app can refuse a changed archive

The developer of an app can turn on
[a check in Electron](https://www.electronjs.org/docs/latest/tutorial/asar-integrity).
The app then has the SHA-256 of the list in its archive, in `Info.plist` on macOS
or in a resource of the program on Windows. When the list has changed, Electron
closes the app at its start. Every change of a file changes the list. Linux has
no such check.

On macOS the archive is also part of the code signature of the app. After a
change the signature is not valid any more, and macOS can refuse to open the app.

ArcForge cannot update the checksum in the app or its signature. So before the
first save over an open ASAR archive, or the first change in Direct Mode, it
asks:

> **The app might not open after this change**
>
> “app.asar” belongs to an app. The app or the system can compare it with a
> stored checksum or signature, and ArcForge cannot update those. Keep a copy of
> the original file, so that you can put it back.

- **Save** saves the archive. ArcForge does not ask again while it is open.
- **Save As…** writes a copy and leaves the original.
- **Cancel** writes nothing. The change stays staged. In Direct Mode it also
  turns the mode off, so that you can undo the change.

Save As does not ask, because the original stays. The review before the first
copy says that the changed copy may not work in place of the original.

`afc` does not ask. Before it writes anything, it prints a warning on standard
error, and then it saves. With `--in-place` the warning is:

    Warning: “app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back.

With `--output` the original stays, and the warning is about the new file:

    Warning: “app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, so the changed copy may not work in place of the original.

`--dry-run` shows the warning and writes nothing, so use it when you want to
decide first. With `--json` the warning is a
[`note` on standard error](automation.md#output), and `post_commit_warnings` in
the report has it too. After a save with `--in-place`, the report says that the
app might not open in place of the advice to keep a copy.

A program that uses [the library](library.md) gets the warnings with the result
of the save. Make a copy before you replace the archive of an app with it.

An update of the app replaces the archive, and your changes with it.

## Not supported

- ArcForge does not make new ASAR archives.
- It does not change the checksum in an app and does not sign an app again.

## Tests

`research/asar/make_fixtures.mjs` packs a small folder with three versions of
the asar program and records what `@electron/asar` 4.3.4 reads from the
archives. The tests compare every file with that record. Damaged and hostile
lists are built in `crates/asar/tests` for the format and in
`crates/core/src/archive/asar/tests.rs` for what ArcForge makes of them, and one
test in each changes each byte of an archive. The tests of saving are in
`crates/asar/tests/change.rs` and `crates/core/src/archive/asar/tests/rewrite.rs`.
The conformance suite reads a changed archive with Python's `json` and SHA-256.

The fuzz target `crates/asar/fuzz` opens any bytes, reads every file, changes the
archive and compares what was kept, also below links. It ran 36 million times in
15 minutes with 6 processes on 24 December 2026 and found nothing.

| Archive | Checked with |
| --- | --- |
| `@electron/asar` 4.3.4 | Test files, and the archives of installed apps |
| `asar` 3.2.0 | A test file, and files of exactly one and two blocks |
| `asar` 3.0.3, without SHA-256 | A test file |
| With files beside it | A test file, and the archives of installed apps |
| Made on Windows, with `\` in links | Built in a test only |
| A checksum other than SHA-256 | Built in a test only |

Changed archives were compared too. In copies of the archives of 13 installed
apps and of the test files, `afc` deleted a file (and in most of them a folder),
renamed a file, replaced one with 9 MiB of new data, and added a folder with a
program and an empty file, one save after another. `@electron/asar` 4.3.4 then listed and
extracted each archive. Every file was as expected, the fields and the order of
the kept entries were the same, and the new checksums were right.

An archive that `asar` 3.0.3 made has the files behind two links to folders
again below the links. After each of four changes with `afc`, the data of every
file that was left was the same, also below the links.

A small app with Electron 45.8.2 on Linux (ARM64) started with its archive
before and after such changes, and used the replaced, added and renamed files.
The check of the archive exists only on macOS and Windows. ArcForge was not
tested with an app that has it turned on.

No code of `@electron/asar` is in ArcForge. The program was used to write and
read the files above, and its source to learn the layout.
