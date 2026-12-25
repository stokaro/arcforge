//! The files of an ARC archive: read from their headers when it opens,
//! decoded one at a time later.

use std::collections::{BTreeSet, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use delharc::crc::Crc16;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::format::{ARCHIVE_INFO, FOLDER, Header, Headers, Next};
use super::{FORMAT, decode, invalid, method_name};
use crate::archive::container::ChecksumAlgorithm;
use crate::archive::derived::dos_time;
use crate::archive::members::keys::{Protection, Xor};
use crate::archive::members::{
    CHUNK, Costs, Decoded, MemberFormat, MemberSession, comment, entries, hex,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryChecksum,
    EntryFacts, EntryId, EntryKind, FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase,
    OpenProgress, OpenProgressSink, ProviderMetadataProperties,
};

/// Folders of ARC 6 inside one another.
const MAX_DEPTH: usize = 64;

#[derive(Debug)]
pub(super) struct File {
    at: u64,
    data_at: u64,
    header: Header,
    /// With the folders around the file, which its header does not name.
    name: Vec<u8>,
    comment: Vec<u8>,
    /// Why ArcForge does not read it.
    refusal: Option<String>,
}

impl File {
    fn is_directory(&self) -> bool {
        self.header.method == FOLDER
    }

    fn method(&self) -> Option<&'static str> {
        method_name(self.header.method)
    }

    /// Whether a password can be why the file does not match its checksum.
    /// No password changes the sizes of a stored file.
    fn can_have_password(&self) -> bool {
        let Header {
            method,
            packed,
            size,
            ..
        } = self.header;
        self.refusal.is_none()
            && !self.is_directory()
            && packed > 0
            && !(matches!(method, 1 | 2) && packed != size)
    }
}

/// Why ArcForge does not read a file of `method`.
fn refusal(method: u8) -> Option<String> {
    match method {
        1..=9 | FOLDER => None,
        10 => Some(
            "the file uses ARC method 10 (Crushed of PAK, or Trimmed of ARC 7), and ArcForge reads methods 1 to 9"
                .into(),
        ),
        11 => Some(
            "the file uses ARC method 11 (Distilled of PAK), and ArcForge reads methods 1 to 9"
                .into(),
        ),
        other => Some(format!(
            "the file uses ARC method {other}, and ArcForge reads methods 1 to 9"
        )),
    }
}

/// A folder of ARC 6, which has headers of its own.
struct Folder {
    /// Its name and those of the folders around it, with `/` at the end.
    name: Vec<u8>,
    end: u64,
}

#[derive(Debug, Default)]
pub(super) struct Archive {
    files: Vec<File>,
    comment: Vec<u8>,
    /// Records of ARC 6 and later, which are no files.
    records: u64,
    /// Where the archive ends, and how many bytes come after it.
    after: Option<(u64, u64)>,
    damage: Option<String>,
}

/// A name for a message or a fact, which no filename policy reaches.
fn plain(raw: &[u8]) -> String {
    part::resolve(raw, false, Default::default()).display
}

