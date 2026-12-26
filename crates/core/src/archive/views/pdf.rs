//! The files inside a PDF document, for a document that is opened as `pdf`:
//! attachments, scripts, metadata, images, sounds and models (ISO 32000-2).
//! A PDF opens as a document otherwise. The file is read in parts and each
//! entry is decoded as it is read. Scripts are data and never run, and no
//! address in the document is opened.

#[cfg(test)]
mod changes;
mod contents;
mod crypt;
mod document;
mod filters;
#[cfg(test)]
mod memory;
mod syntax;

use std::io::Read;
use std::sync::Arc;

use md5::{Digest as _, Md5};
use sha2::{Digest as _, Sha256};

use self::contents::{Contents, Data, Item, Stream};
use self::crypt::{Crypt, FileKey};
use self::document::Document;
use self::syntax::Budget;
use super::PDF;
use crate::archive::container::ChecksumAlgorithm;
use crate::archive::derived;
use crate::archive::members::keys::Protection;
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource, SourceWindow};
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryChecksum,
    EntryId, FilenamePolicy, FormatDetail, OpenProgressSink, PasswordEvidence,
    ProviderMetadataProperties,
};

/// Whether `prefix` is the start of a PDF. Some files have something before
/// the document.
pub(super) fn recognizes(prefix: &[u8]) -> bool {
    let start = &prefix[..prefix.len().min(1024)];
    start.windows(5).any(|bytes| bytes == b"%PDF-")
}

#[derive(Debug)]
struct Files {
    items: Vec<Item>,
    facts: Vec<FormatDetail>,
    crypt: Option<Crypt>,
    /// The key of a document that opens without a password.
    key: Option<FileKey>,
    /// What of the document could not be read.
    damage: Option<String>,
    /// What else is wrong with the document, as sentences.
    notes: Vec<String>,
}

/// The password of a pass and the key that it gives.
type Unlocked = Option<(ArchivePassword, FileKey)>;

impl Files {
    fn item(&self, id: EntryId) -> Option<&Item> {
        usize::try_from(id).ok().and_then(|id| self.items.get(id))
    }

    fn unlock(&self, password: &ArchivePassword) -> Option<FileKey> {
        self.crypt.as_ref()?.unlock(password.expose())
    }

    fn write(
        item: &Item,
        key: Option<&FileKey>,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        if let Some(unread) = &item.unread {
            return Err(ArchiveError::InvalidArchive(unread.reason.clone()));
        }
        match &item.data {
            Data::Text(text) => {
                for bytes in text.chunks(CHUNK) {
                    output.take(bytes)?;
                }
                Ok(())
            }
            Data::Stream(stream) => write_stream(stream, key, reader, output),
        }
    }
}

fn write_stream(
    stream: &Stream,
    key: Option<&FileKey>,
    reader: &mut BudgetReader,
    output: &mut dyn Decoded,
) -> Result<(), ArchiveError> {
    let mut content = stream.packed.open(key, reader)?;
    let mut hash = stream.md5.map(|_| Md5::new());
    let mut size = 0;
    let mut buffer = vec![0; CHUNK];
    loop {
        let count = match content.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        size += count as u64;
        if let Some(stated) = stream.size.filter(|&stated| size > stated) {
            return Err(wrong_size(stated, "more"));
        }
        if let Some(hash) = &mut hash {
            hash.update(&buffer[..count]);
        }
        output.take(&buffer[..count])?;
    }
    if let Some(stated) = stream.size.filter(|&stated| size < stated) {
        return Err(wrong_size(stated, &size.to_string()));
    }
    if let (Some(hash), Some(stated)) = (hash, stream.md5)
        && hash.finalize()[..] != stated
    {
        return Err(ArchiveError::InvalidArchive(
            "the file does not match the MD5 that the document gives for it".into(),
        ));
    }
    Ok(())
}

fn wrong_size(stated: u64, found: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "the document gives the file {stated} bytes, and it has {found}"
    ))
}

