# InstallShield reuse inventory

The [InstallShield readers](../installshield.md) follow the work of other
projects. This page records what was ported, what only served as a description,
and what ArcForge changed. Paths are relative to
`crates/core/src/archive/installshield/`.

## Pinned sources

| Source | Revision | License | Used for |
| --- | --- | --- | --- |
| [twogood/unshield](https://github.com/twogood/unshield) | `6f14d7a7a8273ba0fffb21bfd4d0c3736c4eb9ce` | MIT, [text](../../licenses/unshield-MIT.txt) | `cab/header.rs`, `cab/set.rs`, `cab/data.rs` |
| [lifenjoiner/ISx](https://github.com/lifenjoiner/ISx) 0.3.11 | `3c4177ddd0519244490ff8e78d380110c8dacdc8` | MIT, [text](../../licenses/ISx-MIT.txt) | `setup/layout.rs`, `setup/mod.rs` |
| [`blast.c` 1.3](https://github.com/madler/zlib/tree/v1.3.1/contrib/blast) by Mark Adler | as in wfr/unshieldv3 `4e5700fb97ba9f0338b49c1031834ce42177f265`, SHA-256 `1ab3e479d342bfc144167b808fb00142264bc50f24a110ca88cc774e351c218e` | zlib, [text](../../licenses/blast-Zlib.txt) | `dcl.rs` |
| [agrif/unshield](https://github.com/agrif/unshield) 0.2.0 | `118bc362b576f68ac4fad59237585aa8cc541bc9` | MIT, [text](../../licenses/agrif-unshield-MIT.txt) | `z.rs`, `demo.z` |

## Adapted files

| ArcForge file | Upstream | Changes |
| --- | --- | --- |
| `cab/header.rs` | `lib/cabfile.h`, `lib/file.c`, `lib/file_group.c`, `lib/helper.c`: the fields of the header, the records and the file groups, and how a version word is read | Every offset is checked against the list, which is read once within the metadata limit. Links lead to earlier records only, and each is followed one step. Damaged groups are a warning and leave the files listed. |
| `cab/set.rs` | `lib/cabfile.h`, `lib/file.c`: the header of a volume, and which volume has a file | Files are found through the resolver that all sets share, or beside the set in the archive around it. |
| `cab/data.rs` | `lib/file.c`: the obfuscation, the chunks of Deflate, and split files | Decoded in pieces of 64 KiB with cancellation. The parts of a split file must add up to its size. Chunks without lengths are recognized from the data and need no option. Unknown flags are refused. |
| `setup/layout.rs` | `ISx.c`: the fields of the header, of the two kinds of records and of the plain list, and the key made from a name | Records are read one after another, and every length is checked against the end of the file or its signature. The plain list is taken only when it ends there. PackageForTheWeb and the list with coded names are not in ISx; they are described in the [research](../research/installers.md). |
| `setup/mod.rs` | `ISx.c`: `decode_byte`, `decode_data` and the blocks of 1,024 bytes | Decoded in pieces with cancellation and output limits. The Adler-32 of a zlib stream is compared. A flag that is not known is a warning. |
| `dcl.rs` | `blast.c`: the lengths of the three codes, the base lengths and extra bits, and the steps of `decomp` | An altered version in Rust. It reads from a bounded stream with limits and cancellation and writes through the 64 KiB window that the ARJ reader uses too. Codes are looked up in tables in place of one bit at a time. The size of the file is known, and a stream that gives more or less is an error. |
| `z.rs` | agrif/unshield `src/format.rs`: the fields of the header and of the two kinds of records | The table is read in order within limits on entries and memory. Every offset and length is checked against the archive. Folders without files are kept. A damaged record ends the list with a reason. |

## Descriptions only

- [wfr/unshieldv3](https://github.com/wfr/unshieldv3)
  `4e5700fb97ba9f0338b49c1031834ce42177f265` (Apache-2.0) names the header fields
  that tell the volumes of a split archive apart, and the flag of a stored
  file. No code was taken. The fixtures `medium.Z` and `stored.Z` are its test
  archives, unchanged.

## Why `explode` is not a dependency

The crate [`explode` 0.1.2](https://crates.io/crates/explode/0.1.2) (MIT) is
the newest one, from August 2020. It decodes the same method and streams with a
small window. It reads one bit at a time, builds its tables with `unsafe` code,
and brings one more crate with it. The decoder here is about 200 lines.
