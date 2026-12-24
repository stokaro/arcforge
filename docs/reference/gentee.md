# Gentee reuse inventory

The reader of [CreateInstall setups](../setup-programs.md#createinstall)
follows the sources of the Gentee language, whose launcher and archive
CreateInstall uses. This page records what was taken and what ArcForge changed.
Paths are relative to `crates/core/src/archive/installers`.

## Pinned source

| | |
| --- | --- |
| Repository | [gentee/c-gentee](https://github.com/gentee/c-gentee) |
| Revision | [`f231d698ef7ed54406888619427db7432dccec0e`](https://github.com/gentee/c-gentee/tree/f231d698ef7ed54406888619427db7432dccec0e) |
| License | MIT, [text](../../licenses/gentee-MIT.txt) |
| Copyright | (c) 2006-2014 The Gentee Group |

No C or Gentee code is in ArcForge. The PPMd coder in the same repository has
another author, and ArcForge takes nothing from it.

## What was taken

| File | From | Changes |
| --- | --- | --- |
| `lzge.rs` | `src/projects/gea/LZGE`, `src/projects/gea/Huffman`: the codes, the tables of lengths and offsets, and the decoder | Written in Rust. It reads forward from a bounded stream and gives the output on in pieces, with cancellation. Code lengths, distances and sizes are checked. No tables are shared. The encoder is not ported. |
| `createinstall.rs` | `launcher.c`: the record of the launcher. `geacommon.g`, `gead.g`, `geadfile.g`: the header of the archive, the table of files and the headers of blocks | The sources have version 1 of the archive. The 64-bit fields of version 2 are by observation; see the [research](../research/installers.md). Every offset and length is checked against the file. |

The test in `lzge.rs` has a small encoder of its own, which writes only what the
tests need.

## Fixture

`tests/fixtures/installers/createinstall.exe` is written by
`research/installers/make_fixtures.py`. One of its files has data that the
encoder of the same revision packed; the
[README](../../research/installers/README.md) says how it was built.
