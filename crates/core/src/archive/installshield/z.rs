//! The `.Z` archive of InstallShield 3. The layout follows agrif/unshield
//! 0.2.0 (MIT); see `docs/reference/installshield.md`. The table of the
//! folders and files is at the end of the archive, and each file is stored
//! or one stream of the PKWARE library.

use std::collections::BTreeSet;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::{IMPLODE, STORED, Z, attributes, dcl, invalid};
use crate::archive::derived::dos_time;
use crate::archive::members::window::WINDOW;
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryFacts, EntryId, EntryKind,
    FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties, UnsupportedLayout,
};

/// Unix compress starts with `1F 9D` and has the same extension.
const SIGNATURE: &[u8; 8] = b"\x13\x5d\x65\x8c\x3a\x01\x02\x00";
/// The header, and where the data starts.
const HEADER: usize = 255;
const DIRECTORY_RECORD: usize = 6;
const FILE_RECORD: usize = 30;
/// Longer than any path of Windows 95. Each file repeats the name of its
/// folder, so an endless one would make a small table large.
const MAX_FOLDER_NAME: usize = 1024;
/// The flag of a file that is not compressed.
const FLAG_STORED: u8 = 0x10;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

#[derive(Debug)]
struct Member {
    /// The folder and the name, with the separator of DOS between them.
    name: Vec<u8>,
    /// Where its record is.
    at: u64,
    /// `None` for a folder without files.
    file: Option<File>,
}

#[derive(Debug)]
struct File {
    data_at: u64,
    packed: u32,
    size: u32,
    date: u16,
    time: u16,
    attributes: u32,
    stored: bool,
}

#[derive(Debug)]
struct Archive {
    members: Vec<Member>,
    folders: u16,
    written: Option<String>,
    /// Where the data ends and the table starts.
    table_at: u64,
    end: u64,
    length: u64,
    damage: Option<String>,
}

/// A record as it is stored, and the name at its end.
type Record = (Vec<u8>, Vec<u8>);

/// Reads the table and keeps its fingerprint.
struct Table<'a> {
    reader: BufReader<std::io::Take<&'a mut BudgetReader>>,
    hash: &'a mut Sha256,
    at: u64,
    end: u64,
}

impl Table<'_> {
    /// A record: `fixed` bytes that `lengths` finds the length of the whole
    /// record and of its name in, and the name after them. `None` when they
    /// do not fit.
    fn record(
        &mut self,
        fixed: usize,
        lengths: impl Fn(&[u8]) -> (u16, usize),
    ) -> Result<Option<Record>, ArchiveError> {
        if self.end - self.at < fixed as u64 {
            return Ok(None);
        }
        let mut record = vec![0; fixed];
        self.reader.read_exact(&mut record)?;
        let (length, name) = lengths(&record);
        let length = usize::from(length);
        if length < fixed + name || self.end - self.at < length as u64 {
            return Ok(None);
        }
        record.resize(length, 0);
        self.reader.read_exact(&mut record[fixed..])?;
        self.hash.update(&record);
        self.at += length as u64;
        let name = record[fixed..fixed + name].to_vec();
        Ok(Some((record, name)))
    }
}

