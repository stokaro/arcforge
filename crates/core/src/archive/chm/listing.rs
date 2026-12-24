//! The files of a CHM file, without the streams that only the help viewer
//! uses.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use super::format::{self, Record, Section, read_at, u32_at};
use super::lzx::{Compression, Frames};
use super::{FORMAT, LZX, STORED, invalid};
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::names::{FilenameEncoding, decode};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryFacts, EntryId, EntryKind,
    FilenamePolicy, FormatDetail, ModifiedTime, OpenProgressSink, ProviderMetadataProperties,
};

/// The stream that names the title. The most of it that is read is far
/// more than any program writes.
const SYSTEM: &[u8] = b"/#SYSTEM";
const MAX_SYSTEM: u64 = 64 * 1024;

#[derive(Debug)]
struct File {
    record: Record,
    refusal: Option<String>,
    /// Why its bytes cannot all be there.
    damage: Option<&'static str>,
}

impl File {
    fn is_directory(&self) -> bool {
        self.record.name.ends_with(b"/")
    }

    /// The name without the slash that starts every path of the format.
    fn name(&self) -> &[u8] {
        self.record
            .name
            .strip_prefix(b"/")
            .unwrap_or(&self.record.name)
    }
}

/// What `/#SYSTEM` says about the file.
#[derive(Debug, Default)]
struct About {
    title: Option<String>,
    topic: Option<String>,
    program: Option<String>,
    language: Option<u32>,
}

#[derive(Debug)]
pub(super) struct Archive {
    files: Vec<File>,
    compression: Result<Option<Compression>, ArchiveError>,
    data_at: u64,
    version: u32,
    language: u32,
    internal: usize,
    about: About,
    damage: Option<String>,
}

/// The Windows code page of a language ID, as far as ArcForge decodes it.
fn code_page(language: u32) -> Option<FilenameEncoding> {
    // The low ten bits are the language, the others its region.
    Some(match language & 0x3ff {
        0x02 | 0x19 | 0x22 | 0x23 | 0x2f => FilenameEncoding::Windows1251,
        0x03 | 0x06..=0x07 | 0x09..=0x0c | 0x0f..=0x10 | 0x13..=0x14 | 0x16 | 0x1d => {
            FilenameEncoding::Windows1252
        }
        0x04 if matches!(language >> 10, 1 | 3 | 5) => FilenameEncoding::Big5,
        0x04 => FilenameEncoding::Gbk,
        0x11 => FilenameEncoding::ShiftJis,
        0x12 => FilenameEncoding::EucKr,
        _ => return None,
    })
}

/// Read what `/#SYSTEM` says. It is no part of the files, so nothing that is
/// wrong with it keeps them from opening.
fn about(
    reader: &mut BudgetReader,
    data_at: u64,
    records: &[Record],
) -> Result<About, ArchiveError> {
    let mut about = About::default();
    let Some(at) = records
        .iter()
        .find(|record| record.name == SYSTEM && record.section == Section::Stored)
        .and_then(|record| Some((data_at.checked_add(record.offset)?, record.size)))
        .filter(|&(at, size)| at.checked_add(size).is_some_and(|end| end <= reader.len()))
    else {
        return Ok(about);
    };
    let mut bytes = vec![0; at.1.min(MAX_SYSTEM) as usize];
    read_at(reader, at.0, &mut bytes, "the description of the file")?;
    let mut fields = BTreeMap::new();
    let mut rest = bytes.get(4..).unwrap_or_default();
    while let Some((head, data)) = rest.split_first_chunk::<4>() {
        let code = u16::from_le_bytes([head[0], head[1]]);
        let length = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let Some((value, after)) = data.split_at_checked(length) else {
            break;
        };
        fields.entry(code).or_insert(value);
        rest = after;
    }
    about.language = fields.get(&4).and_then(|value| u32_at(value, 0));
    let text = |code: u16| {
        let value = fields.get(&code)?;
        let value = value.split(|&byte| byte == 0).next().unwrap_or_default();
        let text = std::str::from_utf8(value).map(str::to_owned).ok();
        // Another language's title is in the code page of that language.
        text.or_else(|| decode(value, code_page(about.language?)?))
            .filter(|text| !text.is_empty())
    };
    (about.topic, about.title, about.program) = (text(2), text(3), text(9));
    Ok(about)
}