impl MemberFormat for Files {
    const NAME: &'static str = "PDF";
    const CHECKSUMS: bool = false;
    const PASSWORDS: bool = true;
    const CHECKS_PASSWORDS: bool = true;
    type State = Unlocked;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let item = self.item(id)?;
        let (size, packed, memory) = match &item.data {
            Data::Text(text) => (Some(text.len() as u64), text.len() as u64, 0),
            Data::Stream(stream) => (stream.size, stream.packed.length, stream.packed.memory()),
        };
        Some(Costs {
            size,
            packed,
            memory,
            before: 0,
        })
    }

    fn is_directory(&self, _id: EntryId) -> bool {
        false
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        let unread = self.item(id)?.unread.as_ref()?;
        (!unread.damaged).then_some(&unread.reason)
    }

    fn decode(
        &self,
        id: EntryId,
        _state: &mut Unlocked,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        reader.check()?;
        let item = self.item(id).ok_or(ArchiveError::EntryNotFound(id))?;
        Self::write(item, self.key.as_ref(), reader, output)
    }

    fn protection(&self, id: EntryId) -> Protection {
        let Some(crypt) = self.crypt.as_ref().filter(|_| self.key.is_none()) else {
            return Protection::None;
        };
        match self.item(id) {
            Some(Item { unread: None, data, .. })
                // The text of a document that is locked came out of it with
                // the password.
                if crypt.locks_document()
                    || matches!(data, Data::Stream(stream) if stream.packed.is_encrypted()) =>
            {
                Protection::Encrypted
            }
            _ => Protection::None,
        }
    }

    fn decrypt(
        &self,
        id: EntryId,
        password: &ArchivePassword,
        state: &mut Unlocked,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        reader.check()?;
        let item = self.item(id).ok_or(ArchiveError::EntryNotFound(id))?;
        if !state
            .as_ref()
            .is_some_and(|(known, _)| known.same(password))
        {
            let key = self.unlock(password).ok_or(ArchiveError::WrongPassword {
                entry_id: Some(id),
                evidence: PasswordEvidence::CheckValue,
            })?;
            *state = Some((password.share(), key));
        }
        let key = state.as_ref().map(|(_, key)| key);
        Self::write(item, key, reader, output)
    }

    fn check_password(&self, password: &ArchivePassword) -> Result<(), ArchiveError> {
        match self.unlock(password) {
            Some(_) => Ok(()),
            None => Err(ArchiveError::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::CheckValue,
            }),
        }
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let format_details = match entry {
            None => {
                let mut facts = self.facts.clone();
                facts.push(FormatDetail::new("Checks", self.checks().join(" ")));
                facts
            }
            Some(id) => self
                .item(id)
                .map(|item| item.details.clone())
                .unwrap_or_default(),
        };
        let locked = self.crypt.as_ref().is_some_and(Crypt::locks_document);
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(locked && self.key.is_none()),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details,
        }
    }

    fn checks(&self) -> Vec<String> {
        vec![
            "Reading a file compares it with the size, the MD5 and the Adler-32 checksum that the document has for it. A file that is stored without them has nothing to compare."
                .into(),
        ]
    }

    fn count(&self) -> usize {
        self.items.len()
    }

    fn entry(&self, id: EntryId, _policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let item = self.item(id)?;
        let costs = self.costs(id)?;
        let size = costs.size.unwrap_or_default();
        let mut entry = derived::entry(id, item.path.clone(), hex(&item.raw), size, false, item.at);
        entry.container.size = costs.size;
        entry.container.packed_size = Some(costs.packed);
        entry.compressed_size = costs.packed;
        entry.container.codec = Some(item.codec.into());
        entry.modified.clone_from(&item.modified);
        entry.modified_time = item.modified_time;
        entry.encrypted = self.protection(id) == Protection::Encrypted;
        entry.warnings.clone_from(&item.warnings);
        if let Data::Stream(Stream { md5: Some(md5), .. }) = &item.data {
            entry.container.checksums.push(EntryChecksum {
                algorithm: ChecksumAlgorithm::Md5,
                value: hex(md5),
            });
        }
        if let Some(unread) = &item.unread {
            entry.container.size = None;
            entry.container.packed_size = None;
            entry.container.codec = None;
            (entry.size, entry.compressed_size) = (0, 0);
            entry.warnings.push(if unread.damaged {
                format!("Damaged: {}.", unread.reason)
            } else {
                format!("Not read: {}.", unread.reason)
            });
        }
        Some(entry)
    }

    fn checked(&self, id: EntryId) -> bool {
        self.item(id)
            .is_some_and(|item| matches!(&item.data, Data::Stream(stream) if stream.md5.is_some()))
    }

    fn window(&self, id: EntryId) -> Option<SourceWindow> {
        match self.item(id)? {
            Item {
                data: Data::Stream(stream),
                unread: None,
                ..
            } if stream.packed.is_stored() && stream.md5.is_none() => {
                SourceWindow::new(stream.packed.at, stream.packed.length).ok()
            }
            _ => None,
        }
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn unlisted(&self) -> Option<String> {
        Some("the pages of the document are not listed".into())
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }
}

pub(super) fn open(
    source: Arc<dyn ReadSource>,
    meter: Option<ReadMeter>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    let reader = BudgetReader::over_source(Arc::clone(&source), meter, limits, cancel);
    let mut document = Document::open(reader, Budget::new(limits, cancel), password)?;
    let contents = Contents::read(&mut document, limits, progress)?;
    let mut hash = Sha256::new();
    hash.update(b"ArcForge PDF v1");
    hash.update(source.len().to_le_bytes());
    for item in &contents.items {
        item.hash(&mut hash);
    }
    let bytes_read = document.bytes_read();
    let crypt = document.crypt.take();
    // The key of a password goes with the password, which the session can
    // forget.
    let key = document.key.take().filter(|_| {
        crypt
            .as_ref()
            .is_some_and(|crypt| crypt.unlock(b"").is_some())
    });
    drop(document);
    let files = Files {
        items: contents.items,
        facts: contents.facts,
        crypt,
        key,
        damage: contents.damage,
        // Test and Extract tell the damage on their own.
        notes: contents.notes.clone(),
    };
    let entries = entries(&files, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    Ok(OpenedArchive {
        format: PDF.into(),
        metadata_revision: format!("{:x}", hash.finalize()),
        contents: ArchiveContents {
            entries,
            compressed_size: source.len(),
            uncompressed_size,
            comment_hex: String::new(),
            warnings: contents.warning.into_iter().chain(contents.notes).collect(),
        },
        disabled: Vec::new(),
        session: Arc::new(MemberSession::new(source, files, bytes_read).with_password(password)),
    })
}
