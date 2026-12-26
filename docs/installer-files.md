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
table that overlaps the data, ends outside the file or has other bytes around
it is an error.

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

The bundled `package-rs` reader recognizes a Unicode NSIS 3 first header at
the sector-aligned end of a PE program's stored sections. It checks the
declared envelope and CRC32 from byte 512, the decoded header, all block
boundaries and the file references. The CRC protects the installer data.
There is no individual file checksum or signature check.

- `Installer data/Header.bin` contains the exact decoded header, including the
  instruction and string tables. It cannot reproduce the author's source code.
- A file's Info identifies its **File** instruction by byte offset in that
  header, the offset of its block in the data area and the reconstructed path
  under `$INSTDIR`. Two destinations can refer to the same block.
- The accepted records are literal output directories under `$INSTDIR`,
  literal files and returns. Dynamic paths, other instructions, custom layouts,
  uninstallers and missing CRCs are outside this subset. A broken installer
  reports an error. Choose the program explicitly to inspect its resources.
- A solid block has to decode the prefix before a selected file. Opening
  walks the block once and keeps the index. Reading an earlier member can
  restart the decoder. The read, output, memory, time and cancellation limits
  apply during these passes. A change to the source during a read discards
  its result.

### NSIS evidence

The [generator](../research/installer-fixtures/nsis.py) uses the
[NSIS commands](https://nsis.sourceforge.io/Docs/Chapter4.html) in a single
section with three original text files. The measurements used makensis 3.10
and full 7-Zip 26.02 on Linux arm64. Each row covers the original program
and the PE32+ wrapper in [the corpus](../tests/fixtures/nsis/).

| Compression | Sample | ArcForge | 7-Zip with `-tnsis` |
| --- | --- | --- | --- |
| Stored | `stored.bin`, also PE32 `stored-32.bin` | All three files and header | All three files |
| Independent Deflate | `zlib.bin` | All three files and header | All three files |
| Solid Deflate | `solid-zlib.bin` | All three files and header | All three files |
| Independent LZMA | `lzma.bin` | All three files and header | All three files |
| Solid LZMA | `solid-lzma.bin` | All three files and header | All three files |
| Independent NSIS bzip2 | `bzip2.bin` | Unsupported | All three files |
| Solid NSIS bzip2 | `solid-bzip2.bin` | Unsupported | All three files |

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
cargo test --locked --all-features -p arcforge-core --lib -- provider_tests::nsis::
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
  of their names. You can choose one, as for a ZIP file.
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
