# Microsoft Cabinet archives

ArcForge opens standalone Microsoft CAB files and cabinet sets for listing,
preview, extraction, and integrity checks. The core includes the reader.
External tools are used to generate and verify fixtures. ArcForge creates
standalone cabinets with stored files and can read cabinet sets. Rewriting
cabinets and creating sets are outside the creation subset. An MSI package is
[its own format](compound-storage.md). An InstallShield cabinet (`ISc(`) is
another format that ArcForge does not open yet; see the
[installer research](research/installers.md).

| Folder compression | Read support |
| --- | --- |
| Stored | Reads the blocks covering the selected file. |
| MSZIP | Reads Deflate blocks with up to 32 KiB of prior folder data as history. |
| LZX | Reads folders with 32 KiB to 2 MiB windows through the bundled Rust decoder. |
| Quantum | Lists the members and reports unsupported compression when reading their data. Decoder evaluation is tracked in [#828](https://github.com/stokaro/arcforge/issues/828). |

Open any cabinet in a set. ArcForge uses the recorded names to find its
neighbors, or asks for the missing part through the shared sidecar picker.
It checks set identity, cabinet order, and the continued folder before using a
part. Extraction decodes each selected compressed folder in order and passes
the output through the shared destination and collision checks.
Two entries with the same path remain distinct in the listing. Extracting
both to that path is refused.

ArcForge checks cabinet counts and ranges against file lengths. It compares
each data-block checksum that the cabinet stores and marks files whose blocks
lack a checksum as unverified. CAB has no checksum over decoded bytes.
Authenticode signature presence is displayed when recognized. ArcForge
does not authenticate the signer. File attributes and local MS-DOS timestamps
are displayed and not applied to extracted files.

## Create a standalone CAB

Choose **CAB archive** in the New Archive save panel. The same format is available from the command line.

    arcforge-cli create --format cab --output Documents.cab -- Documents

CAB stores the paths of files as UTF-8. Their paths imply their parent
folders. ArcForge accepts empty files and refuses empty folders before
creating the output. It records representable modification times as local
MS-DOS times with two-second precision. Disk permissions, ownership, and
extended attributes are left on disk. The writer uses one folder with
uncompressed blocks of at most 32 KiB and checks the cabinet's file count,
folder size, and archive size limits.
[Microsoft Cabinet File Format](https://download.microsoft.com/download/4/D/A/4DA14F27-B4EF-4170-A6E6-5B1EF85B1BAA/%5BMS-CAB%5D.pdf)

ArcForge compares the staged cabinet's names, sizes, time fields, and
decoded file contents with the planned inputs before publishing. A
destination that already exists is preserved. Cancel stops the operation
before publication and removes an unfinished stage.

## Reference corpus

The [checked-in corpus](../tests/fixtures/cab-corpus.txt) records the source
and reference tool versions and the expected paths, sizes, and SHA-256
digests. Windows Server 2022 MakeCab wrote the stored, MSZIP, LZX and set
fixtures. The corpus also includes GCab 1.6 and LCab 1.0b12-8 output.
The comparison script reads the files with cabextract 1.11, 7-Zip 25.01 and
Windows Expand where it supports the cabinet. The Rust tests read these
fixtures without reference utilities on PATH.

Run the fixture generator in Windows and Debian environments. For the Debian
phase use GCab, LCab, cabextract, and 7-Zip. The commands for each phase are
recorded in [the Python generator](../scripts/generate_cab_fixtures.py) and
[the Windows generator](../scripts/generate_cab_fixtures.ps1).

Run the CAB tests with the pinned Rust toolchain.

    cargo test --locked -p arcforge-core --lib archive::cab::

## Quantum decoder evaluation

An evaluation outside the ArcForge checkout compiled exav's five Quantum unit
tests and decoded the 59-byte member in its published CAB fixture. The output
matched 7-Zip byte for byte. The CAB uses one frame and a 256 KiB window.
[Decoder and tests](https://github.com/sylvinus/exav/blob/66d44c17306cc1da66a9c292e6fdc94d17baca0a/crates/exav-unpack/src/formats/cab_parse/qtm.rs) ·
[Fixture](https://github.com/sylvinus/exav/blob/66d44c17306cc1da66a9c292e6fdc94d17baca0a/crates/exav-unpack/tests/fixtures/cab/mszip_lzx_qtm.cab)

The candidate is MIT-licensed and attributes its decoder to a functional
specification. The reviewed revision supplies no reference for that
specification and no published corpus for the broader differential results
described by the decoder. Qualifying it requires reproducible reference
streams covering multiple frames, window wraparound, and folder
continuation, plus a traceable specification. Quantum remains unsupported.
[License](https://github.com/sylvinus/exav/blob/66d44c17306cc1da66a9c292e6fdc94d17baca0a/crates/exav-unpack/LICENSE) ·
[Published comparison test](https://github.com/sylvinus/exav/blob/66d44c17306cc1da66a9c292e6fdc94d17baca0a/crates/exav-unpack/tests/suites/cab_quantum.rs)
