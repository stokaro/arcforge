//! The standard security handler of PDF (ISO 32000-2, 7.6): which data is
//! encrypted and how, whether a password is right, and the data itself.

use std::fmt;
use std::io::{self, Read};

use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, array::Array};
use aes::{Aes128, Aes256};
// Each crate has its own version of the trait.
use md5::{Digest as _, Md5};
use sha2::{Digest as _, Sha256, Sha384, Sha512};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use super::syntax::{Dict, Reference, quoted, to_pdf_doc};
use crate::archive::ArchiveError;

const BLOCK: usize = 16;
/// What the first revisions add to a password that has less than 32 bytes.
const PADDING: [u8; 32] = [
    0x28, 0xbf, 0x4e, 0x5e, 0x4e, 0x75, 0x8a, 0x41, 0x64, 0x00, 0x4e, 0x56, 0xff, 0xfa, 0x01, 0x08,
    0x2e, 0x2e, 0x00, 0xb6, 0xd0, 0x68, 0x3e, 0x80, 0x2f, 0x0c, 0xa9, 0xfe, 0x64, 0x53, 0x69, 0x7a,
];
/// The longest password of the last revisions, in bytes.
const LONGEST: usize = 127;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Method {
    /// Not encrypted.
    Identity,
    Rc4,
    Aes128,
    Aes256,
}

/// How the data of one object is encrypted.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cipher {
    pub method: Method,
    pub object: Reference,
}

/// The key of a document, which a password gives.
#[derive(Clone)]
pub(super) struct FileKey(Zeroizing<Vec<u8>>);

impl fmt::Debug for FileKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileKey")
    }
}

/// The encryption dictionary of a document.
#[derive(Debug)]
pub(super) struct Crypt {
    revision: i64,
    /// In bytes.
    key_length: usize,
    owner: Vec<u8>,
    user: Vec<u8>,
    owner_key: Vec<u8>,
    user_key: Vec<u8>,
    permissions: u32,
    id: Vec<u8>,
    pub metadata: bool,
    pub strings: Method,
    pub streams: Method,
    /// For attachments that name no filter of their own.
    pub files: Method,
    named: Vec<(Vec<u8>, Option<Method>)>,
}

fn unsupported(reason: String) -> ArchiveError {
    ArchiveError::Unsupported(reason)
}

fn invalid() -> ArchiveError {
    ArchiveError::InvalidArchive("the encryption record of the PDF is damaged".into())
}

/// The password as SASLprep (RFC 4013) writes it: other spaces are spaces,
/// characters that show nothing go away, and the rest is in the form NFKC.
fn prepared(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !matches!(
                c,
                '\u{ad}'
                    | '\u{34f}'
                    | '\u{1806}'
                    | '\u{180b}'..='\u{180d}'
                    | '\u{200b}'..='\u{200d}'
                    | '\u{2060}'
                    | '\u{fe00}'..='\u{fe0f}'
                    | '\u{feff}'
            )
        })
        .map(|c| match c {
            '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}' => ' ',
            c => c,
        })
        .nfkc()
        .collect()
}

