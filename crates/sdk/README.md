# ArcForge library for Rust

`arcforge-sdk` is the Rust API other programs use for ArcForge's archive
operations. Programs can open, list, test, extract and create archives, build
a read-only folder index, read ranges from stored ZIP and raw TAR files,
cache decoded files for repeated reads, and delete or rename entries in a new
copy. `ZipWriter` writes a ZIP from readers to an open file or a stream. A `Job`
supplies progress, cancellation and limits. The facade provides a capability
report and one error type with stable codes. It wraps `arcforge-core`, whose
API changes with the app, and holds no UI or platform type.

[The library guide](../../docs/library.md) shows how to depend on it and use it;
`examples/archive.rs` is a small program over the whole API. The C library in
[`crates/ffi`](../ffi/README.md) is built on this crate.