impl Archive {
    fn read(
        reader: &mut BudgetReader,
        limits: &ArchiveLimits,
        progress: &OpenProgressSink,
    ) -> Result<(Self, String), ArchiveError> {
        let length = reader.len();
        if length < HEADER as u64 {
            return Err(invalid("it ends inside its header"));
        }
        let mut header = [0; HEADER];
        reader.seek(SeekFrom::Start(0))?;
        reader.read_exact(&mut header)?;
        if !recognizes(&header) {
            return Err(invalid("it has no valid header"));
        }
        // An archive on several disks holds pieces of files, and only its
        // first volume says how many there are. One that says it is the only
        // one is whole.
        let (volumes, volume) = (header[30], header[31]);
        if u16_at(&header, 10) != 0 && (volumes, volume) != (1, 1) {
            return Err(volumes_refused());
        }
        let files = u16_at(&header, 12);
        let end = u64::from(u32_at(&header, 18));
        let table_at = u64::from(u32_at(&header, 41));
        let folders = u16_at(&header, 49);
        if end > length {
            return Err(invalid(format!(
                "it is {length} bytes long and its header says {end}, so its table of files is missing"
            )));
        }
        if table_at < HEADER as u64 || table_at > end {
            return Err(invalid("its table of files lies outside the archive"));
        }
        let mut hash = Sha256::new();
        hash.update(b"ArcForge InstallShield 3 v1");
        hash.update(length.to_le_bytes());
        hash.update(header);
        let mut archive = Self {
            members: Vec::new(),
            folders,
            written: dos_time(u16_at(&header, 14), u16_at(&header, 16)).1,
            table_at,
            end,
            length,
            damage: None,
        };
        reader.seek(SeekFrom::Start(table_at))?;
        let mut table = Table {
            reader: BufReader::with_capacity(CHUNK, reader.take(end - table_at)),
            hash: &mut hash,
            at: table_at,
            end,
        };
        let mut metadata = 0_u64;
        let mut charge = |count: usize| {
            metadata += 160 + count as u64;
            if metadata > limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "InstallShield table bytes".into(),
                ));
            }
            Ok(())
        };
        let mut directories = Vec::new();
        for number in 1..=folders {
            let at = table.at;
            let lengths = |fixed: &[u8]| (u16_at(fixed, 2), usize::from(u16_at(fixed, 4)));
            let Some((record, name)) = table
                .record(DIRECTORY_RECORD, lengths)?
                .filter(|(_, name)| name.len() <= MAX_FOLDER_NAME)
            else {
                return Err(invalid(format!(
                    "the record of folder {number} at byte {at} is damaged"
                )));
            };
            charge(name.len())?;
            directories.push((u16_at(&record, 0), at, name));
        }
        let listed: u64 = directories.iter().map(|d| u64::from(d.0)).sum();
        if listed != u64::from(files) {
            archive.damage = Some(format!(
                "its header counts {files} files and its folders {listed}"
            ));
        }
        let mut records = 0_u64;
        let mut push = |members: &mut Vec<Member>, member| {
            records += 1;
            if records > limits.max_entries {
                return Err(ArchiveError::LimitExceeded(
                    "InstallShield entry count".into(),
                ));
            }
            members.push(member);
            Ok(())
        };
        'folders: for (count, at, folder) in directories {
            if count == 0 && !folder.is_empty() {
                push(
                    &mut archive.members,
                    Member {
                        name: folder,
                        at,
                        file: None,
                    },
                )?;
                continue;
            }
            for _ in 0..count {
                let at = table.at;
                let lengths = |fixed: &[u8]| (u16_at(fixed, 23), usize::from(fixed[29]));
                let Some((record, name)) = table.record(FILE_RECORD, lengths)? else {
                    archive.damage = Some(format!(
                        "the record of a file at byte {at} is not valid, and nothing after it is listed"
                    ));
                    break 'folders;
                };
                // The volumes it ends and starts in, and whether it is split.
                if record[0] > 1 || record[26] != 0 || record[28] > 1 {
                    return Err(volumes_refused());
                }
                charge(folder.len() + name.len())?;
                let mut full = folder.clone();
                if !full.is_empty() {
                    full.push(b'\\');
                }
                full.extend_from_slice(&name);
                push(
                    &mut archive.members,
                    Member {
                        name: full,
                        at,
                        file: Some(File {
                            data_at: u64::from(u32_at(&record, 11)),
                            packed: u32_at(&record, 7),
                            size: u32_at(&record, 3),
                            date: u16_at(&record, 15),
                            time: u16_at(&record, 17),
                            attributes: u32_at(&record, 19),
                            stored: record[25] & FLAG_STORED != 0,
                        }),
                    },
                )?;
                progress.report(OpenProgress {
                    entries: archive.members.len() as u64,
                    ..OpenProgress::bytes(
                        OpenPhase::Reading,
                        table.at - table_at,
                        Some(end - table_at),
                    )
                });
            }
        }
        let revision = format!("{:x}", hash.finalize());
        Ok((archive, revision))
    }

    fn member(&self, id: EntryId) -> Option<&Member> {
        usize::try_from(id).ok().and_then(|id| self.members.get(id))
    }

    fn file(&self, id: EntryId) -> Option<&File> {
        self.member(id)?.file.as_ref()
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Some(damage) = &self.damage {
            warnings.push(format!("The archive is damaged: {damage}."));
        }
        if let Some(unlisted) = self.unlisted() {
            warnings.push(format!("The file has {unlisted}."));
        }
        warnings
    }
}

fn volumes_refused() -> ArchiveError {
    ArchiveError::UnsupportedLayout(UnsupportedLayout::InstallShieldVolume)
}

