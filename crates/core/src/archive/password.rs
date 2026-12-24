//! Passwords for encrypted archives (#49).
//!
//! A password lives only as long as the document it opened. The host gives
//! it to the core once, when the user types it; the core hands it to the
//! provider as an explicit parameter, and the provider's session keeps it
//! for the snapshots of that document. It never appears in an error, a
//! report, a log, a preset, a profile or a process argument, and it is not
//! written to disk.

use std::fmt;
use std::sync::Arc;

use serde::Serialize;
use zeroize::{Zeroize, Zeroizing};

/// The password for an encrypted archive, as the UTF-8 bytes RAR and ZIP
/// derive their keys from.
///
/// It cannot be printed, logged or serialized by accident: it has no
/// `Display` and no `Serialize`, and its `Debug` says only that a password
/// is there. It has no `Clone`: inside the core a document's session and
/// its reader threads share one copy ([`Self::share`]), and the bytes are
/// overwritten with zeros when the last share is dropped.
pub struct ArchivePassword(Arc<Zeroizing<Vec<u8>>>);

/// Why bytes were not accepted as a password.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PasswordInputError {
    /// Nothing was typed.
    Empty,
    /// The bytes are not UTF-8 text, which ArcForge's passwords are.
    NotUtf8,
}

impl fmt::Display for PasswordInputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "the password is empty",
            Self::NotUtf8 => "the password is not UTF-8 text",
        })
    }
}

impl std::error::Error for PasswordInputError {}

impl ArchivePassword {
    /// A password from text the user typed. `None` for an empty one. The
    /// text's buffer becomes the password's, so no second copy is left.
    pub fn new(text: String) -> Option<Self> {
        let bytes = Zeroizing::new(text.into_bytes());
        (!bytes.is_empty()).then(|| Self(Arc::new(bytes)))
    }

    /// A password read as bytes, such as a line of standard input. The
    /// bytes are overwritten with zeros when they are refused.
    pub fn from_utf8(mut bytes: Vec<u8>) -> Result<Self, PasswordInputError> {
        let refused = if bytes.is_empty() {
            Some(PasswordInputError::Empty)
        } else if std::str::from_utf8(&bytes).is_err() {
            Some(PasswordInputError::NotUtf8)
        } else {
            None
        };
        match refused {
            Some(error) => {
                bytes.zeroize();
                Err(error)
            }
            None => Ok(Self(Arc::new(Zeroizing::new(bytes)))),
        }
    }

    /// Whether `bytes`, such as the confirmation of a new password, are
    /// this password.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        self.expose() == bytes
    }

    /// Another handle to the same bytes, for a session or a reader thread
    /// of the same document, or for opening the same file again, as after
    /// the user agreed to the memory an open named. The bytes are not
    /// copied.
    pub fn share(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    /// Whether `other` is a handle to this password's own bytes, as
    /// [`Self::share`] gives, rather than another password.
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The bytes, for the provider that decrypts with them.
    pub(crate) fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for ArchivePassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ArchivePassword(<redacted>)")
    }
}

/// A staged change of the password of an archive's files. The next save
/// writes the data of every file again under the new password, or without
/// one.
pub enum PasswordChange {
    Set(ArchivePassword),
    SetWithNames {
        password: ArchivePassword,
        encrypt_names: bool,
    },
    Remove,
}

impl PasswordChange {
    pub(super) fn new_password(&self) -> Option<&ArchivePassword> {
        match self {
            Self::Set(password) | Self::SetWithNames { password, .. } => Some(password),
            Self::Remove => None,
        }
    }

    pub(super) fn name_encryption(&self) -> Option<bool> {
        match self {
            Self::Set(_) => None,
            Self::SetWithNames { encrypt_names, .. } => Some(*encrypt_names),
            Self::Remove => Some(false),
        }
    }
}

