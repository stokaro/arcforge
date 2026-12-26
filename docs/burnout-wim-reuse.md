# burnout-wim reuse inventory

The WIM reader ([decision](decisions/wim-provider.md), [contract](wim.md))
takes its three decompressors and the layout of a directory entry from
burnout-wim. This page records what was copied and what ArcForge changed.
The [NTFS reader](disk-images.md#ntfs-1098) uses the XPRESS and LZX
decompressors as well, for files that Windows compressed on a volume.

## Pinned source

| | |
| --- | --- |
| Crate | [`burnout-wim` 3.4.1](https://crates.io/crates/burnout-wim/3.4.1) |
| Archive | `burnout-wim-3.4.1.crate`, SHA-256 `d5cb37a45c1bf7804a4e528714008ac549cf7fa8b988fe252c49fea2673a197a` |
| Revision the crate names | [`9064f205f804e8c5e43bb8c73ad3740b0d059d3d`](https://github.com/Stiven-Gjekaj/burnout/tree/9064f205f804e8c5e43bb8c73ad3740b0d059d3d) |
| License | MIT, as the published crate declares; [notice](../licenses/burnout-wim-MIT.txt) |
| Author | Stiven Gjekaj |

Use only this published crate. The upstream repository changed its license to
GPL-3.0 on 2026-12-07, so nothing from a later revision may be taken.

The LZMS decompressor is a port of wimlib code by Eric Biggers, which wimlib
itself gives under the LGPL. Its module says that Eric Biggers permitted the
port under the MIT license on 2026-11-13. That statement stays at the top of
[`lzms/mod.rs`](../crates/core/src/archive/wim/codec/lzms/mod.rs). No source
of wimlib was read or ported for ArcForge.

## Adapted files

Paths are relative to `crates/core/src/archive/wim/` and to `src/` in the
crate. All files are formatted for the 2024 edition, use American spelling,
and say where they come from.

| ArcForge file | Upstream file | Changes |
| --- | --- | --- |
| `codec/huffman.rs` | `huffman.rs` | Provenance header; `Self` in one constructor. |
| `codec/xpress.rs` | `xpress.rs` | Provenance header and module path. `compress` and what it calls are ArcForge's own. |
| `codec/lzx.rs` | `lzx.rs` | Provenance header and module path. `compress` and what it calls are ArcForge's own. |
| `codec/lzms/mod.rs` | `lzms/mod.rs` | `decompress` asks the caller now and then whether to go on, so a 64 MiB block of an ESD file can be canceled; the one-call helpers are built for tests only. |
| `codec/lzms/huffman.rs`, `tables.rs`, `x86.rs` | the same | Spelling only. |
| `codec/lzms/test_encoder.rs` | the same | Built for tests only, as upstream; small changes that Clippy asks for. |
| `metadata.rs` | `metadata.rs` | New code after the documented layout, with the fields of a directory entry as upstream names them. It adds tagged items, hard link groups, the checks against a list that leads back to itself, and the bounds of the [decision](decisions/wim-provider.md#limits). |

Everything else in that folder is ArcForge's own: the header, blob table, XML
and resource readers, split sets, the entry list, both encoders, creation,
saving, and the compatibility tests.
The crate's test images are not copied; the [fixtures](../tests/fixtures/wim/README.md)
are made by wimlib-imagex and DISM.
