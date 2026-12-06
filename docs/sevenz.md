# 7z archives

The desktop and CLI use the same Rust reader for standalone `.7z` archives. The reader and writer ship inside ArcForge. The Files sidebar lists `.7z` files and the Open command detects the archive by its signature.

ArcForge lists files and folders, previews entries with a recorded checksum, extracts selected entries or the full archive, and tests member CRCs and the end of each decoded block. The test checks decoded content and block framing. Packed-stream CRC records are outside this subset. Stored, LZMA and LZMA2 work in solid and non-solid blocks with one packed stream. The reader also supports one length-preserving BCJ x86, BCJ ARM64, or Delta filter after the compression coder. BCJ uses the default starting offset. Delta supports distances 1 through 256. A solid selection may require decoding earlier members. ArcForge discards that output, reports it as it goes and charges it to a nested open, keeps both the decoder and filter state between successive members, and writes selected files using shared extraction placement. The packed size of a solid block is shared, so the listing omits a packed size for individual members in that block.

The reader checks the signature and next-header ranges, and checks the memory of the decoded header and of each block's dictionary before it allocates them. A decoder takes what the data needs: an LZMA or LZMA2 dictionary larger than its block's unpacked size takes only that size, as the window never holds more than the data decoded, so `7z -md=1536m` on a small file reads with little memory. An archive the user opens, also inside another archive, has no fixed bound: the header and the blocks take what they need while it fits in the memory available, and past it nothing is decoded, the desktop asks with the amount and the CLI names `--max-memory-bytes` ([decision](decisions/decoder-memory.md), [size and work limits](reference/limits.md)). A block's need is its window with the LZMA decoder's literal tables and state, and an extraction checks the largest need of its selected blocks once, before it creates anything. The vendored parser decodes an encoded header with the same cut dictionary, reserves the decoded header once at its declared size, and refuses a header whose decoded size and decoder together are past the bound before decoding it, naming that sum. Work with a metadata budget, such as an automatic preview, keeps a header allowance of at most 2 MiB and 256 MiB for a block. The open reports the header bytes read against their total, and then the entries listed, and Cancel stops it between reads and between entries. The total is the 32-byte start header and the header the start header names; when that header is a packed one, as the bundled writer and 7-Zip write it, the packed bytes it names are added to the total as soon as that header is read (#563). It also reports how many bytes of the file it read, so a script's read limit is one budget for the open and the work after it. An automatic preview reads the header again, so the desktop holds it back and offers Load Preview when the header or the entry count is over what an open under the preview's budget accepts, or when the members before the entry in its solid block, the BCJ lookahead or the packed bytes to its end are over the preview's limits. Preview bounds compressed input and decoded output, including earlier solid members and the BCJ filter's lookahead. A limit can therefore prevent a preview whose member size alone would fit. Extract and Test honor cancellation. Extract uses the shared destination free-space reserve. Default extraction uses destination settings. The explicit metadata option restores recorded UTC modification times on verified outputs. AppleDouble `._` files follow the [macOS metadata choice](apple-double.md); an extraction that applies or leaves them out reads them first, decoding a solid block once up to the last of them.

A 7z stored in another archive, such as a ZIP or a TAR, opens through a private copy of that entry (`--inner` in the CLI), and `--open-as 7z` names it among a file's interpretations.

The list can describe entries outside this read subset. BCJ2, other filters and filter chains, encrypted content, encrypted headers, links and special records require separate coverage. Volumes as 7-Zip writes them (name.7z.001, name.7z.002, …) are numbered byte splits of one archive: they open from any part as the joined 7z, as any byte split does (#84). `arcforge-cli split` writes them from a 7z; New Archive does not offer 7z volumes. Filtered writing, solid creation, encryption and rewrite are tracked in [#78](https://github.com/stokaro/arcforge/issues/78).

[`sevenz-rust2` 0.27.0](../THIRD_PARTY_NOTICES.md#7z-parser-source) parses metadata and writes new archives. ArcForge uses a single additional accessor to check that each coder in the supported chain declares one input stream. The upstream parser already requires one output per coder. The upstream dependency enables `optimization` in the pinned `lzma-rust2` 0.26.0, which also supplies the streaming filters. ArcForge's own source keeps the workspace's unsafe-code prohibition. The installed binaries link the codecs and filters in process.

## Create a standalone 7z archive

Use File > New Archive, review the inputs and choose **7z archive** in the save panel's file types (#502). Then choose LZMA2 or Store and review the 7z archive before saving it; **Options…** in the review asks for the method again. The CLI accepts `arcforge-cli create --format 7z --output Example.7z -- InputFolder`. Level 0 stores files. Levels 1 through 9 compress each nonempty file independently with LZMA2. The default is level 5.

The writer preserves names, empty files, directories and representable modification times. It drops POSIX permissions and other filesystem-specific metadata. Links and special files are ineligible under the shared input plan. Creating a 7z is work the user started: it has no entry count, size or time limit unless the caller sets one (`--max-entries` and the other `--max-*` options of `create`), it shows progress, and Stop or Ctrl+C ends it without publishing anything. Its header, estimated before writing, takes what it needs while that fits in the memory available, as an open the user starts reads it. Its stage keeps the free-space reserve of its volume, 256 MiB or a twentieth of a volume under 5 GiB, so a create that would fill the disk stops with the shortage and publishes nothing. Creation checks the inputs while reading, reopens and verifies the staged archive, then publishes exclusively at the chosen path, as a new ZIP is published, also on FAT and exFAT, which have no hard links. A failure before publication leaves the destination and inputs intact.

## Reference fixtures

`tests/fixtures/7zip-26.06-*.hex` encodes three archives made by the official 7-Zip 26.06 writer on macOS ARM64. Each contains `Docs/Guide.txt` with `ArcForge 7z reference fixture` and a line feed, `README.txt` with `archive members stay separate` and a line feed, `Empty/`, and a zero-byte `Blank.txt`. From inside that directory, the reference commands were:

```sh
7zz a -mtm=off -mtc=off -mta=off -m0=LZMA2 -ms=on ../solid.7z Blank.txt Docs Empty README.txt
7zz a -mtm=off -mtc=off -mta=off -m0=LZMA -ms=off ../independent.7z Blank.txt Docs Empty README.txt
7zz a -mtm=off -mtc=off -mta=off -m0=Copy ../stored.7z Blank.txt Docs Empty README.txt
```

The links fixture uses `7zz a -mtm=off -mtc=off -mta=off -m0=Copy -snl links.7z alias.txt regular.txt`, where `alias.txt` is a relative symlink to `regular.txt`.

The solid filter fixtures each hold `01.dat` and `02.dat`. Repeat the
pattern for the format and truncate it independently to 4,093 and 5,009
bytes. The BCJ2 refusal fixture uses the x86 pattern and lengths 37 and 51.
Use these methods with the same 7-Zip writer.

| Fixture suffix | Pattern | Methods |
| --- | --- | --- |
| `bcj-x86` | `e8 01 00 00 00 90` | `-m0=BCJ -m1=LZMA2` |
| `bcj-arm64` | `01 00 00 94` | `-m0=ARM64 -m1=LZMA2` |
| `delta4` | Bytes 32 through 126, ascending | `-m0=Delta:4 -m1=LZMA` |
| `bcj2` | `e8 01 00 00 00 90` | `-m0=BCJ2 -m1=LZMA2` |

Pass `-mtm=off -mtc=off -mta=off -mmt=1 -mhc=off -ms=on`, the methods,
the output filename, and `01.dat 02.dat` to `7zz a`. Inspect the block
with `7zz l -slt` and check its contents with `7zz t`.

Run `cargo test -p arcforge-cli --test archive sevenz::` to check the archives through the installed command interfaces. These tests read checked-in fixtures and require no reference writer.
