# lhasa reuse inventory

The [LHA reader](../lha.md) decodes the files of LHARK with a port of code
from lhasa. This page records what was taken and what ArcForge changed.

## Pinned source

| | |
| --- | --- |
| Project | [lhasa](https://github.com/fragglet/lhasa) |
| Revision | [`75ed83559f23e9538e0045c62f53f77ab03d03d6`](https://github.com/fragglet/lhasa/tree/75ed83559f23e9538e0045c62f53f77ab03d03d6), 2026-06-17 |
| `lib/lk7_decoder.c` | SHA-256 `055f4bca198fba2289885f198ef4638dc5fe7cd215e975d5eff121ff1f7dc070` |
| `lib/lh_new_decoder.c` | SHA-256 `ce73cf813c60b49a3be9a2af010a9a051631e3c3a194a172893c4f12fdeb26c6` |
| License | ISC; [notice](../../licenses/lhasa-ISC.txt) |
| Author | Simon Howard |

lhasa is not a dependency, and no part of it is built or run.

## Ported files

| ArcForge file | Upstream files | Changes |
| --- | --- | --- |
| `crates/core/src/archive/lha/lhark.rs` | the LHARK parts of `lib/lk7_decoder.c` and `lib/lh_new_decoder.c` | Written in Rust as a stream that fills the caller's buffer. The bit reader and the code trees are those of `delharc`. A code or a table size out of range is an error with a reason. |

lhasa takes a file for one of LHARK when its header has level 1, the method
`-lh7-` and a space for the system. Its author says that nothing reliable
tells the two methods apart. ArcForge uses that mark only to choose which
method to try first, and the CRC-16 decides.

## delharc

The other methods come from the [`delharc`](https://crates.io/crates/delharc/0.8.0)
crate, which is a dependency. Its README says that its decoders are based on
lhasa, so lhasa's notice is included for them as well.

## Test archives

The archives in
[`tests/fixtures/lhasa-lha`](../../tests/fixtures/lhasa-lha/README.md) are from
the `test/archives` folder of the same revision.