impl Crypt {
    /// Read the record, whose values are no references. `id` is the first
    /// identifier of the document.
    pub fn new(dict: &Dict, id: Vec<u8>) -> Result<Self, ArchiveError> {
        match dict.get("Filter").and_then(|value| value.name()) {
            Some(b"Standard") => {}
            Some(other) => {
                return Err(unsupported(format!(
                    "the PDF is encrypted for the security handler “{}”, and ArcForge reads documents that are encrypted with a password",
                    quoted(other)
                )));
            }
            None => return Err(invalid()),
        }
        let integer = |key| dict.get(key).and_then(|value| value.integer());
        let bytes = |key| {
            let string = dict.get(key).and_then(|value| value.string());
            // None of them has more than 127 bytes.
            let string = string.unwrap_or_default();
            string[..string.len().min(LONGEST)].to_vec()
        };
        let version = integer("V").ok_or_else(invalid)?;
        let revision = integer("R").ok_or_else(invalid)?;
        let mut named = Vec::new();
        for (name, filter) in dict
            .get("CF")
            .and_then(|value| value.dict())
            .iter()
            .flat_map(|filters| filters.iter())
        {
            let method = match filter
                .dict()
                .and_then(|filter| filter.get("CFM"))
                .and_then(|value| value.name())
            {
                Some(b"None") => Some(Method::Identity),
                // The key has another length in the other version.
                Some(b"V2") if version < 5 => Some(Method::Rc4),
                Some(b"AESV2") if version < 5 => Some(Method::Aes128),
                Some(b"AESV3") if version == 5 => Some(Method::Aes256),
                Some(_) | None => None,
            };
            named.push((name.to_vec(), method));
        }
        // Some programs give this length in bytes.
        let bits = match integer("Length") {
            Some(length @ 1..40) => length * 8,
            Some(length) => length,
            None => 40,
        };
        let key_length = match version {
            1 => 5,
            2 => usize::try_from(bits / 8).map_err(|_| invalid())?,
            // The filters of this version have keys of 128 bits, whatever
            // the length says.
            4 => 16,
            5 => 32,
            _ => {
                return Err(unsupported(format!(
                    "the PDF uses version {version} of its encryption, and ArcForge reads versions 1, 2, 4 and 5"
                )));
            }
        };
        let known = match version {
            5 => matches!(revision, 5 | 6),
            _ => (2..=4).contains(&revision) && (5..=16).contains(&key_length),
        };
        if !known {
            return Err(invalid());
        }
        let mut crypt = Self {
            revision,
            key_length,
            owner: bytes("O"),
            user: bytes("U"),
            owner_key: bytes("OE"),
            user_key: bytes("UE"),
            // Some programs write the number without a sign.
            permissions: integer("P").ok_or_else(invalid)? as u32,
            id,
            metadata: dict
                .get("EncryptMetadata")
                .and_then(|value| value.boolean())
                .unwrap_or(true),
            strings: Method::Rc4,
            streams: Method::Rc4,
            files: Method::Rc4,
            named,
        };
        let long_enough = match version {
            5 => {
                crypt.owner.len() >= 48
                    && crypt.user.len() >= 48
                    && crypt.owner_key.len() == 32
                    && crypt.user_key.len() == 32
            }
            _ => crypt.owner.len() >= 32 && crypt.user.len() >= 16,
        };
        if !long_enough {
            return Err(invalid());
        }
        if version >= 4 {
            let default = |key: &str| match dict.get(key).and_then(|value| value.name()) {
                Some(name) => crypt.named(name),
                None => Ok(Method::Identity),
            };
            let (strings, streams) = (default("StrF")?, default("StmF")?);
            let files = if dict.has("EFF") {
                default("EFF")?
            } else {
                streams
            };
            (crypt.strings, crypt.streams, crypt.files) = (strings, streams, files);
        }
        Ok(crypt)
    }

    /// The method that a filter of this name stands for.
    pub fn named(&self, name: &[u8]) -> Result<Method, ArchiveError> {
        if name == b"Identity" {
            return Ok(Method::Identity);
        }
        match self.named.iter().find(|(found, _)| found == name) {
            Some((_, Some(method))) => Ok(*method),
            Some((_, None)) => Err(unsupported(format!(
                "the encryption filter “{}” of the PDF uses a method that ArcForge does not know",
                quoted(name)
            ))),
            None => Err(ArchiveError::InvalidArchive(format!(
                "the PDF does not say what its encryption filter “{}” is",
                quoted(name)
            ))),
        }
    }

    /// Whether only a password shows what the document has. A document can
    /// encrypt its attachments alone.
    pub fn locks_document(&self) -> bool {
        self.strings != Method::Identity || self.streams != Method::Identity
    }

    /// Whether the key is made of the identifier in the trailer too.
    pub fn needs_id(&self) -> bool {
        self.revision < 5
    }

