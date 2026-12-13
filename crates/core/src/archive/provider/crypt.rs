//! The encryption of ZIP entries: what an entry declares, decrypting WinZip
//! AES and the traditional PKWARE cipher (ZipCrypto), and encrypting with
//! AES-256.
//!
//! All cryptography is the zip crate's: the key derivation, the ciphers, the
//! authentication code and the random salts. Its readers and writers of one
//! entry's encrypted data are private, so [`Decryptor`] gives the crate a
//! directory entry that calls the data stored, and gets back the entry's
//! compressed data, and [`AesEncoder`] takes the data of one stored entry out
//! of an archive the crate writes. Decompressing and compressing stay with
//! ArcForge, whose decoders ask before they take memory.

use std::io::{self, Write};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use std::io::{Cursor, Read};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use std::sync::Arc;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::read::{ArchiveOffset, Config, OwnedZipFileEntry};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::result::ZipError;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::unstable::read::ZipIterable;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::write::{SimpleFileOptions, StreamWriter};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::{AesMode, CompressionMethod, HasZipMetadata as _, ZipReadOptions, ZipWriter};

use super::super::{ArchiveError, ArchivePassword};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use super::headers::classic_u32;
use super::headers::{CentralRecord, u16_at};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use super::io::BudgetReader;

/// The method of an entry whose data WinZip AES encrypts. The method it was
/// compressed with is in the entry's AES extra field.
pub(super) const AES_METHOD: u16 = 99;
/// The WinZip AES extra field.
pub(super) const AES_EXTRA: u16 = 0x9901;
/// PKWARE's strong encryption header, which ArcForge does not read.
const STRONG_ENCRYPTION_EXTRA: u16 = 0x0017;
/// The cipher ArcForge encrypts with, as the capabilities name it.
pub(super) const WRITTEN_CIPHER: &str = "aes-256";
/// The version of the format a reader needs for AES.
pub(super) const AES_VERSION: u16 = 51;
/// The general purpose bit of an encrypted entry.
pub(super) const ENCRYPTED_FLAG: u16 = 1;
const STRONG_FLAG: u16 = 1 << 6;
/// The random bytes and the check byte before ZipCrypto's data.
const ZIPCRYPTO_HEADER: u64 = 12;

/// How an entry's data is encrypted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Encryption {
    None,
    /// The traditional cipher, which does not protect against an attack
    /// today. ArcForge reads it and never writes it.
    ZipCrypto,
    Aes(AesField),
    /// Encrypted in a way ArcForge does not read, and what it is.
    Unsupported(&'static str),
}

/// The WinZip AES extra field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AesField {
    /// 1 for AE-1, which keeps the CRC-32 of the plain data, 2 for AE-2,
    /// which records zero instead.
    vendor: u16,
    /// 1, 2 or 3 for a key of 128, 192 or 256 bits.
    strength: u8,
    /// The method the data was compressed with before it was encrypted.
    pub method: u16,
}

impl AesField {
    const DATA: usize = 7;

    /// What ArcForge writes: AE-2 with a 256-bit key. AE-2 records no
    /// CRC-32, which would tell something about the plain data of a small
    /// file to anyone.
    pub fn written(method: u16) -> Self {
        Self {
            vendor: 2,
            strength: 3,
            method,
        }
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let field = Self {
            vendor: u16_at(data.get(..Self::DATA)?, 0),
            strength: data[4],
            method: u16_at(data, 5),
        };
        (data.len() == Self::DATA
            && matches!(field.vendor, 1 | 2)
            && data[2..4] == *b"AE"
            && matches!(field.strength, 1..=3))
        .then_some(field)
    }

