//! The provider conformance harness (#43).
//!
//! One declarative manifest, `tests/fixtures/conformance-manifest.json`,
//! lists every provider's reference fixtures with the entries an independent
//! reader found in them, the negative cases derived from those fixtures, and
//! the write cases with the independent reader that checks each output. The
//! harness runs every registered provider through the same operations and
//! the same negative cases, so a provider cannot ship an operation that the
//! shared checks skip. `docs/conformance.md` describes the manifest, the
//! report the harness writes and how the support records use it.
//!
//! The harness adds to the per-provider tests; it does not replace them.

mod manifest;
mod mutate;
mod readers;
mod report;
mod run;
mod tests;