    pub fn describe(&self) -> String {
        let methods = [self.streams, self.strings, self.files];
        let method = methods
            .into_iter()
            .find(|method| *method != Method::Identity);
        match method {
            None => "None".into(),
            Some(Method::Rc4) => format!("RC4, {} bits", self.key_length * 8),
            Some(Method::Aes128) => "AES-128".into(),
            Some(_) => "AES-256".into(),
        }
    }

    /// The key of the document, when `password` is one of its two
    /// passwords. It is UTF-8 text, or empty.
    pub fn unlock(&self, password: &[u8]) -> Option<FileKey> {
        let text = std::str::from_utf8(password).unwrap_or_default();
        let mut forms: Vec<Zeroizing<Vec<u8>>> = Vec::new();
        if self.revision >= 5 {
            forms.push(Zeroizing::new(prepared(text).into_bytes()));
        } else {
            forms.extend(to_pdf_doc(text).map(Zeroizing::new));
        }
        // A program that does not convert the password at all.
        if forms.iter().all(|form| form.as_slice() != password) {
            forms.push(Zeroizing::new(password.to_vec()));
        }
        forms.iter().find_map(|form| {
            if self.revision >= 5 {
                self.unlock_long(&form[..form.len().min(LONGEST)])
            } else {
                self.unlock_short(form)
            }
        })
    }

    /// Revisions 2 to 4, algorithms 2 and 4 to 7.
    fn unlock_short(&self, password: &[u8]) -> Option<FileKey> {
        let user = |password: &[u8]| {
            let key = self.short_key(password);
            self.is_user(&key).then_some(FileKey(key))
        };
        user(password).or_else(|| {
            let mut hash = Zeroizing::new(md5(&[&padded(password)[..]]));
            let mut length = 5;
            if self.revision >= 3 {
                for _ in 0..50 {
                    hash = Zeroizing::new(md5(&[&hash[..]]));
                }
                length = self.key_length;
            }
            let mut password = Zeroizing::new(self.owner[..32].to_vec());
            for round in self.rounds().rev() {
                Rc4::new(&round_key(&hash[..length], round)).apply(&mut password);
            }
            user(&password)
        })
    }

    fn rounds(&self) -> std::ops::RangeInclusive<u8> {
        if self.revision == 2 { 0..=0 } else { 0..=19 }
    }

    fn short_key(&self, password: &[u8]) -> Zeroizing<Vec<u8>> {
        let open: &[u8] = if self.revision >= 4 && !self.metadata {
            &[0xff; 4]
        } else {
            &[]
        };
        let mut hash = Zeroizing::new(md5(&[
            &padded(password)[..],
            &self.owner[..32],
            &self.permissions.to_le_bytes(),
            &self.id,
            open,
        ]));
        if self.revision >= 3 {
            for _ in 0..50 {
                hash = Zeroizing::new(md5(&[&hash[..self.key_length]]));
            }
        }
        Zeroizing::new(hash[..self.key_length].to_vec())
    }

    fn is_user(&self, key: &[u8]) -> bool {
        let mut value = if self.revision == 2 {
            PADDING.to_vec()
        } else {
            md5(&[&PADDING, &self.id]).to_vec()
        };
        for round in self.rounds() {
            Rc4::new(&round_key(key, round)).apply(&mut value);
        }
        self.user.starts_with(&value)
    }

    /// Revisions 5 and 6, algorithm 2.A.
    fn unlock_long(&self, password: &[u8]) -> Option<FileKey> {
        let hash = |salt: &[u8], user: &[u8]| {
            if self.revision == 5 {
                let mut hash = Sha256::new();
                hash.update(password);
                hash.update(salt);
                hash.update(user);
                Zeroizing::new(hash.finalize().to_vec())
            } else {
                hardened(password, salt, user)
            }
        };
        let (user, owner) = (&self.user[..48], &self.owner[..48]);
        let (key, mut wrapped) = if hash(&owner[32..40], user)[..] == owner[..32] {
            (hash(&owner[40..], user), self.owner_key.clone())
        } else if hash(&user[32..40], &[])[..] == user[..32] {
            (hash(&user[40..], &[]), self.user_key.clone())
        } else {
            return None;
        };
        let key: [u8; 32] = key.as_slice().try_into().ok()?;
        let mut cipher = cbc::Decryptor::<Aes256>::new(&Array::from(key), &[0; BLOCK].into());
        let (blocks, _) = Array::<u8, _>::slice_as_chunks_mut(&mut wrapped);
        cipher.decrypt_blocks(blocks);
        Some(FileKey(Zeroizing::new(wrapped)))
    }
}

