# Files in Windows installers

Open an installer to see the files it carries. Select one to preview, hash
or extract by ID. ArcForge reads the records as data. It never runs the
program, installation commands, scripts or callbacks. The listing cannot
predict choices a user or an installer would make at runtime.

Use **File > Open As…** to switch to the [program resources](object-files.md).
In the CLI, `info` shows the interpretation IDs. For example, from the project
root, try the [solid sample](../tests/fixtures/nsis/solid-lzma.bin).

```sh
arcforge-cli info tests/fixtures/nsis/solid-lzma.bin
arcforge-cli list --json tests/fixtures/nsis/solid-lzma.bin
arcforge-cli list --json --open-as pe@0 tests/fixtures/nsis/solid-lzma.bin
```

All views are read-only. Files with the same name keep separate IDs.
Extraction applies the [usual placement and collision rules](zip-browser.md).
Extract All leaves the source in place because a file listing omits the
program itself. For MSI or MSM databases, see [Windows Installer](compound-storage.md#windows-installer).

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
  uninstallers, missing CRCs and trailing PE certificate tables are outside
  this subset. A broken installer reports an error. Choose the program
  explicitly to inspect its resources.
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