impl Archive {
    fn read(
        reader: &mut BudgetReader,
        limits: &ArchiveLimits,
        progress: &OpenProgressSink,
    ) -> Result<(Self, String), ArchiveError> {
        let length = reader.len();
        let mut hash = Sha256::new();
        hash.update(b"ArcForge ARC v1");
        hash.update(length.to_le_bytes());
        let mut headers = Headers::new(reader, hash);
        let mut archive = Self::default();
        // The file of each header at the top, which comments count.
        let mut numbers = Vec::new();
        let mut folders: Vec<Folder> = Vec::new();
        let mut metadata = 0_u64;
        let mut count = 0_u64;
        let mut at = 0;
        loop {
            let end = folders.last().map_or(length, |folder| folder.end);
            let (header, problem) = match headers.read(at, end)? {
                Next::Header(header) => (Some(header), String::new()),
                Next::End => match folders.pop() {
                    Some(folder) => {
                        at = folder.end;
                        continue;
                    }
                    None => {
                        archive.finish(&mut headers, at + 2, &numbers, limits)?;
                        break;
                    }
                },
                Next::Damaged(problem) if count == 0 => {
                    return Err(invalid(format!("the first header {problem}")));
                }
                Next::Damaged(_) if at >= end => (
                    None,
                    format!(
                        "the list ends at byte {at} without its end mark, so its end can be missing"
                    ),
                ),
                Next::Damaged(problem) => (None, format!("the header at byte {at} {problem}")),
            };
            // The data of a file must lie within the list that has the file.
            let next = header.as_ref().map_or(0, |header| at + header.next());
            let Some(header) = header.filter(|_| next <= end) else {
                let problem = if problem.is_empty() {
                    format!("the data of the file at byte {at} goes on past the end")
                } else {
                    problem
                };
                let Some(folder) = folders.pop() else {
                    archive.note_damage(format!("{problem}, and nothing from there on is listed"));
                    break;
                };
                // What comes after the folder does not depend on it.
                archive.note_damage(format!(
                    "in the folder “{}”, {problem}, and the rest of the folder is not listed",
                    plain(&folder.name)
                ));
                at = folder.end;
                continue;
            };
            count += 1;
            if count > limits.max_entries {
                return Err(ArchiveError::LimitExceeded("ARC entry count".into()));
            }
            let around = folders
                .last()
                .map_or(&[][..], |folder| folder.name.as_slice());
            let name = [around, &header.name].concat();
            metadata += 128 + name.len() as u64;
            if metadata > limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded("ARC header bytes".into()));
            }
            let data_at = at + header.length;
            let number =
                (!(ARCHIVE_INFO..FOLDER).contains(&header.method)).then_some(archive.files.len());
            if folders.is_empty() {
                numbers.push(number);
            }
            let method = header.method;
            if number.is_none() {
                archive.records += 1;
            } else {
                archive.files.push(File {
                    at,
                    data_at,
                    refusal: refusal(method),
                    header,
                    name: name.clone(),
                    comment: Vec::new(),
                });
            }
            if method == FOLDER {
                if folders.len() == MAX_DEPTH {
                    return Err(ArchiveError::LimitExceeded("ARC folder depth".into()));
                }
                folders.push(Folder {
                    name: [name.as_slice(), b"/"].concat(),
                    end: next,
                });
                at = data_at;
            } else {
                at = next;
            }
            progress.report(OpenProgress {
                entries: count,
                ..OpenProgress::bytes(OpenPhase::Reading, at, Some(length))
            });
        }
        let revision = format!("{:x}", headers.hash.finalize());
        Ok((archive, revision))
    }

    /// Keep the first problem, which is where the list stops being whole.
    fn note_damage(&mut self, problem: String) {
        self.damage.get_or_insert(problem);
    }

    /// Read what comes after the end mark, which ends at `end`.
    fn finish(
        &mut self,
        headers: &mut Headers<'_>,
        end: u64,
        numbers: &[Option<usize>],
        limits: &ArchiveLimits,
    ) -> Result<(), ArchiveError> {
        let length = headers.held.reader.len();
        let notes = headers.notes(end, numbers.len() as u64, limits.max_metadata_bytes)?;
        self.comment = notes.archive;
        let index = |number: u64| numbers.get(usize::try_from(number).ok()?).copied()?;
        for (number, comment) in notes.files {
            headers.held.reader.check()?;
            if let Some(index) = index(number) {
                let file = &mut self.files[index];
                file.comment = comment;
            }
        }
        // A file has one folder. With more of them its name could grow by
        // one part for every few bytes of the archive.
        let mut placed = HashSet::new();
        for (number, mut folder) in notes.folders {
            headers.held.reader.check()?;
            if let Some(index) = index(number)
                && !folder.is_empty()
                && placed.insert(index)
            {
                let file = &mut self.files[index];
                if !folder.ends_with(b"\\") && !folder.ends_with(b"/") {
                    folder.push(b'\\');
                }
                folder.extend_from_slice(&file.name);
                file.name = folder;
            }
        }
        let left = length - notes.end;
        self.after =
            (left > 0 && !headers.is_filler(notes.end, left)?).then_some((notes.end, left));
        Ok(())
    }

    fn file(&self, id: EntryId) -> Option<&File> {
        usize::try_from(id).ok().and_then(|id| self.files.get(id))
    }

    /// Decode a file from `packed`, which gives its data without a password.
    fn unpack(
        file: &File,
        packed: &mut dyn Read,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let mut crc = Crc16::default();
        decode::unpack(
            file.header.method,
            packed,
            u64::from(file.header.packed),
            u64::from(file.header.size),
            &mut |bytes| {
                crc.digest(bytes);
                output.take(bytes)
            },
        )?;
        if crc.sum16() != file.header.crc {
            return Err(invalid("a file does not match its CRC-16"));
        }
        Ok(())
    }

    fn warnings(&self) -> Vec<String> {
        let damage = self
            .damage
            .iter()
            .map(|damage| format!("The archive is damaged: {damage}."));
        let unlisted = self
            .unlisted()
            .map(|unlisted| format!("The file has {unlisted}."));
        damage.chain(unlisted).collect()
    }

    fn facts(&self) -> Vec<FormatDetail> {
        let mut facts = Vec::new();
        let methods: BTreeSet<&str> = self.files.iter().filter_map(File::method).collect();
        if !methods.is_empty() {
            let methods: Vec<_> = methods.into_iter().collect();
            facts.push(FormatDetail::new("Methods", methods.join(", ")));
        }
        if self.records > 0 {
            facts.push(FormatDetail::new(
                "Records of ARC 6",
                format!("{}, not read", self.records),
            ));
        }
        facts.push(FormatDetail::new("Checks", self.checks().join(" ")));
        facts
    }
}