fn md5(parts: &[&[u8]]) -> [u8; 16] {
    let mut hash = Md5::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

fn padded(password: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut bytes = Zeroizing::new(password.to_vec());
    bytes.extend_from_slice(&PADDING);
    bytes.truncate(PADDING.len());
    bytes
}

fn round_key(key: &[u8], round: u8) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(key.iter().map(|byte| byte ^ round).collect())
}

/// Algorithm 2.B of revision 6.
fn hardened(password: &[u8], salt: &[u8], user: &[u8]) -> Zeroizing<Vec<u8>> {
    let first = [password, salt, user].concat();
    let mut key = Zeroizing::new(Sha256::digest(&first).to_vec());
    let mut round = 0_u32;
    loop {
        let once = Zeroizing::new([password, &key[..], user].concat());
        let mut data = Zeroizing::new(once.repeat(64));
        let (secret, vector) = key.split_at(BLOCK);
        let secret: [u8; BLOCK] = secret.try_into().unwrap_or_default();
        let vector: [u8; BLOCK] = vector[..BLOCK].try_into().unwrap_or_default();
        let mut cipher = cbc::Encryptor::<Aes128>::new(&Array::from(secret), &vector.into());
        // 64 copies of anything are whole blocks.
        let (blocks, _) = Array::<u8, _>::slice_as_chunks_mut(&mut data);
        cipher.encrypt_blocks(blocks);
        // 256 leaves 1 when it is divided by 3, so the sum of the bytes
        // leaves what the number of 16 bytes does.
        let sum: u32 = data[..BLOCK].iter().map(|&byte| u32::from(byte)).sum();
        key = Zeroizing::new(match sum % 3 {
            0 => Sha256::digest(&data[..]).to_vec(),
            1 => Sha384::digest(&data[..]).to_vec(),
            _ => Sha512::digest(&data[..]).to_vec(),
        });
        round += 1;
        let last = u32::from(data.last().copied().unwrap_or_default());
        if round >= 64 && last + 32 <= round {
            key.truncate(32);
            return key;
        }
    }
}

struct Rc4 {
    state: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    fn new(key: &[u8]) -> Self {
        let mut state: [u8; 256] = std::array::from_fn(|index| index as u8);
        let mut j = 0_u8;
        for i in 0..256 {
            j = j
                .wrapping_add(state[i])
                .wrapping_add(key[i % key.len().max(1)]);
            state.swap(i, usize::from(j));
        }
        Self { state, i: 0, j: 0 }
    }

    fn apply(&mut self, bytes: &mut [u8]) {
        for byte in bytes {
            self.i = self.i.wrapping_add(1);
            let first = self.state[usize::from(self.i)];
            self.j = self.j.wrapping_add(first);
            let second = self.state[usize::from(self.j)];
            self.state.swap(usize::from(self.i), usize::from(self.j));
            *byte ^= self.state[usize::from(first.wrapping_add(second))];
        }
    }
}

impl Cipher {
    /// The key of the object, algorithm 1.
    fn key(self, file: &FileKey) -> Zeroizing<Vec<u8>> {
        let salt: &[u8] = match self.method {
            Method::Aes256 | Method::Identity => return file.0.clone(),
            Method::Rc4 => b"",
            Method::Aes128 => b"sAlT",
        };
        let (number, generation) = self.object;
        let hash = Zeroizing::new(md5(&[
            &file.0[..],
            &number.to_le_bytes()[..3],
            &generation.to_le_bytes(),
            salt,
        ]));
        Zeroizing::new(hash[..(file.0.len() + 5).min(16)].to_vec())
    }

