//! Encrypted disk images, as `hdiutil create -encryption` and Disk Utility
//! write them. The header names the cipher and the place of the data. It also
//! has the keys of the data, once for each way to open the image. The copy for
//! the password is encrypted with a key that PBKDF2 derives from it.
//!
//! Each block of the data is encrypted with AES-CBC on its own. Its vector is
//! the HMAC of its number, so a block can be read without the ones before it.
use super::super::super::index::{Index, Span};
use super::{ArchiveError, bad, be32, be64};
use crate::archive::source::{ImageOrigin, ReadSource, SourceIdentity};
use crate::archive::{ArchivePassword, PasswordEvidence};
use aes::cipher::{BlockModeDecrypt, InnerIvInit, KeyInit, KeyIvInit, array::Array};
use aes::{Aes128, Aes192, Aes256};
use sha1::{Digest, Sha1};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

pub(super) const MAGIC: &[u8] = b"encrcdsa";
const HEADER: u64 = 76;
const SLOT: u64 = 20;
const MAX_SLOTS: u64 = 64;
/// A key's record up to its encrypted bytes, and the most of it that is read.
const RECORD: usize = 104;
const MAX_RECORD: u64 = 4096;
/// `hdiutil` takes some hundred thousand iterations. This many, for all keys of
/// an image together, take about ten seconds.
const MAX_ITERATIONS: u64 = 1 << 26;
/// `hdiutil` writes blocks of 512 bytes. A read of 32 KiB, as the copies do,
/// then never decrypts a block twice.
const MAX_BLOCK: u64 = 32 << 10;
/// The number that the header gives AES, and the one of Triple DES.
const AES: u64 = 0x8000_0001;
const TRIPLE_DES: u64 = 17;
const PBKDF2: u64 = 103;
const HMAC_SHA1: u64 = 91;
const PASSWORD_SLOT: u64 = 1;
const MAC_KEY: usize = 20;
/// What follows the two keys, so that a wrong password is noticed.
const MARK: &[u8] = b"CKIE\0";
/// The bytes of the key that the password gives.
const WRAP_KEY: usize = 24;
/// How many iterations pass between two looks at a cancel.
const POLL: u64 = 1024;

fn unsupported(reason: &str) -> ArchiveError {
    ArchiveError::Unsupported(reason.into())
}

enum Cipher {
    Aes128(Box<Aes128>),
    Aes256(Box<Aes256>),
}

/// The keys of an image, and where its data is.
pub(in crate::archive::views) struct Volume {
    cipher: Cipher,
    /// SHA-1 after the inner and the outer pad of the HMAC key.
    inner: Sha1,
    outer: Sha1,
    data: Span,
    block: u64,
}

impl fmt::Debug for Volume {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Volume")
            .field("cipher", &self.cipher())
            .field("data", &self.data)
            .field("block", &self.block)
            .finish_non_exhaustive()
    }
}

/// An image that its password opened.
#[derive(Debug)]
pub(in crate::archive::views) struct Unlocked {
    pub password: ArchivePassword,
    pub volume: Arc<Volume>,
}