    /// The whole extra field, with its header.
    pub fn extra(self) -> [u8; 4 + Self::DATA] {
        let mut field = [0; 4 + Self::DATA];
        field[..2].copy_from_slice(&AES_EXTRA.to_le_bytes());
        field[2..4].copy_from_slice(&(Self::DATA as u16).to_le_bytes());
        field[4..6].copy_from_slice(&self.vendor.to_le_bytes());
        field[6..8].copy_from_slice(b"AE");
        field[8] = self.strength;
        field[9..].copy_from_slice(&self.method.to_le_bytes());
        field
    }

    /// The bytes encryption adds: the salt, half as long as the key, the
    /// 2-byte password verifier and the 10-byte authentication code.
    pub fn overhead(self) -> u64 {
        u64::from(self.strength) * 4 + 4 + 2 + 10
    }

    pub fn key_bits(self) -> u16 {
        u16::from(self.strength) * 64 + 64
    }

    /// Whether the entry's CRC-32 field is the plain data's.
    pub fn records_crc32(self) -> bool {
        self.vendor == 1
    }
}

/// The fields of an extra block whose framing was checked when it was read:
/// each field's offset, tag and data.
pub(super) fn extra_fields(extra: &[u8]) -> impl Iterator<Item = (usize, u16, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at;
        let header = extra.get(start..start + 4)?;
        let data = extra.get(start + 4..start + 4 + usize::from(u16_at(header, 2)))?;
        at = start + 4 + data.len();
        Some((start, u16_at(header, 0), data))
    })
}

impl Encryption {
    pub fn of(central: &CentralRecord) -> Self {
        let flags = central.flags();
        let mut aes = extra_fields(&central.extra).filter(|&(_, tag, _)| tag == AES_EXTRA);
        let field = aes.next().and_then(|(_, _, data)| AesField::parse(data));
        let strong = flags & STRONG_FLAG != 0
            || flags & ENCRYPTED_FLAG != 0
                && extra_fields(&central.extra).any(|(_, tag, _)| tag == STRONG_ENCRYPTION_EXTRA);
        if strong {
            return Self::Unsupported("PKWARE strong encryption");
        }
        match (flags & ENCRYPTED_FLAG != 0, central.method(), field) {
            (true, AES_METHOD, Some(field)) if aes.next().is_none() => Self::Aes(field),
            (true, AES_METHOD, _) => Self::Unsupported("an AES header that is not WinZip's"),
            (true, _, _) => Self::ZipCrypto,
            (false, _, _) => Self::None,
        }
    }

    /// The bytes the encryption adds to the compressed data.
    pub fn overhead(self) -> u64 {
        match self {
            Self::ZipCrypto => ZIPCRYPTO_HEADER,
            Self::Aes(field) => field.overhead(),
            Self::None | Self::Unsupported(_) => 0,
        }
    }

    /// The name Info and the command line show.
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::None => return None,
            Self::ZipCrypto => "ZipCrypto (weak)",
            Self::Aes(field) => match field.key_bits() {
                128 => "AES-128",
                192 => "AES-192",
                _ => "AES-256",
            },
            Self::Unsupported(kind) => kind,
        })
    }
}

/// Why an entry's decryption did not start.
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) enum DecryptError {
    /// The entry's password verifier refuses the password.
    WrongPassword,
    Other(ArchiveError),
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl From<ZipError> for DecryptError {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::InvalidPassword => Self::WrongPassword,
            error => Self::Other(error.into()),
        }
    }
}

