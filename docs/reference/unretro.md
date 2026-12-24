# unretro reuse inventory

The [StuffIt reader](../stuffit.md) is a port of the StuffIt modules of
unretro. The [ARJ reader](../arj.md) takes its decoders and the layout of a
header from it. This page records what was taken and what ArcForge changed.

## Pinned source

| | |
| --- | --- |
| Crate | [`unretro` 0.3.0](https://crates.io/crates/unretro/0.3.0) |
| Archive | `unretro-0.3.0.crate`, SHA-256 `b5b8d5d167956e07702ea6bc1ff0aea9cd9b9d428d2558ee5abb502b9bcf6442` |
| Revision the crate names | [`9f4eddada24be567202a789912a0df2e1ece8390`](https://github.com/rickardp/unretro/tree/9f4eddada24be567202a789912a0df2e1ece8390) |
| License | MIT OR Apache-2.0. ArcForge takes it under MIT; [notice](../../licenses/unretro-MIT.txt) |
| Author | Rickard L |

The crate is not a dependency.

## StuffIt

The `docs/stuffit/README.md` of the crate says that the
StuffIt modules were written only from the description in that folder. The
description has no code. Its authors studied another StuffIt library, version
0.1.8, and ran unar as a black box. ArcForge did not check that claim.
No source of The Unarchiver, `stuffit`, `arc-mac` or `newtua-core` was read
for the port.

Paths are relative to `crates/core/src/archive/views/mac/stuffit/` and to
`src/formats/macintosh/sit/` in the crate. The code was written for ArcForge's
streams after the crate's modules and its description, so no file is a copy.
The tables are.

| ArcForge file | Upstream file | Changes |
| --- | --- | --- |
| `fork.rs` | `bits.rs`, `crc.rs`, parts of `mod.rs` | Packed bytes come from the source in parts of 32 KiB, and unpacked bytes go out in such parts. Checks for Cancel and the output limits in between. The reason why a fork is not read is kept and names the fork. |
| `runs.rs` | `rle.rs` | Works on the stream. |
| `lzw.rs` | `lzw.rs` | Works on the stream, with a table that never grows. |
| `huffman.rs` | `huffman.rs` | Works on the stream. |
| `lz.rs`, `lz_tables.rs` | `method13.rs` | A window of 64 KiB in place of the whole output. The tables are the same numbers. |
| `deflate.rs` | part of `mod.rs` | `flate2`, which ArcForge has, on the stream. |
| `arsenic.rs` | `arsenic.rs` | One block at a time, sent on as it is unsorted. The size of the fork bounds the block. |
| `classic.rs` | `classic.rs`, `names.rs` | Reads one header at a time. Dates and Finder flags are kept, and folders are listed. |
| `five.rs` | `sit5.rs`, `names.rs` | The same. The first entry is where the header says, so archives from Windows, which have it at 100, open. Comments, dates and Windows attributes are kept. Links that lead back, and entries that overlap, end the list with a warning. |
| `mod.rs` | parts of `mod.rs` | ArcForge's own, but for the order in which the two containers are tried. |

The crate drops a resource fork that is no valid resource map. ArcForge keeps
every resource fork.

The tests use the worked examples and the test streams of the description. The
archives in [`tests/fixtures/stuffit`](../../tests/fixtures/stuffit/README.md)
are not from the crate.

## ARJ

The crate holds a whole archive and each decoded file in memory, and has no
cancellation. Paths are relative to `crates/core/src/archive/arj/` and to
`src/` in the crate.

| ArcForge file | Upstream file | Changes |
| --- | --- | --- |
| `decode.rs` | `formats/dos/arj.rs`: the bit reader, the Huffman tables, `decode_huffman` and `decode_fastest` | Bits come from a bounded reader with limits and cancellation. Output goes through a 64 KiB window in pieces, which is in `members/window.rs` for other readers too. A match that reaches back before the start of the file is an error. |
| `format.rs` | `formats/dos/arj.rs`: the constants, the fields of a header and the check of its CRC-32 | Headers are read one at a time from the source, within the archive's length and limits on their number. Extended headers are skipped with their own check of the length. |
| `tests.rs` | the header and bit stream builders in the same file | Rewritten for ArcForge's session and errors. |

The rest of the folder is ArcForge's own: the list, the names, dates and
comments, the refusals, damage reports, and the session that it shares with
other readers.

No source of the GPL `arj` program and none of `unarc-rs` was read or copied.
The fixtures are archives that the `arj` program wrote from data this project
made; [ARJ archives](../arj.md#tests) says how.
