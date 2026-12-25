//! The password of a session, for formats that have no value to check one
//! with: only a file that decodes to its checksum shows that it is right.

use std::collections::BTreeSet;
use std::io::{self, Read};
use std::sync::{Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

use crate::archive::{ArchiveError, ArchivePassword, EntryId, PasswordEvidence, PasswordStatus};

/// What a format says about the encryption of a file.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::archive) enum Protection {
    #[default]
    None,
    /// The file can have a password, and nothing in the archive says so.
    Unmarked,
    Encrypted,
}

#[derive(Debug)]
struct Given {
    password: ArchivePassword,
    /// A file decoded to its checksum with it.
    proven: bool,
}

/// The password that the user gave, and what reading has shown about it.
#[derive(Debug, Default)]
pub(in crate::archive) struct Keys {
    /// The strongest protection of a file in the archive.
    protection: Protection,
    given: Mutex<Option<Given>>,
    /// Files without a mark that did not decode without a password.
    suspects: Mutex<BTreeSet<EntryId>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keys {
    pub fn new(protection: Protection, password: Option<&ArchivePassword>) -> Self {
        let keys = Self {
            protection,
            ..Self::default()
        };
        if let Some(password) = password.filter(|_| keys.takes_one()) {
            keys.give(password);
        }
        keys
    }

    pub fn takes_one(&self) -> bool {
        self.protection != Protection::None
    }

    pub fn give(&self, password: &ArchivePassword) {
        *lock(&self.given) = Some(Given {
            password: password.share(),
            proven: false,
        });
        lock(&self.suspects).clear();
    }

    pub fn given(&self) -> Option<ArchivePassword> {
        lock(&self.given)
            .as_ref()
            .map(|given| given.password.share())
    }

    /// A file decoded with `password`. One that was replaced since says
    /// nothing about the new one.
    pub fn prove(&self, password: &ArchivePassword) {
        if let Some(given) = lock(&self.given).as_mut()
            && given.password.same(password)
        {
            given.proven = true;
        }
    }

    pub fn forget(&self) {
        lock(&self.given).take();
    }

    pub fn status(&self) -> PasswordStatus {
        match (self.protection, lock(&self.given).as_ref()) {
            (Protection::None, _) => PasswordStatus::NotNeeded,
            (_, Some(given)) if given.proven => PasswordStatus::Checked,
            (_, Some(_)) => PasswordStatus::Unchecked,
            (Protection::Unmarked, None) => PasswordStatus::Unmarked,
            (Protection::Encrypted, None) => PasswordStatus::Missing,
        }
    }

    /// The error for a file without a mark that has `problem` when it is
    /// read without a password.
    pub fn suspect(&self, id: EntryId, problem: String) -> ArchiveError {
        lock(&self.suspects).insert(id);
        ArchiveError::DamagedOrEncrypted {
            entry_id: id,
            problem,
        }
    }

    pub fn suspects(&self, id: EntryId) -> bool {
        lock(&self.suspects).contains(&id)
    }

    /// The user was asked for a password. The files are read as they are
    /// until they fail again.
    pub fn clear_suspects(&self) {
        lock(&self.suspects).clear();
    }
}

/// The error of a file that was read with a password. One that does not
/// decode has another password, or is damaged: only its checksum shows it.
pub(in crate::archive) fn wrong(id: EntryId) -> impl FnOnce(ArchiveError) -> ArchiveError {
    move |error| match error {
        ArchiveError::InvalidArchive(_) => ArchiveError::WrongPassword {
            entry_id: Some(id),
            evidence: PasswordEvidence::Checksum,
        },
        error => error,
    }
}

/// What `reader` gives, each byte combined by XOR with the next one of a key
/// that repeats. ARJ and ARC encrypt a file so.
pub(in crate::archive) struct Xor<'a> {
    reader: &'a mut dyn Read,
    key: Zeroizing<Vec<u8>>,
    at: usize,
}

impl<'a> Xor<'a> {
    pub fn new(reader: &'a mut dyn Read, key: Zeroizing<Vec<u8>>) -> Self {
        Self { reader, key, at: 0 }
    }
}

impl Read for Xor<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(buffer)?;
        for byte in &mut buffer[..count] {
            // A password has at least one byte.
            *byte ^= self.key[self.at];
            self.at = (self.at + 1) % self.key.len();
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_repeats_across_reads_of_any_size() {
        let plain = b"The key goes on where the last read stopped.";
        let key = b"abc";
        let mut garbled: Vec<u8> = plain
            .iter()
            .zip(key.iter().cycle())
            .map(|(byte, key)| byte ^ key)
            .collect();
        garbled.push(0);
        for size in [1, 2, 3, 7, 64] {
            let mut source = &garbled[..plain.len()];
            let mut reader = Xor::new(&mut source, Zeroizing::new(key.to_vec()));
            let mut decoded = Vec::new();
            let mut buffer = vec![0; size];
            loop {
                let count = reader.read(&mut buffer).unwrap();
                if count == 0 {
                    break;
                }
                decoded.extend_from_slice(&buffer[..count]);
            }
            assert_eq!(decoded, plain, "reads of {size}");
        }
    }

    #[test]
    fn a_password_is_proven_only_while_it_is_the_one_given() {
        let password = |text: &str| ArchivePassword::new(text.into()).unwrap();
        let (one, other) = (password("one"), password("other"));
        let keys = Keys::new(Protection::Encrypted, None);
        assert_eq!(keys.status(), PasswordStatus::Missing);
        keys.give(&one);
        assert_eq!(keys.status(), PasswordStatus::Unchecked);
        keys.prove(&other);
        assert_eq!(keys.status(), PasswordStatus::Unchecked);
        keys.prove(&one);
        assert_eq!(keys.status(), PasswordStatus::Checked);
        keys.forget();
        assert_eq!(keys.status(), PasswordStatus::Missing);

        let keys = Keys::new(Protection::Unmarked, None);
        assert_eq!(keys.status(), PasswordStatus::Unmarked);
        assert!(!keys.suspects(3));
        keys.suspect(3, "it is damaged".into());
        assert!(keys.suspects(3) && !keys.suspects(4));
        keys.clear_suspects();
        assert!(!keys.suspects(3));

        let keys = Keys::new(Protection::None, Some(&one));
        assert_eq!(keys.status(), PasswordStatus::NotNeeded);
        assert!(keys.given().is_none());
    }
}
