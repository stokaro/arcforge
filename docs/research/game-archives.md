# Game engine archives

Research for [#112](https://github.com/stokaro/arcforge/issues/112),
2026-12-18. Programs and fixtures: [research/game-archives](../../research/game-archives/README.md).
The original results below describe the prototypes. ArcForge now reads
stored Quake PAK files, uncompressed WAD2 and WAD3 lumps, Valve VPK, the maps
of Quake, GoldSrc and Source, FreeSpace VP 2, Homeworld BIG, Relic SGA 2,
Zanzarah PAK, and the catalogs and packed files of Egosoft. See
[format support](../formats.md) and [Game archives](../game-archives.md) for
the current limits.

## Stored resources in ArcForge

ArcForge identifies these containers from the directory header. The
`.pak` extension alone cannot distinguish a Quake file from another
engine's archive. A PAK whose directory starts at exactly 32 or 48 MiB has
the same header as a Git packfile, so ArcForge also checks the first
directory row. Original PAK paths keep their folder hierarchy. A WAD
record has a name and a type byte. For example, `bricks.43.lmp` contains
the complete stored texture with its levels and palette. Extracting it
does not create a bitmap. There is no checksum for an individual member.

A WAD of Doom (`IWAD` for a game, `PWAD` for an addition) has rows of 16 bytes: a
place, a size and a name of up to eight bytes
([description](https://doomwiki.org/wiki/WAD)). There is no type byte. The lumps of a
map follow a marker without data and have the same names in each map, so they are
listed in a folder with the name of the marker. Programs that make WAD files let
several lumps share data, so an overlap is no damage here, and a lump that ends
behind the file is Not read while the others are listed.

For the other two, the reader checks the directory, each data range, overlap with other
records, the entry count and the read and metadata budgets. It refuses
compressed lumps and unsafe paths. The original directory order gives
each entry its ID. Filenames use the [object export rules](../object-files.md).

Regenerate the synthetic inputs and check the exported bytes from the
repository root.

```sh
python3 -I research/game-archives/make_fixtures.py check research/game-archives/fixtures
cargo test --locked -p arcforge-core --lib game_exports
```

The [conformance manifest](../../tests/fixtures/conformance-manifest.json)
includes `quake-pak/pack` and `quake-pak/wad2`. Each has four original
inputs, also read back with vgio 1.3.0. The WAD3 test compares all five
lumps with the synthetic source bytes, including the 1,150-byte texture.

## Decision

**Build first, read only, in native Rust with ArcForge's own readers:**

1. Valve VPK 1 and 2 with numbered files.
2. Quake PAK and WAD2/WAD3, FreeSpace VP, and the ZIP inside Source maps.
3. MPQ 1 to 4 through the classic tables, with zlib, bzip2, sparse and PKWARE.
4. Godot PCK 1 to 4, alone and at the end of a program.
5. Ren'Py RPA 1.0 to 3.0 and RPG Maker RGSSAD 1 and 3.
6. Unity bundles: UnityFS 6 to 9, UnityRaw, UnityWeb and UnityWebData.

These readers are small (the whole prototype is about 2,300 lines) and need no
new codec except PKWARE DCL. The named crates are not better starting points: two
of them, `valve_pak` 0.1.0 and `wow-mpq` 0.8.0, returned wrong bytes without an
error in the tests below.

**Later:** Egosoft catalogs, Homeworld BIG and SGA 2, Zanzarah, MPQ audio
codecs, and Unity serialized files. Turning textures, sounds and
meshes into common files is separate work for every engine.

**Not now, and not impossible:** GCF, NCF and XZP (no permissive description
and no legal sample), SGA 3 to 11 (no independent fixture), and every archive
whose key is outside the file (Wolf RPG, encrypted Godot, Unity China). The last
group opens only with a key the user gives, see [Keys](#keys-and-obfuscation).

## Every family and variant

Status words: `prototype works` means the bytes matched another reader or the
generator's input; the fixture column says which. `candidate not run`,
`no fixture` and `infeasible` are literal. "Slice n" is under
[Follow-up work](#follow-up-work). All offsets are from the start of the file.

| Family and variant | Identified by | Candidate (version, license) | Fixture and result | Status | Next step |
| --- | --- | --- | --- | --- | --- |
| Egosoft X2/X3 CAT + DAT | No signature. Name `.cat`, and the unmasked first line names a `.dat`, and every line parses | Own reader. Reference: x3wcx `2a0fb96`, MIT | `x3.cat` and three real catalogs equal x3kc `1fdadcc` | prototype works | Slice 11 |
| Egosoft X Rebirth/X4 CAT + DAT | No signature. Name `.cat` and every line is `path size time md5` | Own reader. References: x4pack `4d1c5a1` and x4cat `62148b0`, MIT | `x4.cat` and four real catalogs equal x4cat `62148b0` | prototype works | Slice 11 |
| Egosoft PCK, PBD, PBB | gzip magic, plain or under a one-byte mask that is the first byte XOR C8 | Own reader with flate2. Reference: x3wcx | `masked.pck` and 46 real `.pck` files, one of them masked, equal x3kc `1fdadcc` | prototype works | Slice 11 |
| Egosoft files before X2 | not researched | none | none | no fixture | Slice 11 describes or excludes them |
| FreeSpace VP 2 | `VPVP` at 0, version 2 at 4 | Own reader. Reference: vp `8712319`, MIT | `sample.vp` equals the input and vp | prototype works | Slice 4 |
| FreeSpace Open compressed VP | not researched | none permissive found (QtVP is GPL-3.0) | none | no fixture | Slice 4: find a description, refuse until then |
| Relic BIG `RBF1.23` (Homeworld), stored and LZSS | `RBF1.23` at 0 | Own reader. Reference: python-naabal `1ff7b7f`, MIT | `homeworld.big` and `homeworld-lzss.big` equal the input and python-naabal `1ff7b7f` | prototype works for stored data; ArcForge reads both | Slice 12 |
| Same, LZSS data | flag in the entry | none run; format known from the same sources | none | no fixture | Slice 12 adds a generator and the decoder |
| Homeworld Remastered encrypted `.big` | not researched | a GPL-2.0 tool exists (mon/bigDecrypter) | none | no fixture | Slice 15 |
| Relic SGA 2 (Homeworld 2) | `_ARCHIVE` at 0, 2 at 8 | Own reader. sga 0.2.0 and HLLib both refuse version 2 | `homeworld2.big` and four real archives equal relic-tool-sga-v2 2.1.0 | prototype works | Slice 12 |
| Relic SGA 3 to 11 | `_ARCHIVE`, version at 8 | sga 0.2.0, MIT; HLLib for 4 and 5 | none. The crate reads the versions 10 and 11 it wrote itself, which is not independent | no fixture | Slice 15 |
| Valve VPK 1 | 34 12 AA 55 at 0, 1 at 4 | Own reader. `vpk` 0.3.1, MIT, works. `valve_pak` 0.1.0, MIT, gives wrong bytes | `v1_dir.vpk` equals the input, HLLib, vpk 1.4.0 and srctools | prototype works | Slice 1 |
| Valve VPK 2 | same, 2 at 4 | same | `v2_dir.vpk`, `single.vpk` same; 6 of 7 ValvePak test files equal vpk 1.4.0 | prototype works | Slice 1 |
| Valve GCF, NCF | GCF: no signature confirmed from a permissive source | HLLib `a1e37af`, LGPL | none: Steam content is not redistributable | no fixture | Slice 14 |
| Valve XZP (Xbox) | not confirmed from a permissive source | HLLib, LGPL | none | no fixture | Slice 14 |
| Quake PAK (also GoldSrc) | `PACK` at 0 | Own reader | `quake.pak` equals the input, HLLib, vgio. LibreQuake `pak0.pak`: 353 files equal vgio | prototype works | Slice 2 |
| WAD2 (Quake) | `WAD2` at 0 | Own reader | `quake.wad` and LibreQuake `gfx.wad` (149 files) equal vgio | prototype works | Slice 2 |
| WAD3 (GoldSrc) | `WAD3` at 0 | Own reader | `goldsrc.wad` equals the input. HLLib only writes converted BMP files | prototype works | Slice 2 |
| WAD entries with a compression type | byte in the entry | none | none; no sample found | no fixture | Slice 2 refuses them by name |
| BSP 29, 30 (Quake, GoldSrc) | version at 0, then 15 lumps that fit | Own reader | `goldsrc.bsp`; LibreQuake `b_rock1.bsp` lists 14 lumps, not compared | prototype works | Slice 3 |
| VBSP (Source) | `VBSP` at 0 | Own reader; vbsp 0.9.2, MIT, parses map content | `source.bsp`: lump 40 is a ZIP and equals the input and HLLib | prototype works | Slice 3 |
| VBSP with LZMA lumps | `LZMA` at the start of the lump, and its size in the table | Own reader in the core | `source-lzma.bsp`, and two real maps equal CPython's `lzma` and srctools 2.7.0 | in the core | Slice 3 |
| VBSP with L4D2's lump order | version before the offset in each row | vbsp 0.9.2 has the rule | none | candidate not run | Slice 3 |
| MPQ 1 | `MPQ` 1A at a multiple of 512 | Own reader. mpq 0.8.1 (MIT/Apache-2.0), wow-mpq 0.8.0 (MIT OR Apache-2.0), ceres-mpq 0.1.9 (MIT), StormLib 9.22 (MIT) | `v1-*.mpq` equal StormLib; `devilutionx.mpq` (143 files) equals StormLib | prototype works | Slice 5 |
| MPQ 2 | same, 1 at 12 | same; ceres-mpq refuses it | `v2-*.mpq` and a 2010 StarCraft II replay equal StormLib | prototype works | Slice 5 |
| MPQ 3, 4 with classic tables | same, 2 or 3 at 12 | same; wow-mpq does not find the files | `v3-sparse`, `v4-zlib` and a 2016 replay equal StormLib | prototype works | Slice 5 |
| MPQ 3, 4 with HET/BET tables only | hash table size 0 | StormLib, MIT, as the source for a port | `v4-later.mpq`, and `v4-packed.mpq` with a compressed BET: StormLib `d60b7e6` reads them | fixtures only | Slice 6 |
| MPQ without `(listfile)` | hash table without that name | any | `v1-nolist.mpq`: bytes right, names unknown | prototype works | Slice 5: numbered entries |
| MPQ encrypted, name unknown | flag 10000 (hex) in the block | StormLib finds the key from known file headers | `v1-crypt-nolist.mpq`: StormLib reads it, the prototype says why it does not | prototype works (refusal) | Slice 16: key or name from the user |
| MPQ PKWARE sectors | codec byte 08 | `implode` 0.1.1 (in mpq) and `pklib` 0.1.0 (in wow-mpq), MIT | `v1-pkware.mpq`: both crates equal the input; our reader refuses it by name | prototype works, in the crates | Slice 5 |
| MPQ Huffman, ADPCM, LZMA sectors | codec bytes 01, 40 and 80, 12 | StormLib, MIT, as the source for a port | `v1-huffman.mpq`: StormLib reads it, wow-mpq gives wrong bytes, the rest refuse. `v1-sound.mpq` and `v4-lzma.mpq`: StormLib `d60b7e6` reads them | fixtures by StormLib | Slice 6 |
| MPQ patch files (World of Warcraft) | flag 100000 (hex) | wow-mpq `PatchChain` | none | no fixture | Slice 6 refuses by name |
| StarCraft II `.SC2Replay` | `MPQ` 1B user data, then MPQ | as MPQ | 2 replays equal StormLib, 10 and 17 files | prototype works | Slice 5 |
| StarCraft II `.SC2Map`, `.s2ma`, Warcraft III `.w3x` | MPQ after 0 or 512 bytes | as MPQ | none with a clear license | no fixture | Slice 5: generated prefix; ask a map author |
| CASC (newer Blizzard games) | a folder of files, not an archive file | none | none | Not MPQ, not covered | A separate issue if anyone asks |
| Ren'Py RPA-1.0 (`.rpi` + `.rpa`) | No signature. Name `.rpi`, zlib, and the index parses | Own reader | `v1.rpi` equals the input and Ren'Py 8.3.4 | prototype works | Slice 8 |
| Ren'Py RPA-2.0, RPA-3.0 | `RPA-2.0 `, `RPA-3.0 ` at 0 | Own reader | `v2.rpa`, `v3.rpa`, `official.rpa`, `rpatool.rpa` equal the input; Ren'Py and unrpa agree | prototype works | Slice 8 |
| RPA-3.2, RPA-4.0, ALT-1.0, ZiX | `RPA-3.2`, `RPA-4.0`, others | unrpa 2.3.0, GPL-3.0, lists them. Ren'Py itself has none of them | none | no fixture | Slice 8 refuses by name |
| RPG Maker XP `.rgssad`, VX `.rgss2a` | `RGSSAD` 00 01 at 0 | Own reader. rpgmad-lib 8.1.0, WTFPL, works | `xp.rgssad` equals the input and rpgmad-lib | prototype works | Slice 9 |
| RPG Maker VX Ace `.rgss3a` | `RGSSAD` 00 03 at 0 | same | `ace.rgss3a` same | prototype works | Slice 9 |
| Zanzarah PAK | u32 0, then a count, and a table that fits | Own reader. zzio `16a1aa9` and unpackrat `d5cf614`, MIT | `zanzarah.pak` equals the input. zanzapack cuts 4 bytes from each file. The two test archives of zzio hold the texts that its tests expect | prototype works | Slice 13 |
| Godot PCK 1 (Godot 3) | `GDPC` at 0, 1 at 4 | Own reader | `godot3.6.pck`, written by Godot, equals the input | prototype works | Slice 7 |
| Godot PCK 2 (4.0 to 4.4), 3 (4.5, 4.6), 4 (4.7, 4.8) | same, 2, 3 or 4 at 4 | Own reader | PCKs written by Godot 4.0, 4.4.1, 4.6, 4.8 equal the input | prototype works | Slice 7 |
| Godot PCK in a program | `GDPC` in the last 4 bytes, length before it | Own reader | Built in a test from `godot4.6.pck` | prototype works | Slice 7 |
| Godot encrypted directory or files | flag 1 | AES-256; the key is in the game's program | `godot4.6-encrypted.pck`: refused, says a key is needed | prototype works (refusal) | Slice 16 |
| Godot sparse PCK, patch entries (delta, removal) | flags 4; file flags 4, 2 | Godot `a7f39f7`, MIT, as reference | none | no fixture | Slice 7 lists and refuses them |
| WolfRPG `.wolf`, `data.wolf` | No fixed plain signature for the encrypted versions | unwolf 0.2.0, MIT; UberWolf `f419137`, MIT; unpackrat | none: no free game found | no fixture | Slice 16 |
| UnityFS 6, 7, 8: stored, LZ4, LZMA | `UnityFS` 00 at 0 | Own reader. UnityPy 1.25.4, MIT, as reference | 3 generated bundles equal the input and UnityPy; 9 real ones (Unity 2017.4 to 6000.7) equal UnityPy | prototype works | Slice 10 |
| UnityFS 9 (Unity 7000 beta) | same, 9 at 8 | Own reader. UnityPy 1.25.4 fails on LZ4 and lists nothing for LZMA | `unityfs-v9.bundle` equals the input. A real build as LZ4 and as LZMA gives the same 4 files | prototype works | Slice 10; check again when Unity 7000 is final |
| UnityFS with LZHAM | codec 4 | none | none | no fixture | Slice 10 refuses it |
| UnityFS with Zstandard | codec 5 | `ruzstd` 0.9.1, MIT, already in ArcForge | `contentdirectory-zstd/content0.archive` of UnityDataTools | not in the prototype | Read since #1036 |
| UnityFS, Unity China encryption | block flag 100 (hex) and a header | UnityPy reads it with a key | none | no fixture | Slice 16 |
| UnityRaw, UnityWeb 1 to 3 | `UnityRaw`, `UnityWeb` at 0 | Own reader | `old.unityraw`, `old.unity3d` (version 3) equal the input and UnityPy | prototype works | Slice 10 |
| `UnityWebData1.0` (`.data` of web builds) | that text at 0, often inside gzip or Brotli | Own reader | Real `HelloWorld.data`: 6 files; the bundle in it equals UnityPy | prototype works | Slice 10 |
| Unity serialized files (`.assets`, `level0`, `CAB-*`) | No signature; the header must be consistent | UnityPy; crates unity-asset 0.2.0 and rabex 0.3.3, not evaluated | The bundles above hold real ones | candidate not run | Slice 17 |

Extensions are never an identity: `.pak` is Quake and Zanzarah, `.big` is Homeworld
and SGA, `.pck` is Egosoft and Godot, `.dat` and `.cat` are anything. The test
`an_extension_is_not_an_identity` gives a text file eight such names, and all are
unknown. For the three layouts without a signature (both catalogs and `.rpi`) the
name may choose the parser, but only a complete index that fits is accepted.

## Keys and obfuscation

Three cases look alike and are different:

| Case | Examples | Handling |
| --- | --- | --- |
| The value is in the file, or is one constant of the format | RPA-3.0 (key in the header), RGSS3A (seed in the header), RGSSAD 1 (always `DEADCAFE`), Egosoft masks, Homeworld names, MPQ tables | Read it. Nothing secret is needed or recovered |
| The key follows from a name in the archive | MPQ encrypted files | Read when the name is known, from `(listfile)` or the user |
| The key is somewhere else | Wolf RPG (in the engine), encrypted Godot (in the game), Unity China, SGA with AES, MPQ files without a name | Do not search for it or ship it. List what can be listed and say that a key is needed |

**Owner decision (2026-12-19):** for the last case ArcForge takes a key from the
user, as it takes passwords (slice 16). It does not get a key out of a program,
does not recover one from known plaintext as StormLib does, and ships no key.

## Named tools

| Tool | Families here | License | Host |
| --- | --- | --- | --- |
| Observer `ddbe6b6`, modules `x23cat`, `vp`, `relic`, `valve`, `mpq` | Egosoft, VP, BIG/SGA, HLLib's set, MPQ | LGPL-3.0-or-later as a whole. `x2fd` inside `x23cat` has no license file; its readme says so and assumes LGPL. `relic` contains code from Homeworld's published source, which has its own EULA | Windows DLLs for FAR |
| HLLib `a1e37af` | PAK, WAD, VPK, BSP, VBSP, GCF, NCF, XZP, SGA 4 and 5 | LGPL-2.1-or-later | Built and ran on Linux x86_64 |
| StormLib `d60b7e6` | MPQ 1 to 4 | MIT | Debian packages it; ran on Linux x86_64 |
| unpackrat `d5cf614`: godot 1.2.2, renpy 3.3.1, rpgmaker 1.3.1, unity 2.0.0, wolfrpg 1.0.1, zanzarah 2.3.1 | the engines | MIT | Windows DLLs for FAR, through Observer |

The Windows DLLs were not run. They can only be a Windows option behind the
host that [#114](https://github.com/stokaro/arcforge/issues/114) studies. Each
has a portable replacement below: `x23cat` slice 11, `vp` 4, `relic` 12 and 15,
`valve` 1, 2, 3 and 14, `mpq` 5 and 6, godot 7, renpy 8, rpgmaker 9, unity 10,
zanzarah 13, wolfrpg 16. StormLib is C++. It is the reference to compare with,
and the source for a port of the missing MPQ codecs, not a library to link.

HLLib hides errors: it exits 0 and writes nothing for a missing numbered VPK, or an
empty file for a PAK entry past the end. It crashed (exit 139) on a false WAD3 texture.

## Facts for the readers (little-endian unless noted)

### Plain tables: PAK, WAD, VP, BSP, Zanzarah, SGA 2

- **PAK:** `PACK`, directory offset and length. Entries of 64 bytes: name[56],
  offset, size.
- **WAD2/3:** magic, count, offset. Entries of 32 bytes: offset, stored size,
  size, type, compression, 2 unused, name[16]. Names repeat across types, so the
  type must be part of the shown name. Raw export is the lump; a picture needs a
  palette and is a conversion.
- **VP:** version 2, table offset, count. Entries of 44 bytes: offset, size,
  name[32], Unix time. Size 0 opens a folder and `..` closes it, so a depth limit
  is needed, and an empty file cannot be stored.
- **BSP 29/30:** 15 lumps of offset and size. **VBSP:** 64 lumps of offset,
  size, version, and an ident that is the unpacked size of an LZMA lump. Such a
  lump is `LZMA`, the size, the packed size, the five bytes of properties, and
  raw LZMA data without an end mark. Lump 40 is a normal ZIP, for the nested open
  ArcForge has. A compressed map has LZMA files in it. Programs for Quake maps
  add lumps behind the 15: `BSPX`, a count, and rows of name[24], offset and size.
- **Zanzarah:** u32 0, count, then path (length first), offset from the end of
  the table, size. Each block starts with the u32 0x101 and, in two of the three
  archives that unpackrat's notes describe, ends with 0x202. Its rule: cut both only
  when every block has both. Real paths start with `..\` (zzio): remove exactly one.
- **SGA 2:** MD5 values, name, then a table of sections, folders, files and
  names. Storage type 0 is stored, 0x10 and 0x20 are zlib; two real archives have
  a file of type 0x20. A record lies before the data of each file. It starts with
  the name and ends with the time and the CRC-32. It has 264 bytes from Relic's
  Mod Packager and 268 in the archives that the samples call manual.

### VPK

A tree of NUL-terminated texts: extension, folder, name. One space means empty.
Then CRC-32, preload length (u16), file number (u16), offset, length, FFFF. Data
is the preload bytes from the index, then a range of file number n, named by
replacing `_dir` with `_000`. Number 7FFF means this file, after the tree.
Version 2 ends with MD5 rows (one kind is BLAKE3 in new files) and a signature;
the prototype does not check them.

`valve_pak` 0.1.0 seeks to `archive_offset + position`, where the position already
counts the preload bytes. A file with both comes back shifted and without an error:
0 of 4 right in `v1_dir.vpk` and `v2_dir.vpk`.

A missing numbered file must not stop the list; mark its entries. A name without
`_dir` can still have numbered files (ValvePak's `test_without_suffix.vpk`).

### MPQ

- Header at any multiple of 512: 32, 44, 68 or 208 bytes. A `MPQ` 1B header
  before it points to it. Offsets count from the MPQ header.
- **Names are not stored.** The hash table holds two 32-bit hashes and a
  language. `(listfile)` gives names when it exists, and may be incomplete.
  Names are case-insensitive, `\` separates folders, and one name may exist in
  several languages. An entry without a name gets a number and no guess.
- A file is sectors of `512 << shift` bytes with an offset table, or one unit.
  The first byte of a packed sector is a set of codecs. A sector as long as its
  data is stored. The key of an encrypted file is a hash of its base name.
- StormLib's source describes Warcraft III map protectors that fake the user
  data header and the table sizes, because the game ignores them and treats every
  map as version 1. No sample here. Such a map must fail within the limits.

Crate results over nine StormLib files (`candidates/`): mpq 0.8.1 read 7 and
refused Huffman and sparse by name. ceres-mpq read version 1 with zlib only, as
it documents. wow-mpq read 6, did not find files in versions 3 and 4, and
returned wrong bytes for Huffman with no error (right sizes, 0 of 4 right).
StormLib 9.22 cannot read back the LZMA sectors it writes (error 1004), but
`d60b7e6` can, and `v4-lzma.mpq` is from there. The other fixtures of that
revision, in `tests/fixtures/game-engines`, have ADPCM, checksums of sectors and
`(attributes)`. It writes no compressed tables, and it takes a compressed hash
table for one that was cut and drops some of its rows.

### Egosoft and Homeworld

- **X2/X3 `.cat`:** byte i XOR `(0xDB + i) & 0xFF`. First line: a `.dat` name
  that the game ignores. Then `path size` lines; the path may hold spaces.
  `.dat`: members back to back, XOR 0x33. Names are Latin-1.
- **X4 `.cat`:** text `path size time md5`; `.dat` plain. `ext_NN.cat` and
  `subst_NN.cat` are separate archives. Later ones override earlier ones in the
  game; ArcForge shows each file as it is.
- **PCK/PBD/PBB:** one gzip file. With a mask, byte 0 is k and the rest is XOR
  `k ^ 0xC8`. `.pbd` holds a `.bod`, `.pbb` a `.bob`. Mods also have files with
  these extensions that are not packed.
- **Homeworld:** 32-byte rows with CRC-32 of each half of the name; the name is
  before the data, each byte XOR the previous plain one from 0xD5. Packed data is
  LZSS, with the highest bit of each byte first: a 1 and a byte, or a 0, 12 bits
  with a place in a ring of 4 KiB, and 4 bits with the length less 2. The data
  starts at place 1, and place 0 ends it.

### Ren'Py and RPG Maker

- **RPA index:** zlib, then a Python pickle of `{name: [(offset, length,
  start)]}`. RPA-3.0 XORs both numbers with the header's key.
- **Never unpickle it.** The prototype has a parser for the 40 or so opcodes of
  dicts, lists, tuples, integers and strings. One exception was needed: Python 3
  writes `bytes` in protocol 2 as a call of `bytes` or `_codecs.encode`. Those
  two forms are read as data. Any other name ends the parse:
  `bad-rpa-reduce.rpa` gives `the index names __builtin__.print`, and nothing runs.
- The third value holds the first bytes of the file, which are then not in the
  data. It is empty in what the current archiver writes. The archive of a game
  of 2011 has 16 bytes there for each of its 597 files, and the length counts
  them, as in the loader of Ren'Py 6.10. 589 of these files are PNG, JPEG and
  Ogg files that end exactly where that length says. Ren'Py 8.3.4 fails on such
  a file, and its current source has no code for it.
- **RGSSAD 1** has no table: one key runs through all headers, so listing walks
  the file and skips the data. **RGSSAD 3** has a table. Data is XOR with a key
  that steps every 4 bytes, so it is a stream. Old names may be Shift JIS, where
  0x5C can be half of a character: decode before splitting at `\`.

### Godot

Version, engine version, flags and file base, then rows of path, offset, size,
MD5 and (from 2) flags. Offsets count from the PCK from version 3 on, and in 2
with flag 2; in 1 and older 2 from the start of the whole file. Godot 4.0 writes
`res://` before each path, 4.4.1 does not. A PCK holds imported files (`.ctex`,
`.sample`); turning them into PNG or WAV is a conversion.

### Unity

- Big-endian header, then a block list (stored, LZ4 or LZMA) at the start or the
  end, then blocks. Entries are ranges of the joined data. LZ4 blocks are
  128 KiB in the real files, so one entry needs only its blocks. Every real LZMA
  bundle was one block: the last entry needs everything before it, as in `.tar.gz`.
- Version 9 adds a 64-bit offset to each row of the block list, from the start of
  the data, and leaves padding between blocks. Earlier versions have none.
- From version 7 the header is aligned to 16 bytes. UnityPy also does this for
  version 6 from Unity 2019.4.15 on; no real sample has it.
- Unity's own test files have a bundle of version 8 with block method 5, which is
  Zstandard. It has 27,177 bytes in one block, and the frame has the size but no
  checksum. UnityPy 1.25.4 has no decoder for it, but it reads the file with
  one from outside. How Unity divides more data into blocks is not known.
- The entries are serialized files and their `.resS` and `.resource` data. That
  is the raw export. Textures, sounds and meshes need the serialized-file reader
  and a codec each, with their own fixtures and checks.

### Sidecars, limits and hostile input

Numbered VPK files, `.dat` and `.rpa` are found by a name built from the
selected file's own name. In the product they go through `SidecarResolver` with
the folder policy of #53. VPK needs `Volume`; the pairs need a new `SidecarKind`
(a data file), because `Extent` means a disk image. Names inside an archive
never choose a sidecar, not even the first line of an X3 catalog.

Entry names go through the product's normal path checks. Cases for tests: `..\`
(Zanzarah), absolute paths and drives (all), names that differ only by case
(VPK, MPQ), duplicates (WAD, MPQ languages), names with no text (MPQ).

| Hostile file | Result | Peak memory |
| --- | --- | --- |
| `bad-pak-size.pak`, an entry of 2 GiB | `range 1110+2147483648 is outside the file` | 2 MB |
| `bad-rpa-bomb.rpa`, 20 KB that unpack to 20 MiB | stops at the 16 MiB metadata limit | 38 MB |
| `bad-unityfs-lz4.bundle`, a block that writes past its size | `provided output is too small`, nothing written past it | 2 MB |
| `lonely_dir.vpk`, no `_000` | listed, each entry says the file is missing | 2 MB |

`truncated_and_changed_files_do_not_panic` opens and extracts 17,400 cut or
changed copies of the fixtures in under a minute (debug build) with no panic.
`extraction_stops_when_cancelled` stops an MPQ extraction after one sector. A
symbolic link is refused as a sidecar. The product uses its own `ArchiveLimits`.

## What was run

On macOS arm64 with Rust 1.100.1: `cargo test --locked` (12 tests pass),
`cargo clippy --all-targets -- -D warnings`, and `candidates`. In a
`debian:trixie` x86_64 container: the generators and `independent.py`.

Inputs: `readme.txt` `632763b3d08c4229b88b87f27ce0f8ad3d1a8e3a4d843007f2d73e6c7022d780`,
`pixels.tga` `b233d0d7dca967bfe44a8c24c3103c5e4e517f2e8cf871900fa97c997d8c8276`,
`tone.wav` `6daf7385f32a01f69ebeb62f422f8c1143f7ac4b72a10999ac86d7573d454766`,
`big.bin` `d71fbf4425b511c041908b8f44c408d968ded03fcdc72a41f6cb9cc9e9a186e0`.
All fixtures marked as equal to the input gave these four.

For real samples the value is the SHA-256 of the sorted list of entry hashes,
one per line: `game-archives hash FILE | grep -oE '[0-9a-f]{64}$' | sort | shasum -a 256`.
The other reader's list gave the same value, except where the row says otherwise.

| Sample | Entries | Digest | Compared with |
| --- | --- | --- | --- |
| LibreQuake `pak0.pak` | 353 | `42bcff7480bf33ad52c5151f6134cc0ab72801469558b00d8dd08eb48d7140cc` | vgio |
| LibreQuake `gfx.wad` | 149 | `1e6f696baed95512532f3abff9c7de8a11dca1cac807debb7ba128372dc4cf9b` | vgio |
| `devilutionx.mpq` | 143 | `6d0661f42314fb89dff0226ecee1573ff301c3cb482851e75bc21daa28beb819` | StormLib |
| Replay 1.0.0 | 10 | `857c5d7809e07ab970772786e880380241d15ebf67263d051586eb8bced11d5f` | StormLib |
| Replay 3.16 | 17 | `4197a8335204b3b11cec038625c0958f6d26b753f64b9c55de060236d08eabc3` | StormLib |
| Unity 2019.4, 2021.3, 2023.1 assetbundle | 3 each | `334d0b569994…`, `f4e376e7f0bd…`, `9af3f4a48c11…` | UnityPy |
| Unity 2019.4, 2021.3, 2023.1 scenes | 4 each | `d04c9b67e29e…`, `3e0d40e0885e…`, `5559c4a4170b…` | UnityPy |
| Unity 6000.7.0b1 `managedreferences.bundle` | 1 | `7164844b05ac…` | UnityPy |
| Unity 2021.3.20f1 `data.unity3d` (LZ4) | 5 | `4ec003d68eeedaaa6ae06cb53e11800a6f9d250f91cdc7d81f0d70a7e97363a4` | UnityPy |
| Unity 2017.4.28f1 `alienprefab` | 2 | `7f26ea9207e69c1c4b21f62ac0031c272431ef28d5a2b69b371f920563bffa25` | UnityPy, and the loose file Unity publishes |
| Unity 7000.0.0b2 scenes, LZ4 and LZMA | 4 | `40394c3b41038d757d173c859d7f2b43dbf09f012a470eb98c84e50932e23d88` | each other |
| `data.unity3d` in `HelloWorld.data` | 5 | `1a470f02a3b1c01b8d265173dfd00c7c79f7d1808d6f2bbd2fec057298a786c7` | UnityPy |
| ValvePak `test_dir`, `test_single` | 3 | `c5dd355f99ff597029f2bfc3b7cc1c6d8fc2dfd855f5639a4ece6acde0364d41` | vpk 1.4.0 |
| ValvePak `broken_dir` | 6 | `20b3187ce4f74bb8a97183d29a0310b4dbc0228d48d9a5146cc00b965cce7df5` | Same bytes; vpk 1.4.0 shows `test. ` for `test` |

The readers of ArcForge were checked in the same way when they were written. `afc extract`
gave the same files, byte for byte, as the other reader:

| Sample | SHA-256 of the file | Entries | Compared with |
| --- | --- | --- | --- |
| Godot 4.7.1 export `2d_dodge_the_creeps`, `index.pck` of [godot-demo-projects](https://github.com/godotengine/godot-demo-projects) `gh-pages` at `b1fe8088` | `989666e8c4619bc4022903cfb58fd29d88b881a136452952a3df06b8cf99ad70` | 48 | GodotPckTool 2.3 |
| The same for `2d_pong` | `e10e410d98a4214e588821c836d49f99dd882087e06484410cce643020c3aee9` | 22 | GodotPckTool 2.3 |
| The same for `gui_regex` | `ed8da6d6895c7281ffc682f0f9cc89dc6bcca30f3236b941d03aaaebc8b77821` | 10 | GodotPckTool 2.3 |
| `game/data.rpa` of the free first act of Katawa Shoujo, [version 5 for Linux](https://cdn.fhs.sh/ks/bin/a1v5/) (2011) | `da702142ccdc9d3f704d854fcffb81d1980c5327adb56a8ca65bc96bdc344800` | 597 | the index as CPython's `pickle` reads it without any callable names |
| `Game.rgss2a`, exported by RPG Maker VX, in [rgssad-rs](https://github.com/nathaniel-daniel/rgssad-rs) `test_data` at `2c0163f4` | `ef1449a96aaea94d1082486aadfd68c3e2692a4a0b4dd8578c3940483263b7cc` | 16 | the files of the project that was exported |
| `Game.rgss3a`, exported by RPG Maker VX Ace, from the same place | `5aa6375ea59262ad4667d6c3267ec815e24d1d1394ab8339c80b46429c02561d` | 16 | the files of the project that was exported |
| `devilutionx.mpq` release 5 of [devilutionx-assets](https://github.com/diasurgical/devilutionx-assets/releases) | `190701ca282fef8fa8b3f165322760813d6b199462bb4e2587a20068c08accd3` | 143 | StormLib `d60b7e6` |
| `1.0.0.16117/1.SC2Replay`, 2010, in [sc2reader](https://github.com/ggtracker/sc2reader) `test_replays` at `382b1935` | `da41516d285acb2ddb9d07b039e64499c50ffdb5312babd35fb17de802b8b4c4` | 10 | StormLib `d60b7e6` |
| `3.16/AbyssalReef.SC2Replay`, 2016, from the same place | `9eacb378e6d976429f58120be845aa64e671fe51c4ad81be4d1180caaba66558` | 17 | StormLib `d60b7e6` |
| The bundles of [UnityDataTools](https://github.com/Unity-Technologies/UnityDataTools) `1eb37f9a` that the [README](../../research/game-archives/README.md) lists, except version 9: ten files | in the README | 31 | UnityPy 1.25.4 |
| `LeadingEdgeBuilds/AssetBundlesLz4/scenes` and `LeadingEdgeBuilds/AssetBundles/scenes`, version 9, from the same place | in the README | 4 each | each other |
| `WebBundles/HelloWorld.data` from the same place | in the README | 6 | UnityPy 1.25.4 |

**Not run:** any of this on Windows or on arm64 Linux; the Windows DLLs;
HLLib's GCF and XZP readers (no sample); archives over 4 GiB; a commercial game's
archives; every row above that says so.

## Follow-up work

Every production slice is native Rust in `crates/core` and read only. None needs a
helper program, a system library or unsafe code, so each covers all six targets
(macOS, Windows, Linux on x86_64 and arm64) with the same tests in CI. Each moves its
fixtures to the core's tests and adds a truncated, an overflowing and an unsafe-name
case. "Check" is the independent reader and the real sample to run once and record.

| Slice | What the user gets, exact scope | Fixtures | Check |
| --- | --- | --- | --- |
| 1. VPK | Browse and extract Source and Source 2 packages: versions 1 and 2, preload, numbered files through the resolver, CRC-32, MD5 rows | `v1_dir`, `v2_dir`, `single`, `lonely_dir` | vpk 1.4.0, HLLib; ValvePak's `test_dir.vpk` |
| 2. Quake PAK, WAD2, WAD3 | Raw files and lumps, with the lump type in the name | `quake.pak`, `quake.wad`, `goldsrc.wad`, `bad-pak-size.pak` | vgio; LibreQuake |
| 3. BSP and VBSP | A map's lumps, and its embedded ZIP opened in place. BSP 29 and 30, VBSP, then LZMA lumps and L4D2's lump order | `goldsrc.bsp`, `source.bsp`; new ones for LZMA and L4D2 | HLLib, vbsp; a LibreQuake map |
| 4. FreeSpace VP | Version 2. Compressed VP is refused by name | `sample.vp`, `bad-vp-offset.vp` | vp `8712319`; a free FreeSpace Open mod |
| 5. MPQ, classic tables | Versions 1 to 4, StarCraft II replays, 512-byte prefixes, unnamed entries, languages; zlib, bzip2, sparse, and PKWARE by `pklib`, `implode` or our own decoder. Done: [Game engine archives](../game-engines.md#mpq) | all `*.mpq` here; a generated 512-byte prefix | StormLib; `devilutionx.mpq`, two replays |
| 6. MPQ, the rest | Huffman, ADPCM and LZMA ported from StormLib with its notice; HET/BET-only tables, sector checksums; patch files refused by name. Done: [Game engine archives](../game-engines.md#mpq) | `v1-huffman.mpq`, `v1-sound.mpq`, `v4-lzma.mpq`, `v4-later.mpq`, `v1-checksums.mpq`, `v2-checksums.mpq` | StormLib |
| 7. Godot PCK | Versions 1 to 4, alone and in a program. Encrypted, sparse and patch entries say what they are. Done: [Game engine archives](../game-engines.md#godot-pck) | all `godot*.pck`; a generated embedded one | Godot itself; one official demo export |
| 8. Ren'Py RPA | 1.0, 2.0 and 3.0 with the fixed pickle subset; other versions refused by name. Done: [Game engine archives](../game-engines.md#renpy) | `v1.rpi`, `v2.rpa`, `v3.rpa`, `official.rpa`, `rpatool.rpa`, `bad-rpa-*` | Ren'Py 8.3.4; a free visual novel |
| 9. RPG Maker | RGSSAD 1 and 3, Shift JIS names from the filename profile. Done: [Game engine archives](../game-engines.md#rpg-maker) | `xp.rgssad`, `ace.rgss3a`; one with Japanese names | rpgmad-lib; a free game |
| 10. Unity bundles | UnityFS 6 to 9, UnityRaw and UnityWeb 1 to 3, `UnityWebData1.0`. Raw files only. Done: [Game engine archives](../game-engines.md#unity) | all `unityfs-*`, `old.*`, `bad-unityfs-lz4` | UnityPy; UnityDataTools' files |
| 11. Egosoft | X2/X3 and X4 catalogs, masked PCK, PBD, PBB | `x3.cat`, `x4.cat`, `masked.pck` | x3wcx's tests, x4pack; a free mod |
| 12. Relic, old | Homeworld `RBF1.23` with LZSS, and SGA 2 | `homeworld.big`, `homeworld-lzss.big`, `homeworld2.big` | python-naabal, relic-tool-sga-v2; a free mod |
| 13. Zanzarah PAK | The one known layout, with unpackrat's trimming rule | `zanzarah.pak` | zzio and its test archives. No free sample of the game is known |
| 14. Evidence: GCF, NCF, XZP | Nothing yet: `unsupported`. Find a permissive description or a legal sample | none | HLLib as a black box only, it is LGPL |
| 15. Evidence: SGA 3 to 11, Homeworld Remastered | Nothing yet. Then native, or sga 0.2.0 as the source for a port. Not as a dependency: it returns encrypted data as if it were plain, and it pulls in a texture encoder with prebuilt objects, which is a risk for six targets | files that Relic's own tools wrote for a free mod | sga 0.2.0, HLLib for 4 and 5 |
| 16. Decision: keys outside the file | Does ArcForge take a key from the user for Godot, Unity China and WolfRPG? May it recover keys of unnamed MPQ files? WolfRPG has no reader slice before this | `godot4.6-encrypted.pck`, `v1-crypt-nolist.mpq` | Godot, StormLib |
| 17. Unity serialized files | List the objects of `.assets` and `CAB-*` with `.resS` through the resolver. Raw object bytes only | the smallest UnityDataTools files, if their license allows it, or generated | UnityPy |
| 18. Asset conversion | One issue for each decoder, after its reader: WAD and BSP textures to PNG, Godot `.ctex` and `.sample`, Unity textures, sounds and meshes. The interface labels the result as converted | one for each pixel or sample format | pixel or sample comparison with the engine's own export |
