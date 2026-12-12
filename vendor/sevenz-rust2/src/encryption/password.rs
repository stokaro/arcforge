use std::sync::Arc;
#[cfg(feature = "aes256")]
use std::sync::{Mutex, PoisonError};

use crate::ByteWriter;

/// A password used for password protected, encrypted files.
///
/// Use [`Password::empty()`] to create an empty password when no
/// password is used.
///
/// You can convert strings easily into password using the Into/From traits:
///
/// ```rust
/// use sevenz_rust2::Password;
///
/// let password: Password = "a password string".into();
/// ```
#[derive(Default, Clone)]
pub struct Password(Arc<PasswordData>);

#[derive(Default)]
struct PasswordData {
    bytes: Vec<u8>,
    #[cfg(feature = "aes256")]
    key: Mutex<Option<CachedKey>>,
}

#[cfg(feature = "aes256")]
struct CachedKey {
    cycles: u8,
    salt: Vec<u8>,
    bytes: [u8; 32],
}

#[cfg(feature = "aes256")]
impl Drop for CachedKey {
    fn drop(&mut self) {
        self.bytes.fill(0);
        std::hint::black_box(&mut self.bytes);
    }
}

impl PartialEq for Password {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

/// ArcForge: never print the password.
impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(<redacted>)")
    }
}

impl Password {
    /// Creates a new [`Password`] from the given password string.
    ///
    /// Internally a password string is encoded as UTF-16.
    pub fn new(password: &str) -> Self {
        Self::from(password)
    }

    /// Creates a new [`Password`] from the given raw bytes.
    pub fn from_raw(bytes: &[u8]) -> Self {
        Self::from_bytes(bytes.to_vec())
    }

    /// Creates an empty password.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Returns the byte representation of the password.
    pub fn as_slice(&self) -> &[u8] {
        &self.0.bytes
    }

    /// Returns `true` if the password is empty.
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }

    fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(Arc::new(PasswordData {
            bytes,
            #[cfg(feature = "aes256")]
            key: Mutex::new(None),
        }))
    }

    /// Cache at most one derived key for this password and its clones.
    #[cfg(feature = "aes256")]
    pub(super) fn cached_key(
        &self,
        cycles: u8,
        salt: &[u8],
        derive: impl FnOnce() -> [u8; 32],
    ) -> [u8; 32] {
        let mut cached = self.0.key.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = cached.as_ref()
            && key.cycles == cycles
            && key.salt == salt
        {
            return key.bytes;
        }
        let bytes = derive();
        *cached = Some(CachedKey {
            cycles,
            salt: salt.to_vec(),
            bytes,
        });
        bytes
    }
}

/// ArcForge: overwrite the password's bytes when it is dropped, so the
/// encoded password does not stay in freed memory.
impl Drop for PasswordData {
    fn drop(&mut self) {
        self.bytes.fill(0);
        std::hint::black_box(&mut self.bytes);
    }
}

impl AsRef<[u8]> for Password {
    fn as_ref(&self) -> &[u8] {
        &self.0.bytes
    }
}

impl From<&str> for Password {
    fn from(s: &str) -> Self {
        let mut result = Vec::with_capacity(s.len() * 2);
        let utf16 = s.encode_utf16();
        for u in utf16 {
            let _ = result.write_u16(u);
        }
        Self::from_bytes(result)
    }
}
