# 7z archives

The desktop and CLI use the same Rust reader for standalone `.7z` archives. The reader and writer ship inside ArcForge. The Files sidebar lists `.7z` files and the Open command detects the archive by its signature.

ArcForge lists files and folders, previews entries with a recorded checksum, extracts selected entries or the full archive, and tests member CRCs and the end of each decoded block. The test checks decoded content and block framing. Packed-stream CRC records are outside this subset. Stored, LZMA and LZMA2 work in single-coder solid and non-solid blocks. A solid selection may require decoding earlier members. ArcForge discards that output, keeps the current decoder between successive members, and writes selected files using shared extraction placement. The packed size of a solid block is shared, so the listing omits a packed size for individual members in that block.

The reader checks the signature and next-header ranges and caps header-buffer and payload dictionary allocations separately. The header allowance is at most 2 MiB and the payload dictionary allowance is 128 MiB. A single LZMA coder with the bundled writer's descriptor can use its preset's 8 MiB dictionary while keeping the same header-size allowance. Preview bounds compressed input and decoded output, including any earlier solid members. Extract and Test honor cancellation. Extract uses the shared destination free-space reserve. Default extraction uses destination settings. The explicit metadata option restores recorded UTC modification times on verified outputs.

The list can describe entries outside this read subset. Filter chains, encrypted content, encrypted headers, split volumes, links and special records require separate coverage. Solid creation, encryption and rewrite are tracked in [#78](https://github.com/stokaro/arcforge/issues/78).

`sevenz-rust2` 0.27.0 parses metadata and writes new archives. Its upstream dependency enables `optimization` in the already pinned `lzma-rust2` 0.26.0. ArcForge's own source keeps the workspace's unsafe-code prohibition. The installed binaries link the codecs and do not call the 7-Zip command line tool.

## Create a standalone 7z archive

Use File > New Archive and choose 7z Archive. Choose LZMA2 or Store and review the inputs before selecting the destination. The CLI accepts `arcforge-cli create --format 7z --output Example.7z -- InputFolder`. Level 0 stores files. Levels 1 through 9 compress each nonempty file independently with LZMA2. The default is level 5.

The writer preserves names, empty files, directories and representable modification times. It drops POSIX permissions and other filesystem-specific metadata. Links and special files are ineligible under the shared input plan. Creation checks the inputs while reading, reopens and verifies the staged archive, then publishes exclusively at the chosen path. A failure before publication leaves the destination and inputs intact.

## Reference fixtures

`tests/fixtures/7zip-26.06-*.hex` encodes three archives made by the official 7-Zip 26.06 writer on macOS ARM64. Each contains `Docs/Guide.txt` with `ArcForge 7z reference fixture` and a line feed, `README.txt` with `archive members stay separate` and a line feed, `Empty/`, and a zero-byte `Blank.txt`. From inside that directory, the reference commands were:

```sh
7zz a -mtm=off -mtc=off -mta=off -m0=LZMA2 -ms=on ../solid.7z Blank.txt Docs Empty README.txt
7zz a -mtm=off -mtc=off -mta=off -m0=LZMA -ms=off ../independent.7z Blank.txt Docs Empty README.txt
7zz a -mtm=off -mtc=off -mta=off -m0=Copy ../stored.7z Blank.txt Docs Empty README.txt
```

The links fixture uses `7zz a -mtm=off -mtc=off -mta=off -m0=Copy -snl links.7z alias.txt regular.txt`, where `alias.txt` is a relative symlink to `regular.txt`.

Run `cargo test -p arcforge-cli --test archive sevenz::` to check the archives through the installed command interfaces. These tests read checked-in fixtures and require no reference writer.