/// The zip crate's entry for an encrypted entry's data, with the data called
/// stored.
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) struct Decryptor {
    entry: OwnedZipFileEntry,
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl Decryptor {
    /// `data_start` is where the data starts, as the checked local header
    /// says.
    pub fn new(
        central: &CentralRecord,
        encryption: Encryption,
        data_start: u64,
    ) -> Result<Self, ArchiveError> {
        let (method, aes) = match encryption {
            Encryption::ZipCrypto => (0, None),
            Encryption::Aes(field) => (
                AES_METHOD,
                // AE-2, so the crate does not compare the CRC-32 of the
                // compressed data with the plain data's.
                Some(AesField {
                    vendor: 2,
                    method: 0,
                    ..field
                }),
            ),
            Encryption::None | Encryption::Unsupported(_) => {
                return Err(ArchiveError::Unsupported(
                    "the entry has no encryption ArcForge reads".into(),
                ));
            }
        };
        let Some(size) = central.compressed_size.checked_sub(encryption.overhead()) else {
            return Err(ArchiveError::InvalidArchive(
                "an encrypted entry is shorter than its encryption header".into(),
            ));
        };
        let wide = central.compressed_size >= u64::from(u32::MAX);
        let mut extra = Vec::new();
        if wide {
            extra.extend_from_slice(&1_u16.to_le_bytes());
            extra.extend_from_slice(&16_u16.to_le_bytes());
            extra.extend_from_slice(&size.to_le_bytes());
            extra.extend_from_slice(&central.compressed_size.to_le_bytes());
        }
        extra.extend(aes.iter().flat_map(|field| field.extra()));
        let sizes = if wide {
            [u32::MAX; 2]
        } else {
            [classic_u32(central.compressed_size), classic_u32(size)]
        };
        // The flags, time and CRC-32 stay: ZipCrypto's check byte is one
        // of the time or of the CRC-32, as the descriptor flag says.
        let mut directory = Vec::with_capacity(46 + 1 + extra.len() + 22);
        directory.extend_from_slice(b"PK\x01\x02");
        directory.extend_from_slice(&AES_VERSION.to_le_bytes());
        directory.extend_from_slice(&AES_VERSION.to_le_bytes());
        directory.extend_from_slice(&(central.flags() & (ENCRYPTED_FLAG | 8)).to_le_bytes());
        directory.extend_from_slice(&u16::to_le_bytes(method));
        directory.extend_from_slice(&central.header[12..20]);
        directory.extend(sizes.iter().flat_map(|size| size.to_le_bytes()));
        directory.extend_from_slice(&1_u16.to_le_bytes());
        directory.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        // No comment, disk, attributes or local header offset.
        directory.extend_from_slice(&[0; 14]);
        directory.push(b'x');
        directory.extend_from_slice(&extra);
        let length = directory.len() as u32;
        directory.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        directory.extend_from_slice(&length.to_le_bytes());
        directory.extend_from_slice(&[0; 6]);
        let mut archive = ZipIterable::try_new(
            Cursor::new(directory),
            Config {
                archive_offset: ArchiveOffset::Known(0),
            },
        )?;
        let entry: OwnedZipFileEntry = archive
            .files()?
            .next()
            .ok_or_else(|| ArchiveError::InvalidArchive("no entry to decrypt".into()))??
            .into();
        // A new entry's cache is empty, so this cannot fail.
        let _ = entry.get_metadata().data_start.set(data_start);
        Ok(Self { entry })
    }

    /// Check the password as far as the entry's header can, and decrypt the
    /// compressed data. The reader reaches its end only after the
    /// authentication code of AES data matched. ZipCrypto has none.
    pub fn open<'a>(
        &'a self,
        reader: &'a mut BudgetReader,
        password: &ArchivePassword,
    ) -> Result<impl Read + 'a, DecryptError> {
        Ok(self.entry.as_ref().with_reader(
            reader,
            ZipReadOptions::new()
                .password(Some(password.expose()))
                .ignore_crc32(true),
        )?)
    }
}

