# Microsoft Cabinet archives

ArcForge opens standalone Microsoft CAB files and cabinet sets for listing,
preview, extraction, and integrity checks. The core includes the reader.
External tools are used to generate and verify fixtures. ArcForge creates
standalone cabinets with stored files and can read cabinet sets. Rewriting
cabinets and creating sets are outside the creation subset. An MSI package is
[its own format](compound-storage.md). An InstallShield cabinet (`ISc(`) has the
same extension and is [another format](installshield.md).

| Folder compression | Read support |
| --- | --- |
| Stored | Reads the blocks covering the selected file. |
| MSZIP | Reads Deflate blocks with up to 32 KiB of prior folder data as history. |
| LZX | Reads folders with 32 KiB to 2 MiB windows through the bundled Rust decoder. |
| Quantum | Reads folders with 1 KiB to 2 MiB windows through ArcForge's own decoder; see [below](#quantum-decoder). |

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
does not authenticate the signer. File attributes are displayed and not
applied to extracted files. A time has no time zone, and `--preserve-metadata`
restores it as [local time of this computer](zip-browser.md#restoring-times).

## Cabinets behind a program

A cabinet behind a program opens as the cabinet, and so does the one that IExpress
puts in the resources of a setup program
([#1119](https://github.com/stokaro/arcforge/issues/1119)). Nothing in the program is
run. Info shows **Self-extracting** and **Archive starts at**, and the resources of
the program stay under **Open As**. The cabinet is read alone when it is one of a
set. It cannot be changed in the program.

A program can have several cabinets, one behind the other. The setup programs of WiX
have their own files in the first one and what they install in the next ones, with the
signature of the program in between. The first one opens. A warning gives the number of
cabinets, and each one is under **Open As** (`--open-as cab@OFFSET`). A cabinet that
starts more than 64 KiB behind the end of the one before is not found. See
[archives after a program](zip-browser.md#archives-after-a-program).

## Create a standalone CAB

Choose **CAB** in the list of formats in New Archive. The same format is available from the command line.

```sh
afc create Documents.cab Documents/
```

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

## Quantum decoder

ArcForge decodes Quantum folders with its own decoder,
[`arcforge-quantum`](../crates/quantum/README.md), under the MIT license
like the core ([#828](https://github.com/stokaro/arcforge/issues/828)). It
was written from Matthew T. Russotto's public description,
[Quantum Compression](http://www.russotto.net/quantumcomp.html), and
MS-CAB. Black-box tests against cabextract and 7-Zip settled the details
that the description leaves open. The crate's README records them.

exav was evaluated first, at revision
[`66d44c1`](https://github.com/sylvinus/exav/tree/66d44c17306cc1da66a9c292e6fdc94d17baca0a).
Its five Quantum unit tests passed, and its 59-byte CAB member decoded as
7-Zip decodes it. The decoder says it follows a functional specification,
but that revision does not name the specification. Its wider comparison
corpus is not published either. The provenance could not be established,
so ArcForge does not use exav's code and its decoder was written without
reading it. The other decoders are LGPL (libmspack, 7-Zip, ms-compress) or
say they were ported from LGPL code (compcol, binary-refinery, Cabriolet).
None of them was read.

The decoder holds the folder's window and a few kilobytes of models. The
reader checks that, with two data blocks, against the decoder memory limit
before it starts. Output goes out one frame of at most 32 KiB at a time,
and Cancel stops between blocks. Damaged data stops the file with "holds
damaged Quantum data" and the reason. A window outside 2^10 to 2^21 bytes,
which MS-CAB does not define, is refused before reading. ArcForge does not
create Quantum cabinets.

### Quantum corpus

Current tools do not write Quantum: Windows Server 2022 `makecab` refuses
`CompressionType=QUANTUM`. The [Quantum corpus](../tests/fixtures/cab-quantum-corpus.txt)
holds eight cabinets written by the crate's test encoder. They count as
evidence because cabextract 1.11, 7-Zip 25.01 and Windows Server 2022
`expand.exe` 5.00 extract the same bytes. `expand.exe` does not read
cabinet sets, so the set is checked with the other two. Together they
cover:

- files sharing a folder over many frames, and an empty file;
- a 1 KiB window wrapped more than 100 times by matches of every kind;
- every position and length slot of a 2 MiB window, model halving and
  reordering, and three folders with different windows and a stored one in
  one cabinet;
- a match back across the whole 2 MiB window after it wrapped;
- a folder and a block continued over three cabinets of a set;
- the members of the Windows Installer fixtures, which an MSI package
  reads as its external cabinet.

Regenerate the corpus in three steps. Write the cabinets on any host, read
them with `expand.exe` in Windows, then compare in Debian with cabextract
and 7-Zip installed:

    cargo run --locked -p arcforge-quantum --example quantum_cabinets -- OUT
    powershell -File scripts/generate_cab_fixtures.ps1 -ExpandOnly OUT OUT
    python3 scripts/generate_cab_fixtures.py quantum OUT > tests/fixtures/cab-quantum-corpus.txt

The Debian step needs `tools.txt` and `expand.txt` from the Windows step in
`OUT`. It fails if any tool's result differs from what the encoder wrote.

No redistributable cabinet from the original Quantum compressor is known.
The mid-1990s installer media that used it cannot be shared. exav's fixture
[`mszip_lzx_qtm.cab`](https://github.com/sylvinus/exav/blob/66d44c17306cc1da66a9c292e6fdc94d17baca0a/crates/exav-unpack/tests/fixtures/cab/mszip_lzx_qtm.cab)
(SHA-256 `0ce0b55fe705b744d41bb361170c0467db30da0c7f9bdd386d5dade71a78e171`)
is one, from 1997, with a 256 KiB window. ArcForge extracts its 59-byte
`qtm.txt` as cabextract and 7-Zip do. The file probably comes from
libmspack's tests, so it is not copied here. To check it, download it and
run the test that reads it:

    ARCFORGE_QUANTUM_SAMPLE=mszip_lzx_qtm.cab cargo test --locked -p arcforge-core --lib the_original_compressors_cabinet -- --ignored

That file is the only output of the original compressor tested. A
cabinet from another version of that compressor could still differ from
the encoder and description in some detail.
