# Game engine archives

Games made with a general engine keep their files in packages that the engine
defines. ArcForge opens these without another program and without running
anything from them:

- [Godot PCK](#godot-pck)
  ([#1028](https://github.com/stokaro/arcforge/issues/1028)),
- [Ren'Py](#renpy) archives
  ([#1029](https://github.com/stokaro/arcforge/issues/1029)),
- [RPG Maker](#rpg-maker) XP, VX and VX Ace
  ([#1030](https://github.com/stokaro/arcforge/issues/1030)).

The desktop and the CLI use the same read-only `engines-rs` provider. It works
the same on macOS, Windows and Linux. ArcForge does not register file types for
these packages, because their extensions belong to several programs. Open the
file with **File > Open**, by dropping it on the window, or in the CLI. The
contents decide what a file is, never its extension. The files of Quake and
GoldSrc are described with the [object files](object-files.md).

Files are shown and extracted as they are stored. An engine changes pictures,
sounds and models into a form of its own when a game is exported. ArcForge does
not change them back.

**Keys.** Some games encrypt their files. ArcForge has no keys, does not look for
one in the program of a game and does not work one out from the data. It says
which file is encrypted and does not read it. There is no field yet for a key
that you have.

## Godot PCK

A game made with Godot has its files in a `.pck` beside the program or at the
end of it. ArcForge reads versions 1 to 4, which Godot 3 and 4 write.

- **In a program.** An export can put the PCK into the program for Windows or
  Linux. The program then opens as the files of the game. **File > Open As…**
  switches to the [program resources](object-files.md). If the program was
  signed after the export, ArcForge finds the PCK by its section, as Godot does.
- **Names** are UTF-8. The `res://` before the names of older packages is left
  out.
- **Checks.** Each file has an MD5, which is compared when the file is read. The
  packer in Godot 3 writes zeros in its place. Such a file is read, and Test says
  that nothing was compared.
- **Not read:**
  - A PCK whose list of files is encrypted does not open, and the message says
    why. If only some files are encrypted, they are listed and named, and the
    others can be read.
  - A sparse PCK lists files that are beside it. They are listed and not read.
  - A patch can remove a file or have only the changes to one. Such an entry
    says so, and the other files of the patch can be read.

| Version | Checked with |
| --- | --- |
| 1 (Godot 3) | A file that Godot 3.6 wrote |
| 2 (Godot 4.0 to 4.4) | Files that Godot 4.0 and 4.4.1 wrote |
| 3 (Godot 4.5 and 4.6) | A file that Godot 4.6 wrote |
| 4 (Godot 4.7 and later) | A file that Godot 4.8 wrote, and three exported demo projects of Godot |
| At the end of a program | Test files only, with versions 1 to 4 |
| In a signed program | A test file only |
| An encrypted list of files | A file that Godot 4.6 wrote, which is refused |
| Encrypted files, sparse packages, patches | Test files only |

## Ren'Py

Visual novels made with Ren'Py have their pictures, music and scripts in `.rpa`
files in the folder `game`. ArcForge reads versions 1.0, 2.0 and 3.0.

- **The index** is a Python pickle, which is a small program that can call any
  function. ArcForge does not run it. It reads the names and numbers in it as
  data, and an index with anything else is refused with the name of what it
  calls.
- **Version 1.0** has its index in an `.rpi` file and the data in an `.rpa` file
  with the same name. Open the `.rpi` file. Neither file has a signature, so the
  `.rpi` file must have this extension, and its whole index must fit the data. If
  the `.rpa` file is not beside it, ArcForge asks for it. Inside another archive
  it is found there.
- **Old archives** of version 3.0 can have the first bytes of each file in the index.
  ArcForge puts them back.
- **Names** are UTF-8 or the bytes that the system of the author had. For those,
  choose the filename encoding.
- **Checks.** The format has no checksum. Only the length of each file is
  compared, and Test says that nothing else was.
- **Not read:** archives that other programs made up, such as `RPA-3.2`,
  `RPA-4.0` and `ALT-1.0`. The message names them.

| Version | Checked with |
| --- | --- |
| 1.0 | A test file only, which Ren'Py 8.3.4 reads |
| 2.0 | A test file only, which Ren'Py 8.3.4 reads |
| 3.0 | Files that Ren'Py 8.3.4 and rpatool wrote, and the archive of a free game of 2011 |

## RPG Maker

Games made with RPG Maker XP, VX and VX Ace can have their pictures, sounds and
data in one archive: `Game.rgssad`, `Game.rgss2a` or `Game.rgss3a`. ArcForge
reads version 1, which XP and VX write, and version 3 of VX Ace. The files are
masked with a key that is a constant of the format or is in the archive, so no
key is needed.

- **Names** of older games are in the encoding of the system that packed them,
  often Shift JIS. Choose the filename encoding. ArcForge decodes a name before
  it divides it into folders, because the second byte of a Japanese character
  can look like a backslash.
- **A damaged archive** of version 1 has no list of its files. If it is cut in
  the last file, ArcForge lists the files up to there and says so. If it is cut
  between two files, nothing in it shows that files are missing.
- **Checks.** The format has no checksum. Only the length of each file is
  compared, and Test says that nothing else was.
- **Not read:** any other version. The message has its number.

| Version | Checked with |
| --- | --- |
| 1 | A project exported by RPG Maker VX. Its archive has the same files as the project |
| 3 | The same for RPG Maker VX Ace |
| Names in Shift JIS | Test files only |

## Limits

The number of files, the length of the names and the bytes read are bounded as
for the other formats, and so is what a preview decodes. Files are read in
pieces, and Cancel works between them. A file whose place or size is wrong ends
with an error for that file, and the others can be read.

The facts about the formats, the programs that wrote the test files and the
list of the real files are in the [research](research/game-archives.md).
