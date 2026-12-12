#[cfg(feature = "aes256")]
mod aes;
mod password;

/// ArcForge: the AES-256 decoder of a 7z coder, for a caller that builds
/// its own chain of decoders.
#[cfg(feature = "aes256")]
pub use aes::Aes256Sha256Decoder;
#[cfg(feature = "aes256")]
pub(crate) use aes::*;
pub use password::*;