impl Clone for PasswordChange {
    /// Another handle to the same bytes, as [`ArchivePassword::share`].
    fn clone(&self) -> Self {
        match self {
            Self::Set(password) => Self::Set(password.share()),
            Self::SetWithNames {
                password,
                encrypt_names,
            } => Self::SetWithNames {
                password: password.share(),
                encrypt_names: *encrypt_names,
            },
            Self::Remove => Self::Remove,
        }
    }
}

impl PartialEq for PasswordChange {
    fn eq(&self, other: &Self) -> bool {
        self.name_encryption() == other.name_encryption()
            && match (self.new_password(), other.new_password()) {
                (Some(one), Some(other)) => one.matches(other.expose()),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for PasswordChange {}

impl fmt::Debug for PasswordChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Set(_) => "Set(<redacted>)",
            Self::SetWithNames {
                encrypt_names: true,
                ..
            } => "Set(<redacted>, encrypt names)",
            Self::SetWithNames {
                encrypt_names: false,
                ..
            } => "Set(<redacted>, keep names readable)",
            Self::Remove => "Remove",
        })
    }
}

/// How the provider found that a password does not open the data.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordEvidence {
    /// The format's own password check rejected it, before any data was
    /// decrypted: RAR 5 and ZIP's AES store a check value for that, and
    /// ZipCrypto one byte. The password is wrong; the data is not to blame.
    CheckValue,
    /// The decrypted data or header failed its checksum. The format has no
    /// separate password check, or only ZipCrypto's one byte, which one
    /// wrong password in 256 passes, so the password is wrong or the data
    /// is damaged; the two cannot be told apart.
    Checksum,
}

/// What a session knows about the password it was given.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordStatus {
    /// The archive has nothing encrypted.
    NotNeeded,
    /// The format does not say which files are encrypted, and no password
    /// was given. A file that does not match its checksum can be damaged or
    /// encrypted.
    Unmarked,
    /// Something is encrypted and no password was given.
    Missing,
    /// A password was given for this session, and the format's check
    /// value accepted it, or an encrypted file decrypted with it and
    /// matched its checksum.
    Checked,
    /// A password was given for this session, and nothing has checked it
    /// yet: the format has no check value, so only reading the data shows
    /// whether it is right. Opening encrypted headers with it does not
    /// prove that the files use the same password.
    Unchecked,
}

impl PasswordStatus {
    /// Whether no password was given and the archive has a use for one.
    pub fn takes_password(self) -> bool {
        matches!(self, Self::Missing | Self::Unmarked)
    }

    /// The Info line for the session's password, or `None` when nothing
    /// says that a file is encrypted. `headers_encrypted` says whether the
    /// password opened the list of entries.
    pub fn summary(self, headers_encrypted: bool) -> Option<&'static str> {
        Some(match self {
            Self::NotNeeded | Self::Unmarked => return None,
            Self::Missing => "Not given",
            Self::Checked => "Given for this session; the archive's check values accept it",
            Self::Unchecked if headers_encrypted => {
                "Given for this session; it opened the encrypted headers"
            }
            Self::Unchecked => "Given for this session; checked as each file is read",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_never_prints_its_bytes() {
        let password = ArchivePassword::new("sentinel-Пароль-42".into()).unwrap();
        let debug = format!("{password:?} {:?}", Some(&password));
        assert!(!debug.contains("sentinel"));
        assert!(debug.contains("<redacted>"));
        assert_eq!(password.expose(), "sentinel-Пароль-42".as_bytes());
        let shared = password.share();
        drop(password);
        assert_eq!(shared.expose(), "sentinel-Пароль-42".as_bytes());
    }

    #[test]
    fn empty_and_non_utf8_input_is_refused() {
        assert!(ArchivePassword::new(String::new()).is_none());
        assert_eq!(
            ArchivePassword::from_utf8(Vec::new()).unwrap_err(),
            PasswordInputError::Empty
        );
        assert_eq!(
            ArchivePassword::from_utf8(vec![0xff, 0xfe]).unwrap_err(),
            PasswordInputError::NotUtf8
        );
        assert!(ArchivePassword::from_utf8(b"ok".to_vec()).is_ok());
    }
}
