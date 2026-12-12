//! The passwords of a save: entries keep their encryption, files from disk
//! written beside encrypted ones are encrypted too, and a staged password
//! change writes every file's data again under the new password, or without
//! one. ArcForge encrypts with AES-256 only.

use super::super::crypt::{AesEncoder, Encryption};
use super::super::payload::SessionPassword;
use super::super::{check_readable, encrypted};
use super::*;
use crate::archive::{
    ArchivePassword, DecoderMemory, PasswordChange, RewriteEncryption, RewritePassword,
};

pub(super) struct Protection {
    /// The password of the entries that stay as they are, and of the files
    /// added beside them.
    session: Option<SessionPassword>,
    change: Option<PasswordChange>,
    /// Whether the source has an encrypted entry ArcForge reads.
    sealed: bool,
}

impl Protection {
    pub fn new(source: &SourceState, edits: ArchiveEdits<'_>) -> Self {
        Self {
            session: source.session_password(),
            change: edits.files.password.clone(),
            sealed: source
                .records
                .iter()
                .any(|record| encrypted(record) && check_readable(record).is_ok()),
        }
    }

    /// The password of a file added from disk. Beside encrypted entries a
    /// plain file would be a silent gap, so it is encrypted as they are.
    pub fn added(&self) -> Option<&ArchivePassword> {
        match &self.change {
            Some(PasswordChange::Set(password) | PasswordChange::SetWithNames { password, .. }) => {
                Some(password)
            }
            Some(PasswordChange::Remove) => None,
            None if self.sealed => self.session.as_ref().map(|kept| &kept.password),
            None => None,
        }
    }

    /// The password of the file that takes the place of `record`'s data.
    pub fn replaced(&self, record: &ProviderRecord) -> Option<&ArchivePassword> {
        if self.change.is_none() && !encrypted(record) {
            return None;
        }
        self.added()
    }