    /// A string of an object.
    pub fn string(self, file: &FileKey, bytes: &mut Vec<u8>) -> Result<(), ArchiveError> {
        if self.method == Method::Identity || bytes.is_empty() {
            return Ok(());
        }
        let mut plain = Vec::with_capacity(bytes.len());
        Decrypted::new(self, file, bytes.as_slice())?.read_to_end(&mut plain)?;
        *bytes = plain;
        Ok(())
    }
}

enum Engine {
    Rc4(Box<Rc4>),
    Aes128(Box<cbc::Decryptor<Aes128>>),
    Aes256(Box<cbc::Decryptor<Aes256>>),
}

/// The data that `input` holds in encrypted form.
pub(super) struct Decrypted<R> {
    input: R,
    engine: Engine,
    buffer: Zeroizing<Vec<u8>>,
    /// Where the decrypted bytes not yet given start and end. The rest up
    /// to `filled` is not decrypted.
    start: usize,
    end: usize,
    filled: usize,
    ended: bool,
}

const ROOM: usize = 32 * 1024;

impl<R: Read> Decrypted<R> {
    pub fn new(cipher: Cipher, file: &FileKey, mut input: R) -> Result<Self, ArchiveError> {
        let key = cipher.key(file);
        let mut vector = [0; BLOCK];
        let mut ended = false;
        if cipher.method != Method::Rc4 {
            // An empty string has no block at all.
            let mut read = 0;
            while read < BLOCK {
                match input.read(&mut vector[read..]) {
                    Ok(0) => break,
                    Ok(count) => read += count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error.into()),
                }
            }
            ended = read == 0;
            if !ended && read < BLOCK {
                return Err(ends_early().into());
            }
        }
        let wrong = |_| ArchiveError::InvalidArchive("the key of the PDF has a wrong size".into());
        let engine = match cipher.method {
            Method::Aes128 => {
                let key: [u8; 16] = key.as_slice().try_into().map_err(wrong)?;
                Engine::Aes128(Box::new(cbc::Decryptor::new(
                    &Array::from(key),
                    &vector.into(),
                )))
            }
            Method::Aes256 => {
                let key: [u8; 32] = key.as_slice().try_into().map_err(wrong)?;
                Engine::Aes256(Box::new(cbc::Decryptor::new(
                    &Array::from(key),
                    &vector.into(),
                )))
            }
            _ => Engine::Rc4(Box::new(Rc4::new(&key))),
        };
        Ok(Self {
            input,
            engine,
            buffer: Zeroizing::new(vec![0; ROOM]),
            start: 0,
            end: 0,
            filled: 0,
            ended,
        })
    }

    /// Decrypt more. The last block says how much of it is padding, so it
    /// is held back until the input ends.
    fn fill(&mut self) -> io::Result<()> {
        self.buffer.copy_within(self.end..self.filled, 0);
        self.filled -= self.end;
        (self.start, self.end) = (0, 0);
        let kept = self.filled;
        while !self.ended && self.filled < ROOM {
            match self.input.read(&mut self.buffer[self.filled..]) {
                Ok(0) => self.ended = true,
                Ok(count) => self.filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
            if self.filled - kept >= ROOM / 2 {
                break;
            }
        }
        let bytes = &mut self.buffer[..self.filled];
        match &mut self.engine {
            Engine::Rc4(state) => {
                state.apply(bytes);
                self.end = self.filled;
            }
            engine => {
                let whole = bytes.len() / BLOCK * BLOCK;
                if self.ended && whole < bytes.len() {
                    // What can be read goes out before the error.
                    if whole == 0 {
                        return Err(ends_early());
                    }
                }
                let last = self.ended && whole == bytes.len();
                let ready = if self.ended {
                    whole
                } else {
                    whole.saturating_sub(BLOCK)
                };
                let (blocks, _) = Array::<u8, _>::slice_as_chunks_mut(&mut bytes[..ready]);
                match engine {
                    Engine::Aes128(cipher) => cipher.decrypt_blocks(blocks),
                    Engine::Aes256(cipher) => cipher.decrypt_blocks(blocks),
                    Engine::Rc4(_) => {}
                }
                self.end = ready;
                if last && ready > 0 {
                    // Some programs write no padding at all.
                    let count = usize::from(bytes[ready - 1]);
                    if (1..=BLOCK).contains(&count)
                        && bytes[ready - count..ready]
                            .iter()
                            .all(|&byte| usize::from(byte) == count)
                    {
                        self.end = ready - count;
                        self.filled = self.end;
                    }
                }
            }
        }
        Ok(())
    }
}

