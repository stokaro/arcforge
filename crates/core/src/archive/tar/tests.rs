//! TAR reading, writing and rewriting, with fixtures built at test time:
//! headers assembled here byte by byte, archives from this module's own
//! writer, and archives from the system's `tar` where one is installed.

mod fixtures;
mod interop;
mod large;
mod read;
mod write;