    /// How the entry's own data changes. `None` copies it as it is.
    fn recoding(&self, record: &ProviderRecord) -> Option<Recoding<'_>> {
        match &self.change {
            Some(PasswordChange::Set(password) | PasswordChange::SetWithNames { password, .. })
                if encrypted(record) || !super::super::is_directory(record) =>
            {
                Some(Recoding::Encrypt(password))
            }
            Some(PasswordChange::Remove) if encrypted(record) => Some(Recoding::Decrypt),
            _ => None,
        }
    }

    /// The password the written archive opens with.
    pub fn written(&self) -> Option<SessionPassword> {
        match &self.change {
            Some(PasswordChange::Set(password) | PasswordChange::SetWithNames { password, .. }) => {
                Some(SessionPassword {
                    password: password.share(),
                    checked: true,
                })
            }
            Some(PasswordChange::Remove) => None,
            None => self.session.as_ref().map(SessionPassword::share),
        }
    }

    /// Refuse a save, before anything is written, whose password does not
    /// open every encrypted entry it reads. `read` are the entries whose own
    /// data the output keeps, and `adds` says whether it gets files from
    /// disk under the session's password.
    pub fn check(
        &self,
        source: &SourceState,
        reader: &mut BudgetReader,
        read: &[usize],
        adds: bool,
        memory: DecoderMemory,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if matches!(
            self.change,
            Some(PasswordChange::SetWithNames {
                encrypt_names: true,
                ..
            })
        ) {
            return Err(ArchiveError::Unsupported(
                "ZIP cannot encrypt the names of its entries".into(),
            ));
        }
        if matches!(self.change, Some(PasswordChange::Remove)) && !self.sealed {
            return Err(ArchiveError::Unsupported(
                "the archive has no encrypted files, so there is no password to remove".into(),
            ));
        }
        let sealed = |&index: &usize| encrypted(&source.records[index]);
        let mut wanted = read.iter().copied().filter(sealed).peekable();
        let adds = adds && self.change.is_none() && self.sealed;
        let first = wanted.peek().copied();
        if first.is_none() && !adds {
            return Ok(());
        }
        let Some(session) = &self.session else {
            let first = first.or_else(|| (0..source.records.len()).find(sealed));
            return Err(ArchiveError::PasswordRequired {
                entry_id: first.map(|index| index as EntryId),
            });
        };
        let mut refused = None;
        let mut opened = session.checked;
        for index in wanted {
            cancel.check()?;
            let record = &source.records[index];
            match source
                .access(record, index as EntryId, memory, cancel)
                .check_password(reader)
            {
                Ok(()) => opened |= matches!(record.encryption, Encryption::Aes(_)),
                Err(error @ ArchiveError::WrongPassword { .. }) => {
                    refused.get_or_insert((index, error));
                }
                Err(error) => return Err(error),
            }
        }
        if let Some((index, error)) = refused {
            if !opened {
                return Err(error);
            }
            let name = String::from_utf8_lossy(&source.records[index].raw.name);
            return Err(ArchiveError::Unsupported(format!(
                "{name} has another password than the files the archive's password opens, and ArcForge saves an encrypted archive only when one password opens all its files"
            )));
        }
        if adds && !opened {
            // ZipCrypto's one check byte takes one wrong password in 256.
            // New files must not be locked with a password that was never
            // right, so one entry is read with it.
            let smallest = (0..source.records.len())
                .filter(sealed)
                .filter(|&index| {
                    let record = &source.records[index];
                    record.raw.size != 0 && check_readable(record).is_ok()
                })
                .min_by_key(|&index| source.records[index].raw.compressed_size);
            if let Some(index) = smallest {
                let record = &source.records[index];
                source.read_entry(
                    reader,
                    record,
                    index as EntryId,
                    memory,
                    cancel,
                    &mut |_| cancel.check(),
                )?;
            }
        }
        Ok(())
    }

    /// What the save encrypts and decrypts, for its report. `read` are the
    /// entries whose data it keeps and `replaced` those it writes from disk.
    pub fn report<'r>(
        &self,
        read: impl Iterator<Item = &'r ProviderRecord>,
        replaced: impl Iterator<Item = &'r ProviderRecord>,
        added: usize,
    ) -> Option<RewriteEncryption> {
        let mut report = RewriteEncryption {
            password: match &self.change {
                Some(PasswordChange::Set(_) | PasswordChange::SetWithNames { .. })
                    if self.sealed =>
                {
                    RewritePassword::Changed
                }
                Some(PasswordChange::Set(_) | PasswordChange::SetWithNames { .. }) => {
                    RewritePassword::Set
                }
                Some(PasswordChange::Remove) => RewritePassword::Removed,
                None => RewritePassword::Kept,
            },
            files_encrypted: 0,
            files_decrypted: 0,
            names_encrypted: None,
        };
        for record in read {
            match self.recoding(record) {
                Some(Recoding::Encrypt(_)) => report.files_encrypted += 1,
                Some(Recoding::Decrypt) => report.files_decrypted += 1,
                None => {}
            }
        }
        let replaced = replaced
            .filter(|record| self.replaced(record).is_some())
            .count();
        let added = if self.added().is_some() { added } else { 0 };
        report.files_encrypted += (replaced + added) as u64;
        (self.change.is_some() || report.files_encrypted != 0).then_some(report)
    }
}

#[derive(Clone, Copy)]
enum Recoding<'a> {
    Encrypt(&'a ArchivePassword),
    Decrypt,
}

/// What an entry's own data was written as, and the bytes its record took.
pub(super) struct WrittenEntry {
    /// Set when the data was encrypted or decrypted anew.
    pub data: Option<WrittenData>,
    pub length: u64,
}

/// Where an entry's local record is in the source.
#[derive(Clone, Copy)]
pub(super) struct SourceRecord<'a> {
    pub source: &'a SourceState,
    pub index: usize,
    pub region: LocalRegion,
}

