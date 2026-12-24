# chm-rs reuse inventory

The [CHM reader](../chm.md) takes the layout of the headers, the directory
and the compressed section from chm-rs. This page records what was copied
and what ArcForge changed.

## Pinned source

| | |
| --- | --- |
| Crate | [`chm-rs` 0.3.0](https://crates.io/crates/chm-rs/0.3.0) |
| Archive | `chm-rs-0.3.0.crate`, SHA-256 `b741c3aff2893635ddadfc0b07c7242183afd29f4350c135063eb6d6f1f55f07` |
| Revision the crate names | [`9f5893c49c6faffe7694cbb04fa14fd0fdbd60f7`](https://github.com/dottedmag/chm-rs/tree/9f5893c49c6faffe7694cbb04fa14fd0fdbd60f7) |
| License | Apache-2.0 OR LGPL-2.1-or-later; ArcForge takes Apache-2.0, [text](../../licenses/chm-rs-Apache-2.0.txt) |
| Copyright | © 2026 Mikhail Gusarov |

## Why it is not a dependency

chm-rs decodes with `lzxd`, as ArcForge does for cabinets, and reads a file
from the last point where the decoder starts anew. ArcForge ports that part.
The crate itself does not fit:

- `lzxd` can panic on damaged data. chm-rs calls it without a guard, and
  under a lock that a panic leaves unusable.
- It reads the whole directory with no limit on entries or memory, and keeps
  a record and a search key for each part of each path.
- Its source and its one decoder are fixed when a file opens, so an operation
  cannot have its own limits and its own Cancel.
- It does not tell the size of the LZX window, which ArcForge compares with
  the memory a decoder may use.

## Adapted files

Paths are relative to `crates/core/src/archive/chm/` and to `src/` in the
crate.

| ArcForge file | Upstream file | Changes |
| --- | --- | --- |
| `format.rs` | `directory.rs`: `parse`, `parse_listing`, `encint` and `is_internal_path` | Pages are read within limits on entries, metadata and bytes read. A chain of pages that leads back to itself is found by its length and not by a set of page numbers. A version that is not read is refused by name. A name without a slash at its start is listed; chm-rs counts it as internal. |
| `lzx.rs` | `compression.rs` | The decoder and its last frame belong to one operation. A panic of `lzxd` becomes an error, and the decoder is dropped. A cancel and the limits are checked at each frame. The size of a frame is compared after decoding. When the last frame does not decode to 32 KiB, it is tried again with the shorter size that the table gives. |

The rest of the folder is ArcForge's own: the list, the title and language,
the damage reports, the tests, and the session that it shares with the ARJ
reader.

No source of CHMLib and none of 7-Zip was read or copied.