fn entry(file: &File, id: EntryId, policy: &FilenamePolicy) -> ArchiveEntry {
    let header = &file.header;
    let mut name = part::resolve(&file.name, false, policy.choice_for(id));
    // The format comes from DOS, where no name has a backslash.
    name.separate_backslashes();
    let directory = file.is_directory();
    if directory && !name.display.ends_with('/') {
        name.display.push('/');
    }
    let (dos_seconds, modified) = if header.date == 0 && header.time == 0 {
        (None, None)
    } else {
        dos_time(header.date, header.time)
    };
    let size = if directory { 0 } else { u64::from(header.size) };
    let packed = if directory {
        0
    } else {
        u64::from(header.packed)
    };
    ArchiveEntry {
        id,
        raw_name_hex: hex(&file.name),
        raw_local_name_hex: hex(&file.name),
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: hex(&file.comment),
        flags: 0,
        local_flags: 0,
        compressed_size: packed,
        size,
        compression_method: 0,
        crc32: 0,
        kind: if directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        unix_mode: None,
        posix_permissions: None,
        is_directory: directory,
        encrypted: false,
        local_header_offset: file.at,
        modified,
        modified_time: ModifiedTime {
            utc_seconds: None,
            dos_seconds,
        },
        warnings: file
            .refusal
            .iter()
            .map(|reason| format!("Not read: {reason}."))
            .collect(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(packed),
            checksums: (!directory)
                .then(|| EntryChecksum {
                    algorithm: ChecksumAlgorithm::Crc16,
                    value: format!("{:04x}", header.crc),
                })
                .into_iter()
                .collect(),
            codec: file.method().map(Into::into),
        },
        link: None,
        name,
    }
}

impl MemberFormat for Archive {
    const NAME: &'static str = "ARC";
    const CHECKSUMS: bool = true;
    const PASSWORDS: bool = true;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let file = self.file(id)?;
        if file.is_directory() {
            return Some(Costs {
                size: Some(0),
                packed: 0,
                memory: 0,
                before: 0,
            });
        }
        Some(Costs {
            size: Some(u64::from(file.header.size)),
            packed: u64::from(file.header.packed),
            memory: match file.header.method {
                1..=3 => 2 * CHUNK as u64,
                _ => decode::MEMORY,
            },
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.file(id).is_some_and(File::is_directory)
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        self.file(id)?.refusal.as_deref()
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let file = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        if file.is_directory() {
            return Ok(());
        }
        reader.seek(SeekFrom::Start(file.data_at))?;
        Self::unpack(file, reader, output)
    }

    /// ARC writes no mark for a file with a password.
    fn protection(&self, id: EntryId) -> Protection {
        match self.file(id) {
            Some(file) if file.can_have_password() => Protection::Unmarked,
            _ => Protection::None,
        }
    }

    /// The packed data is combined by XOR with the password in capitals.
    fn decrypt(
        &self,
        id: EntryId,
        password: &ArchivePassword,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let file = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        reader.seek(SeekFrom::Start(file.data_at))?;
        let key = Zeroizing::new(password.expose().to_ascii_uppercase());
        Self::unpack(file, &mut Xor::new(reader, key), output)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let file = entry.and_then(|id| self.file(id));
        let (decoded_comment, comment_encoding) =
            comment(file.map_or(&self.comment, |file| &file.comment));
        let format_details = match file {
            None => self.facts(),
            Some(file) if file.is_directory() => Vec::new(),
            Some(file) => vec![FormatDetail::new("Method", file.header.method.to_string())],
        };
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment,
            comment_encoding,
            format_details,
        }
    }

    fn checks(&self) -> Vec<String> {
        vec!["Reading a file compares it with its CRC-16. The headers have no checksum.".into()]
    }

    fn count(&self) -> usize {
        self.files.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        self.file(id).map(|file| entry(file, id, policy))
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn unlisted(&self) -> Option<String> {
        let (at, count) = self.after?;
        Some(format!(
            "{count} bytes after the archive ends at {at}, which are no part of it"
        ))
    }
}

/// Open the archive in `source`, which starts at `start` in its file.
#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    source: Arc<dyn ReadSource>,
    start: u64,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    password: Option<&ArchivePassword>,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    cancel.check()?;
    source.check_unchanged()?;
    let mut reader =
        BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
    let (archive, metadata_revision) = Archive::read(&mut reader, limits, progress)?;
    let entries = entries(&archive, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let contents = ArchiveContents {
        entries,
        compressed_size: source.len(),
        uncompressed_size,
        comment_hex: hex(&archive.comment),
        warnings: archive.warnings(),
    };
    Ok(OpenedArchive {
        format: FORMAT.into(),
        metadata_revision,
        contents,
        disabled: Vec::new(),
        session: Arc::new(
            MemberSession::new(source, archive, reader.bytes_read())
                .with_password(password)
                .after_program(start),
        ),
    })
}