impl Archive {
    fn new(contents: format::Contents, reader: &mut BudgetReader) -> Result<Self, ArchiveError> {
        let format::Contents {
            version,
            language,
            data_at,
            records,
            ..
        } = contents;
        let compression = match Compression::read(reader, data_at, &records) {
            Err(error @ (ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))) => {
                Err(error)
            }
            other => Ok(other?),
        };
        let about = about(reader, data_at, &records)?;
        let stored = reader.len() - data_at;
        // The packed files are in one stream, which the file has to hold
        // like any other.
        let needed = records
            .iter()
            .filter(|record| record.section == Section::Stored)
            .map(|record| record.offset + record.size)
            .max()
            .unwrap_or_default();
        let mut damage = (needed > stored).then(|| {
            format!(
                "the file ends {} bytes before its data does",
                needed - stored
            )
        });
        if let Err(ArchiveError::InvalidArchive(problem)) = &compression {
            damage.get_or_insert_with(|| problem.clone());
        }

        let internal = records.iter().filter(|record| record.is_internal()).count();
        let mut files: Vec<File> = records
            .into_iter()
            .filter(|record| !record.is_internal() && record.name != b"/")
            .map(|record| {
                let directory = record.name.ends_with(b"/");
                let refusal = match (&record.section, &compression) {
                    _ if directory && record.size == 0 => None,
                    _ if directory => Some("a folder with data of its own is not read".into()),
                    (Section::Other(section), _) => Some(format!(
                        "the file is in section {section}, which is not known"
                    )),
                    (Section::Lzx, Err(ArchiveError::Unsupported(reason))) => Some(reason.clone()),
                    _ => None,
                };
                let end = record.offset + record.size;
                let damage = match (&record.section, &compression) {
                    (Section::Stored, _) if end > stored => {
                        Some("the file goes on past the end of the archive")
                    }
                    (Section::Lzx, Ok(Some(lzx))) if end > lzx.span => {
                        Some("the file goes on past the end of the compressed data")
                    }
                    (Section::Lzx, Err(ArchiveError::InvalidArchive(_))) if record.size > 0 => {
                        Some("the description of the compressed files is damaged")
                    }
                    _ => None,
                };
                File {
                    record,
                    refusal,
                    damage,
                }
            })
            .collect();
        // The directory is sorted by name. In the order of their data, all
        // files are read in one pass over the compressed section.
        files.sort_by_key(|file| {
            let section = match file.record.section {
                _ if file.is_directory() => 0,
                Section::Stored => 1,
                Section::Lzx => 2,
                Section::Other(_) => 3,
            };
            (section, file.record.offset)
        });
        Ok(Self {
            files,
            compression,
            data_at,
            version,
            language,
            internal,
            about,
            damage,
        })
    }

    fn file(&self, id: EntryId) -> Option<&File> {
        usize::try_from(id).ok().and_then(|id| self.files.get(id))
    }

    fn lzx(&self) -> Option<&Compression> {
        self.compression.as_ref().ok()?.as_ref()
    }

    fn method(file: &File) -> Option<&'static str> {
        match file.record.section {
            _ if file.is_directory() => None,
            Section::Stored => Some(STORED),
            Section::Lzx => Some(LZX),
            Section::Other(_) => None,
        }
    }

    fn facts(&self) -> Vec<FormatDetail> {
        let mut facts = Vec::new();
        let mut fact = |label, value: Option<String>| {
            if let Some(value) = value {
                facts.push(FormatDetail::new(label, value));
            }
        };
        fact("Title", self.about.title.clone());
        fact("First page", self.about.topic.clone());
        fact("Written by", self.about.program.clone());
        let language = self.about.language.unwrap_or(self.language);
        fact("Windows language ID", Some(format!("0x{language:04x}")));
        fact("Format version", Some(self.version.to_string()));
        fact(
            "Internal streams",
            (self.internal > 0).then(|| format!("{}, not listed", self.internal)),
        );
        fact(
            "LZX window",
            self.lzx().map(|lzx| format!("{} KiB", lzx.window() / 1024)),
        );
        fact("Checks", Some(self.checks().join(" ")));
        facts
    }
}

