# StormLib reuse inventory

The reader of [MPQ archives](../game-engines.md#mpq) follows StormLib. This page
records what was taken and what ArcForge changed. Paths are relative to
`crates/core/src/archive/engines/mpq`.

## Pinned source

| | |
| --- | --- |
| Repository | [ladislav-zezula/StormLib](https://github.com/ladislav-zezula/StormLib) |
| Revision | [`d60b7e6d3501474f4d92c7b9c752a37e78385f67`](https://github.com/ladislav-zezula/StormLib/tree/d60b7e6d3501474f4d92c7b9c752a37e78385f67) |
| License | MIT, [text](../../licenses/stormlib-MIT.txt) |
| Copyright | (c) 1999-2013 Ladislav Zezula |

ArcForge does not link StormLib, and no C or C++ code is in ArcForge. StormLib
has libraries of other authors in the same repository. ArcForge takes nothing
from them.

## What was taken

| File | From | Changes |
| --- | --- | --- |
| `huffman.rs` | `src/huffman/huff.cpp`: the weights of the nine kinds of data, and the decoder | Written in Rust with the tree in arrays. Damaged data ends with an error, where the source has assertions. The table for short codes and the encoder are not ported. |
| `adpcm.rs` | `src/adpcm/adpcm.cpp`: the two tables and `DecompressADPCM` | Written in Rust for slices. The encoder and the coding of the StarCraft beta are not ported. |

These parts have code of ArcForge and follow the layout and the order of steps
that StormLib has:

| File | Follows |
| --- | --- |
| `table.rs`, `later.rs` | `src/SBaseFileTable.cpp`: the headers, the classic tables, and the bit fields of HET and BET |
| `crypt.rs` | `src/SBaseCommon.cpp`: the hash of a name, the cipher and the key of a file |
| `codec.rs` | `src/SCompression.cpp`: the order of the methods, and the start of LZMA data. `src/sparse/sparse.cpp`: the meaning of a control byte |
| `checks.rs` | `src/SFileAttributes.cpp`, `src/SFileVerify.cpp`: the sizes that `(attributes)` can have, and which checksums stand for none |

The hash of a name in `later.rs` is `hashlittle2` of Bob Jenkins'
[lookup3](https://burtleburtle.net/bob/c/lookup3.c), which is in the public
domain. PKWARE data is read by the decoder of the
[InstallShield archives](installshield.md).

## Fixtures

The programs in `research/game-archives` that link StormLib wrote the MPQ files
in `tests/fixtures/game-engines`: `make_mpq.c`, `make_more_mpq.c` and
`wrap_mpq.py`. `list_mpq.c` read them back.
