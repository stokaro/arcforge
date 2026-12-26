//! The password of an installer: how one is checked, and the key of each
//! chunk.
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use sha1::{Digest, Sha1};
use zeroize::Zeroizing;

use super::super::input::Decrypt;
use super::ArchiveError;
use super::cipher::{Arc4, XChaCha20, pbkdf2};
use crate::archive::members::keys::{self, Keys};
use crate::archive::{ArchivePassword, CancellationToken, PasswordEvidence, PasswordStatus};

/// The first bytes of an ARC4 stream, which the author drops.
const DROPPED: usize = 1000;

/// What the setup data has to check a password with.
#[derive(Clone, Copy, Debug)]
pub(super) enum Check {
    /// SHA-1 of a fixed text, the salt and the password.
    Sha1 {
        hash: [u8; 20],
        salt: [u8; 8],
        unicode: bool,
    },
    /// Four bytes of a stream that the derived key gives.
    Derived {
        salt: [u8; 16],
        iterations: u32,
        nonce: [u8; 24],
        test: [u8; 4],
    },
}

/// What a password gives for decryption.
enum Key {
    /// The password as the installer hashes it.
    Text(Zeroizing<Vec<u8>>),
    Derived(Zeroizing<[u8; 32]>),
}

/// The streams that are no chunk, by the number that takes the place of
/// their first file.
#[derive(Clone, Copy)]
pub(super) enum Table {
    Header = -2,
    Locations = -3,
}
const PASSWORD_TEST: i32 = -1;

/// The part of a chunk's key that is stored with it, or made from its place.
#[derive(Clone, Copy, Debug)]
pub(super) enum Lock {
    Salt([u8; 8]),
    Place { start: u64, first: i32 },
}

fn stream(key: &[u8; 32], base: &[u8; 24], start: u64, first: i32) -> XChaCha20 {
    let mut nonce = *base;
    for (byte, place) in nonce
        .iter_mut()
        .zip(start.to_le_bytes().into_iter().chain(first.to_le_bytes()))
    {
        *byte ^= place;
    }
    XChaCha20::new(key, &nonce)
}