impl File {
    fn codec(&self) -> &'static str {
        if self.stored { STORED } else { IMPLODE }
    }
}

impl MemberFormat for Archive {
    const NAME: &'static str = "InstallShield 3";
    const CHECKSUMS: bool = false;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let file = self.member(id)?.file.as_ref();
        Some(Costs {
            size: Some(file.map_or(0, |file| u64::from(file.size))),
            packed: file.map_or(0, |file| u64::from(file.packed)),
            memory: file
                .filter(|file| !file.stored)
                .map_or(0, |_| (WINDOW + CHUNK) as u64),
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.member(id).is_some_and(|member| member.file.is_none())
    }

    fn refusal(&self, _id: EntryId) -> Option<&str> {
        None
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let member = self.member(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        let Some(file) = &member.file else {
            return Ok(());
        };
        let (packed, size) = (u64::from(file.packed), u64::from(file.size));
        if file.data_at < HEADER as u64 || file.data_at + packed > self.table_at {
            return Err(invalid(
                "the data of a file lies outside the data of the archive",
            ));
        }
        reader.seek(SeekFrom::Start(file.data_at))?;
        if !file.stored {
            let mut sink = |bytes: &[u8]| output.take(bytes);
            return Ok(dcl::explode(reader, packed, size, &mut sink)?);
        }
        if packed != size {
            return Err(invalid("a stored file has two sizes"));
        }
        let mut chunk = vec![0; file.size.min(CHUNK as u32) as usize];
        let mut left = size;
        while left > 0 {
            let count = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
            reader.read_exact(&mut chunk[..count])?;
            output.take(&chunk[..count])?;
            left -= count as u64;
        }
        Ok(())
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        let mut detail = |label, value: String| {
            if !value.is_empty() {
                details.push(FormatDetail::new(label, value));
            }
        };
        match entry {
            None => {
                detail("Created", self.written.clone().unwrap_or_default());
                detail("Folders", self.folders.to_string());
                let methods: BTreeSet<&str> = self
                    .members
                    .iter()
                    .filter_map(|member| member.file.as_ref().map(File::codec))
                    .collect();
                detail(
                    "Methods",
                    methods.into_iter().collect::<Vec<_>>().join(", "),
                );
                detail("Checks", self.checks().join(" "));
            }
            Some(id) => {
                if let Some(file) = self.file(id) {
                    detail("Attributes", attributes(file.attributes));
                }
            }
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        vec![
            "The format has no checksum. Reading a file compares only its size with the one in the archive."
                .into(),
        ]
    }

    fn count(&self) -> usize {
        self.members.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        self.member(id).map(|member| entry(member, id, policy))
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn unlisted(&self) -> Option<String> {
        let count = self.length - self.end;
        (count > 0).then(|| {
            format!(
                "{count} bytes after the archive ends at {}, which are no part of it",
                self.end
            )
        })
    }
}

fn entry(member: &Member, id: EntryId, policy: &FilenamePolicy) -> ArchiveEntry {
    let mut name = part::resolve(&member.name, false, policy.choice_for(id));
    name.separate_backslashes();
    let file = member.file.as_ref();
    let directory = file.is_none();
    if directory && !name.display.ends_with('/') {
        name.display.push('/');
    }
    let size = file.map_or(0, |file| u64::from(file.size));
    let packed = file.map_or(0, |file| u64::from(file.packed));
    let (dos_seconds, modified) = file.map_or((None, None), |file| dos_time(file.date, file.time));
    ArchiveEntry {
        id,
        raw_name_hex: hex(&member.name),
        raw_local_name_hex: hex(&member.name),
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: String::new(),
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
        local_header_offset: member.at,
        modified,
        modified_time: ModifiedTime {
            utc_seconds: None,
            dos_seconds,
        },
        warnings: Vec::new(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(packed),
            checksums: Vec::new(),
            codec: file.map(|file| file.codec().into()),
        },
        link: None,
        name,
    }
}

pub(super) fn open(
    source: Arc<dyn ReadSource>,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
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
        comment_hex: String::new(),
        warnings: archive.warnings(),
    };
    Ok(OpenedArchive {
        format: Z.into(),
        metadata_revision,
        contents,
        disabled: Vec::new(),
        session: Arc::new(MemberSession {
            source,
            opened_read: reader.bytes_read(),
            format: archive,
        }),
    })
}
