# Files in Windows installers

Open an installer to see the files it carries. Select one to preview, hash
or extract by ID. ArcForge reads the records as data. It never runs the
program, installation commands, scripts or callbacks. The listing cannot
predict choices a user or an installer would make at runtime.

Use **File > Open As…** to switch to the [program resources](object-files.md).
In the CLI, `info` shows the interpretation IDs. For example, from the project
root, try the [solid sample](../tests/fixtures/nsis/solid-lzma.bin).

```sh
afc info tests/fixtures/nsis/solid-lzma.bin
afc list --json tests/fixtures/nsis/solid-lzma.bin
afc list --json --open-as pe@0 tests/fixtures/nsis/solid-lzma.bin
```

All views are read-only. Files with the same name keep separate IDs.
Extraction applies the [usual placement and collision rules](zip-browser.md).
Extract All leaves the source in place because a file listing omits the
program itself. For MSI or MSM databases, see [Windows Installer](compound-storage.md#windows-installer).
For setups made with InstallShield, see [InstallShield files](installshield.md#setup-programs),
and for the ones of install4j, Wise and CreateInstall, see [their page](setup-programs.md).

## Signed installers

A signed NSIS or Inno Setup installer lists the same files as the unsigned
one. Signing adds a certificate table at the end of the program and gives its
offset and size in the security directory of the PE header. The data of the
installer ends there, apart from zeros up to a multiple of eight bytes. A
table that overlaps the data or ends outside the file is an error. Other bytes
around it are an error for Inno Setup, and Info counts them for NSIS.

The uninstaller of a signed NSIS installer has a copy of the installer's
program, which still names the place of the signature in the installer. When no
table can be there, the uninstaller opens, and Info says that the signature is
not in this file.

**Info** says whether there is a signature. ArcForge does not check it, so
neither opening nor testing says who signed the program.

The samples `signed-lzma.bin` and `signed-stored-32.bin` of
[NSIS](../tests/fixtures/nsis/) and `signed-zip.bin` and `signed-lzma2.bin` of
[Inno Setup](../tests/fixtures/inno/) are the unsigned ones after
osslsigncode 2.9 with a certificate made for them. Its key was not kept.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -keyout key.pem -out cert.pem -days 36500 -subj "/CN=ArcForge test files" \
  -addext "extendedKeyUsage=codeSigning"
osslsigncode sign -h sha256 -certs cert.pem -key key.pem \
  -in lzma.bin -out signed-lzma.bin
```

## NSIS

The bundled `package-rs` reader opens installers of NSIS 3, Unicode and ANSI,
for 32-bit and 64-bit Windows, and ANSI installers of NSIS 2
([#1086](https://github.com/stokaro/arcforge/issues/1086),
[#1087](https://github.com/stokaro/arcforge/issues/1087)). It reads stored
data, Deflate, LZMA and the bzip2 of NSIS
([#1088](https://github.com/stokaro/arcforge/issues/1088)), solid or with each
file on its own. The installer has to start at a multiple of 512 bytes, right
after the stored sections of a PE program.

**Every block of data is listed.** The files come from the **File**
instructions in the header. Instructions are read in the order in which they
are stored and never run. One that places no file is passed over, and so are
conditions and jumps: both sides of a condition are listed.

- A path starts at the folder that the last **SetOutPath** before the file
  names. The sections share this folder, as they run one after another. A
  function starts with an unknown one, shown as `$OUTDIR`.
- The folder is unknown again after an instruction that writes something else
  to `$OUTDIR`, such as a value of the registry. **Push $OUTDIR** and
  **Pop $OUTDIR** bring it back when there is no jump, call or plug-in between
  them. Calls are not followed: files after a call are listed in the folder
  from before it, even if the function sets another one.
- A file in `$INSTDIR` has no folder in front of its path. Any other folder
  keeps the name of its variable: `$PLUGINSDIR/System.dll`, `$0/notes.txt`,
  `$SMPROGRAMS/Notes.lnk`. A variable that the script declares has a number,
  such as `$_0_`, because the installer does not store its name. So has a text
  that depends on the language, such as `$(LSTR_37)`.
- No path leaves the folder that you extract to. `C:\Tools` becomes `C_/Tools`,
  and `\\server\share` becomes `UNC/server/share`. A step above a variable is
  written behind its name: `$INSTDIR\..\Shared` is `$INSTDIR../Shared`. Info
  has the path as it is in the script.
- Two instructions for one path are two entries, unless they write the same
  data. Then it is one entry, and Info has the number of instructions.
- Entries are in the order of the data, not of the script.
- The uninstaller is a copy of the installer's program with other icons and
  one block of data behind it. ArcForge puts it together from these parts. If
  the icons do not fit the program, the entry has only the data, and a warning
  says so.
- `Installer data/Header.bin` is the decoded header with the instruction and
  string tables. It cannot reproduce the author's source code. A block that no
  instruction names, for example from **ReserveFile**, is
  `Installer data/Block at N.bin`, where N is its place in the data area.
- The compiler writes zeros over a function that nothing calls and keeps the
  data of its files. Info says so, and this data is listed without a name too.

**Info** shows the version and the characters of the strings, the width of
addresses, the layout, the languages, the number of file records and of blocks
without one, and for each file its path in the script, its block and its date.

**Names in ANSI installers** have no recorded encoding. ArcForge uses the
Windows code page of the first language in the script that is not English. Every
script has English unless it names another language, so English says little
about the author. English and Russian give Windows-1251, French and Greek give
Windows-1252, and English alone gives Windows-1252. A name with letters outside
ASCII is marked as provisional, unless all languages of the installer have the
same code page and one of them is not English. As for a ZIP, you choose a
filename encoding for a provisional name before it is extracted. Windows-1250
and a few other code pages are not among these encodings, so a name in one of
them is not marked. Info still says that it is a guess.

**Checks.** An installer has at most one CRC32, from byte 512 to the end of its
data. Files have no checksum, and the bzip2 of NSIS leaves out the checksums of
its blocks. Without the CRC32 (`CRCCheck off`) an installer opens, and Info says
that a change can go unnoticed. Other data behind an installer is counted in
Info and not listed.

An installer is **unsupported** when its header has a layout that ArcForge does
not know, for example from a changed build of NSIS, or when none of its file
records leads to a block. The Unicode builds of NSIS 2 are recognized and not
read. It is **damaged** when its parts contradict each other. Instructions with
an unknown number are a warning: their data is listed without a name.

**Limits.** Opening decodes everything once, because only that shows the sizes.
The files of a solid installer are listed in the order of the data, so reading
them in order decodes it once more. A file that a script writes to several
places is kept in memory for the next entry, up to 64 MiB. Reading an earlier
file restarts the decoder. A header has at most 64 MiB, and an installer
1,048,576 blocks and as many file records. A path has at most 64 KiB. The
characters read from strings and the paths made of them, which count twice when
they are listed, have 128 MiB together. An installer of half a million files is
near that, and a small file gets there when many instructions name one long
string. The read, output, memory, time and cancellation limits apply to every
pass over the data, the header and the instructions. Making the list from what
was read can be canceled and has no time limit. A change to the source during a
read discards its result.

### NSIS evidence

The layout follows the source of NSIS 3.11; the
[reuse inventory](reference/nsis.md) lists what was taken. 7-Zip is only an
independent reader to compare with. The
[generator](../research/installer-fixtures/nsis.py) uses the
[NSIS commands](https://nsis.sourceforge.io/Docs/Chapter4.html) with original
text files.

The first seven samples have a single section with three files, from
makensis 3.10, compared with full 7-Zip 26.02 on Linux arm64. Each row covers
the original program and the PE32+ wrapper in
[the corpus](../tests/fixtures/nsis/).

| Compression | Sample | ArcForge | 7-Zip with `-tnsis` |
| --- | --- | --- | --- |
| Stored | `stored.bin`, also PE32 `stored-32.bin` | All three files and header | All three files |
| Independent Deflate | `zlib.bin` | All three files and header | All three files |
| Solid Deflate | `solid-zlib.bin` | All three files and header | All three files |
| Independent LZMA | `lzma.bin` | All three files and header | All three files |
| Solid LZMA | `solid-lzma.bin` | All three files and header | All three files |
| Independent NSIS bzip2 | `bzip2.bin` | All three files and header | All three files |
| Solid NSIS bzip2 | `solid-bzip2.bin` | All three files and header | All three files |

The next five samples have one ordinary script: two functions, two sections, an
uninstaller, a folder with **File /r**, files in `$PLUGINSDIR`, `$0`,
`$SMPROGRAMS`, a variable, a text of the language, a disk and above `$INSTDIR`,
one file in several places, and one block that no instruction names. They are
from makensis 3.11, compared with 7-Zip 25.01 on Linux arm64. The generator
decodes them, puts its own text in the place of the icons, and packs them again
with Deflate.

| Sample | Layout | ArcForge | 7-Zip with `-tnsis` |
| --- | --- | --- | --- |
| `script.bin` | Unicode, 32-bit, solid | 14 files, the header and the block without a name | The same 14 files |
| `script-blocks.bin` | The same, each file on its own | The same | The same 14 files |
| `script-64.bin` | Unicode, 64-bit, solid | The same | The same 14 files |
| `script-ansi.bin` | ANSI, with a name in Windows-1251 | The same | The same 14 files |
| `script-codes-2.bin` | The same with the string codes of NSIS 2, solid | The same | The same 14 files, as NSIS 2 |

Five smaller samples have one section each, in 32-bit solid Deflate:

| Sample | Script | ArcForge | 7-Zip with `-tnsis` |
| --- | --- | --- | --- |
| `folders.bin` | **Push** and **Pop** of `$OUTDIR`, **ReadRegStr** into it, and a function that nothing calls | Four files, the header and the block of the function | The same four files. It puts the two after **Pop** in `$TEMP/Helper`, where the script does not put them |
| `ansi-russian-english.bin`, `ansi-english-russian.bin` | ANSI with two languages in this order and a name in Windows-1251 | One file, with its name | The same file |
| `ansi-french-greek.bin`, `ansi-greek-french.bin` | The same with a name in the code page of the first language | One file, with its name | The same file |

Installers with the programs of NSIS in them are not stored here. 358 of them
were built with makensis 3.11 and compared per file by SHA-256: 60 from ten of
its example scripts, 251 from all examples for x86-ansi, x86-unicode and
amd64-unicode, and 47 from scripts for paths, stored and empty files,
conditions and two uninstallers, with every compressor, solid or not, and with
and without a CRC32. In 353 the files are the same as from 7-Zip, and so are the
dates of those with the same path. The other five are `Library.nsi`. ArcForge
lists the same data there in fewer entries: 7-Zip shows two blocks a second
time, as `test.dll` and `test.exe`, and no file record has these names.
7-Zip leaves out 150 uninstallers that ArcForge lists. It opens each of them,
and the CRC32 in them is correct where they have one. It does not open a solid
Deflate installer of 116 MB. ArcForge does, and its files are equal to the
originals.

**Not confirmed by a real sample.** No compiler of NSIS 2 made
`script-codes-2.bin`: the generator changes only the codes in the strings. The
source of NSIS 3.11 does not have the codes of NSIS 2. It writes the tables of
the languages in reverse, and whether NSIS 2 did so is not known. That matters
only for the code page of an installer with several languages. An installer that
a released product ships was not compared either.

The standalone [nsis 0.6.3](https://docs.rs/nsis/0.6.3/nsis/) trial compared
all seven layouts with each of the two resource-only wrappers. All 21 paths
and payloads matched on PE32. All PE32+ inputs failed its PE32 check. The
trial reads the installer from a slice and materializes each file. ArcForge
uses its own parser and bounded stream readers for both wrappers. 7-Zip
provides independent evidence only. ArcForge never starts an external helper
or retries a failed read with a different decoder.

To reproduce the comparisons, use an empty output directory. The generator
checks each original and each wrapper against the source bytes with 7-Zip.
Only the archive and our resource-only PE header survive in a fixture.
It recalculates the installer CRC32 after replacing the program. No generated
installer needs to run.

```sh
python3 research/installer-fixtures/nsis.py tests/fixtures/object-views out
cargo test --locked --all-features -p arcforge-core --lib -- nsis
```

The [conformance suite](conformance.md) also compares SHA-256 digests of
the files and header from the solid LZMA sample in the packaged CLI.

## Inno Setup

A [small example](../tests/fixtures/inno/solid-zip.bin) shows three text files.
ArcForge lists every file whose data is in the installer. It reads the script
no further than its length, and nothing runs.

- **Files**: a file with a condition is listed like any other. Its Info has the
  components, tasks, languages, check function and Windows versions that setup
  asks for, the destination as the author wrote it, the version of the file and
  its SHA-1 or SHA-256. Two files for one path, for example one for each
  language, stay two entries. A file with the flag `dontcopy` is there for the
  setup itself, and Info says so.
- **Left out**: entries without data in the installer are counted in the Info of
  the document. These are files that setup takes from another place, downloads
  or makes, such as the uninstaller. Shortcuts, registry entries, folders and
  other actions are counted there too. The wizard images, the license and the
  libraries of the setup are not listed.
- **Paths**: when all files go to the application folder, `{app}`, the paths
  start inside it. Otherwise each path keeps its constant as the first folder:
  `{app}/bin/guide.exe`, `{tmp}/helper.dll`, `{code:Folder|x}/data.txt`.
  ArcForge replaces no constant, because only a running setup knows the value.
  A `\` or `/` inside a constant becomes `_`. Outside a constant `{{` stands for
  one brace, as in the names of files that a wildcard found: `{{0F2A}.dat` is
  listed as `{0F2A}.dat`. The colon of a drive becomes `_`, a folder `..`
  becomes `__`, and a separator at the start is left out, so that no file is
  written outside the folder that you choose. Info shows the original
  destination.
- **Names**: the builds without Unicode, up to 5.6.1, do not record the encoding
  of their names. It is the code page of the author's computer. The languages of
  the setup point to it, with the same rule as for names in
  [ANSI installers of NSIS](#nsis): the first language that is not English
  counts. A language can name its code page, and otherwise it is the one that
  Windows has for this language. English and Russian give Windows-1251, and
  English alone gives Windows-1252. These names are marked as provisional in the
  same cases, and you can choose another encoding.
- **Asian code pages**: the setup data also has the bytes that start a character
  of two bytes on the author's computer. A language whose code page has other
  bytes is passed over. For example, Japanese does not count when the computer
  had no such bytes. When no language is left, the bytes of code page 932 mean
  Shift JIS. Those that 936, 949 and 950 have in common mean GBK, which is only
  the most common of the three. Both are marked as provisional.
- **Times**: the compiler stores the local time of the author's computer without
  its zone, or UTC when `TimeStampsInUTC` is on. That is the default only since
  7.0.0.2, so nearly all older installers have times without a zone. ArcForge
  shows such a time as it is stored.
- **Compression**: stored, zlib, bzip2, LZMA and LZMA2 with any dictionary. The
  memory limit counts what the decoder takes for the data that is there, not the
  size that the dictionary could have. Files in a solid chunk are read in one
  pass. The filter that Inno Setup puts on programs is undone.
- **Checks**: opening compares the CRC-32 of the loader record, of both tables
  and of each packet. Reading a file compares its SHA-1 or SHA-256. The last
  file of a chunk also needs a right end of the compressed data.
- **Data files**: `Setup-1.bin`, `Setup-2.bin` and so on, or `Setup-1a.bin`,
  `Setup-1b.bin` when a disk has several, must be beside the setup program. A
  file can go over the end of one into the next. A missing one is named, and you
  can choose it. The [shared file resolver](architecture.md) refuses links and
  notices a changed file. For the
  [external sample](../tests/fixtures/inno/external.bin) keep `external-1.bin`
  beside `external.bin`.
- **Passwords**: encrypted files need the password, as in other archives. The
  setup data has a value that tells a wrong password from damage: a salted SHA-1
  with ARC4 up to 6.3, and four bytes of the XChaCha20 stream with a key from
  PBKDF2 from 6.4 on. From 6.5 on an author can encrypt the list of files too.
  ArcForge then asks for the password when it opens the file. Many setups only
  ask for a password and encrypt nothing. They open without one, and Info says
  so. A wrong password that is given with the open is refused there, as for a ZIP
  or RAR file, also when the list needs none. An installer inside an archive is
  first tried with the password of that archive. The four bytes let one of about
  four billion wrong passwords pass. Its files then fail their checksum.

ArcForge follows the PE resource directory to RCDATA 11111. A file name or a
string somewhere in a program does not select this reader. **Open As** keeps
the original PE bytes separate from the list. When the settings after the file
list do not have the expected form, the files are listed with a warning.
Limits, cancellation and the deadline apply during the listing, also inside a
long name and while the key of a password is made.

A setup made with `UseSetupLdr=no` is not recognized. Its `setup.exe` has no
loader record, and the tables are in `setup-0.bin` beside it. ArcForge shows the
resources of the program instead.

### Versions

The setup data starts with the version that last changed its layout, so
installers of 6.0.5 have the layout 6.0.0. ArcForge reads all layouts that
releases 5.5.0 to 7.1.1 write. For the first ones there is evidence from
outside; the others follow only the author's structures. No installer that a
compiler of these versions wrote was at hand, except for 6.0.5.

| Layout | Releases | Evidence |
| --- | --- | --- |
| 5.5.0, 5.5.6, 5.5.7, each with and without Unicode | 5.5.0 to 5.6.1 | innoextract 1.9 reads the installers that the tests make, with equal files |
| 6.0.0 | 6.0.x | Installers of the 6.0.5 compiler, and innoextract 1.9 |
| 6.1.0 | 6.1.x, 6.2.x | innoextract 1.9 reads the installers that the tests make, with equal files |
| 6.3.0 | 6.3.x | Author's structures only |
| 6.4.0.1, 6.4.2, 6.4.3 | 6.4.x | Author's structures only |
| 6.5.0, 6.5.2 | 6.5.x | Author's structures only |
| 6.6.0, 6.6.1 | 6.6.x | Author's structures only |
| 6.7.0 | 6.7.x | Author's structures only |
| 7.0.0.1, 7.0.0.3, 7.1.1 | 7.x | Author's structures only |

Every other ID is refused as unsupported, and the message shows it. This
includes the versions before 5.5.0 and editions such as "My Inno Setup
Extensions". The versions just before 5.5.0 already have SHA-1. In the
description of innoextract, files have MD5 from 4.2.0 to 5.3.8, CRC-32 in 4.0.1
to 4.1, and Adler-32 before that. ArcForge does not read these.

### Inno Setup evidence

The [input](../research/installer-fixtures/input.iss.in) and
[builder](../research/installer-fixtures/make-inno.ps1) use three original
text files. The trial used the [6.0.5 release](https://github.com/jrsoftware/issrc/releases/tag/is-6_0_5)
on Windows Server 2022 and the
[record definitions for that revision](https://github.com/jrsoftware/issrc/blob/e459051a298530b97c28d6f2c8e39c63ae9544b1/Projects/Struct.pas).
The compiler distribution's SHA-256 was
`ae6823b523df87e9441789e51845434e4e0e70aac0b88afe80f94f20f4b98acb`. ArcForge reads the records with its own code.
No external reader, installer engine or compiler is shipped.

The comparison used the original outputs of ISCC. A match means all
three relative names and all three payloads agreed with the inputs.
The [inno 0.7.6](https://docs.rs/inno/0.7.6/inno/) experiment enabled
`extract` and iterated `streaming_files`. The external comparison used
innoextract 1.9 on Linux ARM64.

| Layout | ArcForge | inno 0.7.6 | innoextract 1.9 |
| --- | --- | --- | --- |
| Stored, zlib, LZMA and LZMA2, independent | Match | Match | Match |
| Solid zlib, LZMA and LZMA2 | Match | Match | Match |
| Independent bzip2 | Match | Unsupported codec | Match |
| External zlib volume | Match | Chunk marker error | Match |
| Prompt, unencrypted data | Match in a test installer | Match | Match |
| No setup loader | PE view only | Unrecognized | Unrecognized |

The prompt example has no encrypted bytes. The candidate could not enforce
ArcForge's header allocation and decoder budgets through this API. A helper
fallback would also need to preserve entry IDs, limit reads and mediate each
sidecar. The bundled reader has no automatic fallback.

The other versions are tested with installers that the
[tests write](../crates/core/src/archive/provider_tests/inno/build.rs). They
take the records from a [table](../tests/fixtures/inno/records.txt) that a
[script](../research/installer-fixtures/inno-records.py) makes from the author's
units, and not from the reader. Each layout is written with all five
compression methods, conditions, two folders, a program with the filter, other
setup sections, encrypted files and several data files. innoextract 1.9 knows
the layouts up to 6.1.0. It extracted all 56 of these installers, and the files
were equal to the input. To repeat this, write the installers into an empty
folder and give each to `innoextract --password-file password`:

```sh
ARCFORGE_INNO_OUT="$PWD/out" cargo test --locked -p arcforge-core --lib -- \
  --ignored write_installers_for_another_reader
```

[`encrypted.bin`](../tests/fixtures/inno/encrypted.bin) is one of them, with the
password `Grün 42`. The [inventory](reference/inno-setup.md) lists what follows
the author's sources.

To reproduce the fixtures, put the builder and input in a new directory
beside a `compiler` subdirectory containing the verified ISCC distribution.
Run `make-inno.ps1` there and transfer `examples` as data. The
[generator](../research/installer-fixtures/inno.py) uses LLVM 23.1.7
(`llvm-rc` and `lld-link`) to create a PE with one resource and no entry
point. It keeps the file records and payloads, removes the runtime, artwork,
language data and helper libraries, and writes new table checksums.
`plain-table.bin` uses uncompressed tables for regression tests.
Two Windows builds reproduced all eleven unsigned files that come from the
compiler. No output program needs to run.

```sh
python3 research/installer-fixtures/inno.py examples out
diff -rq -x 'signed-*' -x encrypted.bin -x records.txt tests/fixtures/inno out
cargo test --locked --all-features -p arcforge-core --lib -- provider_tests::inno::
```

The packaged CLI runs the solid zlib fixture and the encrypted one against the
[conformance manifest](conformance.md). To repeat the independent check, copy that
sample to an empty directory as `Notes.exe`, then use
`innoextract --silent -d files Notes.exe` and compare the files under
`files/app` with the original inputs.
