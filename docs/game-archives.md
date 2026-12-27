# Game archives

Many games keep their files in archives of their own. ArcForge opens these
without another program:

- [Valve VPK](#valve-vpk) of the Source and Source 2 engines
  ([#1023](https://github.com/stokaro/arcforge/issues/1023));
- [maps of Quake, GoldSrc and Source](#maps-of-quake-goldsrc-and-source)
  ([#1024](https://github.com/stokaro/arcforge/issues/1024));
- [VP archives of FreeSpace](#freespace-vp)
  ([#1025](https://github.com/stokaro/arcforge/issues/1025));
- [Homeworld BIG](#homeworld-big), [Relic SGA](#relic-sga) and
  [Zanzarah PAK](#zanzarah-pak)
  ([#1033](https://github.com/stokaro/arcforge/issues/1033));
- [catalogs](#egosoft-x-catalogs) and [packed files](#egosoft-packed-files) of
  Egosoft's X games ([#1032](https://github.com/stokaro/arcforge/issues/1032)).

The desktop and the CLI use the same read-only `game-archives-rs` provider. It
works the same on macOS, Windows and Linux. The contents of a file decide its
format, and the extension alone never does. PAK and WAD files of Quake and Doom have
a reader of their own, described in the [research](research/game-archives.md#stored-resources-in-arcforge).

The WAD files of Doom (`IWAD` and `PWAD`) and of the games on its engine list their
lumps in one row, and each map repeats the same names. ArcForge shows a map as a
folder with its lumps (#1106). A lump has the name `NAME.lmp` and is not converted.

Other programs use the same extensions, so ArcForge does not register these file
types with the system. Its own Files list shows `.vpk`, `.bsp`, `.vp`, `.sga` and
`.wad` files. Open the others with **File > Open**, by dropping them on the
window, or in the CLI.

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

## Maps of Quake, GoldSrc and Source

A map (`.bsp`) is a table of lumps, and each lump has one kind of data: the
entities, the faces, the light and so on. ArcForge lists the lumps that have
data and gives them as they are. It does not draw or convert a map.

- **Names** are the number of the lump and what it holds: `00-entities.txt`,
  `07-faces.lmp`, `40-pakfile.zip`. The entities are a text, and the other lumps
  are binary data. A few numbers mean different things in different versions of
  the Source engine. Such a lump has only its number, as `22.lmp`.
- **The ZIP in a Source map** is lump 40. It has the textures and models that
  were packed for this map, and it opens in place.
- **Compressed maps.** `bspzip -repack -compress` packs most lumps with LZMA, and
  ArcForge unpacks them. The game lump (35) has a table of its own with packed
  parts, and it is given as it is.
- **Added lumps.** Newer compilers for Quake maps add lumps behind the others,
  each with a name (`BSPX`). They are listed in the folder `bspx`.
- **Recognition.** A Source map starts with `VBSP`. A Quake or GoldSrc map starts
  only with the number 29 or 30, so ArcForge takes it only when its whole table
  fits: there are entities, the lumps start after the table and share no bytes,
  and each one has whole rows.
- **Checks.** The format has no checksum. Reading a lump compares only its size,
  and Test says so.
- **Not read:** maps with the table order of Left 4 Dead 2 and lumps with an
  unknown mark, which are named, because no sample was found. Maps of Quake 2 and
  3, of the Xbox 360 and of Titanfall are other formats and are not recognized.

| Version | Checked with |
| --- | --- |
| 29 (Quake) | 24 real maps, ten of them with added lumps |
| 30 (GoldSrc) | A test file only |
| 19, 20, 21, 25 and 42 (Source) | Eight real maps |
| 20 and 25 with LZMA lumps | Two real maps with 142 and 2 files in their ZIP, and a test file |
| Left 4 Dead 2 | A test file only, which is refused |

The real maps are those of LibreQuake 0.09-beta, `dm_lockdown` of Valve's
[Source SDK 2013](https://github.com/ValveSoftware/source-sdk-2013), and test maps
of [bsp_tool](https://github.com/snake-biscuits/bsp_tool),
[srctools](https://github.com/TeamSpen210/srctools) and the
[website of Momentum Mod](https://github.com/momentum-mod/website). Every lump
was compared with what Python's `struct` and `lzma` read by the table. The lumps
of the Source maps, except the game lump, were also compared with `srctools`
2.7.0, and the entities of the Quake maps with `vgio` 1.3.0. The
[research files](../research/game-archives/README.md) list the hashes of the maps.

## FreeSpace VP

FreeSpace, FreeSpace 2 and FreeSpace Open keep their files in VP archives
(`.vp`).

- **Files** are listed in their folders with their dates, which are in UTC. The
  dates are shown and not restored. Names have no recorded encoding. An empty
  file cannot be stored in this format: a row without data is a folder.
- **Damage.** When a row of the list is damaged, the files before it are shown,
  with a warning.
- **Checks.** The format has no checksum. Reading a file compares only its size,
  and Test says so.
- **Not read:** files that FreeSpace Open compressed (often in `.vpc` files),
  because no description of that form was found that can be used here. They are
  listed, and their details name the reason. The other files can be read. Versions
  other than 2 are refused by name.

| Version | Checked with |
| --- | --- |
| 2 | Six real archives with 4,224 files, and test files |
| 2, with compressed files | A test file only, whose compressed file is refused |

The real archives are packages of the MediaVPs and of FreeSpace Port from
[Nebula](https://fsnebula.org), the mod library of FreeSpace Open. All files were
compared with what Python's `struct` reads by the list. Four of the archives were
also compared with [vp](https://github.com/daftmugi/vp) at `8712319`. The
[research files](../research/game-archives/README.md) list their hashes.

## Homeworld BIG

Homeworld and Homeworld: Cataclysm keep their files in `.big` archives that start
with `RBF1.23`.

- **Files** are listed with their paths and their dates in UTC, in the order of
  their data. The names are masked in the archive, and ArcForge unmasks them. They
  have no recorded encoding.
- **Packed files** are unpacked. The games use a packing of their own (LZSS).
- **Damage.** A file whose name or data is not all in the archive gets a number as
  its name, and the others can be read.
- **Checks.** Opening compares the checksums of the names. The format has none of
  the data, so reading a file compares only its size, and Test says so.
- **Not read:** archives of Homeworld Classic, the edition of 2015. They have the
  same signature and another list, and they are refused by name. The encrypted
  archives of Homeworld Remastered are not read either.

| Version | Checked with |
| --- | --- |
| `RBF1.23`, stored and packed files | Test files only, which another reader reads as well |
| Homeworld Classic | A test file only, which is refused |

No archive of the games is free, so none was checked. The packing follows
[python-naabal](https://github.com/aheadley/python-naabal) at `1ff7b7f`, which
describes the format under the MIT license. That program reads the test archives
as ArcForge does, and ArcForge read files that its packer made.

## Relic SGA

Homeworld 2 (`.big`) and Dawn of War (`.sga`) use SGA archives, which start with
`_ARCHIVE`.

- **Files** are listed in their folders with their dates in UTC. An archive can
  have several drives, such as `data` and `attrib`. They are folders then, and one
  drive alone is left out. Info shows the title of the archive.
- **Packed files** are unpacked with zlib.
- **Checks.** Each file is compared with the CRC-32 in the record before its data.
  Opening compares the MD5 of the table, and a test of the whole archive compares
  the MD5 of the table and the data, too. When a file has no such record, Test
  says so.
- **Not read:** versions other than 2. Later games of Relic use them, and they are
  refused by name.

| Version | Checked with |
| --- | --- |
| 2 | Four real archives, two of them made with Relic's Mod Packager, and test files |
| Others | Test files only, which are refused |

The real archives are the samples of
[relic-tool-sga-v2](https://github.com/MAK-Relic-Tool/SGA-V2) at `4e58125`. Their
files equal what that program unpacks in version 2.1.0.

## Zanzarah PAK

Zanzarah: The Hidden Portal keeps its files in `.pak` archives. Nothing in them
names the format. ArcForge takes a file as one, whatever its name, only when its
whole list fits: every path is a text, all data lies in the file, and the first
file starts with the number that starts each file in this format.

- **Files** are listed with their paths. Each path starts with one step to the
  folder above, which is left out. A second one stays, and such a file is not
  extracted. The format has no dates or attributes, and names have no recorded
  encoding.
- **Numbers around the data.** Each file starts with a number that is not part of
  it, and in most archives it ends with one. ArcForge leaves them out, the last one
  only when every file has it.
- **Checks.** The format has no checksum. Reading a file compares only its size,
  and Test says so.

| Version | Checked with |
| --- | --- |
| The one that is known | Two small archives of another project, and test files |

The two archives are the test files of [zzio](https://github.com/Helco/zzio) at
`16a1aa9`, and they hold the texts that its tests expect. No archive of the game
is free, so none was checked.

## Egosoft X catalogs

X2, X3, X Rebirth and X4 keep their files in pairs: `01.cat` has the list, and
`01.dat` has the data. Open the `.cat` file. Nothing in it names the format.
ArcForge takes a file with that extension as a catalog only when every line of
it fits. Other files that end in `.cat`, such as those of Windows, are not taken.

- **Files** are listed with their paths. X Rebirth and X4 have the date of each
  file in UTC, and X2 and X3 have none. Names have no recorded encoding.
- **The data file** is found in the folder of the catalog by the name of the
  catalog, or in the same folder inside another archive. When it is missing,
  ArcForge asks for it, and `--sidecar 01.dat=PATH` gives it to `afc`. The first
  line of an X2 or X3 catalog names a data file, too. The games do not use that
  name, and neither does ArcForge. Info shows it.
- **A mask.** The list and the data of X2 and X3 are masked with constants, which
  ArcForge removes.
- **Damage.** When the data file is shorter than the list says, the files at its
  end are damaged and the others can be read.
- **Checks.** X Rebirth and X4 have an MD5 of each file, which is compared when
  the file is read. An MD5 of zeros stands for none. The format of X2 and X3 has
  no checksum. Reading a file compares only its size, and Test says so.
- **Several catalogs.** The games read all numbered catalogs of a folder, and a
  later one replaces files of an earlier one. ArcForge opens one catalog at a
  time and does not lay them over each other. In X4 an empty row with an MD5 of
  zeros removes a file of an earlier catalog. ArcForge lists it as an empty file
  and says so in its details.

| Version | Checked with |
| --- | --- |
| X2 and X3 | Three real catalogs of mods for X3, and test files |
| X Rebirth and X4 | Five real catalogs of mods for X4, and test files |

The catalogs of the games are not free, so none was checked, and neither was one
of X2 or X Rebirth. The files of X3 equal what
[x3kc](https://github.com/DIMOSUS/x3kc) at `1fdadcc` extracts, and those of X4
equal what [x4cat](https://github.com/meethune/x4cat) at `62148b0` extracts. The
data file of one X4 mod is shorter than its catalog says, and ArcForge reports
that.

## Egosoft packed files

X2 and X3 pack single files once more: `.pck` for texts, scripts and textures,
`.pbd` and `.pbb` for models. Such a file is a gzip stream, and often each of its
bytes is changed with one byte, which its first byte tells. ArcForge opens them on
their own and in place inside a catalog.

- **The name** is not in the packed file. ArcForge shows the one that the games
  look for: `.bod` for a `.pbd` and `.bob` for a `.pbb`. A `.pck` becomes `.xml`,
  `.txt` or `.dds` by its contents, and anything else keeps its name with `.out`.
- **Checks.** The CRC-32 and the size are compared when the file is read.
- **Without a mask** it is a gzip file and opens as one, with the same names.
- **Not packed.** Some files with these extensions are the plain model or text.
  They are not archives.

| Kind | Checked with |
| --- | --- |
| Masked `.pck` | One real file of a mod for X3, and test files |
| `.pck` without a mask | 45 real files of mods for X3, and test files |
| `.pbd` and `.pbb` | Test files only |

The real files equal what x3kc at `1fdadcc` unpacks.

## Limits

The number of files and the size of the list are bounded as for the other
formats, and so is what a preview decodes. Extraction has no limit of its own.
Files are read in pieces, and Cancel works between them. A place that lies
outside its file is reported as damage of that file, and the others can be read.
Names go through the [usual placement and collision rules](zip-browser.md): a
name that would lead out of the folder is refused before anything is written,
and the second of two files with one name gets a number.

The facts about the formats are in the [research](research/game-archives.md).
The readers are ArcForge's own. HLLib, which is under the LGPL, was only run as a
separate program in the research.
