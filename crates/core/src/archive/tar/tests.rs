//! TAR reading, writing and rewriting, with fixtures built at test time:
//! headers assembled here byte by byte, archives from this module's own
//! writer, and archives from the system's `tar` where one is installed.

mod apple_double;
mod converted_links;
mod detection;
mod failures;
mod fixtures;
mod headers;
mod interop;
mod large;
pub(super) mod late;
mod links;
pub(super) mod progress;
mod read;
mod retention;
mod rewrite;
mod stream_save;
mod streaming;
mod write;