impl SourceRecord<'_> {
    /// Write the entry under the names of `encoded`: its data as it is, or
    /// decrypted and encrypted as the save's password change asks. The
    /// compressed data stays the same either way.
    #[allow(clippy::too_many_arguments)] // One save's state, borrowed apart.
    pub fn write<W: Write>(
        self,
        reader: &mut BudgetReader,
        writer: &mut W,
        encoded: &SerializedRepresentation,
        local_header: &mut Vec<u8>,
        protection: &Protection,
        memory: DecoderMemory,
        cancel: &CancellationToken,
    ) -> Result<WrittenEntry, ArchiveError> {
        let (data_start, fingerprint, end, _) = self.region;
        let record = &self.source.records[self.index];
        let start = record.raw.local_offset;
        local_header.resize((data_start - start) as usize, 0); // 30 fixed bytes and two u16 lengths
        reader.read_at(start, local_header)?;
        let actual: [u8; 32] = Sha256::digest(&*local_header).into();
        if actual != fingerprint {
            return Err(ArchiveError::SourceChanged);
        }
        let Some(recoding) = protection.recoding(record) else {
            let header = write_local(writer, local_header, encoded)?;
            // The compressed data and any data descriptor, unchanged.
            let remaining = end - data_start;
            if io::copy(&mut (&mut *reader).take(remaining), writer)? != remaining {
                return Err(ArchiveError::SourceChanged);
            }
            return Ok(WrittenEntry {
                data: None,
                length: checked_write_end(header as u64, remaining)?,
            });
        };
        let access = self
            .source
            .access(record, self.index as EntryId, memory, cancel);
        // An AE-2 entry records no CRC-32, so a plain one needs its data
        // read for it. An encrypted one gets none, and its data is compared
        // by its authentication code.
        let crc32 = match recoding {
            _ if record.records_crc32() => Some(record.raw.crc32()),
            Recoding::Decrypt => Some(access.read(reader, &mut |_| cancel.check())?.crc32),
            Recoding::Encrypt(_) => None,
        };
        let data = recoded_data(record, matches!(recoding, Recoding::Encrypt(_)), crc32)?;
        let extra = data.local_extra(&without_structure(&encoded.local_extra)?)?;
        let mut header = [0; 30];
        header.copy_from_slice(&record.local.header);
        header[4..6].copy_from_slice(&data.version().to_le_bytes());
        header[8..10].copy_from_slice(&data.header_method().to_le_bytes());
        header[14..18].copy_from_slice(&data.header_crc32().to_le_bytes());
        header[18..26].copy_from_slice(&data.local_sizes());
        set_name_fields(
            &mut header,
            6,
            26,
            data.flags(encoded.local_flags),
            &encoded.local_name,
            &extra,
        );
        for bytes in [&header[..], &encoded.local_name, &extra] {
            writer.write_all(bytes)?;
        }
        let written = match recoding {
            Recoding::Encrypt(password) => {
                let mut encoder = AesEncoder::new(&mut *writer, password)?;
                access.copy_compressed(reader, &mut |chunk| Ok(encoder.write_all(chunk)?))?;
                encoder.finish()?.1
            }
            Recoding::Decrypt => {
                access.copy_compressed(reader, &mut |chunk| Ok(writer.write_all(chunk)?))?
            }
        };
        if written != data.compressed {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(WrittenEntry {
            length: checked_write_end(
                (header.len() + encoded.local_name.len() + extra.len()) as u64,
                written,
            )?,
            data: Some(data),
        })
    }
}

/// The header fields of `record`'s data once it is encrypted, or not.
fn recoded_data(
    record: &ProviderRecord,
    encrypt: bool,
    crc32: Option<u32>,
) -> Result<WrittenData, ArchiveError> {
    let compressed = record
        .raw
        .compressed_size
        .checked_sub(record.encryption.overhead())
        .ok_or_else(|| {
            ArchiveError::InvalidArchive(
                "an encrypted entry is shorter than its encryption header".into(),
            )
        })?;
    WrittenData {
        method: record.method(),
        crc32,
        compressed,
        size: record.raw.size,
        encrypted: false,
        wide: false,
    }
    .sealed(encrypt)
}

/// The fields of a rewritten record that do not describe its data: the AES
/// and ZIP64 fields are written anew.
fn without_structure(bytes: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    representation::without_fields(bytes, &[0x0001, super::super::crypt::AES_EXTRA])
}

/// The central header and extra fields of an entry whose data was encrypted
/// or decrypted anew.
pub(super) fn recoded_central(
    original: &[u8; 46],
    data: WrittenData,
    central_extra: &[u8],
) -> Result<([u8; 46], Vec<u8>), ArchiveError> {
    let mut header = *original;
    header[6..8].copy_from_slice(&data.version().to_le_bytes());
    header[10..12].copy_from_slice(&data.header_method().to_le_bytes());
    header[16..20].copy_from_slice(&data.header_crc32().to_le_bytes());
    Ok((header, data.with_aes(without_structure(central_extra)?)?))
}