/// SHA-1 after each pad of an HMAC key.
fn pads(key: &[u8]) -> (Sha1, Sha1) {
    let mut block = Zeroizing::new([0_u8; 64]);
    if key.len() > block.len() {
        block[..MAC_KEY].copy_from_slice(&Sha1::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |with: u8| Sha1::new_with_prefix(Zeroizing::new(block.map(|byte| byte ^ with)));
    (pad(0x36), pad(0x5c))
}

fn hmac((inner, outer): (&Sha1, &Sha1), text: &[&[u8]]) -> [u8; MAC_KEY] {
    let mut hash = inner.clone();
    for part in text {
        hash.update(part);
    }
    outer
        .clone()
        .chain_update(hash.finalize())
        .finalize()
        .into()
}

/// PBKDF2 with HMAC-SHA-1. The image says how many iterations there are, so
/// `poll` can stop it. It gets how many were done since the last call.
fn derive(
    password: &[u8],
    salt: &[u8],
    iterations: u64,
    mut poll: impl FnMut(u64) -> Result<(), ArchiveError>,
) -> Result<Zeroizing<[u8; WRAP_KEY]>, ArchiveError> {
    let (inner, outer) = pads(password);
    let keyed = (&inner, &outer);
    let mut key = Zeroizing::new([0; WRAP_KEY]);
    for (number, part) in (1_u32..).zip(key.chunks_mut(MAC_KEY)) {
        let mut last = Zeroizing::new(hmac(keyed, &[salt, &number.to_be_bytes()]));
        let mut sum = last.clone();
        for round in 1..iterations {
            if round.is_multiple_of(POLL) {
                poll(POLL)?;
            }
            *last = hmac(keyed, &[last.as_slice()]);
            for (byte, next) in sum.iter_mut().zip(last.iter()) {
                *byte ^= next;
            }
        }
        part.copy_from_slice(&sum[..part.len()]);
    }
    Ok(key)
}

fn blocks_of<N: aes::cipher::array::ArraySize>(bytes: &mut [u8]) -> &mut [Array<u8, N>] {
    Array::<u8, N>::slice_as_chunks_mut(bytes).0
}

/// A copy of the keys that a password opens.
struct Slot {
    salt: Vec<u8>,
    iterations: u64,
    vector: [u8; 16],
    triple_des: bool,
    wrapped: Vec<u8>,
}

impl Slot {
    fn read(record: &[u8]) -> Result<Self, ArchiveError> {
        if record.len() < RECORD {
            return Err(bad("short key in an encrypted DMG"));
        }
        let [kdf, prf, iterations, salt] = [0, 4, 8, 12].map(|at| be32(record, at));
        let [bits, algorithm, padding, mode, size] =
            [84, 88, 92, 96, 100].map(|at| be32(record, at));
        // 7 is PKCS #7, 6 is CBC.
        if kdf != PBKDF2
            || prf != 0
            || bits != WRAP_KEY as u64 * 8
            || (padding, mode) != (7, 6)
            || !matches!(algorithm, AES | TRIPLE_DES)
        {
            return Err(unsupported(
                "ArcForge does not know how the key of this encrypted DMG is protected.",
            ));
        }
        let triple_des = algorithm == TRIPLE_DES;
        let vector = be32(record, 48) as usize;
        let wrapped = usize::try_from(size)
            .ok()
            .and_then(|size| record[RECORD..].get(..size));
        let Some(wrapped) = wrapped.filter(|wrapped| {
            !wrapped.is_empty()
                && wrapped
                    .len()
                    .is_multiple_of(if triple_des { 8 } else { 16 })
        }) else {
            return Err(bad("invalid key length in an encrypted DMG"));
        };
        if iterations == 0 || !(1..=32).contains(&salt) || !matches!(vector, 8 | 16) {
            return Err(bad("invalid key settings in an encrypted DMG"));
        }
        Ok(Self {
            salt: record[16..16 + salt as usize].to_vec(),
            iterations,
            // macOS 26 and later give AES a vector of eight bytes, and zeros
            // after it.
            vector: std::array::from_fn(|i| if i < vector { record[52 + i] } else { 0 }),
            triple_des,
            wrapped: wrapped.to_vec(),
        })
    }

    /// The key of the data and the one of the vectors, if `key` is right.
    fn unwrap(&self, key: &[u8; WRAP_KEY], length: usize) -> Option<Zeroizing<Vec<u8>>> {
        let mut plain = Zeroizing::new(self.wrapped.clone());
        if self.triple_des {
            let vector: [u8; 8] = self.vector[..8].try_into().expect("half a vector");
            cbc::Decryptor::<des::TdesEde3>::new(&Array::from(*key), &vector.into())
                .decrypt_blocks(blocks_of(&mut plain));
        } else {
            cbc::Decryptor::<Aes192>::new(&Array::from(*key), &self.vector.into())
                .decrypt_blocks(blocks_of(&mut plain));
        }
        let padding = usize::from(*plain.last()?);
        let size = plain.len().checked_sub(padding)?;
        let keys = length + MAC_KEY;
        // Both lengths leave a padding that a wrong key does not give by chance.
        let right = plain[size..]
            .iter()
            .all(|byte| usize::from(*byte) == padding)
            && (size == keys || (size == keys + MARK.len() && &plain[keys..size] == MARK));
        plain.truncate(keys);
        right.then_some(plain)
    }
}

impl Volume {
    /// Open the image with its password. The key shows whether the password
    /// is right, before any of the data is read.
    pub(super) fn unlock(
        ix: &mut Index<'_>,
        image: Span,
        password: Option<&ArchivePassword>,
    ) -> Result<Unlocked, ArchiveError> {
        let head = ix.read(image.part(0, HEADER)?)?;
        if be32(&head, 8) != 2 {
            return Err(unsupported(
                "ArcForge does not know this version of encrypted DMG images.",
            ));
        }
        let bits = be32(&head, 24);
        // 5 is CBC without padding.
        if be32(&head, 12) != 16
            || be32(&head, 16) != 5
            || be32(&head, 20) != AES
            || !matches!(bits, 128 | 256)
            || be32(&head, 28) != HMAC_SHA1
            || be32(&head, 32) != MAC_KEY as u64 * 8
        {
            return Err(unsupported(
                "ArcForge does not know the encryption of this DMG.",
            ));
        }
        let block = be32(&head, 52);
        let (length, start, slots) = (be64(&head, 56), be64(&head, 64), be32(&head, 72));
        if !(512..=MAX_BLOCK).contains(&block) || !block.is_power_of_two() {
            return Err(bad("invalid block size in an encrypted DMG"));
        }
        if slots == 0 || slots > MAX_SLOTS {
            return Err(bad("invalid number of keys in an encrypted DMG"));
        }
        let stored = length
            .checked_next_multiple_of(block)
            .filter(|stored| *stored != 0)
            .ok_or_else(|| bad("invalid length of an encrypted DMG"))?;
        if start < HEADER + slots * SLOT {
            return Err(bad("the data of an encrypted DMG overlaps its header"));
        }
        let data = Span {
            len: length,
            ..image
                .part(start, stored)
                .map_err(|_| bad("the encrypted DMG ends before its data"))?
        };
        if stored / block > u64::from(u32::MAX) {
            return Err(unsupported("This encrypted DMG is too large."));
        }
        let table = ix.read(image.table(HEADER, slots, SLOT)?)?;
        let mut found = Vec::new();
        let mut problem = None;
        for slot in table.as_chunks::<{ SLOT as usize }>().0 {
            if be32(slot, 0) != PASSWORD_SLOT {
                continue;
            }
            let (at, size) = (be64(slot, 4), be64(slot, 12));
            let end = at.checked_add(size);
            if size > MAX_RECORD || end.is_none_or(|end| end > start) {
                return Err(bad("invalid key place in an encrypted DMG"));
            }
            match Slot::read(&ix.read(image.part(at, size)?)?) {
                Ok(slot) => found.push(slot),
                Err(error) => problem = Some(error),
            }
        }
        if found.is_empty() {
            return Err(problem.unwrap_or_else(|| {
                unsupported(
                    "This DMG opens only with a certificate, and ArcForge opens encrypted images with a password.",
                )
            }));
        }
        let rounds: u64 = found.iter().map(|slot| slot.iterations).sum();
        if rounds > MAX_ITERATIONS {
            return Err(unsupported(
                "The key of this encrypted DMG would take too long to derive.",
            ));
        }
        let password = password.ok_or(ArchiveError::PasswordRequired { entry_id: None })?;
        // The key has two parts, each of which takes all the iterations.
        let (mut done, total) = (0, 2 * rounds);
        for slot in &found {
            let key = derive(password.expose(), &slot.salt, slot.iterations, |count| {
                done += count;
                ix.deriving(done, total);
                ix.check()
            })?;
            let size = bits as usize / 8;
            let Some(keys) = slot.unwrap(&key, size) else {
                continue;
            };
            let (secret, mac) = keys.split_at(size);
            let (inner, outer) = pads(mac);
            let wrong = |_| bad("invalid key of an encrypted DMG");
            return Ok(Unlocked {
                password: password.share(),
                volume: Arc::new(Self {
                    cipher: if size == 16 {
                        Cipher::Aes128(Box::new(Aes128::new_from_slice(secret).map_err(wrong)?))
                    } else {
                        Cipher::Aes256(Box::new(Aes256::new_from_slice(secret).map_err(wrong)?))
                    },
                    inner,
                    outer,
                    data,
                    block,
                }),
            });
        }
        // The password can belong to a key that ArcForge cannot read.
        Err(problem.unwrap_or(ArchiveError::WrongPassword {
            entry_id: None,
            evidence: PasswordEvidence::CheckValue,
        }))
    }

    pub(super) fn cipher(&self) -> &'static str {
        match self.cipher {
            Cipher::Aes128(_) => "AES-128",
            Cipher::Aes256(_) => "AES-256",
        }
    }

    /// The bytes of the image in `parent`, which holds the encrypted ones.
    pub fn source(self: &Arc<Self>, parent: Arc<dyn ReadSource>) -> Arc<dyn ReadSource> {
        Arc::new(Decrypted {
            volume: Arc::clone(self),
            parent,
        })
    }

    /// Decrypt whole blocks, of which the first is `number`.
    fn decrypt(&self, number: u64, bytes: &mut [u8]) {
        let keyed = (&self.inner, &self.outer);
        for (number, block) in (number..).zip(bytes.chunks_exact_mut(self.block as usize)) {
            // The count of blocks was checked to fit when the image opened.
            let hash = hmac(keyed, &[&(number as u32).to_be_bytes()]);
            let vector: [u8; 16] = hash[..16].try_into().expect("a hash is longer");
            let (vector, block) = (Array::from(vector), blocks_of(block));
            match &self.cipher {
                Cipher::Aes128(key) => {
                    cbc::Decryptor::inner_iv_init(&**key, &vector).decrypt_blocks(block);
                }
                Cipher::Aes256(key) => {
                    cbc::Decryptor::inner_iv_init(&**key, &vector).decrypt_blocks(block);
                }
            }
        }
    }
}

/// An encrypted image as the bytes that it protects. They are decrypted for
/// each read and not kept.
#[derive(Debug)]
struct Decrypted {
    volume: Arc<Volume>,
    parent: Arc<dyn ReadSource>,
}

impl Decrypted {
    /// Read whole blocks from block `number` on.
    fn fill(&self, number: u64, bytes: &mut [u8], charged: &mut u64) -> Result<(), ArchiveError> {
        let mut at = self.volume.data.at + number * self.volume.block;
        let mut rest = &mut *bytes;
        while !rest.is_empty() {
            let count = self.parent.read_counted(at, rest, charged)?;
            // The image was long enough when it opened.
            if count == 0 || count > rest.len() {
                return Err(ArchiveError::SourceChanged);
            }
            at += count as u64;
            rest = &mut rest[count..];
        }
        self.volume.decrypt(number, bytes);
        Ok(())
    }
}

impl ReadSource for Decrypted {
    fn len(&self) -> u64 {
        self.volume.data.len
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.read_counted(offset, buffer, &mut 0)
    }
    fn read_counted(
        &self,
        offset: u64,
        buffer: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        let left = self.len().saturating_sub(offset).min(buffer.len() as u64);
        if left == 0 {
            return Ok(0);
        }
        let size = self.volume.block;
        let (number, skip) = (offset / size, (offset % size) as usize);
        let whole = (left / size * size) as usize;
        if skip == 0 && whole != 0 {
            self.fill(number, &mut buffer[..whole], charged)?;
            return Ok(whole);
        }
        let mut block = Zeroizing::new(vec![0; size as usize]);
        self.fill(number, &mut block, charged)?;
        let count = (block.len() - skip).min(left as usize);
        buffer[..count].copy_from_slice(&block[skip..][..count]);
        Ok(count)
    }
    /// Whole blocks are read, also for a part of one.
    fn stored_bytes(&self, offset: u64, length: u64) -> u64 {
        if length == 0 {
            return 0;
        }
        let size = self.volume.block;
        let start = offset / size * size;
        let end = offset
            .saturating_add(length)
            .div_ceil(size)
            .saturating_mul(size);
        let at = self.volume.data.at.saturating_add(start);
        self.parent.stored_bytes(at, end - start)
    }
    fn identity(&self) -> &SourceIdentity {
        self.parent.identity()
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.parent.check_unchanged()
    }
    fn check_unchanged_in(&self, offset: u64, length: u64) -> Result<(), ArchiveError> {
        let at = self.volume.data.at.saturating_add(offset);
        self.parent.check_unchanged_in(at, length)
    }
    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        self.parent.image_origin()
    }
    fn set_files(&self) -> Vec<PathBuf> {
        self.parent.set_files()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::source::HostFile;
    use aes::cipher::BlockModeEncrypt;

    #[test]
    fn rfc_6070_gives_the_derived_keys() {
        for (iterations, key) in [
            (1, "0c60c80f961f0e71f3a9b524af6012062fe037a6"),
            (4096, "4b007901b765489abead49d926f721d065a429c1"),
        ] {
            let found = derive(b"password", b"salt", iterations, |_| Ok(())).unwrap();
            let found: String = found[..20].iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(found, key);
        }
    }

    /// Any range of the image gives the bytes that it protects, also one that
    /// starts or ends inside a block or at the short last block.
    #[test]
    fn every_range_decrypts_to_its_own_bytes() {
        let plain: Vec<u8> = (0..512 * 5 + 100_u32).map(|n| (n * 7 / 5) as u8).collect();
        let (inner, outer) = pads(&[5; MAC_KEY]);
        let key = Array::from([3; 16]);
        let mut stored = vec![1; 300];
        for (number, block) in (0_u32..).zip(plain.chunks(512)) {
            let mut block = block.to_vec();
            block.resize(512, 0);
            let hash = hmac((&inner, &outer), &[&number.to_be_bytes()]);
            let vector = Array::try_from(&hash[..16]).unwrap();
            cbc::Encryptor::<Aes128>::new(&key, &vector).encrypt_blocks(blocks_of(&mut block));
            stored.extend(block);
        }
        let name = format!("arcforge-encrypted-ranges-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, stored).unwrap();
        let volume = Arc::new(Volume {
            cipher: Cipher::Aes128(Box::new(Aes128::new(&key))),
            inner,
            outer,
            data: Span {
                at: 300,
                len: plain.len() as u64,
            },
            block: 512,
        });
        let source = volume.source(Arc::new(HostFile::open_selected(&path).unwrap()));
        assert_eq!(source.len(), plain.len() as u64);
        for (offset, length, stored) in [(0, 0, 0), (0, 512, 512), (511, 2, 1024), (2600, 1, 512)] {
            assert_eq!(source.stored_bytes(offset, length), stored);
        }
        for start in [
            0, 1, 511, 512, 513, 1024, 2559, 2560, 2600, 2659, 2660, 9000,
        ] {
            for length in [0, 1, 511, 512, 513, 1500, 4000] {
                let mut bytes = vec![0; length];
                let mut have = 0;
                loop {
                    let count = source
                        .read_at((start + have) as u64, &mut bytes[have..])
                        .unwrap();
                    if count == 0 {
                        break;
                    }
                    have += count;
                }
                let from = start.min(plain.len());
                assert_eq!(bytes[..have], plain[from..(from + length).min(plain.len())]);
            }
        }
        drop(source);
        std::fs::remove_file(path).unwrap();
    }
}