fn sha1_of(parts: &[&[u8]]) -> [u8; 20] {
    let mut hash = Sha1::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

/// The bytes that the setup program hashes for a password. A build without
/// Unicode takes them from the code page of the computer it runs on, so all
/// the ones that can write the password are tried.
fn spellings(password: &ArchivePassword, unicode: bool) -> Vec<Zeroizing<Vec<u8>>> {
    let Ok(text) = std::str::from_utf8(password.expose()) else {
        return Vec::new();
    };
    if unicode {
        return vec![Zeroizing::new(
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        )];
    }
    if text.is_ascii() {
        return vec![Zeroizing::new(text.as_bytes().to_vec())];
    }
    [
        encoding_rs::WINDOWS_1252,
        encoding_rs::WINDOWS_1250,
        encoding_rs::WINDOWS_1251,
        encoding_rs::WINDOWS_1253,
        encoding_rs::WINDOWS_1254,
        encoding_rs::WINDOWS_1255,
        encoding_rs::WINDOWS_1256,
        encoding_rs::WINDOWS_1257,
        encoding_rs::WINDOWS_1258,
        encoding_rs::WINDOWS_874,
        encoding_rs::SHIFT_JIS,
        encoding_rs::GBK,
        encoding_rs::EUC_KR,
        encoding_rs::BIG5,
    ]
    .into_iter()
    .filter_map(|encoding| {
        let (bytes, _, lossy) = encoding.encode(text);
        let bytes = Zeroizing::new(bytes.into_owned());
        (!lossy).then_some(bytes)
    })
    .collect()
}

fn refused() -> ArchiveError {
    ArchiveError::WrongPassword {
        entry_id: None,
        evidence: PasswordEvidence::CheckValue,
    }
}

impl Check {
    /// The key that `password` gives, when it is the right one.
    fn key(
        &self,
        password: &ArchivePassword,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Option<Key>, ArchiveError> {
        cancel.check()?;
        Ok(match self {
            Self::Sha1 {
                hash,
                salt,
                unicode,
            } => spellings(password, *unicode)
                .into_iter()
                .find(|text| sha1_of(&[b"PasswordCheckHash", salt, text]) == *hash)
                .map(Key::Text),
            Self::Derived {
                salt,
                iterations,
                nonce,
                test,
            } => {
                let text = spellings(password, true).pop().unwrap_or_default();
                let key = pbkdf2(&text, salt, *iterations, &mut || {
                    cancel.check()?;
                    if deadline.is_some_and(|end| Instant::now() >= end) {
                        return Err(ArchiveError::LimitExceeded("password check time".into()));
                    }
                    Ok(())
                })?;
                let mut found = [0; 4];
                stream(&key, nonce, 0, PASSWORD_TEST).apply(&mut found);
                (found == *test).then_some(Key::Derived(key))
            }
        })
    }

    fn decrypt(&self, key: &Key, lock: Lock) -> Option<Decrypt> {
        match (self, key, lock) {
            (Self::Sha1 { .. }, Key::Text(text), Lock::Salt(salt)) => {
                let mut cipher = Arc4::new(&Zeroizing::new(sha1_of(&[&salt, text]))[..]);
                cipher.apply(&mut Zeroizing::new([0; DROPPED])[..]);
                Some(Box::new(move |data| cipher.apply(data)))
            }
            (Self::Derived { nonce, .. }, Key::Derived(key), Lock::Place { start, first }) => {
                let mut cipher = stream(key, nonce, start, first);
                Some(Box::new(move |data| cipher.apply(data)))
            }
            _ => None,
        }
    }

    pub(super) const fn cipher(&self) -> &'static str {
        match self {
            Self::Sha1 { .. } => "ARC4",
            Self::Derived { .. } => "XChaCha20",
        }
    }
}

/// What the check has said. Making a key takes a while, so it is made once
/// for all chunks.
#[derive(Default)]
struct Known {
    /// The one that was last found right, with its key.
    right: Option<(ArchivePassword, Arc<Key>)>,
    /// The one that was last refused.
    refused: Option<ArchivePassword>,
}

/// The password of an open installer with encrypted files.
pub(in crate::archive::package) struct Protection {
    check: Check,
    keys: Keys,
    /// The list of files is encrypted too.
    headers: bool,
    /// By part; `None` for one that is not encrypted.
    locks: Vec<Option<Lock>>,
    known: Mutex<Known>,
}

impl fmt::Debug for Protection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Protection")
            .field("cipher", &self.check.cipher())
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

impl Protection {
    pub(super) fn new(check: Check, headers: bool, password: Option<&ArchivePassword>) -> Self {
        Self {
            check,
            keys: Keys::new(keys::Protection::Encrypted, password),
            headers,
            locks: Vec::new(),
            known: Mutex::default(),
        }
    }

    pub(super) fn set_locks(&mut self, locks: Vec<Option<Lock>>) {
        self.locks = locks;
    }

    fn key(
        &self,
        password: &ArchivePassword,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Arc<Key>, ArchiveError> {
        let known = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        // The user can type the same one again.
        let same = |known: &ArchivePassword| known.expose() == password.expose();
        {
            let known = known();
            if let Some((right, key)) = &known.right
                && same(right)
            {
                return Ok(Arc::clone(key));
            }
            if known.refused.as_ref().is_some_and(same) {
                return Err(refused());
            }
        }
        // Nobody waits for the key of another password.
        let made = self.check.key(password, cancel, deadline)?.map(Arc::new);
        let mut known = known();
        match &made {
            Some(key) => known.right = Some((password.share(), Arc::clone(key))),
            None => known.refused = Some(password.share()),
        }
        made.ok_or_else(refused)
    }

    fn unlocked(
        &self,
        lock: Lock,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Decrypt, ArchiveError> {
        let password = self
            .keys
            .given()
            .ok_or(ArchiveError::PasswordRequired { entry_id: None })?;
        let key = self.key(&password, cancel, deadline)?;
        self.keys.prove(&password);
        self.check
            .decrypt(&key, lock)
            .ok_or_else(|| super::bad("a chunk is not encrypted as its header says"))
    }

    /// The stream of a table when the whole index is encrypted.
    pub(super) fn table(
        &self,
        table: Table,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Option<Decrypt>, ArchiveError> {
        if !self.headers {
            return Ok(None);
        }
        let lock = Lock::Place {
            start: 0,
            first: table as i32,
        };
        self.unlocked(lock, cancel, deadline).map(Some)
    }

    /// Compare the password that came with the open. A wrong one stops it,
    /// as in the other formats that have a value to check one with, although
    /// the list may need none.
    pub(super) fn check_given(
        &self,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<(), ArchiveError> {
        if let Some(password) = self.keys.given() {
            self.key(&password, cancel, deadline)?;
            self.keys.prove(&password);
        }
        Ok(())
    }

    /// What decrypts the stored bytes of a part, or `None` for one that is
    /// not encrypted.
    pub(in crate::archive::package) fn decrypt(
        &self,
        part: usize,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Option<Decrypt>, ArchiveError> {
        self.locks
            .get(part)
            .copied()
            .flatten()
            .map(|lock| self.unlocked(lock, cancel, deadline))
            .transpose()
    }

    pub(in crate::archive::package) fn unlock(
        &self,
        password: &ArchivePassword,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.key(password, cancel, None)?;
        self.keys.give(password);
        self.keys.prove(password);
        Ok(())
    }

    pub(in crate::archive::package) fn locked(&self) -> bool {
        self.keys.given().is_none()
    }

    pub(in crate::archive::package) fn status(&self) -> PasswordStatus {
        self.keys.status()
    }

    pub(super) fn cipher(&self) -> &'static str {
        self.check.cipher()
    }

    /// Whether the list of files is encrypted too.
    pub(in crate::archive::package) fn headers(&self) -> bool {
        self.headers
    }

    /// Drop a password that did not open a file. One that opened the list
    /// is right.
    pub(in crate::archive::package) fn forget(&self) {
        if !self.headers {
            self.keys.forget();
        }
    }

    pub(in crate::archive::package) fn given(&self) -> Option<ArchivePassword> {
        self.keys.given()
    }
}
