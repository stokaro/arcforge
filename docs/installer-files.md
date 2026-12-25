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

A [file-only example](../tests/fixtures/inno/solid-zip.bin) shows three
text files. **Info** reports the application and version, independent or
solid storage, each file's location record, size, UTC modification time and
SHA-1. The listing omits the `{app}\` prefix. It makes no claim about the
destination a running installer would choose.

ArcForge follows the PE resource directory to RCDATA 11111, validates
the loader offsets and checks the CRC32 of both table headers and each
packet. The metadata revision includes both decoded tables. A filename
alone or a string embedded somewhere in a program cannot select this reader.
**Open As** keeps the original PE bytes separate from the reconstructed list.
An ordinary PE without a supported loader may still open as a program.

- Read a stored, zlib, bzip2, LZMA or LZMA2 chunk. The LZMA2 subset uses
  an 8 MiB dictionary. Every file read checks its recorded SHA-1. Finishing
  the final file of a compressed chunk also requires an exact end and a
  successful decoder result. A file earlier in the same chunk can still
  be previewed if the final stream checksum fails.
- An external volume must be the single `-1.bin` companion of the setup file.
  ArcForge uses the [shared file resolver](architecture.md), rechecks the
  source before publishing, and refuses links, wrong volume headers and
  changed files. For the [external sample](../tests/fixtures/inno/external.bin)
  keep `external-1.bin` beside `external.bin`.
- Read and metadata limits, cancellation and the operation deadline apply
  during listing. Decoder memory applies to the LZMA dictionary and the
  retained header. The payload is read on demand. A late file in a solid
  stream can require decoding a large prefix. Selecting an earlier file
  restarts the stream if necessary.
- The supported index is Unicode 6.0.0 as written by compiler 6.0.5. Other
  versions and layouts are unverified. Conditional files, compiled scripts,
  dynamic paths, additional setup sections, instruction filters, multiple
  external volumes and uninstaller records are outside this subset. A
  password prompt and an encrypted payload are distinct unsupported cases.
  ArcForge never requests or tests a password for these installers.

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
| Prompt, unencrypted data | Unsupported prompt | Match | Match |
| No setup loader | PE view only | Unrecognized | Unrecognized |

The prompt example has no encrypted bytes. These trials establish no
encrypted-file support. The candidate could not enforce ArcForge's
header allocation and decoder budgets through this API. A helper fallback
would also need to preserve entry IDs, limit reads and mediate each
sidecar. The bundled reader has no automatic fallback.

To reproduce the fixtures, put the builder and input in a new directory
beside a `compiler` subdirectory containing the verified ISCC distribution.
Run `make-inno.ps1` there and transfer `examples` as data. The
[generator](../research/installer-fixtures/inno.py) uses LLVM 23.1.7
(`llvm-rc` and `lld-link`) to create a PE with one resource and no entry
point. It keeps the file records and payloads, removes the runtime, artwork,
language data and helper libraries, and writes new table checksums.
`plain-table.bin` uses uncompressed tables for regression tests.
Two Windows builds reproduced all eleven unsigned files. No output
program needs to run.

```sh
python3 research/installer-fixtures/inno.py examples out
diff -rq -x 'signed-*' tests/fixtures/inno out
cargo test --locked --all-features -p arcforge-core --lib -- provider_tests::inno::
```

The packaged CLI runs the solid zlib fixture against the [conformance
manifest](conformance.md). To repeat the independent check, copy that
sample to an empty directory as `Notes.exe`, then use
`innoextract --silent -d files Notes.exe` and compare the files under
`files/app` with the original inputs.
