# Old archives and classic Mac files

Research for [#113](https://github.com/stokaro/arcforge/issues/113),
2026-12-18. Programs and fixtures: [research/legacy-archives](../../research/legacy-archives/README.md).
This report describes the prototypes on that date. Check
[format support](../formats.md) for the current subset. The
[in-process LHA reader](../lha.md) now covers slice 5, but for `-lh2-`,
`-lh3-` and self-extracting programs.

## Decision

**Build first, read only, in native Rust:**

1. The Mac envelopes: BinHex 4.0, MacBinary I to III, AppleSingle, and a
   standalone AppleDouble file. ArcForge's own parser, about 330 lines in the
   prototype. StuffIt and LHA files from a Mac need it too.
2. StuffIt and StuffIt 5, ported from unretro 0.3.0.
3. ARJ methods 0 to 4, ported from unretro 0.3.0.
4. CHM through chm-rs 0.3.0, which uses the `lzxd` version ArcForge already has.
5. LHA through delharc 0.8.0 in place of the bsdtar helper.
6. Classic ARC, with a reader of our own.

**Later:** passwords and volumes of these formats, HA, HXS and StuffIt X. ACE
is done.

**Not now, and not impossible:** UC2, old JAR `.j`, IMP, AIN, RK and LIMIT.
The existing decoders have terms or origins ArcForge cannot take, or no
decoder is published. Each has a next experiment below.

This subset is a start. It does not finish the epic row for old archives.

## Every family and variant

Status words: `prototype works` means the bytes matched another reader or the
generator's input. `candidate not run`, `no fixture` and `infeasible` are
literal; `infeasible` applies to the named route, not to the format.
Offsets are decimal from the start of the file.

| Family and variant | Identified by | Candidate (version, license) | Fixture and result | Status | Next step |
| --- | --- | --- | --- | --- | --- |
| LHA `-lh0-`, `-lh5-`, `-lh6-`, `-lh7-`, `-lhd-`, header levels 0 to 3 | `-l??-` at 2, header checksum | delharc 0.8.0, MIT OR Apache-2.0 plus lhasa's ISC notice. At the time of this study, bsdtar helper | 144 of lhasa's test files with only these methods equal lhasa | prototype works | Slice 5: done |
| LHA `-lh1-`, `-lh4-`, `-lhx-` | same | delharc (`lhx` feature) | `lh1-64k.lzh`, `lh4.lzh`, `lhx.lzh` equal lhasa | prototype works | Slice 5: done |
| LHA `-lh2-`, `-lh3-` | same | none found: delharc and lhasa both refuse them | lhasa has `unlha32/lh2.lzh` and `lh3.lzh` (ISC), not committed | candidate not run | Slice 5: named and not read, and the fixtures are committed. Then describe the methods from those files |
| LArc `-lzs-`, `-lz4-`, `-lz5-` | same | delharc | `initial.lzs`, `lzs.lzs` equal lhasa | prototype works | Slice 5: done |
| PMarc `-pm0-`, `-pm1-`, `-pm2-` | same | delharc | `pm2.pma` and 8 more equal lhasa | prototype works | Slice 5: done |
| LHARK, which stores its own method as `-lh7-` | same as `-lh7-`; lhasa tells them apart | lhasa, ISC, as source for a port | `lhark-lh7.lzh`: delharc, unretro and bsdtar fail, lhasa reads it | candidate not run | Slice 5: done with a [port of lhasa](../reference/lhasa.md) |
| LHA from MacLHA | The member is a MacBinary file. Levels 1 and 2 also have the OS byte `m`; level 0 has none | delharc, then the envelope reader | `maclha.lzh` gives name and data fork | prototype works | Slice 5: done |
| LHA self-extracting | search the program for a header | delharc, given the offset | 13 programs in lhasa's tests; delharc alone does not find the header | candidate not run | Slice 7: done |
| ARJ methods 0 to 4 | `60 EA` at 0 and the header CRC-32 | unretro 0.3.0, MIT OR Apache-2.0 | `method1.arj` to `method4.arj`, plus method 0, equal the input, arj and 7-Zip | prototype works | Slice 3 |
| ARJ garbled (standard) | flag in the file header | unarc-rs 0.8.1 for comparison | `garbled.arj`: unretro refuses it by name; unarc-rs and arj read it with the password | prototype works | Passwords and volumes |
| ARJ GOST encryption | encryption version in the main header | none | arj 3.10.22 crashed while writing one | no fixture | Find a legal sample, then a reader for GOST 28147 |
| ARJ volumes `.a01` | volume flags | arj helper reads them | `volume.arj` with `volume.a01`: unretro refuses by name, arj joins them | candidate not run | Passwords and volumes: done, with sets of three volumes that arj wrote |
| ARJ chapters, comments, self-extracting | main header | none run | none | no fixture | Slice 3 shows comments; slice 7 opens self-extracting files; chapters stay listed |
| CHM | `ITSF`, 3 at 4 | chm-rs 0.3.0, Apache-2.0 OR LGPL-2.1-or-later | `pages.chm` equals the input, CHMLib and 7-Zip | prototype works | Slice 4 |
| HXS (Help 2) | `ITOLITLS` at 0 | own parser with `lzxd`; 7-Zip 25.01 lists it as supported | none found with a clear license | no fixture | Follow-up 8 |
| StuffIt 1.5 to 4.5 | one of the `SIT!` signatures and `rLau` at 10 | unretro 0.3.0, MIT OR Apache-2.0 | `classic.sit` (methods 0 and 13) equals unar, both forks | prototype works | Slice 2 |
| StuffIt methods 1, 2, 3, 14 | method byte | unretro has decoders | none here; its documents name 19 classic archives as evidence | candidate not run | Slice 2 needs fixtures |
| StuffIt methods 5, 6, 8 | method byte | deark (MIT-style) for 5 and 6; none for 8 | none | no fixture | Refuse by name in slice 2 |
| StuffIt 5 (versions 5 to 7) | `StuffIt (c)1997-` | unretro | `stuffit5.sit` (0 and 15) equals unar. `stuffit5-windows.sit` is refused: first entry at 100, the crate asks for 114. With that constant changed in a scratch copy it equals unar | prototype works | Slice 2 takes 100 |
| StuffIt passwords | flag on each fork | unar 1.10.8 helper, LGPL | 6.5.1 Mac and 7 Windows: unar's output equals the plain archive. 4.5 and 7 Mac: unar fails | candidate not run | Passwords and volumes |
| StuffIt segments, self-extracting `.sea` | resource fork, or search | none run | none here | no fixture | Follow-up 7: `.sea` done, whose data fork is the archive. Segments stay open |
| StuffIt X `.sitx` | `StuffIt!` or `StuffIt?` at 0 | none permissive; unar and newtua-core are LGPL | "Compatible" files from Windows 2009 and 2010: unar reads all. Default Windows files: one of three members fails (method 7). StuffIt 7 for Mac: unar and newtua-core both fail to open all 6. The 8 encrypted Windows files fail | infeasible with any known open reader for Mac files | Follow-up 9 |
| BinHex 4.0 `.hqx` | the line `(This file must be converted with BinHex` | ours | `binhex.hqx`, `binhex-no-rle.hqx` equal the input and unar | prototype works | Slice 1 |
| MacBinary I, II, III | no signature in I; CRC at 124 in II and III; `mBIN` at 102 in III | ours | four files equal the input and unar | prototype works | Slice 1 |
| AppleSingle | `00 05 16 00` | ours | `applesingle.as` equals the input and unar | prototype works | Slice 1 |
| AppleDouble, standalone | `00 05 16 07` | ours; the product's parser for `._name` members | `appledouble.ad` equals the input and unar | prototype works | Slice 1 |
| Resource fork as a file of its own | none | resource-fork 0.3.10 (MIT OR Apache-2.0) lists the resources | none | candidate not run | Keep as bytes; browsing resources is separate work |
| ACE 1 and 2 | `**ACE**` at 7, header CRC | port of acefile (BSD-2-Clause) or of unarc-rs's ACE module, derived from it | unarc-rs's `license1.ace`, `license2.ace` (its tests) equal the known text and unace 2.5 | prototype works | Follow-up 10, done |
| ACE volumes, passwords, self-extracting | flags; search the program | same | unace 2.5 read one 3-volume set | candidate not run | Follow-up 10, done |
| Classic ARC, methods 1 to 9 | `1A` and a method at 0. Short and common, so the first header must check out | own reader; deark's `arc` module (MIT-style) as source | `stored.arc`, `crunched.arc`, `squashed.arc` equal the input, arc 5.21q and nomarch, through unarc-rs. Its own `cpm.arc` (methods 3 and 4) gives the files stored beside it. Methods 1, 5, 6 and 7 have no fixture | prototype works | Slice 6 |
| PAK, ARC methods 10 and 11 | same | none: unarc-rs took its tables from PAK.EXE by disassembly | unarc-rs's fixtures equal the known text | infeasible from that source | Refuse by name; clean description first |
| ARC password | none: a wrong password only fails the CRC | own reader; XOR with the password in upper case | `garbled.arc` with `SECRET` equals the input | prototype works | Passwords and volumes |
| HA: CPY, ASC, HSC | `HA` and a count at 0. Weak: check the first header | clean-room reader. ha 0.999 is GPL-2.0 | unarc-rs's three fixtures equal the known text. No second reader was run | prototype works, provenance open | Follow-up 11 |
| UC2, UE2 | `UC2` `1A` at 0 | klauspost/uc2 and the original source are LGPL-3.0; unarc-rs's module derives from the original | unarc-rs's four fixtures equal the known text; UE2 refused by name | infeasible in MIT code from these sources; own reader only | Follow-up 12 |
| Old JAR `.j` (ARJ Software) | `1A 4A 61 72 1B 00` at 14, after a header CRC | unarc-rs's module states that it is a port of JAR32.EXE from its disassembly, with a dictionary copied out of the program | ten fixtures read; four contain the known text, the rest were not compared. `SAMPLE.J` of the official release gives one file | infeasible from that source | Follow-up 12 |
| IMP 1.x | `IMP` `0A` at 0 | the publisher's `unimp.c` 1.13: free to distribute unchanged, and for use in other programs only to list or extract IMP files | none | no fixture | Follow-up 12: clean-room reader |
| AIN | no published signature. A wiki gives `21` at 0 and a checksum of the first 22 bytes | none found | none | no fixture | Follow-up 12 |
| RK, WinRK, RKIVE `.rkv` | `RK` at the end of the file; at least five incompatible formats | none found | none | no fixture | Follow-up 12 |
| LIMIT `.lim` | unclear: file(1) says `LIM` `1A`, the File Formats wiki `4C 4D 1A` | none found | none | no fixture | Follow-up 12 |

Formats with the same or similar names, each separate:

| This one | Is not | Tell them apart |
| --- | --- | --- |
| Classic ARC, `1A` at 0 | FreeArc, `41 72 43 01` at 0, also `.arc` | Read the first bytes |
| Old JAR, `.j` | Java JAR, a ZIP | `PK` at 0 for Java |
| InstallShield `.Z`, `13 5D 65 8C` at 0 (#105) | Unix compress, `1F 9D` at 0 | Read the first bytes |
| BinHex, MacBinary, AppleSingle, AppleDouble | StuffIt and other codecs | The envelope holds one file and never compresses it. `classic.sit.hqx` is a BinHex file that contains `classic.sit`, byte for byte |

## Forks, names and metadata: the contract

This extends [macOS metadata](../apple-double.md) and follows what the
[HFS reader](../disk-images.md) already does.

- **Reading.** A file with a resource fork or Finder information is shown as
  its data fork, with a `._name` AppleDouble member beside it. The member
  holds the Finder information as record 9 and the fork as record 2, from
  offset 50, with no gap. Extraction then follows the existing choice: apply
  on macOS, keep, or leave out, always named in the review and report.
  The prototype writes such members. `ditto -x` applied them and both forks
  and the type, creator and flags came back (BinHex, MacBinary III and
  AppleSingle).
- **No data fork.** A file that holds only a resource fork still gets an
  empty data file. `Test Image` in `classic.sit` is such a file.
- **Never silent.** A fork that cannot be read fails the item, naming the
  fork. A resource fork that is no valid resource map is still the file's
  fork and is kept. unretro drops it without a message (test
  `known_gaps_of_the_stuffit_crate`), so the port must not copy that.
- **What has no place in the member.** The creation date, a Finder comment,
  the MacBinary "protected" bit and the StuffIt archive comment go in the
  inspector and in the report. The member may carry records 4 and 8, which
  the product's parser lists and does not apply.
- **Names.** Mac OS Roman unless the format says otherwise; macOS's
  `applesingle` writes UTF-8 in record 3. A slash inside a name is shown as a
  colon. A name that is empty, `.`, `..` or has a NUL is refused. The shared
  placement policy then applies, on Windows too.
- **Finder flags.** They are shown as stored. The MacBinary II standard asks a
  receiver to clear some flags and the window position. ArcForge does not,
  because the copy should keep what the file holds; macOS's `macbinary`
  clears the bundle flag.
- **Rewriting.** None of these formats is written. Saving a file from one
  into ZIP, 7z or TAR goes through the same `._name` member, so both forks
  move together, or the review says that they do not.

## Facts for the implementations

### Mac envelopes

MacBinary: a 128-byte header (name at 1, type at 65, flags at 73 and 101,
lengths at 83 and 87, comment length at 99, secondary header at 120, CRC at
124), then both forks, each padded to 128 bytes. Version III adds the name's
script and the extended flags at 106. Version I has neither signature nor
CRC. It is only offered when bytes 0, 74 and 82 and 99 to 127 are zero and
both lengths fit the file. BinHex: six bits per character between two
colons, runs marked by `90`, and a CRC each for header, data and resource
fork. AppleSingle: a table of records; the reader refuses overlaps, repeats,
a data fork in AppleDouble and records that end after the file.

macOS 27.2.1's `macbinary encode` writes an empty name when the name is not
ASCII. The prototype and the standard do not recognize such a file. ArcForge
now opens it under the file's own name when the header checksum is right.
[RFC 1740](https://www.rfc-editor.org/rfc/rfc1740),
[RFC 1741](https://www.rfc-editor.org/rfc/rfc1741) and the
[MacBinary II standard](http://files.stairways.com/other/macbinaryii-standard-info.txt)
define the layouts.

### StuffIt

unretro's `docs/stuffit/` describes both containers and methods 1, 2, 3, 13,
14 and 15. Its authors state that the reader was written from that text alone
and never from another implementation's source. That is a claim by the
project; nobody audited it here. The other crates were not chosen: stuffit
0.4.1 names files of The Unarchiver (LGPL) as its reference, and arc-mac
0.5.1 says that its StuffIt methods are ports of it. unretro cannot be used
as it is: it reads the whole archive into memory, calls back with whole
forks, has no cancellation inside a fork, and drops flags and comments.
Port the modules to ArcForge's bounded streams. The CRC-16 of each fork must
be checked; method 15 has its own CRC-32 instead.

### LHA

delharc streams, checks the CRC-16, and is a port of lhasa, so lhasa's ISC
notice ships with it. Build it with `no-unsafe-assertions`. Without that
feature a release build tells the compiler that its table bounds hold, so a
wrong assumption about hostile input would be undefined behavior, not a
panic. On the 229 of lhasa's test files that lhasa 0.4.0 lists, 193 gave the
same files and 2 (`-lh2-`, `-lh3-`) were refused by both. The other 34: 13
self-extracting programs, 2 LHARK files, 10 MacLHA files (lhasa removes the
MacBinary header), 1 over this harness's 64 MiB limit, and 8 damaged, hostile
or odd files where the two tools differ in what they write.

The `bsdtar` helper of that time had a gap: it converted a MacLHA member to a
MacBinary file and said nothing about it. bsdtar 3.7.4 gave 18,304 bytes for a
file whose data fork has 18,092. It also refused `-lh1-`, `-lh4-`, `-lzs-` and
`-lz5-` and did not recognize PMarc files.

### ARJ

The header and the local headers each have a CRC-32. Methods 1 to 3 share
one LZ77 and Huffman coder with a 26 KB window; method 4 is simpler. Names
carry no encoding, so the user needs the choice. The unretro module says it was written from the header description in ARJ's TECHNOTE
file and black-box runs. unarc-rs's ARJ decoder has no statement of origin.

### CHM and HXS

CHM: `ITSF` header, `ITSP` directory of `PMGL` pages, sections, and one LZX
stream with a reset table. The prototype leaves out the entries that chm-rs
marks as internal. chm-rs opens through `Read + Seek`, returns a bounded
reader for each entry and has no unsafe code. It uses CHMLib only in its
parity tests. libchm 0.3.1 (MIT) has its own LZX decoder whose constants and
comments match libmspack and CHMLib (LGPL), without attribution, so it is not
a candidate. HXS is another container, `ITOLITLS`. Whether `lzxd` reads its data
is an assumption until a sample is found.

### ARC, ACE, HA

ARC: a header of 25 bytes for method 1 and 29 for the others, CRC-16 of the
unpacked data, end mark `1A 00`. ACE: the format is described in TECHNOTE.DOC
of the ACE 1.2b package; the dictionary size comes from the header and must be
limited before allocation. That size is not needed: matches refer back at most
4 MiB. HA: ASC is
arithmetic coding over LZ, HSC a finite-context model. A format description
ships with the GPL source, so one person should write the specification and
another the code.

### Checked candidates that stay out of the product

- **unarc-rs 0.8.1** (MIT OR Apache-2.0) is a collection, and its modules
  differ. LHA is delharc. ACE is derived from acefile (BSD-2-Clause, needs
  its notice). ARC follows `dearc.pas` and `arccode.c`; methods 10 and 11 and
  `.j` come from disassembled programs; UC2 follows the LGPL source; HA says
  that the original is GPL and does not say how the port was made; ARJ says
  nothing. It also prints a debug line to standard output for UC2. Using the
  whole crate would bring all of that and about 80 further packages.
- **newtua-core 0.3.0** (LGPL-3.0-or-later) was run as a black box. It reads
  the ARJ, ARC and StuffIt fixtures without a password and the envelopes; it
  has no CHM, ACE or HA; it fails on the same StuffIt X files as unar.

## Helper programs

ArcForge runs no other program for a format. That
[decision is closed](../decisions/archive-helpers.md), and the table is only a
record of what was looked at. None was run on Windows, on macOS or on arm64 for
this report. Debian 13 builds all of them for x86_64 and arm64. "Where" lists
Debian and Homebrew, the two package sources that were checked.

| Helper | Covers | Where | License | How it would run | Assessment |
| --- | --- | --- | --- | --- | --- |
| unar, lsar 1.10.8 | StuffIt passwords, compatible StuffIt X | Debian, Homebrew (arm64 macOS, both Linux). The publisher offers macOS and Windows downloads, not checked | LGPL-2.1-or-later | `lsar -j`, `unar -k visible -o DIR FILE` | Takes a path and writes a folder. The password is a command-line argument, visible to other processes. On failure it leaves empty files: exit status 1 and every fork must be checked. Last release 2023 |
| 7-Zip 25.01 | ARJ, CHM, HXS | Debian, Homebrew (arm64 macOS, both Linux); other builds not checked | LGPL with other parts | `7z x -y -oDIR FILE` | Not needed for ARJ and CHM. The only tool found for HXS |
| unace-nonfree 2.5 | ACE, volumes | Debian only | Own license: no use to build an ACE archiver | `unace x -y FILE` | Old C code on hostile input. Exit status 9 on a CRC error. Prefer native |
| arj 3.10.22 | ARJ, volumes | Debian only | GPL-2.0-or-later | `arj x -y FILE` | Crashed with "stack smashing detected" while writing with GOST. Comparison only |
| arc 5.21q, nomarch 1.4 | Classic ARC | Debian only | GPL-2.0 | `arc x FILE` | Comparison only |
| DOS and Windows programs for IMP, AIN, RK, LIMIT, UC2, `.j` | Their own format | 16 or 32-bit x86 | Closed, or limited terms | Emulator | Not run. No safe or portable route on six systems |

No helper was proposed for the first six slices.

## What was run

On macOS 27.2.1 (arm64), Rust 1.100.1:

```sh
cargo +1.100.1 test                    # 12 passed
cargo +1.100.1 test --features unarc   # 13 passed
python3 -I mac_envelopes.py fixtures/mac
```

On Linux x86_64 (`rust:1.100.1-trixie` container) `cargo test --locked` passed
the same 12 tests. `cargo check` passed for x86_64 macOS, both Windows targets
and arm64 Linux, where nothing was run.

The tests cover: both forks of every envelope, a round trip through the
sidecar, damaged and oversized lengths, overlapping records, names that try
to leave the folder, an output limit and a cancellation flag for every
reader, and 22,102 files with one changed byte. Each must return without a
panic. Cancellation reaches into a file for delharc, chm-rs and the
envelopes; for unretro only between forks.

Comparison in a `debian:trixie` container (x86_64): unar 1.10.8, lhasa 0.4.0,
bsdtar 3.7.4, 7-Zip 25.01, arj 3.10.22, arc 5.21q, nomarch 1.4, CHMLib 0.40a,
unace 2.5 and 1.2b.

```sh
unar -q -f -D -k visible -o OUT FILE
lhasa -xfqw=OUT FILE
extract_chmLib pages.chm OUT; 7z x -y -oOUT pages.chm
arj x -y FILE; arc x FILE; nomarch FILE; unace x -y FILE
```

| Output | SHA-256 |
| --- | --- |
| Data fork of every `mac` fixture | `e1c85d3ae12e3ce1f942c851613c12eb245e7e9fe534b8b284ed794363059ee9` |
| Its resource fork | `827ba7d6f59a9dc96032aa0da57553341d9d0789626497a4e5072bcf95984be1` |
| `testfile.PICT` in `classic.sit` and `stuffit5.sit`, data | `318d71cd4d027c6bec6917af3ddc3b7df0ec8b07031045a9cdd9052b94c7782e` |
| The same, resource fork | `011604ad448ef4451081d04bd395c2a974cab637877fb64b45e62ebe39bc452e` |
| `text.txt` in every ARJ and ARC fixture | `05cd6342d22c3a57bcc2977728065fbba2baf0478c138e885210c408eaca22d3` |
| `sub/long.html` in `pages.chm` (three LZX frames) | `5781881e337fbd894e14a230815f1a3debcf42e8968347b79d3ffaf428d1f517` |
| `gpl-2` in `lh4.lzh`, `lzs.lzs`, `lhx.lzh` | `8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643` |
| The text in unarc-rs's ACE, ARC, HA, UC2 and `.j` fixtures | `c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4` |

**Not run:** the prototype on Windows, x86_64 macOS and arm64 Linux; unar, 7-Zip
or any other helper outside Debian; the original HA and UC2 programs, whose
sources were not built, so those two families have no second reader; GOST in
ARJ; any file of HXS, IMP, AIN, RK or LIMIT; ArcForge's own extraction with
these `._name` members. Downloads that are not committed:
`https://www.sac.sk/download/pack/` `unimp113.zip`
(`19a43fa979fd709b6a0e4f90c05bdd53259c12a3be62842d7445c3173d6e6728`),
`ace12b.zip` (`9392b5f28cf136f5ab8e0336ec73802c656da4a918092e1580515edc6fe4a809`),
`jar102x.exe` (`4eefb8f463b7e01bcfae6d64bdf6418ab774cb74d20c1abb41c5204e0955f2e0`, never executed).

## Follow-up work

Every native slice targets macOS, Windows and Linux on x86_64 and arm64, and
needs: a dangerous-name fixture, lengths past the end, an output limit that
stops a bomb, Cancel inside one large file, and the byte-change test.

1. **Open a BinHex, MacBinary, AppleSingle or AppleDouble file as one file with
   both forks.** Native, ours. Fixtures `mac/`. Adds the shared `._name`
   builder that slices 2 and 5 use. Done: [Classic Mac files](../mac-files.md).
2. **Open StuffIt and StuffIt 5 archives.** Port of unretro (MIT notice) to
   streams, from its specification. Methods 0, 1, 2, 3, 13, 15; others refused
   by name. Fixtures `stuffit/`, plus old archives for 1, 2 and 3. Done, with
   method 14 as well: [StuffIt archives](../stuffit.md). Open: no archive that
   StuffIt wrote with method 1, 2, 3 or 14 was found, so those were checked
   only with streams made for the tests, and where an archive comment is
   stored is not known. Passwords and segments stay open in slice 7.
3. **Open ARJ archives.** Port of unretro. Methods 0 to 4, comments, DOS names
   with a choice of encoding. Fixtures `arj/`. Done: [ARJ archives](../arj.md).
   Chapters are listed without being separated.
4. **Open CHM files.** chm-rs as a dependency, pinned, or its parser ported.
   Fixture `chm/`. Done with a port: [CHM help files](../chm.md). HXS stays
   open in slice 8. A file written by HTML Help Workshop and one of version 2
   have not been tested.
5. **Read every LHA method without a helper.** delharc with `lhx` and
   `no-unsafe-assertions`. Same snapshot as today, plus encodings, comments,
   Test and the Mac App Store. Splits MacLHA members into forks, refuses
   LHARK by name. Keep the helper until all its tests pass natively. Done, with
   LHARK as well: [LHA archives](../lha.md). Open: `-lh2-` and `-lh3-`, which
   neither delharc nor lhasa decodes. No archive of MacLHA with a resource fork had a license
   for the tests, so those are built there.
6. **Open classic ARC archives.** Own reader, deark as source with its notice.
   Methods 1 to 9. Fixtures `arc/`, plus new ones for 1 and 3 to 7. Done:
   [ARC archives](../arc.md). Open: no archive of an old program with method
   1, 5, 6 or 7 was found, so those were made here and read by arc.
7. **Passwords, volumes and self-extracting files** for ARJ, ARC, StuffIt and
   LHA. Native. Passwords are never passed on a command line. Fixtures
   `garbled.*`, `volume.*`, `classic-password.sit`. Done: passwords of ARJ and
   ARC, volumes of ARJ, and self-extracting files of ARJ, LHA, ARC and
   StuffIt. Not done: ARJ files encrypted with GOST, for which there is no
   fixture, passwords of StuffIt, for which no usable description was found,
   and self-extracting programs of StuffIt for Windows.
8. **Open HXS help files.** Own `ITOLITLS` parser with `lzxd`. First step: one
   sample with a clear license; compare with 7-Zip.
9. **Decide on StuffIt X.** Experiment: describe the catalog of
   `mac.sitx` (record types 63 and 23 stop both open readers) from the files
   alone. Until then the app names the format and says that it cannot read it.
10. **Open ACE archives.** Port of acefile (BSD-2-Clause) with a dictionary
    limit. Done: [ACE archives](../ace.md), with passwords, volumes and
    self-extracting programs. `make_ace.py` writes the fixtures, and ACE 2.0 in
    an emulator read them. unarc-rs's files were only compared, as their origin
    is not stated.
11. **Open HA archives.** Clean-room specification, then a native reader.
12. **Open UC2, old JAR, IMP, AIN, RK and LIMIT**, one at a time.
    Owner decisions of 2026-12-19:
    UC2 gets a reader of ArcForge's own, with no LGPL code and no LGPL
    helper; describe the format from legal samples and public descriptions.
    IMP is clean-room: one person studies `unimp.c` and writes a
    specification, another who has not seen `unimp.c` writes the reader from
    that specification, and tests check it against `unimp`'s output.
    Old JAR and AIN, LIMIT, RK: collect legal samples and describe the
    format from them. Recognize each by name meanwhile, where the signature
    is certain.
