# Large ZIP64 verification

The tests below use ArcForge source `9855ce5a77bcd58a7eb4f0d4e34586df8d04a46a`
and Rust 1.100.1. They cover headless ZIP creation and editing for [#93](https://github.com/stokaro/arcforge/issues/93).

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

| Supported target | Evidence for this source |
| --- | --- |
| macOS ARM64 | macOS 27.2.1 on APFS. All 889 tests in `cargo xtask check` passed. The large-offset, high-count, and large logical file cases ran locally. |
| macOS x86-64 | Large writes pending on this architecture. |
| Linux x86-64 | Debian 12 Linux container. The large-offset and high-count checks with Python’s ZIP reader passed, along with the real ENOSPC test. |
| Linux ARM64 | Large writes pending on this architecture. |
| Windows x86-64 | The GNU-target CLI ran the large-offset and high-count checks with Python 3.13.11 in a Windows Server Core 2022 Hyper-V container under ContainerUser. The CLI and its tests cross-check for MSVC. Large writes with the packaged MSVC binary are pending. |
| Windows ARM64 | The CLI and its tests cross-check for MSVC. Large writes pending on this architecture. |

The workspace gate also passed cooperative cancellation before publication and
a concurrent source change before commit. Those tests use small fixtures.
The evidence covers CLI archive operations. Desktop jobs currently use the fixed
default write limits. [#243](https://github.com/stokaro/arcforge/issues/243)

## Reproduce

Use a new evidence directory. The script checks both offsets and counts with
Python's ZIP reader and reads fixed headers separately to verify the raw ZIP64
fields. The output archives require about 12 GiB of peak working space. The
temporary input can require another 4 GiB on a filesystem without sparse files.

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
