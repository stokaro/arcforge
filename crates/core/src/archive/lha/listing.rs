//! Parse raw LHA paths without the decoder's filesystem path sanitizer.
//! Unsafe names and duplicate records must reach the shared placement policy.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use delharc::header::{LhaHeader, TimestampResult};
use sha2::{Digest, Sha256};

use super::{Member, Session, invalid, stream};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, ChecksumAlgorithm, EntryChecksum,
    EntryFacts, EntryId, EntryKind, EntryLink, FilenameEncoding, FilenamePolicy, ModifiedTime,
    NameProvenance, OpenPhase, OpenProgress, OpenProgressSink,
};

/// Extended headers form a chain. Bound and hash it as it is read, before
/// the decoder can accumulate an arbitrary number of extensions.
struct HeaderReader<'a> {
    input: &'a mut BudgetReader,
    hash: &'a mut Sha256,
    left: u64,
}

impl Read for HeaderReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 && !buf.is_empty() {
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "LHA header bytes".into(),
            )));
        }
        let len = (buf.len() as u64).min(self.left) as usize;
        let n = self.input.read(&mut buf[..len])?;
        self.hash.update(&buf[..n]);
        self.left -= n as u64;
        Ok(n)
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
    let mut entries = Vec::new();
    let mut members = Vec::new();
    let mut levels = std::collections::BTreeSet::new();
    let mut methods = std::collections::BTreeSet::new();
    let mut size = 0u64;
    let mut header_bytes = 0u64;
    let mut hash = Sha256::new();
    hash.update(b"ArcForge LHA v1");
    hash.update(source.len().to_le_bytes());
    while reader.stream_position()? < reader.len() {
        reader.check()?;
        let offset = reader.stream_position()?;
        let mut input = HeaderReader {
            input: &mut reader,
            hash: &mut hash,
            left: (limits.max_metadata_bytes - header_bytes).min(16 * 1024 * 1024),
        };
        let Some(header) = LhaHeader::read(&mut input).map_err(|error| match error {
            delharc::LhaError::Io(error) => ArchiveError::from(error),
            other => invalid(other),
        })?
        else {
            break;
        };
        let id = entries.len() as EntryId;
        if id >= limits.max_entries {
            return Err(ArchiveError::LimitExceeded("LHA entry count".into()));
        }
        let start = reader.stream_position()?;
        header_bytes += start - offset;
        let end = start
            .checked_add(header.compressed_size)
            .filter(|end| *end <= reader.len())
            .ok_or_else(|| invalid("member extends past the end of the source"))?;
        let entry = entry(&header, offset, id, policy)?;
        let member = Member {
            start,
            compression: header.compression,
            packed: header.compressed_size,
            size: header.original_size,
            crc: header.file_crc,
            level: header.level,
            mode: entry.unix_mode,
            owner: header.parse_unix_uid_gid(),
        };
        limits.decoder_memory.check(member.window())?;
        size = size
            .checked_add(member.size)
            .ok_or_else(|| invalid("decoded size overflow"))?;
        levels.insert(member.level);
        if &member.compression != b"-lhd-" {
            methods.insert(member.compression);
        }
        if let Some(budget) = &meter.traversal {
            budget.charge_decoded(member.size)?;
        }
        // Keep the original open-time integrity guarantee. Nothing needs
        // to survive this pass except offsets and checked metadata.
        stream::decode(&mut reader, &member, |_, _| Ok(()))?;
        reader.seek(SeekFrom::Start(end))?;
        members.push(member);
        entries.push(entry);
        progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            end,
            Some(source.len()),
        ));
    }
    reader.check()?;
    source.check_unchanged()?;
    if entries.is_empty() {
        return Err(invalid("missing member header"));
    }
    let contents = ArchiveContents {
        entries,
        compressed_size: source.len(),
        uncompressed_size: size,
        comment_hex: String::new(),
        warnings: Vec::new(),
    };
    Ok(OpenedArchive {
        format: "lha".into(),
        metadata_revision: format!("{:x}", hash.finalize()),
        contents,
        disabled: Vec::new(),
        session: Arc::new(Session {
            source,
            members,
            opened_read: reader.bytes_read(),
            details: vec![
                crate::archive::FormatDetail::new("Read with", "ArcForge (delharc)".into()),
                crate::archive::FormatDetail::new(
                    "Header levels",
                    levels
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                crate::archive::FormatDetail::new(
                    "Methods",
                    methods
                        .iter()
                        .map(|m| String::from_utf8_lossy(m))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                crate::archive::FormatDetail::new(
                    "Checked",
                    "Every member's CRC-16 when the archive opened".into(),
                ),
            ],
        }),
    })
}

fn raw_path(header: &LhaHeader) -> Vec<u8> {
    let mut name = &*header.filename;
    let mut path: &[u8] = &[];
    for ext in header.iter_extra() {
        match ext {
            [1, value @ ..] => name = value,
            [2, value @ ..] => path = value,
            _ => {}
        }
    }
    let mut raw = Vec::with_capacity(path.len() + name.len());
    raw.extend(path.iter().map(|&b| if b == 0xff { b'/' } else { b }));
    raw.extend_from_slice(name);
    raw
}

fn entry(
    header: &LhaHeader,
    offset: u64,
    id: EntryId,
    policy: &FilenamePolicy,
) -> Result<ArchiveEntry, ArchiveError> {
    let directory = match &header.compression {
        b"-lhd-" if header.compressed_size != 0 || header.original_size != 0 => {
            return Err(invalid("directory contains data"));
        }
        b"-lhd-" => true,
        b"-lh0-" if header.compressed_size != header.original_size => {
            return Err(invalid("stored member size mismatch"));
        }
        b"-lh0-" | b"-lh5-" | b"-lh6-" | b"-lh7-" => false,
        method => {
            return Err(ArchiveError::Unsupported(format!(
                "LHA method {}",
                String::from_utf8_lossy(method)
            )));
        }
    };
    let permissions = header.parse_unix_permissions();
    let symlink = permissions.is_some_and(|p| p.is_link());
    if symlink && !directory {
        return Err(invalid("symbolic link contains data"));
    }
    let mode = permissions.map(|p| u32::from(p.bits()));
    let raw = raw_path(header);
    let mut choice = policy.choice_for(id);
    let cp932 = choice.encoding.is_none() && matches!(header.os_type, b'M' | b'W' | b'w');
    if cp932 {
        choice.encoding = Some(FilenameEncoding::ShiftJis);
    }
    let resolve = |bytes: &[u8]| {
        let mut name = part::resolve(bytes, false, choice);
        if cp932 && name.provenance == NameProvenance::UserFallback {
            name.provenance = NameProvenance::DetectedEncoding;
        }
        // A 0x5c byte can be the second byte of a CP932 character.
        if name.provenance != NameProvenance::EscapedBytes {
            name.display = name.display.replace('\\', "/");
        }
        name
    };
    let (path, link) = if symlink {
        let Some(sep) = raw.iter().position(|&b| b == b'|') else {
            return Err(invalid("missing link target"));
        };
        let target = &raw[sep + 1..];
        let resolved = resolve(target);
        if target.is_empty() || resolved.provenance == NameProvenance::EscapedBytes {
            return Err(invalid("invalid link target"));
        }
        (
            &raw[..sep],
            Some(EntryLink::Symbolic {
                target: Some(resolved.display),
                directory: None,
                junction: false,
            }),
        )
    } else {
        (raw.as_slice(), None)
    };
    if path.is_empty() {
        return Err(invalid("empty name"));
    }
    let mut name = resolve(path);
    let kind = if symlink {
        EntryKind::Symlink
    } else if directory {
        if !name.display.ends_with('/') {
            name.display.push('/');
        }
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let (utc_seconds, dos_seconds) = match header.parse_last_modified() {
        TimestampResult::Utc(time) => (Some(time.timestamp()), None),
        TimestampResult::Naive(time) => (None, Some(time.and_utc().timestamp())),
        TimestampResult::None => (None, None),
    };
    let modified = utc_seconds.or(dos_seconds).and_then(part::utc_text);
    let hex: String = path.iter().map(|b| format!("{b:02x}")).collect();
    let size = header.original_size;
    let packed = header.compressed_size;
    Ok(ArchiveEntry {
        id,
        name,
        raw_name_hex: hex.clone(),
        raw_local_name_hex: hex,
        raw_extra_hex: String::new(),
        raw_local_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        flags: 0,
        local_flags: 0,
        compressed_size: packed,
        size,
        compression_method: 0,
        crc32: 0,
        kind,
        unix_mode: mode,
        posix_permissions: mode.map(|m| m & 0o7777),
        is_directory: kind == EntryKind::Directory,
        encrypted: false,
        local_header_offset: offset,
        modified,
        modified_time: ModifiedTime {
            utc_seconds,
            dos_seconds,
        },
        warnings: Vec::new(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(packed),
            checksums: vec![EntryChecksum {
                algorithm: ChecksumAlgorithm::Crc16,
                value: format!("{:04x}", header.file_crc),
            }],
            codec: Some(String::from_utf8_lossy(&header.compression[1..4]).into_owned()),
        },
        link,
    })
}
