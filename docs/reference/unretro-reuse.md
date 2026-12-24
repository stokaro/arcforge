# unretro reuse inventory

The [ARJ reader](../arj.md) takes its decoders and the layout of a header
from unretro. This page records what was copied and what ArcForge changed.

## Pinned source

| | |
| --- | --- |
| Crate | [`unretro` 0.3.0](https://crates.io/crates/unretro/0.3.0) |
| Archive | `unretro-0.3.0.crate`, SHA-256 `b5b8d5d167956e07702ea6bc1ff0aea9cd9b9d428d2558ee5abb502b9bcf6442` |
| Revision the crate names | [`9f4eddada24be567202a789912a0df2e1ece8390`](https://github.com/rickardp/unretro/tree/9f4eddada24be567202a789912a0df2e1ece8390) |
| License | MIT OR Apache-2.0; ArcForge takes MIT, [notice](../../licenses/unretro-MIT.txt) |
| Copyright | (c) 2025 Rickard L |

The crate is not a dependency. It holds a whole archive and each decoded file
in memory, and has no cancellation.

## Adapted files

Paths are relative to `crates/core/src/archive/arj/` and to `src/` in the
crate.

| ArcForge file | Upstream file | Changes |
| --- | --- | --- |
| `decode.rs` | `formats/dos/arj.rs`: the bit reader, the Huffman tables, `decode_huffman` and `decode_fastest` | Bits come from a bounded reader with limits and cancellation. Output goes through a 64 KiB window in pieces. A match that reaches back before the start of the file is an error. |
| `format.rs` | `formats/dos/arj.rs`: the constants, the fields of a header and the check of its CRC-32 | Headers are read one at a time from the source, within the archive's length and limits on their number. Extended headers are skipped with their own check of the length. |
| `tests.rs` | the header and bit stream builders in the same file | Rewritten for ArcForge's session and errors. |

The rest of the folder is ArcForge's own: the list, the names, dates and
comments, the refusals, damage reports, and the session that it shares with
other readers.

No source of the GPL `arj` program and none of `unarc-rs` was read or copied.
The fixtures are archives that the `arj` program wrote from data this project
made; [ARJ archives](../arj.md#tests) says how.
