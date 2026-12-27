//! The AES-256 layer of a 7z block: CBC over the packed data, with a key
//! that many rounds of SHA-256 derive from the password.

use std::io::{self, Read};
use std::sync::{Mutex, PoisonError};

use aes::Aes256;
use aes::cipher::{BlockModeDecrypt, KeyIvInit, array::Array};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::{ArchiveError, invalid, unsupported};
use crate::archive::ArchivePassword;

const BLOCK: usize = 16;
const ROOM: usize = 64 * 1024;
/// The most rounds, as a power of two, that a key is derived with. 7-Zip
/// writes 19. An archive that asks for more would only take the time.
const MAX_CYCLES_POWER: u8 = 24;
/// The value that stands for no derivation at all.
const RAW_KEY: u8 = 0x3f;
/// How many keys a password keeps. An archive has one salt, or one for each
/// block.
const KEPT_KEYS: usize = 16;

/// A password as 7z takes it, in UTF-16LE, with the keys derived from it.
pub(super) struct Password {
    text: Zeroizing<Vec<u8>>,
    keys: Mutex<Vec<Key>>,
}

struct Key {
    power: u8,
    salt: Vec<u8>,
    bytes: Zeroizing<[u8; 32]>,
}

impl Password {
    pub(super) fn new(password: &ArchivePassword) -> Result<Self, ArchiveError> {
        let text = super::password_text(password)?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(2 * text.len()));
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        Ok(Self {
            text: bytes,
            // A list that grows would leave keys behind in freed memory.
            keys: Mutex::new(Vec::with_capacity(KEPT_KEYS)),
        })
    }

    fn key(&self, power: u8, salt: &[u8]) -> Zeroizing<[u8; 32]> {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = keys
            .iter()
            .find(|key| key.power == power && key.salt == salt)
        {
            return key.bytes.clone();
        }
        let bytes = if power == RAW_KEY {
            raw_key(salt, &self.text)
        } else {
            derive(power, salt, &self.text)
        };
        if keys.len() == KEPT_KEYS {
            keys.remove(0);
        }
        keys.push(Key {
            power,
            salt: salt.to_vec(),
            bytes: bytes.clone(),
        });
        bytes
    }
}

/// The salt and then the password, as far as they fit.
fn raw_key(salt: &[u8], text: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0; 32]);
    for (to, from) in key.iter_mut().zip(salt.iter().chain(text)) {
        *to = *from;
    }
    key
}

/// The SHA-256 of `2^power` rounds of the salt, the password and the
/// round's number.
fn derive(power: u8, salt: &[u8], text: &[u8]) -> Zeroizing<[u8; 32]> {
    let rounds = 1_u64 << power;
    // Many rounds at once: the hash takes long input faster than short.
    let batch = rounds.min(64);
    let unit = salt.len() + text.len() + 8;
    let mut input = Zeroizing::new(Vec::with_capacity(unit * batch as usize));
    for _ in 0..batch {
        input.extend_from_slice(salt);
        input.extend_from_slice(text);
        input.extend_from_slice(&[0; 8]);
    }
    let mut hash = Sha256::new();
    for first in (0..rounds).step_by(batch as usize) {
        for (round, unit) in (first..).zip(input.chunks_exact_mut(unit)) {
            let at = unit.len() - 8;
            unit[at..].copy_from_slice(&round.to_le_bytes());
        }
        hash.update(&*input);
    }
    Zeroizing::new(hash.finalize().into())
}

/// What the coder's properties say: the rounds, the salt and the first
/// vector, of which only the start is stored.
fn settings(properties: &[u8]) -> Result<(u8, &[u8], [u8; BLOCK]), ArchiveError> {
    let short = || invalid("the AES-256 properties are too short");
    let (&first, rest) = properties.split_first().ok_or_else(short)?;
    let power = first & 0x3f;
    if power > MAX_CYCLES_POWER && power != RAW_KEY {
        return Err(unsupported(&format!(
            "a key derived in 2^{power} rounds of SHA-256"
        )));
    }
    // Without a salt and a vector there may be no second byte.
    let (&second, rest) = rest.split_first().unwrap_or((&0, &[]));
    let salt = usize::from(first >> 7) + usize::from(second >> 4);
    let stored = usize::from(first >> 6 & 1) + usize::from(second & 0x0f);
    let (salt, rest) = rest.split_at_checked(salt).ok_or_else(short)?;
    let mut vector = [0; BLOCK];
    vector[..stored].copy_from_slice(rest.get(..stored).ok_or_else(short)?);
    Ok((power, salt, vector))
}

/// The data that the AES-256 layer decrypts from `input`, with its padding.
pub(super) struct Decrypted<R> {
    input: R,
    cipher: cbc::Decryptor<Aes256>,
    buffer: Zeroizing<Vec<u8>>,
    /// Where the decrypted bytes not yet read start and end.
    start: usize,
    end: usize,
    /// Where the bytes read from the input end: after the decrypted ones
    /// there may be a part of the next block.
    filled: usize,
}