fn entry(id: EntryId, file: &File, policy: &FilenamePolicy) -> ArchiveEntry {
    let name = part::resolve(file.name(), true, policy.choice_for(id));
    let directory = file.is_directory();
    let size = file.record.size;
    // The compressed files are one stream, so one of them has no packed
    // size of its own.
    let packed = match file.record.section {
        Section::Stored => Some(size),
        _ => None,
    };
    let mut warnings = Vec::new();
    if let Some(reason) = &file.refusal {
        warnings.push(format!("Not read: {reason}."));
    } else if let Some(problem) = file.damage {
        warnings.push(format!("Damaged: {problem}."));
    }
    ArchiveEntry {
        id,
        raw_name_hex: hex(&file.record.name),
        raw_local_name_hex: hex(&file.record.name),
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        flags: 0,
        local_flags: 0,
        compressed_size: packed.unwrap_or_default(),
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
        local_header_offset: 0,
        modified: None,
        modified_time: ModifiedTime {
            utc_seconds: None,
            dos_seconds: None,
        },
        warnings,
        container: EntryFacts {
            size: Some(size),
            packed_size: packed,
            checksums: Vec::new(),
            codec: Archive::method(file).map(Into::into),
        },
        link: None,
        name,
    }
}

impl MemberFormat for Archive {
    const NAME: &'static str = "CHM";
    const CHECKSUMS: bool = false;
    type State = Frames;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let record = &self.file(id)?.record;
        let lzx = self
            .lzx()
            .filter(|_| record.section == Section::Lzx && record.size > 0);
        Some(Costs {
            size: record.size,
            // Packed data is less than twice a file of whole frames; the
            // decoder reads no more than the frames it needs.
            packed: record.size,
            memory: lzx.map_or(0, Compression::memory),
            before: lzx.map_or(0, |lzx| lzx.before(record.offset)),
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
        frames: &mut Frames,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let file = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        if let Some(problem) = file.damage {
            return Err(invalid(problem));
        }
        let Record {
            section,
            offset,
            size,
            ..
        } = file.record;
        if size == 0 {
            return Ok(());
        }
        match section {
            Section::Stored => {
                let at = self
                    .data_at
                    .checked_add(offset)
                    .ok_or_else(|| invalid("a file is outside the archive"))?;
                reader.seek(SeekFrom::Start(at))?;
                let mut left = size;
                let mut chunk = vec![0; usize::try_from(size).unwrap_or(CHUNK).min(CHUNK)];
                while left > 0 {
                    let count = usize::try_from(left).unwrap_or(CHUNK).min(chunk.len());
                    reader.read_exact(&mut chunk[..count])?;
                    output.take(&chunk[..count])?;
                    left -= count as u64;
                }
                Ok(())
            }
            Section::Lzx => self
                .compression
                .as_ref()
                .map_err(Clone::clone)?
                .as_ref()
                .ok_or_else(|| invalid("the description of its compressed files is missing"))?
                .copy(frames, reader, offset, size, output),
            Section::Other(section) => {
                Err(ArchiveError::Unsupported(format!("CHM section {section}")))
            }
        }
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            format_details: match entry {
                None => self.facts(),
                Some(_) => Vec::new(),
            },
            ..ProviderMetadataProperties::default()
        }
    }

    fn checks(&self) -> Vec<String> {
        vec![
            "The files of a CHM file have no checksum, so nothing checks their data.".into(),
            "Damaged LZX data is found only where it cannot be decoded.".into(),
        ]
    }

    fn count(&self) -> usize {
        self.files.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        self.file(id).map(|file| entry(id, file, policy))
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    /// The format is one of Windows, where a backslash separates folders.
    fn backslash_may_separate(&self, _id: EntryId) -> bool {
        true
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
    let mut contents = format::read(&mut reader, limits, progress)?;
    let metadata_revision = std::mem::take(&mut contents.revision);
    let archive = Archive::new(contents, &mut reader)?;
    let entries = entries(&archive, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let warnings = archive
        .damage
        .iter()
        .map(|damage| format!("The archive is damaged: {damage}."))
        .collect();
    Ok(OpenedArchive {
        format: FORMAT.into(),
        metadata_revision,
        contents: ArchiveContents {
            entries,
            compressed_size: source.len(),
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        disabled: Vec::new(),
        session: Arc::new(MemberSession {
            source,
            opened_read: reader.bytes_read(),
            format: archive,
        }),
    })
}