/// Encrypts one entry's data with AES-256 as it is written, and passes it on
/// as the archive stores it: the random salt, the password verifier, the
/// encrypted data and the authentication code.
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(super) struct AesEncoder<W: Write> {
    zip: Option<ZipWriter<StreamWriter<EntryData<W>>>>,
    /// Where the entry's data ends, once known.
    end: Arc<AtomicU64>,
    plain: u64,
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl<W: Write> AesEncoder<W> {
    pub fn new(inner: W, password: &ArchivePassword) -> Result<Self, ArchiveError> {
        let end = Arc::new(AtomicU64::new(u64::MAX));
        let mut zip = ZipWriter::new_stream(EntryData {
            inner,
            header: [0; 30],
            held: 0,
            skip: 0,
            passed: 0,
            end: Arc::clone(&end),
        });
        zip.start_file(
            "x",
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .large_file(true)
                .with_aes_encryption_bytes(AesMode::Aes256, password.expose()),
        )?;
        Ok(Self {
            zip: Some(zip),
            end,
            plain: 0,
        })
    }

    /// Write the authentication code. Returns the writer, and the bytes it
    /// was given.
    pub fn finish(mut self) -> Result<(W, u64), ArchiveError> {
        let length = self
            .plain
            .checked_add(AesField::written(0).overhead())
            .ok_or_else(|| ArchiveError::LimitExceeded("encrypted entry length".into()))?;
        let Some(zip) = self.zip.take() else {
            return Err(ArchiveError::Io("the encoder was already finished".into()));
        };
        self.end.store(length, Ordering::Relaxed);
        let data = zip.finish()?.into_inner();
        if data.passed != length {
            return Err(ArchiveError::Io(
                "the encrypted data has another length than its method gives it".into(),
            ));
        }
        Ok((data.inner, length))
    }
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl<W: Write> Write for AesEncoder<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let zip = self
            .zip
            .as_mut()
            .ok_or_else(|| io::Error::other("the encoder was already finished"))?;
        let count = zip.write(bytes)?;
        self.plain += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl<W: Write> Drop for AesEncoder<W> {
    fn drop(&mut self) {
        // The crate completes an archive it drops. After a failure nothing
        // more may reach the writer.
        self.end.store(0, Ordering::Relaxed);
    }
}

/// Passes on one entry's data and drops its local header, its descriptor and
/// the directory.
#[cfg(not(arcforge_variant = "unpacker-free"))]
struct EntryData<W> {
    inner: W,
    header: [u8; 30],
    held: usize,
    /// Bytes of the entry's name and extra field still to come.
    skip: usize,
    passed: u64,
    end: Arc<AtomicU64>,
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl<W: Write> Write for EntryData<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut rest = bytes;
        if self.held < self.header.len() {
            let count = rest.len().min(self.header.len() - self.held);
            self.header[self.held..self.held + count].copy_from_slice(&rest[..count]);
            self.held += count;
            rest = &rest[count..];
            if self.held < self.header.len() {
                return Ok(bytes.len());
            }
            self.skip =
                usize::from(u16_at(&self.header, 26)) + usize::from(u16_at(&self.header, 28));
        }
        let skipped = rest.len().min(self.skip);
        self.skip -= skipped;
        rest = &rest[skipped..];
        let room = self.end.load(Ordering::Relaxed).saturating_sub(self.passed);
        let count = usize::try_from(room).map_or(rest.len(), |room| room.min(rest.len()));
        self.inner.write_all(&rest[..count])?;
        self.passed += count as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

// Keep the shared rewrite signature type-checkable without an encryption writer.
#[cfg(arcforge_variant = "unpacker-free")]
pub(super) struct AesEncoder<W: Write>(std::marker::PhantomData<W>);

#[cfg(arcforge_variant = "unpacker-free")]
impl<W: Write> AesEncoder<W> {
    pub fn new(_output: W, _password: &ArchivePassword) -> Result<Self, ArchiveError> {
        Err(super::super::capabilities::not_in_this_build(
            "ZIP encryption",
        ))
    }

    pub fn finish(self) -> Result<(W, u64), ArchiveError> {
        Err(super::super::capabilities::not_in_this_build(
            "ZIP encryption",
        ))
    }
}

#[cfg(arcforge_variant = "unpacker-free")]
impl<W: Write> Write for AesEncoder<W> {
    fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}