impl<R: Read> Decrypted<R> {
    pub(super) fn new(
        input: R,
        properties: &[u8],
        password: &Password,
    ) -> Result<Self, ArchiveError> {
        let (power, salt, vector) = settings(properties)?;
        let key = password.key(power, salt);
        Ok(Self {
            input,
            cipher: cbc::Decryptor::new(&Array::from(*key), &vector.into()),
            buffer: Zeroizing::new(vec![0; ROOM]),
            start: 0,
            end: 0,
            filled: 0,
        })
    }

    pub(super) fn into_inner(self) -> R {
        self.input
    }

    /// Decrypt the next blocks. `false` at the end of the input.
    fn fill(&mut self) -> io::Result<bool> {
        // Keep what was read when the input fails and is read again.
        self.buffer.copy_within(self.end..self.filled, 0);
        self.filled -= self.end;
        (self.start, self.end) = (0, 0);
        while self.filled < BLOCK {
            match self.input.read(&mut self.buffer[self.filled..]) {
                Ok(0) if self.filled == 0 => return Ok(false),
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the encrypted data ends inside an AES block",
                    ));
                }
                Ok(count) => self.filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let (blocks, _) = Array::<u8, _>::slice_as_chunks_mut(&mut self.buffer[..self.filled]);
        self.cipher.decrypt_blocks(blocks);
        self.end = self.filled / BLOCK * BLOCK;
        Ok(true)
    }
}

impl<R: Read> Read for Decrypted<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || (self.start == self.end && !self.fill()?) {
            return Ok(0);
        }
        let count = output.len().min(self.end - self.start);
        output[..count].copy_from_slice(&self.buffer[self.start..][..count]);
        self.start += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn password(text: &str) -> Password {
        Password::new(&ArchivePassword::new(text.into()).unwrap()).unwrap()
    }

    /// The definition of the derivation, one round after another.
    fn by_definition(power: u8, salt: &[u8], text: &[u8]) -> [u8; 32] {
        let mut hash = Sha256::new();
        for round in 0..1_u64 << power {
            hash.update(salt);
            hash.update(text);
            hash.update(round.to_le_bytes());
        }
        hash.finalize().into()
    }

    #[test]
    fn a_key_is_the_hash_of_every_round() {
        for power in [0, 3, 6, 7, 12] {
            for salt in [&b""[..], b"salt", &[7; 16]] {
                assert_eq!(
                    *derive(power, salt, b"p\0w\0"),
                    by_definition(power, salt, b"p\0w\0"),
                    "2^{power}, {salt:?}"
                );
            }
        }
        let raw = password("ab").key(RAW_KEY, b"salt");
        assert_eq!(raw[..8], *b"salta\0b\0");
        assert_eq!(raw[8..], [0; 24]);
    }

    #[test]
    fn a_password_keeps_the_keys_of_the_last_salts() {
        let password = password("secret");
        for salt in 0..=KEPT_KEYS as u8 {
            assert_eq!(*password.key(2, &[salt]), *password.key(2, &[salt]));
        }
        let keys = password.keys.lock().unwrap();
        assert_eq!(keys.len(), KEPT_KEYS);
        assert_eq!(keys[0].salt, [1]);
    }

    #[test]
    fn properties_are_checked_before_a_key_is_derived() {
        assert_eq!(settings(&[19]).unwrap(), (19, &[][..], [0; 16]));
        let (power, salt, vector) = settings(&[0xd3, 0x12, 1, 2, 3, 4, 5]).unwrap();
        assert_eq!((power, salt), (19, &[1, 2][..]));
        assert_eq!(vector[..4], [3, 4, 5, 0]);
        assert!(matches!(
            settings(&[]),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert!(matches!(
            settings(&[0xd3, 0x12, 1, 2, 3, 4]),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert!(matches!(
            settings(&[25, 0]),
            Err(ArchiveError::Unsupported(_))
        ));
    }

    /// Gives a few bytes at a time, so blocks arrive in parts.
    struct Slow<'a>(&'a [u8], usize);

    impl Read for Slow<'_> {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            let count = self.1.min(output.len());
            self.0.read(&mut output[..count])
        }
    }

    #[test]
    fn data_decrypts_the_same_in_parts_of_any_size() {
        use aes::cipher::BlockModeEncrypt;

        let password = password("secret");
        let properties = [0x42, 0x00, 9];
        let (power, salt, vector) = settings(&properties).unwrap();
        let plain: Vec<u8> = (0..ROOM as u32 + 160).map(|at| (at * 7) as u8).collect();
        let key = password.key(power, salt);
        let mut packed = plain.clone();
        cbc::Encryptor::<Aes256>::new(&Array::from(*key), &vector.into())
            .encrypt_blocks(Array::<u8, _>::slice_as_chunks_mut(&mut packed).0);
        for size in [1, 15, 16, 17, 4096, usize::MAX] {
            let mut data = Vec::new();
            Decrypted::new(Slow(&packed, size), &properties, &password)
                .unwrap()
                .read_to_end(&mut data)
                .unwrap();
            assert!(data == plain, "parts of {size}");
        }
        let error = Decrypted::new(&packed[..40], &properties, &password)
            .unwrap()
            .read_to_end(&mut Vec::new())
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
