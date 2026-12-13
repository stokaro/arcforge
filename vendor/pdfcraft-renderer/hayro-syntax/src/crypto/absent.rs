//! ArcForge: the `crypto` module of ArcForge Unpacker Free, which has no
//! cipher code (#643). It has the types of `mod.rs`, and refuses every
//! encrypted document.

use crate::object::{Dict, ObjectIdentifier};
use alloc::vec::Vec;

/// An error that occurred during decryption.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DecryptionError {
    /// The ID entry is missing in the PDF.
    MissingIDEntry,
    /// The PDF is password-protected and no password (or a wrong one) was
    /// provided.
    PasswordProtected,
    /// The PDF has invalid encryption.
    InvalidEncryption,
    /// The PDF uses an unsupported encryption algorithm.
    UnsupportedAlgorithm,
}

#[derive(Debug, Clone)]
pub(crate) enum Decryptor {
    None,
}

#[derive(Debug, Copy, Clone)]
pub(crate) enum DecryptionTarget<'a> {
    String,
    Stream,
    NamedStream(#[allow(dead_code)] &'a str),
}

impl Decryptor {
    pub(crate) fn decrypt(
        &self,
        _id: ObjectIdentifier,
        data: &[u8],
        _target: DecryptionTarget<'_>,
    ) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
}

pub(crate) fn get(
    _dict: &Dict<'_>,
    _id: &[u8],
    _password: &[u8],
) -> Result<Decryptor, DecryptionError> {
    Err(DecryptionError::UnsupportedAlgorithm)
}
