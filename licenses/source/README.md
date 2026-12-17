# Corresponding dependency source

## option-ext 0.2.0

The unmodified `option-ext` dependency used by `dirs-sys` is licensed under
**MPL-2.0**, independently of ArcForge's MIT source. The complete published source
package accompanies every ArcForge binary bundle in
`licenses/source/option-ext-0.2.0.crate`. This is a gzip-compressed tar archive;
extract it with `tar -xzf option-ext-0.2.0.crate` to obtain the original Rust source,
Cargo manifests, README and `LICENSE.txt`. No source changes have been made.

Published source: <https://crates.io/api/v1/crates/option-ext/0.2.0/download>.
Upstream: <https://github.com/soc/option-ext>.
Package manifest author: Simon Ochsenreither.
SHA-256 (also the registry checksum in `Cargo.lock`): `04744f49eae99ab78e0d5c0b603ab218f515ea8cfe5a456d7629ad883a3b6e7d`.

The original MPL-2.0 text is included inside that source package and in
[the generated dependency licenses](../dependencies.md). Recipients retain all
rights to this source under MPL-2.0. ArcForge's license does not alter those rights.
The dependency remains a separate crate; its source is not copied into ArcForge
implementation files. This source distribution and notice implement the source
availability required by [MPL sections 3.1–3.3](https://www.mozilla.org/en-US/MPL/2.0/).
See also the license steward's [FAQ, questions 8 and 11](https://www.mozilla.org/en-US/MPL/2.0/FAQ/).

## cbindgen 0.29.4

`cbindgen`, also **MPL-2.0**, is a dependency of `xtask` only: `cargo xtask
library-header` uses it to write `crates/ffi/include/arcforge.h`. No ArcForge
binary bundle or library package contains it, so it has no source to
distribute here. The header it writes declares only ArcForge's own C
interface, which is MIT like the rest of the library. Its license text is in
[the generated dependency licenses](../dependencies.md).
