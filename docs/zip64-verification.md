# Large ZIP64 verification

The initial boundary tests used ArcForge source
`9855ce5a77bcd58a7eb4f0d4e34586df8d04a46a` and Rust 1.100.1. They cover
headless ZIP creation and editing. [#93](https://github.com/stokaro/arcforge/issues/93)

## Boundary results

| Case | Result |
| --- | --- |
| Stored archive | The file was 4,294,967,812 bytes on macOS. The second and third local records started at offsets 4,294,967,295 and 4,294,967,393. Their central records used a ZIP64 offset and version 4.5 or higher. |
| Save As | The tail entry acquired its new name. The retained offsets, local headers, descriptors, central attributes and other nonstructural fields matched, and the source archive's SHA-256 matched the value before Save As. |
| In-place Save | Shortening the first name by one byte moved the second record to 4,294,967,294 and removed its ZIP64 offset field. The third record moved to 4,294,967,392 and kept a ZIP64 offset. The independent reader checked every payload's CRC and SHA-256 in both outputs. |
| Read budget | A 5 GiB archive-read allowance aborted an in-place rename. The original bytes and destination directory contents were the same afterward. |
| Entry count | Creation produced 65,535 and 65,537 records, including the input directory. The verifier checked the exact footer and every CRC. A separate rewrite reduced the count from 65,536 to 65,535, then to 65,534, where the classic footer fit again. |
| Large logical file | A 4,294,967,313-byte file was created with Deflate and read back independently on macOS. Both entry headers declared at least version 4.5. The CLI's peak resident size was 7,651,328 bytes. A separate measured 4,294,967,820-byte Stored rewrite peaked at 7,143,424 bytes. |
| Full staging volume | An in-place rewrite in an 8 MiB Linux tmpfs ran out of space while staging a copy of a roughly 6 MiB Stored archive. The CLI reported `outcome: unchanged`. The original SHA-256 and CRC matched, and the directory had no extra entries after the error. |

## Platform coverage

The packaged columns show checks for the materialized offset, entry count,
and read-budget failure at
`c6b6f4297f78c4b01a54957ad26aa795e2944848`. The initial evidence column
retains the additional environments and cases for the starting revision.

| Target | Initial evidence | Packaged offset and entry count |
| --- | --- | --- |
| macOS ARM64 | macOS 27.2.1 on APFS. All 889 tests in `cargo xtask check` passed. The large-offset, high-count, and large logical file cases ran locally. | [Passed](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147650790931) |
| macOS x86-64 | — | [Passed](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147650790837) |
| Linux x86-64 | Debian 12 container. The Python reader passed the large-offset and high-count checks, and the staging probe reached ENOSPC. | [Passed](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147650790947) |
| Linux ARM64 | — | [Passed](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147650790760) |
| Windows x86-64 MSVC | The GNU CLI passed both materialized checks with Python 3.13.11 in Windows Server Core 2022 under ContainerUser. The CLI and tests cross-checked for MSVC. | [Passed](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147650790955) |
| Windows ARM64 MSVC | The CLI and tests cross-checked for MSVC. | [Passed](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147650790965) |

The workspace gate also passed cooperative cancellation before publication and
a concurrent source change before commit. Those tests use small fixtures.
The evidence covers CLI archive operations. The desktop carries its ZIP write
profile (No Limits by default, or an explicit Standard or Large Archives)
through input planning, review and writing.
The native capture suite records the system ZIP Write Limits dialog on macOS,
Windows and Linux. [#243](https://github.com/stokaro/arcforge/issues/243)

## Packaged conformance

The six-target CI matrix runs the independent Python reader against each
unpacked package. Its `zip-write-evidence-<target>` artifact binds the
results to the package hash, source commit, and native target. The regular
suite verifies signed and unsigned 64-bit descriptors declared only in the
central directory, refusal when the CRC or either size disagrees, preservation
of a locator-shaped comment and its real ZIP64 footer, and exact headers for
small replacements. The `raw_export` report records the packaged
`export-entry` command with an empty PATH. Python creates a ZIP with two
same-name binary members and independently reads each by record index. The
packaged CLI exports each exact payload by entry ID and records its SHA-256,
rejects a stale view and an occupied destination, and preserves the source.
The core suite exercises the shared read and time budgets across source
revalidation and verifies that a failed retry leaves the original and
destination directory intact.

The [raw-export package run](https://github.com/stokaro/arcforge/actions/runs/48060533577)
passed on all six native targets at `37266ece192963b42329d6c0aaaf11eb2a37e3f2`.
Every report records two distinct entry IDs with verified CRCs, hashes of
both exported payloads, rejection of a stale revision and an occupied
destination, and an unchanged source ZIP.

The [large ZIP64 package run](https://github.com/stokaro/arcforge/actions/runs/48058622815)
passed on macOS, Linux, and Windows MSVC, each on ARM64 and x86-64.
The six reports bind a clean package at `6b104c77839527cabc752ceb66a3b90db162c2e8`
to its native target. Each records 65,537 entries, a 4,294,967,812-byte
source archive, the last local record at byte 4,294,967,393, and an
unchanged source with no staging file after the forced read-budget
failure. The run covers the materialized offset and entry-count cases.
The large logical file and disk-full cases have the separate coverage
listed above.

The [aggregate release verification](https://github.com/stokaro/arcforge/actions/runs/48115141272/job/147692730454)
ran `verify-release --large-zip64` against the six native bundles from
clean source `c6b6f4297f78c4b01a54957ad26aa795e2944848`. It verified all 18
assets and required both materialized ZIP64 reports for every target.
The six native jobs also passed the split ZIP fixture regressions. Each
shipped CLI opened the reference set from every volume, verified preview
and extraction payload bytes, diagnosed missing and refused sidecars, and
kept the input set unchanged. The [format inventory](formats.md#zip-zip) records
the six targets for split ZIP reads.

Run the materialized offset and entry-count cases with the CI workflow's
`large_zip64` checkbox. The same cases can run against a local native package.

```sh
cargo xtask package
cargo xtask verify-package --zip-write-evidence target/zip64-bundle-proof --large-zip64
```

The package check uses the installed `python3` on macOS and Linux and
`python` on Windows. The evidence directory must be new. The large-offset
run requires at least 9 GiB free before starting and keeps the final
in-place archive. All inputs are synthetic. Physical offset, count and
logical entry-size checks have separate evidence.

## Rejection checks on delivered bundles

The ARM64 macOS verifier at `f739a882117ca20826b07e022c78d2727498ee82`
accepted the unmodified package against its clean source
`add829cd0adaebf81b4c2ce42d963e7626836971`. Five copies with a freshly
computed archive checksum each exited 1 when checked by the same verifier.
Both downloaded packages kept their original bytes.
[ARM64 package](https://github.com/stokaro/arcforge/actions/runs/48094846779/artifacts/16184652673) ·
[Intel package](https://github.com/stokaro/arcforge/actions/runs/48094846779/artifacts/16189723348)

| Change to the ARM64 bundle | Rejection |
| --- | --- |
| Remove the standalone CLI, keeping the copy inside the app | Bundle layout reports the missing CLI. |
| Replace the standalone CLI with the Intel executable from the same source | Executable architecture check rejects the Intel Mach-O. |
| Set the top-level `BUILD-INFO.json` version to `0.0.0` | Source, version, and target metadata check rejects the new version. |
| Append one line to the top-level `THIRD_PARTY_NOTICES.md` | The delivered notice differs from the original source. |
| Replace both CLI copies with an ARM64 executable linked to a test library, and omit the library | The native CLI smoke check reports the loader error. |

Each negative case began with a copy of the successful evidence JSON.
The verifier removed that stale file and left no replacement when the check
failed. To replay, run `xtask verify-package --target aarch64-apple-darwin
--directory DIR` from the package's source checkout. Give the unmodified
bundle and each variant a separate output directory. Preserve the archive
name and per-file modes when repacking, regenerate the archive's SHA-256
sidecar, and copy the successful evidence beside each variant before running
the check. For the runtime case, the ARM64 fixture first ran successfully
beside its test library. The altered package kept both CLI copies identical,
and the verifier reached `--version` before the macOS loader rejected the
missing library.

## Reproduce

Use a new evidence directory. The script checks both offsets and counts with
Python's ZIP reader and reads fixed headers separately to verify the raw ZIP64
fields. The materialized offset check keeps up to two full-size fixture files
at once. It requires at least 9 GiB free before starting.

```sh
cargo build --locked -p arcforge-cli
python3 -B scripts/verify_zip_creation.py --cli target/debug/arcforge-cli \
  --directory target/zip64-proof --large-offset --entry-count
```

Append `--large-entry` on a host with verified sparse-file support to run the
compressed file-size cases as well. On Windows pass the path to `arcforge-cli.exe`
and use the offset and count switches. See the [ZIP contract](zip-browser.md#verify-new-zip-creation)
for the verified limits and fixture options.

For the Linux space-failure probe, mount a fresh 8 MiB test filesystem and
create a roughly 6 MiB Stored ZIP called `original.zip` in its root with one
file called `large.txt`. Run the following command with that directory as the
working directory. Check that it exits with code 4 and the disk-full error,
then compare the original SHA-256 and directory entries.

```sh
arcforge-cli rename original.zip --entry 0 --name renamed.txt --in-place --json
```
