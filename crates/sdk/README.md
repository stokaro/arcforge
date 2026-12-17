# ArcForge library for Rust

`arcforge-sdk` is the Rust API other programs use for ArcForge's archive
operations: open and list, test, extract, create, and delete or rename entries
into a new copy, with progress, cancellation and limits on a `Job`, a capability
report and one error type with stable codes. It wraps `arcforge-core`, whose own
API changes with the app, and holds no UI or platform type.

[The library guide](../../docs/library.md) shows how to depend on it and use it;
`examples/archive.rs` is a small program over the whole API. The C library in
[`crates/ffi`](../ffi/README.md) is built on this crate.