fn ends_early() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "the encrypted data ends inside a block of AES",
    )
}

impl<R: Read> Read for Decrypted<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        while self.start == self.end {
            if self.ended && self.filled == self.end {
                return Ok(0);
            }
            self.fill()?;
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

    #[test]
    fn a_password_is_prepared_as_the_standard_says() {
        assert_eq!(prepared("S\u{aa}SL\u{ad}prep\u{a0}\u{2168}"), "SaSLprep IX");
    }

    fn hex(text: &str) -> Vec<u8> {
        text.as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    /// The test vectors that are published with the cipher.
    #[test]
    fn rc4_gives_the_published_bytes() {
        for (key, plain, expected) in [
            (&b"Key"[..], &b"Plaintext"[..], "bbf316e8d940af0ad3"),
            (b"Wiki", b"pedia", "1021bf0420"),
            (b"Secret", b"Attack at dawn", "45a01f645fc35b383552544b9bf5"),
        ] {
            let mut bytes = plain.to_vec();
            Rc4::new(key).apply(&mut bytes);
            assert_eq!(bytes, hex(expected));
        }
    }

    fn encrypt(key: &[u8; 16], vector: [u8; 16], plain: &[u8], pad: bool) -> Vec<u8> {
        let mut data = plain.to_vec();
        if pad {
            let count = BLOCK - data.len() % BLOCK;
            data.extend(vec![count as u8; count]);
        }
        let mut cipher = cbc::Encryptor::<Aes128>::new(&Array::from(*key), &vector.into());
        let (blocks, _) = Array::<u8, _>::slice_as_chunks_mut(&mut data);
        cipher.encrypt_blocks(blocks);
        [&vector[..], &data].concat()
    }

    /// Reads of any size give the same bytes, with the padding left out.
    #[test]
    fn aes_data_ends_before_its_padding() {
        struct Small<'a>(&'a [u8], usize);
        impl Read for Small<'_> {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                let count = self.1.min(output.len());
                self.0.read(&mut output[..count])
            }
        }
        let file = FileKey(Zeroizing::new(vec![7; 16]));
        let cipher = Cipher {
            method: Method::Aes128,
            object: (12, 3),
        };
        let key: [u8; 16] = cipher.key(&file).as_slice().try_into().unwrap();
        for length in [0, 1, 15, 16, 17, ROOM - 1, ROOM, ROOM + 1, 3 * ROOM + 5] {
            let plain: Vec<u8> = (0..length).map(|index| (index % 249) as u8).collect();
            let data = encrypt(&key, [9; 16], &plain, true);
            for size in [1, 7, 4096, usize::MAX] {
                if size == 1 && length > ROOM {
                    continue;
                }
                let mut found = Vec::new();
                Decrypted::new(cipher, &file, Small(&data, size))
                    .unwrap()
                    .read_to_end(&mut found)
                    .unwrap();
                assert!(found == plain, "{length} bytes in reads of {size}");
            }
            // A part of a block is missing.
            let mut found = Vec::new();
            let cut = &data[..data.len() - 3];
            assert!(
                Decrypted::new(cipher, &file, cut)
                    .unwrap()
                    .read_to_end(&mut found)
                    .is_err()
            );
        }
        let plain = [0xaa; 32];
        let mut bytes = encrypt(&key, [1; 16], &plain, false);
        cipher.string(&file, &mut bytes).unwrap();
        assert_eq!(bytes, plain);
        let mut nothing = Vec::new();
        cipher.string(&file, &mut nothing).unwrap();
        assert!(nothing.is_empty());
    }
}
