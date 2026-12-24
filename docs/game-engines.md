# Game engine archives

Many games keep their files in packages that their engine defines. ArcForge
opens these without another program and without running anything from them:

- [Godot PCK](#godot-pck)
  ([#1028](https://github.com/stokaro/arcforge/issues/1028)),
- [Ren'Py](#renpy) archives
  ([#1029](https://github.com/stokaro/arcforge/issues/1029)),
- [RPG Maker](#rpg-maker) XP, VX and VX Ace
  ([#1030](https://github.com/stokaro/arcforge/issues/1030)),
- [MPQ](#mpq), the archive of Blizzard's games, replays and maps
  ([#1026](https://github.com/stokaro/arcforge/issues/1026),
  [#1027](https://github.com/stokaro/arcforge/issues/1027)),
- [Unity](#unity) bundles
  ([#1031](https://github.com/stokaro/arcforge/issues/1031)).

The desktop and the CLI use the same read-only `engines-rs` provider. It works
the same on macOS, Windows and Linux. ArcForge does not register file types for
these packages, because their extensions belong to several programs. Open the
file from ArcForge's own Files list, which shows the usual extensions, with
**File > Open**, by dropping it on the window, or in the CLI. The contents
decide what a file is, never its extension. The files of Quake and GoldSrc are
described with the [object files](object-files.md).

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

## MPQ

Diablo, StarCraft, Warcraft III, World of Warcraft and StarCraft II keep their
files in MPQ archives, and so do their replays and maps. ArcForge reads versions
1 to 4, StarCraft II replays and maps, which have data of the game before the
archive, and Warcraft III maps, which have 512 bytes there.

- **Names** are not part of the format. An archive can have a file `(listfile)`
  with them. A file that it does not name is listed as `File` and a number. The
  names are in the encoding of the system that made the archive.
- **Languages.** One name can have a file for each language. All of them are
  listed, and the language is added to the name: `readme (deDE).txt`.
- **Encrypted files.** The key is made from the name of the file. If the list has
  the name, the file is read. If not, ArcForge says so and does not try to find
  the key. Other programs can guess it from the start of known kinds of files.
- **Compression.** Each sector of a file says how it is compressed: with zlib,
  bzip2, PKWARE's library, Huffman codes, a coding for runs of zeros, or several
  of them, or with LZMA. Sounds can have ADPCM. That coding loses some of the
  sound when the archive is made, so the file has the samples that a game plays.
- **Tables.** Versions 3 and 4 can have two later tables, HET and BET, with the
  classic ones or without them. ArcForge uses them when they are alone.
- **Checks.** ArcForge compares each of these that an archive has:
  - The CRC-32 and the MD5 of each file in `(attributes)`. Maps that were changed
    later often have an `(attributes)` of other files. It is not used then, and
    Info says so.
  - The checksum of each sector. A sector can go without one.
  - In version 4, the MD5 of the header, of the tables and of each part of the
    stored data.

  If a file has none of them, only its length is compared, and Test says so. The
  signature of an archive is not checked.
- **Not read:**
  - Patches of World of Warcraft, which have only the changes to a file of
    another archive.
  - Warcraft III maps with tables that lie outside the file. Some programs that
    protect maps write them so that only the game reads the map.
  - Audio of the beta of StarCraft, which has a coding of its own.
  - CASC, which newer games use. It is a folder of files and another format.

| Version | Checked with |
| --- | --- |
| 1 | Files that StormLib wrote, and the archive of DevilutionX with 143 files |
| 2 | Files that StormLib wrote, and a StarCraft II replay of 2010 |
| 3 | A file that StormLib wrote |
| 4 | Files that StormLib wrote, and a StarCraft II replay of 2016 |
| Warcraft III maps | A test file only, which StormLib reads |
| Files in several languages | A file that StormLib wrote |
| Huffman, ADPCM and LZMA | Files that StormLib wrote |
| HET and BET alone | A file of StormLib without the classic tables, which StormLib reads |
| Compressed tables | Test files only, which StormLib reads |
| Checksums of sectors | Files that StormLib wrote |
| `(attributes)` | Files that StormLib wrote, and both replays |
| MD5 of the stored data | Files that StormLib wrote, and the replay of 2016 |

The reader follows the sources of StormLib under the MIT license, and the
decoders of Huffman codes and ADPCM are ported from there. The
[inventory](reference/stormlib.md) lists what was taken.

## Unity

Games made with Unity can have their files in bundles: `data.unity3d`, asset
bundles with any extension or none, and the `.data` file of a build for the web.
ArcForge reads UnityFS 6 to 9, which Unity 5.3 and later write, the older
UnityRaw and UnityWeb 1 to 3, and UnityWebData 1.0.

- **The files** in a bundle are Unity's own, such as `CAB-…`, `…sharedAssets`,
  `level0` and `….resS`. Each can hold many objects. ArcForge does not list the
  objects and does not turn them into pictures, sounds or models.
- **Compression.** The files of a bundle are one row of data, which is packed in
  blocks with LZ4, LZMA or Zstandard, or not at all. ArcForge unpacks only the
  blocks of the file that you want. With LZMA there is usually one block for
  everything, so a file at its end needs all data before it. Extract All unpacks
  that block once. The packed size of a file is not shown, because the files
  share the blocks.
- **Builds for the web** can have the `.data` file in gzip or Brotli. Open that
  file, then the `.data` file in it, then `data.unity3d`.
- **A bundle that is cut short** opens with a warning, and the files before the
  cut can be read.
- **Checks.** The format has no checksum. Only the length of each file is
  compared, and Test says that nothing else was. A block with Zstandard can have
  a checksum of its own. It is compared when the end of the block is read, but
  the file of Unity that was checked has none.
- **Not read:**
  - Bundles with the encryption of Unity China. The key is not in the bundle, and
    the message says so.
  - Blocks with LZHAM. The files in such blocks are listed and named, and the
    others can be read.
  - UnityRaw and UnityWeb later than version 3.

| Version | Checked with |
| --- | --- |
| UnityFS 6 | Bundles of Unity 2017.4 and 2019.4, and files that UnityPy reads |
| UnityFS 6 with an aligned header | A file that UnityPy wrote |
| UnityFS 7 and 8 | Bundles of Unity 2021.3, 2023.1 and 6000.7, and files that UnityPy wrote |
| UnityFS 9 (beta of Unity 7000) | One set of scenes that Unity built with LZ4 and with LZMA. Both give the same files. UnityPy does not read this version |
| UnityRaw and UnityWeb 1 to 3 | Test files only, which UnityPy reads |
| UnityWebData 1.0 | A web build with 6 files, and the bundle in it |
| Zstandard | A bundle of version 8 from Unity's own tests, with one block, and a file that UnityPy wrote with the library of Zstandard |
| LZHAM, Unity China | Test files only, which are refused |

## Limits

The number of files, the length of the names and the bytes read are bounded as
for the other formats, and so is what a preview decodes. Files are read in
pieces, and Cancel works between them. A file whose place or size is wrong ends
with an error for that file, and the others can be read.

The facts about the formats, the programs that wrote the test files and the
list of the real files are in the [research](research/game-archives.md).
