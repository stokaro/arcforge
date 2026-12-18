//! Static readers for the installer payloads of issue #105.
//!
//! Evidence, not a product. Each reader takes the whole file as a slice, finds
//! the payload through the file's own tables, and hands every member to a
//! [`Sink`]. No reader runs anything, and none searches for a magic number to
//! find its payload.

pub mod bytes;
pub mod gea;
pub mod install4j;
pub mod is_cab;
pub mod is_exe;
pub mod is_z;
pub mod lzge;
pub mod pe;
pub mod setup_factory;
pub mod sink;
pub mod wise;
pub mod zip;

/// Why a reader stopped.
#[derive(Debug)]
pub enum Error {
    /// A table, length or checksum of the file does not hold.
    Damaged(String),
    /// The file is of the family, in a form this reader does not decode.
    Unsupported(String),
    /// The output limit was reached.
    Limit,
    /// The caller canceled.
    Canceled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Damaged(what) => write!(f, "damaged: {what}"),
            Error::Unsupported(what) => write!(f, "not supported here: {what}"),
            Error::Limit => f.write_str("output limit reached"),
            Error::Canceled => f.write_str("canceled"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn damaged<T>(what: impl Into<String>) -> Result<T> {
    Err(Error::Damaged(what.into()))
}
