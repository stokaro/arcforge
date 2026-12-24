# InstallShield, Install4j and older installers

Research for [#105](https://github.com/stokaro/arcforge/issues/105),
2026-12-18. Programs, fixtures and sample addresses:
[research/installers](../../research/installers/README.md). Nothing here is
product support. Every format below stays `planned` or `unsupported` in
[format support](../formats.md) until its own issue ships with tests.

## Decision

**Build first, read only, in native Rust, in this order:**

1. InstallShield cabinets, `data1.hdr` with `data1.cab` and more volumes.
   One reader covers the sets from before version 5 to the current layout.
2. InstallShield Setup programs (five layouts) and the InstallShield 3 `.Z`
   archive. Most Setup programs hold an MSI, a Microsoft cabinet, an `ISc(` set
   or a `.Z`, which then opens as a nested archive.
3. Install4j media for Windows and Unix. ZIP and LZMA are already here.
4. Wise installers with a payload in ZIP form.
5. CreateInstall 8 (the Gentee launcher and a GEA 2 archive).

**Later:** Setup Factory 8 to 10 (it works on one installer, and one is not
enough), Installer VISE for Mac, and the other Wise form.

**Not now, and not impossible:** Setup Factory 3.1 to 7, Windows VISE, the
CreateInstall archive of 2003, PPMd and passwords in GEA, and InstallShield 3
archives in several volumes. Each lacks a legal sample or a description. The
next experiment is below.

None of the five needs a Windows-only worker. This subset does not finish the
epic rows for installers.

## Every family and variant

Status words: `prototype works`, `candidate not run`, `no fixture`,
`infeasible`. Commits of the candidates are in [Candidates](#candidates).

| Family and variant | Identified by | Candidate | Fixture and result | Status | Next step |
| --- | --- | --- | --- | --- | --- |
| **InstallShield cabinet**, before 5, one `data1.cab` | `ISc(` at 0, version word 0x01000004, file table in the cabinet | own reader; twogood/unshield (MIT) | unshield's four test sets: 610 files, contents equal to unshield's MD5 lists | prototype works | slice 1 |
| InstallShield cabinet 5 | the same, word 0x01005000, table in `data1.hdr` | own reader; unshield; unshield-rs (MIT) | Apache 1.3.9, 1.3.12, 1.3.14: 1707 files, MD5 in the records holds, same contents as both candidates; `is-cab/v5` | prototype works | slice 1 |
| InstallShield cabinet 7 | the same, word 0x01007000 | the same | Holodeck 2.8.0: 958 files in two volumes, same contents as both candidates; `is-cab/v7` | prototype works | slice 1 |
| InstallShield cabinet 6, 8 to 16 | the same, other version words | the same | none found; the record layout is the one of 7 in both candidates | no fixture | one sample for each before its version is called verified |
| InstallShield cabinet 17 and later, names in UTF-16 | the same | the same | `is-cab/v17`, synthetic; both candidates read it | prototype works (synthetic only) | one real set |
| **InstallShield 3 `.Z`**, one volume | `13 5D 65 8C 3A 01 02 00` at 0 | own reader with `explode` 0.1.2 (MIT); agrif/unshield (MIT); exav (MIT) | six small archives and three from Apache 1.3.6 (524 files); exav agrees on the six of them it was given and can read | prototype works | slice 2 |
| InstallShield 3 `.Z`, several volumes | the same; one file per disk | putara/isdecomp (WTFPL) | none | no fixture | find a multi-disk set; until then refuse it by name |
| **InstallShield program**, coded list | u32 length, coded name, u32, u32 size, data; a zero ends a group | own reader | Apache 1.3.6: 11 members, the list ends exactly at the end of the file; names unread | prototype works | slice 2; the name code is open |
| PackageForTheWeb | u32 length, coded settings, a Microsoft cabinet that ends the payload | own reader | Apache 1.3.9, 1.3.12, 1.3.14 | prototype works | slice 2 |
| `InstallShield` stream | `InstallShield\0` after the last section | own reader; lifenjoiner/ISx (MIT, Windows source) | `InstallShield.exe`, synthetic | prototype works (synthetic only) | one real sample |
| `ISSetupStream` | `ISSetupStream\0` after the last section | own reader; exav; XArchive (MIT, not run) | six GitHub projects: 30 members, same contents as exav | prototype works | slice 2 |
| Plain list of files | name, path, version and decimal size as text | own reader | Apache 1.3.22 and 1.3.26, Holodeck | prototype works | slice 2 |
| **Install4j**, Windows `.exe` | table `0xE8E413D5`, 1, CRC-32 and length after the last section | own reader | versions 7, 10 and 13: CRC-32 of the payload and of each member | prototype works | slice 3 |
| Install4j, Unix `.sh` | two lengths that the script states | own reader | versions 7, 10 and 13 | prototype works | slice 3 |
| Install4j, macOS installer | `Contents/Resources/app/*.dat` in a DMG | own reader; 7-Zip 26.02 | Cytoscape 3.10.5: plain ZIP files, 680 different files. A "single bundle" DMG (TripleA) holds the app itself and needs no reader. | prototype works | slice 3 |
| Install4j with a password or pack200 | not known | none | none | no fixture | refuse by name; look for a sample |
| **Wise**, ZIP form | overlay header behind a PE or NE program, ZIP entries at its end | own reader; REWise (GPL-3.0, black box) | Python 1.5.2, 2.0.1, 2.1.3, 2.2.3, 2.3.5: 8878 members, CRC-32, same bytes and paths as REWise | prototype works | slice 4 |
| Wise, raw Deflate form | the same header, no ZIP entries | REWise (GPL-3.0); XArchive (MIT, not run); Dumplings notes (MIT) | none with clear terms | no fixture | slice 7 starts with a sample |
| Wise with `.W02` volumes, with a DLL name in the header, Wise for Windows Installer | not checked | REWise documents `.W02` input | none | no fixture | after slice 7 |
| **Setup Factory** 8 to 10 | `E0 E0 E1 E1 … E7 E7` after the last section | own reader | Open mSupply 3.5.0: 178 members, 284965235 bytes, CRC-32; `setup-factory/v9.exe` | prototype works | slice 6 |
| Setup Factory 4, 5, 6, 7 | shorter magic, then u8 or u32 counts (Dumplings notes) | defactory (GPL-3.0); sfextract (origin not clear); XArchive (6) | none with clear terms | no fixture | slice 8 |
| Setup Factory 3.1 | `IRDATA.IRD`, `67 57 04 01`, beside a 16-bit program (Dumplings notes) | Dumplings (MIT label; names an LH5 variant as the codec) | none; only copies on sites of third parties | no fixture | slice 8, last |
| **CreateInstall** 8, GEA 2 | `Gentee Launcher\0` record that states its own offset | own reader; gentee/c-gentee (MIT) | CreateInstall 8.5.0, Light and Free: 2026 members, CRC-32 | prototype works | slice 5 |
| Gentee program with a GEA 2 archive | the same record | the same | no separate sample; the launcher is the same | no fixture | covered by slice 5 tests |
| CreateInstall with GEA 1 | `GEA\0`, version word 1 | c-gentee describes it | none | candidate not run | slice 5 reads it only with a sample |
| CreateInstall of 2003 | `GEA\0` with another header, no launcher record | none | `ci.zip`: three such headers seen, layout unknown | infeasible today | describe the header from two or more samples |
| GEA with PPMd or a password | method 2 in a block; a password index in a record | c-gentee | none | no fixture | refuse the member by name |
| **VISE** for Mac, Lite 3.6 | `SVCT` in the data fork, then `CVCT` at the offset it gives | jpt/unvise 0.5.2, timdoug/unvise, viseunpack (all MIT) | Hotfind 1.2.4 (PPC and 68K): the first two agree on every data fork; viseunpack refuses the catalog | prototype works (candidate) | slice 9 |
| VISE for Mac 3.x to 8.5 | the same, other catalog revisions | jpt/unvise; timdoug/unvise | 336 more public files are named in timdoug's list; not run | candidate not run | slice 9 |
| VISE for Windows, `.qdat` and multi-part | not checked | jpt/unvise says that it reads them | none | no fixture | slice 9, second part |
| VISE with a password, Active Install stubs | see the notes of timdoug/unvise | none | none | infeasible today | refuse by name |

Two names that look alike and are not:

- An InstallShield cabinet (`ISc(`) is not a Microsoft cabinet (`MSCF`). A Setup
  folder often holds both, for example `data1.cab` and `engine32.cab`.
- An InstallShield `.Z` is an archive with PKWARE DCL members. A Unix `.Z`
  starts with `1F 9D` and is one LZW stream.

## What can be recovered

| | Raw payload | Synthetic metadata | Cannot be recovered |
| --- | --- | --- | --- |
| InstallShield | files, folders, MD5, file groups | a listing of components and groups from the header | the Setup script as written: `setup.inx` and `setup.ins` are compiled. Where a file group goes is decided by that program. |
| Install4j | files with modes and dates from the ZIPs | `i4jparams.conf` (XML) and `stats.properties` as they are | the `.install4j` project. Conditions may call Java code in `user.jar`. |
| Wise | files, and paths such as `%MAINDIR%\README.txt` | a file list made from the records | the `.wse` source. The script is compiled, and variables get values at run time. |
| Setup Factory | files, and folders such as `%AppFolder%` | the file table of `irsetup.dat` | the project file, and the Lua actions' comments and layout |
| CreateInstall | files and folder names | group numbers | the project. The setup logic is Gentee bytecode in the `.gentee` section. |
| VISE | both forks, type and creator codes | the catalog | the action list as the author wrote it |

A product reader must not show a generated listing as a file of the installer,
and must not resolve a variable: `%SYS32%` becomes a folder named `SYS32`. When
one path has two files, the installer picks one at run time (Python 2.2.3 has
two `msvcrt.dll`), so both stay and one gets a suffix.

## Candidates

| Candidate | Version or commit | License in the repository | Origin of its codecs |
| --- | --- | --- | --- |
| twogood/unshield | 6f14d7a7a8273ba0fffb21bfd4d0c3736c4eb9ce (1.6.2) | MIT, C | zlib. Its README names i5comp and i6comp as references. |
| H0ttDogg/unshield-rs | 93dce42a45ee3b90656017382bf6a892b4d117aa | MIT, Rust | port of unshield |
| sylvinus/exav (exav-unpack 0.0.3) | 66d44c17306cc1da66a9c292e6fdc94d17baca0a | MIT, Rust | `.Z` after agrif, DCL after `explode`, ISSetupStream after ISx. No copyleft source named. |
| agrif/unshield; its codec `explode` | 118bc362b576f68ac4fad59237585aa8cc541bc9 (0.2.0); 0.1.2 | MIT, Rust | "based on blast.c by Mark Adler" (zlib license, notice needed) |
| lifenjoiner/ISx | 3c4177ddd0519244490ff8e78d380110c8dacdc8 | MIT, C | Windows API calls. It did not compile on Linux. |
| gentee/c-gentee | f231d698ef7ed54406888619427db7432dccec0e | MIT (`license.txt`), C | LZGE is Gentee's own. Its PPMd is by Dmitry Shkarin: check the terms before any port. |
| horsicq/XArchive | ea1a5d856976f7f022ddb8b4a341a695089535d2 | MIT, C++ with Qt | readers for every family except a VISE container. Not run: it needs a Qt build. One comment says that its LZGE decoder was reversed from a binary. |
| SpecterShell/Dumplings | f93e15815ddd926391c894e9a4e564ef322459d7 | MIT, PowerShell | Good format notes. Its Wise code names SabreTools as a source, its Setup Factory code names sfextract, SFUnpacker and defactory. Use the notes as facts. Do not port that code. |
| REWise | ce85fdd8204ebdfb03e269bac64128f39085b900 (0.4.0) | GPL-3.0, C | comparison only |
| SabreTools.Serialization, WiseUnpacker | bcf32c33, caa3136c | MIT label | The Wise part is "a C# port of" REWise. The label does not settle it, so ArcForge cannot take it. |
| CybercentreCanada/sfextract | 21f5c559 | MIT label | "based on SFUnpacker", which has no license. The same problem. It does not know the sample here. |
| CYBERDEV/defactory | 4f0c288bbace3336cc233d8b80b441fd720d52ac | GPL-3.0, C | Setup Factory 4 to 7. Not run. |
| jpt/unvise | 2583160ca3d3f022735370974a0094ddba42c5ee (0.5.2) | MIT, Rust | no foreign origin stated |
| timdoug/unvise | 01b08a1455792fc6268127ad9f67f9bb5130d8da | MIT, C | own inflater; best description, `FORMAT.md` |
| bwrsandman/viseunpack | b2536438241618bc712317377b371ffd8544f9e0 | MIT, Rust | It says it reimplements "the installer's Info-ZIP derived inflater". Ask before any port. |
| lazyhamster/Observer | ddbe6b6d13a51c09d14c565e110b3e6b8b06a69a | LGPL-3.0, Windows DLLs | Modules for InstallShield, Install4j, Wise, Setup Factory, Gentee and VISE. A Windows-only worker. Source not read. #114 owns the host. |
| 1577/isx; pawstas80/Unpacker | 25afc9560f1c9d673c86565917a61dab7a7e4ea2; 79c42deb2fe5edfca4ce5f008ad5966d46ff6621 | MIT, Python; Apache-2.0, C# | not run |

Observer and ISx run on Windows only. They are not a backend for macOS or
Linux. Slices 1 to 9 are the portable replacement for each of their modules.
newtua-core 0.3.0 (LGPL-3.0-or-later) was not run: its format list has NSIS and
no family of this issue.

## InstallShield cabinets

Little-endian. Offsets in the file's own tables, no search.

- Common header, 20 bytes: `ISc(`, version, volume flags, descriptor offset,
  descriptor size. A size of 0 marks a data volume. Opening `data2.cab` must
  lead to `data1.hdr`.
- Version rule from unshield: top byte 1 gives `(v >> 12) & 15`; 2 or 4 gives
  `(v & 0xFFFF) / 100`. The oldest word, 0x01000004, gives 0.
- Descriptor: +0x0C file table, +0x14 and +0x18 its size, +0x1C number of
  directories, +0x28 number of files, +0x2C records (6 and later), +0x3E 71
  file group offsets, +0x15A 71 component offsets.
- Record up to 5, found through an offset list: name, directory, u16 flags,
  unpacked, packed, offset at +38, MD5 at +42 (none in the oldest sets).
- Record from 6 on, 0x57 bytes: u16 flags, three u64 sizes, MD5 at +26, name at
  +58, directory at +62, previous link at +76, link flags at +84, volume at +85.
- Flags: 1 split, 2 obfuscated, 4 compressed, 8 invalid. The obfuscation has no
  key: `(b ^ 0xD5)` rotated right by 2, minus `position % 0x47`.
- A file that links to an earlier one has no data of its own. Follow links
  strictly downward, which also ends a loop.
- Data: u16 length and raw Deflate, repeated. Some of the oldest sets have no
  lengths. Their chunks end with an empty block, so they form one stream. The
  version word does **not** tell the two apart (two of unshield's sets have the
  same word and differ). The lengths do: they must fill the packed size exactly.
- Split files: up to 5 nothing flags them. The last file of a volume goes on in
  the next one when the volume header gives it fewer bytes than the record.
- Loose files: one old set (Wireplay) has an empty `data1.cab`, and the packed
  bytes lie beside it under the file's name. That file has the **unpacked**
  length: the packed bytes are padded, or cut inside the last empty block.
- Names: one byte per character with no code page stated; UTF-16 from 17.

Sidecars go through the shared `SidecarResolver`: `data1.hdr`, `dataN.cab` in
the same folder, ASCII case ignored, plus loose files by name. A missing volume
is named, and files that lie whole in other volumes stay readable.

Hostile input: unshield's own test file for CVE-2015-1386 has a record with
many `../`. The prototype stops at its MD5 and writes nothing. unshield at 6f14d7a7
crashed (exit 139) on a header whose descriptor was too short for its group
lists, so do not run the C library inside ArcForge's process.

## InstallShield 3 `.Z`

- u16 files at 12, u32 archive size at 18, u32 unpacked total at 22, u32 table
  offset at 41, u16 directories at 49. Data starts at 255.
- Directory: u16 files, u16 record length, u16 name length, name.
- File: u16 directory at +1, u32 unpacked +3, packed +7, offset +11, DOS date and
  time +15, attributes +19, u16 record length +23, u32 flags +25, name at +29.
- Flag 0x10 means stored. agrif's reader and exav do not know it: exav refuses
  `stored.Z`.
- The codec is PKWARE DCL "implode" with a 4 KiB window. There is **no
  checksum**. Test can only check sizes, and the product has to say so.

## InstallShield programs

The payload runs from the end of the last section to the certificate table. All
five layouts are walked from its start and must end exactly at its end.

- `InstallShield\0` and `ISSetupStream\0`: 46-byte header with a u16 count and a
  u32 type; records of 312 bytes, or of 24 (type 4: 48) bytes and a UTF-16 name.
  Flag 2 or 4 marks coded bytes: swap the nibbles, XOR with the name, which is
  itself XORed with `13 35 86 07`, and complement. With 4 the key starts again
  every 1024 bytes. This is not encryption. The data may then be zlib.
- Plain list and coded list have no count and no checksum. A file that is cut
  exactly between two members looks complete. This is the format's limit.
- PackageForTheWeb: the settings before the cabinet stay unread. The cabinet is
  a normal Microsoft cabinet (`cabextract -t` passes).
- The names in the coded list share a long prefix, so they look like paths under
  one fixed key. Until it is known, the members are `member-1`, `member-2`.

## Install4j

- Windows, after the last section, little-endian: `0xE8E413D5`, 1, CRC-32, u64
  length of everything that the CRC covers. Then numbered byte strings, numbered
  UTF-16 strings, a zero, and one file (u64 size, bytes XOR 0x88) for each name in
  string 2003. Then the data list. Up to 348 zero bytes follow the payload.
- Data list, **big-endian**: `0xE8E413D5`, count, then all rows (u16 name length,
  name, u64 size), then all files in that order.
- Unix: the script states `-Dexe4j.totalDataLength=N`, the bytes after the
  script, and `tail -c M`, the runtime `.tar.gz` at the end. Both must agree: the
  byte before the list is a newline, and the list ends where the runtime starts.
  Read the two numbers as text. Never run the script.
- A data file is a ZIP, or an LZMA-alone stream around a ZIP. The second needs a
  private unpacked copy before the ZIP can be listed, with progress and Cancel.
- Names such as `234.235.644.645.dat` are component numbers. Folders are written
  as `bin\/`.
- `stats.properties` lists the same files with sizes. Show it as a file, and do
  not use it as the index. The string table holds a license key: do not show it.
- A moved copy of the magic number is refused (a test covers it): the reader
  goes by the program's section table, the CRC range and the list.

## Wise

- The overlay starts at the end of the last section. In a 16-bit (NE) program
  it starts inside the last 16-byte unit, so up to 15 positions before the
  computed end have to be tried against the full header check.
- Header: u8 length of a DLL name (0 in all samples), script size at +25, then
  seven or more sizes, the last of which is the length of the whole file. Later
  versions add a bitmap, a marker and texts. Some slots hold garbage, so a slot
  counts only when a ZIP entry of exactly that length is at the cursor.
- After the header's members comes the base for the script's records: start and
  end relative to it, DOS date and time, size, 20 zero bytes and a CRC, then the
  path. The 2.0.1 script has no zero bytes and no CRC.
- The join needs start, end, date, time and size to agree with a ZIP entry. Do
  not join on the script's CRC: in Python 2.3.5 it differs from the ZIP's CRC for
  nearly every file, whose ZIP CRC is right.
- 10 to 15 members of each installer have no path: the installer's own files.

## Setup Factory 8 to 10

- 16-byte magic, 10 bytes, u64 size, `irsetup.exe` with its first 2000 bytes XOR
  7, an optional second program (Lua) with a u64 size, u32 count of support
  files: name in 264 bytes, u64 size, CRC-32, u32, data.
- `irsetup.dat` holds the table of installed files as MFC objects of the class
  `CSetupFileData`: path, name, source folder, dates, target folder, policy
  fields, u64 packed size, CRC-32, a stored flag. The files follow in order.
- Codecs by first byte: LZMA2 (dictionary byte and u64 size), 0x5D LZMA-alone, 0
  or 1 PKWARE DCL.
- The policy fields have no length, so the prototype looks for the next object's
  class reference. Two checks make the result safe: the packed sizes fill the
  payload, and every CRC-32 holds. The product needs the real field layout
  first. That needs installers from 8, 9 and 10.

## CreateInstall and Gentee

- The record `Gentee Launcher\0` gives the program's size, the whole length, the
  number of appended parts with u64 sizes, and its own offset at +45, which tells
  it from a stray copy. The last part is the archive.
- GEA header, 73 bytes: version word 1 (32-bit sizes) or 2 (64-bit sizes),
  flags, volumes, table size, block and solid sizes in units of 256 KiB. The end
  of the data is stored first ("moved") and has to be put back in order.
- A record leaves out fields that did not change. CRC-32 is stored inverted.
- Members are solid: read them in order, and decode once for a whole selection.
- LZGE is LZ77 with Huffman codes that change every 10000 symbols. The port is
  about 250 lines. It gives back 5050 and 199000 bytes that Gentee's own encoder
  packed. That encoder assumes 32-bit pointers and reads one byte before its
  input, so port the decoder and do not link the C code.

## VISE

From timdoug's `FORMAT.md` and the two runs; big-endian. The data fork starts
with `SVCT`; the catalog at the offset at 0x24 holds `CVCT`, `DVCT`, `FVCT` and
`PACK` records, whose sizes depend on a revision. Members are Deflate read in
16-bit words, after a byte substitution. timdoug's reader takes the decoder's
setup from the resource fork and needs both forks; jpt's holds the table and
read the data fork here. Input comes as BinHex or MacBinary; the envelope
readers of #113 cover that.

## What was run

Prototype: `cargo +1.100.1 test` passes on macOS arm64 (nine tests, with
overflow checks) and, with rustc 1.102.0-nightly, on Linux x86_64 in a
container. Windows was not run. The tests cut each single-file fixture at every
length, change every byte, and change every byte of each `data1.hdr`. No run
panics or passes the output limit. They found an underflow in the prototype's
Install4j script check, now fixed. Other tests cover a missing volume, a changed
payload byte, `..\` in a name, the limit, and Cancel before a run and inside a
member.

Each line is `arcforge-installers-eval FORMAT FILE`, exit code 0; the hash is
SHA-256 of the listing after `LC_ALL=C sort`. The README has the other samples.

| Format and file | Members | Bytes | Listing |
| --- | --- | --- | --- |
| `is-z` medium.Z, stored.Z (equal) | 3 | 23629 | 574528e919ca2a5ca9fc93128a83e5fa21fcb90dfbf2736cbfb4aa1eeecfdde7 |
| `is-cab` Holodeck | 958 | 56119275 | 1c03ea8c5ba677908d2135b39b9ee9e963b9287d3fbb5b0f8177041323f21162 |
| `is-exe` Apache 1.3.6 | 11 | 3008620 | 88f548e29a8544350386efcb11bcbb9d433a51587f7162aea5a4e7aa862819e9 |
| `install4j` TripleA 2026, `.exe` | 26 | 96673088 | bdfd22a164cb3b8e4907f3513fed7e21c0f3a39b3a25a3ead99a6470b4d8d949 |
| `install4j` Cytoscape, `.sh` | 691 | 262846202 | f78e27941ee64f0f2d0cb874d33d7c384ab062e3c225302965c3a2612159d8b3 |
| `wise` Python-2.2.3.exe | 2286 | 23745931 | 685b413cf0762abd7f43cea05f3eacde0db7d28b8cc04599f3f222345d6968a5 |
| `setup-factory` Open mSupply | 178 | 284965235 | 1587782ffcac502f8aad860f58793cb20b9786f9872705f0372b199405cd37c6 |
| `createinstall` ci-setup.exe | 674 | 10518324 | 5950c54a02db55d773c99851912a81b83126407fc2048249428bdb1266ebdac6 |

Comparisons, by SHA-256 of the contents (MD5 for unshield's lists):

- `unshield -d OUT x data1.hdr` and `unshield-rs -d OUT x data1.hdr`: no
  difference for the four sets of version 5 and 7, or the three synthetic ones.
- `exav-unpack -o -qq FILE -d OUT`: no difference for six ISSetupStream
  programs and six compressed `.Z`. It reads neither the split and old `ISc(`
  sets nor, as installers, the other families.
- `rewise -r OUT FILE` and `-x OUT FILE`: the same contents for 8878 listed
  members and the same paths. Of two files with one path REWise keeps the last.
  It also writes the dialog bitmap; the prototype does not.
- 7-Zip 26.02 on the `.dat` files of the macOS Cytoscape installer: 680
  different files, 666 of them also in the Unix installer.
- `unvise --forks rsrc FORK OUT` and timdoug's `unvise -a -x OUT FILE.hqx`: seven
  files for each Hotfind installer, the same data forks. SHA-256 of
  `HotFind 1.2.4 (PPC)`:
  `59eb0dccc0aa25b0128be4bddda47558a8ea05b0d472beda9d268d483af6ccc6`. jpt's
  reader ends with exit code 1 on a cut file and on a changed byte.

Setup Factory and CreateInstall have no second reader here. Their evidence is
the CRC-32 of every member. A development build of `arcforge-cli list` shows the
PE programs tried (six) as a program's sections and resources, and refuses
Python-2.0.1.exe (16-bit) and TripleA's `.sh`.

**Not run:** XArchive, 1577/isx, Unpacker, defactory, Observer, ISx, Windows,
arm64 Linux, files over 4 GiB, and every row with `no fixture` or
`candidate not run`.

## Safety for every slice

- No reader starts a program, script, custom action or administrative install.
  No helper program is proposed. If one is added later, its failure is an error.
  It must never fall back to running the installer.
- Offsets, counts and sizes use checked arithmetic. The shared nesting, name and
  free-space rules apply. A run that the user started has no size or time limit.
  Background detection has fixed budgets, so it reads tables only. LZMA
  dictionaries, GEA windows and tables are capped before allocation.
- Detection is an exact structure, never a search. The program view stays the
  default until a payload's table is fully checked.

## Follow-up work

Every slice is read only (detect, list, preview, extract, test), native Rust,
for macOS, Windows and Linux on x86_64 and arm64, also without helper programs
in the Mac App Store build. Each needs: the byte-change and cut tests, a
dangerous name, an output limit, and Cancel inside one large file.

1. **Open an InstallShield cabinet set from any of its files.** Own reader after
   unshield (MIT notice), with the resolver for `data1.hdr`, volumes and loose
   files. Fixtures `is-cab/`, plus generated sets for the old chunks and loose
   files. Replaces Observer's InstallShield module.
   Done: [InstallShield files](../installshield.md).
2. **Open InstallShield Setup programs and `.Z` archives.** Own readers, a
   PKWARE DCL decoder after `explode` and blast (both notices). Fixtures
   `is-exe/`, `is-z/`. Nested MSI, cabinet and `.Z` open in place. Replaces ISx.
   Done: [InstallShield files](../installshield.md). Names in the coded list stay
   in item 10.
3. **Open Install4j installers for Windows, Unix and macOS.** Own reader over the
   existing ZIP and LZMA code; a private copy for LZMA-wrapped data. Fixtures
   `install4j/`. Replaces Observer's Install4j module.
   Done: [Setup programs](../setup-programs.md#install4j). The LZMA data is
   decoded again for each read and needs no private copy.
4. **Open Wise installers with a ZIP payload, with installed paths.** Own reader
   and an NE size function. No code from REWise or SabreTools. Fixture `wise/`
   and a generated NE file. Replaces Observer's Wise module for this form.
   Done: [Setup programs](../setup-programs.md#wise).
5. **Open CreateInstall 8 setups.** Own reader with the LZGE port (MIT notice).
   PPMd and password members are named and refused. Fixture `createinstall/`.
   Replaces Observer's Gentee module.
   Done: [Setup programs](../setup-programs.md#createinstall).
6. **Open Setup Factory 8 to 10 installers.** First step: installers of 8, 9 and
   10, and the field layout of `CSetupFileData` from them. Own reader. Fixture
   `setup-factory/`. Replaces part of Observer's Setup Factory module.
7. **Decide on the raw Deflate form of Wise.** Experiment: find one legal
   installer, describe it from the file, compare with REWise as a black box.
   Build XArchive in a container and compare it too.
8. **Decide on Setup Factory 3.1 to 7.** Experiment: one legal sample for each
   generation, own description, defactory as a black box for 4 to 7. For 3.1, try
   the LH5 decoder of the LHA slice in #113 on its Crusher streams.
9. **Open Installer VISE archives for Mac, then Windows.** Port of jpt/unvise
   after the owner accepts it, with both forks from the envelope readers of #113.
   First step: run it and timdoug's program over the public files in timdoug's
   `SHA256SUMS`. For Windows, find a sample. Replaces Observer's VISE module.
10. **Name what cannot be read yet.** GEA 1, the CreateInstall archive of 2003,
    GEA passwords and PPMd, multi-volume `.Z`, names in the coded list, VISE
    passwords. A sample or a description reopens an item.

Rows of the epic (#6): "InstallShield CAB/HDR/old .Z/EXE wrappers" is slices 1,
2 and 10. "Wise/Setup Factory/CreateInstall/Gentee/VISE" is slices 4 to 10.
"Install4j" is slice 3. "User helper formats/Windows WCX/Observer
compatibility" stays with #114. No row can be closed by this research.
