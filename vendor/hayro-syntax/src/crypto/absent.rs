//! ArcForge: the `crypto` module of ArcForge Unpacker Free, which has no cipher code (#643). It
//! has the types of `mod.rs` and refuses every encrypted document.

use crate::object::{Dict, ObjectIdentifier};
use alloc::vec::Vec;

/// An error that occurred during decryption.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DecryptionError {
    /// No password or a wrong one was provided.
    PasswordProtected,
    /// The PDF has invalid encryption.
    InvalidEncryption,
    /// The PDF uses an unsupported encryption algorithm.
    UnsupportedAlgorithm,
}

impl core::fmt::Display for DecryptionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "encrypted documents are not supported")
    }
}

impl core::error::Error for DecryptionError {}

/// No document has one.
#[derive(Debug, Clone)]
pub(crate) enum Decryptor {}

#[derive(Debug, Copy, Clone)]
pub(crate) enum DecryptionTarget<'a> {
    String,
    Stream,
    Named(#[allow(dead_code)] &'a [u8]),
}

impl Decryptor {
    pub(crate) fn new(
        _dict: &Dict<'_>,
        _id: &[u8],
        _password: &[u8],
    ) -> Result<Self, DecryptionError> {
        Err(DecryptionError::UnsupportedAlgorithm)
    }

    pub(crate) fn set_metadata_id(&mut self, _id: ObjectIdentifier) {
        match *self {}
    }

    pub(crate) fn decrypt(
        &self,
        _id: ObjectIdentifier,
        _data: &[u8],
        _target: DecryptionTarget<'_>,
    ) -> Option<Vec<u8>> {
        match *self {}
    }
}
