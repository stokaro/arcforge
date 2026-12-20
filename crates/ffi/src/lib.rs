//! The C library of ArcForge's archive operations, over the Rust facade in
//! `arcforge-sdk`. `include/arcforge.h` declares it; `docs/library.md`
//! describes the handles, ownership, threading and status codes.
//!
//! The types and the work behind each call are safe Rust in `types`. The
//! exported functions, which read the caller's pointers, are in `abi`, the
//! only module allowed unsafe code.

#[allow(unsafe_code)]
mod abi;
mod folder;
mod types;
