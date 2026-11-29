//! Scan for Entries (#150): list a ZIP's entries from their local headers
//! when its end record or central directory is missing or damaged.
//!
//! The scan only reads. It walks the headers from the start of the file and
//! stops at the central directory, at the first byte that is not a header,
//! or at a limit, and says where. Every entry is marked recovered: only its
//! own local header and, when it is read, its CRC vouch for it. Stored and
//! Deflate entries that are not encrypted can be previewed and extracted;
//! each is checked against its size and CRC as it is read.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};

use super::registry::{ArchiveContents, ArchiveSession, ProviderSource, snapshot_id};
use super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits,
    ArchiveSnapshot, ArchiveStream, CancellationToken, DownloadMark, EntryAccess, EntryId,
    EntryKind, EntryPreview, EntryStream, FilenamePolicy, FormatCapabilities, HeaderNameEvidence,
    ModifiedTime, ProviderDescriptor, StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
    resolve_names,
};

const LOCAL: &[u8; 4] = b"PK\x03\x04";
const DESCRIPTOR: &[u8; 4] = b"PK\x07\x08";
const CHUNK: usize = 64 * 1024;

/// The warning every recovered entry carries.
pub const RECOVERED: &str =
    "Recovered from its local header; the archive's directory does not confirm it.";

/// One entry as its local header describes it.
#[derive(Clone, Debug)]
struct Recovered {
    name: Vec<u8>,
    extra: Vec<u8>,
    flags: u16,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u64,
    size: u64,
    header_offset: u64,
    data_start: u64,
    /// Why the entry cannot be read, when it cannot.
    problem: Option<String>,
}

impl Recovered {
    fn encrypted(&self) -> bool {
        self.flags & 1 != 0
    }

    fn directory(&self) -> bool {
        self.name.last() == Some(&b'/') && self.size == 0
    }
}

/// What the scan found and where it stopped.
struct Scan {
    records: Vec<Recovered>,
    /// Why the scan ended before the central directory, if it did.
    stopped: Option<String>,
    revision: [u8; 32],
}

/// The file as it was scanned, to notice a change before reading it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// List the entries of the ZIP at `path` from its local headers. Never
/// writes; reads at most `limits.max_read_bytes` and stops at
/// `limits.max_entries` or the time limit, saying so in a warning.
pub fn scan_entries(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    cancel.check()?;
    policy.validate().map_err(ArchiveError::Unsupported)?;
    let ProviderSource { path, mut file } = ProviderSource::open(path)?;
    let stamp = Stamp::of(&file)?;
    let scan = scan(&mut file, stamp.length, limits, cancel)?;
    if scan.records.is_empty() {
        return Err(ArchiveError::InvalidArchive(match &scan.stopped {
            Some(reason) => format!("no entries were found: {reason}"),
            None => "no entries were found".into(),
        }));
    }
    let entries = entries(&scan.records, policy);
    let compressed_size = scan
        .records
        .iter()
        .map(|record| record.compressed_size)
        .sum();
    let uncompressed_size = scan.records.iter().map(|record| record.size).sum();
    let mut warnings = vec![format!(
        "{} recovered from local headers. The archive's directory is missing or damaged, so names, sizes and dates come from each entry's own header; extraction checks each entry's CRC.",
        counted(scan.records.len())
    )];
    if let Some(reason) = &scan.stopped {
        warnings.push(format!("The scan stopped early: {reason}."));
    }
    let session = Arc::new(RecoveredSession {
        path: path.clone(),
        file: Mutex::new(file),
        stamp,
        records: scan.records,
    });
    let descriptor = descriptor();
    let format = descriptor.variants[0].clone();
    Ok(ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path,
        hex(&scan.revision),
        ArchiveContents {
            entries,
            compressed_size,
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        policy.clone(),
        ArchiveCapabilities::new(&descriptor, format),
        session,
    ))
}

fn counted(count: usize) -> String {
    if count == 1 {
        "1 entry was".into()
    } else {
        format!("{count} entries were")
    }
}

/// A read-only format: list, inspect, preview and extract.
fn descriptor() -> ProviderDescriptor {
    let codecs = vec!["stored".to_owned(), "deflate".to_owned()];
    ProviderDescriptor {
        id: "zip-scan".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        variants: vec![FormatCapabilities {
            id: "zip-recovered".into(),
            label: "ZIP (recovered entries)".into(),
            extension: "zip".into(),
            operations: vec![
                ArchiveCapability::List,
                ArchiveCapability::Info,
                ArchiveCapability::Preview,
                ArchiveCapability::Extract,
            ],
            preview_compression: codecs.clone(),
            extraction_compression: codecs,
            encrypted_content: false,
            multi_disk: false,
            write: false,
        }],
    }
}

fn scan(
    file: &mut File,
    length: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Scan, ArchiveError> {
    let mut reader = ScanReader {
        file,
        length,
        budget: limits.max_read_bytes,
        deadline: Instant::now() + limits.operation_timeout,
        cancel,
    };
    let mut revision = Sha256::new();
    revision.update(length.to_le_bytes());
    let mut records = Vec::new();
    let mut offset = 0_u64;
    let stopped = loop {
        if records.len() as u64 >= limits.max_entries {
            break Some(format!(
                "the limit of {} entries was reached",
                limits.max_entries
            ));
        }
        match next_entry(&mut reader, offset, &mut revision) {
            Ok(Step::Entry(record, next)) => {
                records.push(*record);
                offset = next;
            }
            Ok(Step::Stop(record, reason)) => {
                records.extend(record.map(|record| *record));
                break reason;
            }
            // A limit ends the scan with what was found so far.
            Err(ArchiveError::LimitExceeded(limit)) => {
                break Some(format!("the {limit} limit was reached at byte {offset}"));
            }
            Err(error) => return Err(error),
        }
    };
    Ok(Scan {
        records,
        stopped,
        revision: revision.finalize().into(),
    })
}

/// The scanned file with the limits every read counts against.
struct ScanReader<'a> {
    file: &'a mut File,
    length: u64,
    budget: u64,
    deadline: Instant,
    cancel: &'a CancellationToken,
}

impl ScanReader<'_> {
    fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if Instant::now() >= self.deadline {
            return Err(ArchiveError::LimitExceeded("time".into()));
        }
        read_at(self.file, offset, buffer, &mut self.budget)
    }
}

/// What the header at an offset gave.
enum Step {
    /// An entry, and the offset after it.
    Entry(Box<Recovered>, u64),
    /// The end of the scan: the central directory (no reason), or the
    /// first thing that is not a whole entry, which may itself be listed.
    Stop(Option<Box<Recovered>>, Option<String>),
}

fn next_entry(
    reader: &mut ScanReader<'_>,
    offset: u64,
    revision: &mut Sha256,
) -> Result<Step, ArchiveError> {
    let length = reader.length;
    if offset >= length {
        return Ok(Step::Stop(
            None,
            (offset > length)
                .then(|| format!("the file ends inside the data descriptor before byte {offset}")),
        ));
    }
    if length - offset < 30 {
        return Ok(Step::Stop(
            None,
            Some(format!("the file ends inside a header at byte {offset}")),
        ));
    }
    let mut header = [0; 30];
    reader.read(offset, &mut header)?;
    match &header[..4] {
        signature if signature == LOCAL => {}
        b"PK\x01\x02" | b"PK\x05\x06" | b"PK\x06\x06" => return Ok(Step::Stop(None, None)),
        _ => {
            return Ok(Step::Stop(
                None,
                Some(format!("no entry header at byte {offset}")),
            ));
        }
    }
    let name_length = u64::from(u16_at(&header, 26));
    let extra_length = u64::from(u16_at(&header, 28));
    let data_start = offset + 30 + name_length + extra_length;
    if data_start > length {
        return Ok(Step::Stop(
            None,
            Some(format!("the file ends inside the header at byte {offset}")),
        ));
    }
    let mut names = vec![0; (name_length + extra_length) as usize];
    reader.read(offset + 30, &mut names)?;
    revision.update(header);
    revision.update(&names);
    let extra = names.split_off(name_length as usize);
    let mut record = Box::new(Recovered {
        name: names,
        extra,
        flags: u16_at(&header, 6),
        method: u16_at(&header, 8),
        dos_time: u16_at(&header, 10),
        dos_date: u16_at(&header, 12),
        crc32: u32_at(&header, 14),
        compressed_size: u64::from(u32_at(&header, 18)),
        size: u64::from(u32_at(&header, 22)),
        header_offset: offset,
        data_start,
        problem: None,
    });
    let zip64 = apply_zip64(&mut record);
    let described = record.flags & 8 != 0;
    if described && record.compressed_size == 0 && record.size == 0 {
        let Some((compressed, size, crc32)) = find_descriptor(reader, &record, zip64)? else {
            record.problem = Some(
                "its size is recorded only after its data, and no record of it was found".into(),
            );
            return Ok(Step::Stop(
                Some(record),
                Some(format!(
                    "the end of the entry at byte {offset} could not be found"
                )),
            ));
        };
        record.compressed_size = compressed;
        record.size = size;
        record.crc32 = crc32;
    }
    let Some(data_end) = data_start
        .checked_add(record.compressed_size)
        .filter(|end| *end <= length)
    else {
        record.problem = Some("the file ends inside its data".into());
        return Ok(Step::Stop(
            Some(record),
            Some(format!("the file ends inside the entry at byte {offset}")),
        ));
    };
    let next = if described {
        data_end.saturating_add(descriptor_length_at(reader, data_end, zip64)?)
    } else {
        data_end
    };
    Ok(Step::Entry(record, next))
}

/// Read the ZIP64 sizes from the extra field when the header defers to it.
/// Returns whether the entry uses ZIP64.
fn apply_zip64(record: &mut Recovered) -> bool {
    let wants_size = record.size == u64::from(u32::MAX);
    let wants_compressed = record.compressed_size == u64::from(u32::MAX);
    let mut rest = record.extra.as_slice();
    while let [a, b, c, d, tail @ ..] = rest {
        let id = u16::from_le_bytes([*a, *b]);
        let Some(data) = tail.get(..usize::from(u16::from_le_bytes([*c, *d]))) else {
            break;
        };
        if id == 1 {
            let mut values = data
                .as_chunks::<8>()
                .0
                .iter()
                .copied()
                .map(u64::from_le_bytes);
            if wants_size && let Some(size) = values.next() {
                record.size = size;
            }
            if wants_compressed && let Some(size) = values.next() {
                record.compressed_size = size;
            }
            return true;
        }
        rest = &tail[data.len()..];
    }
    false
}

/// The length of the data descriptor at `at`: with or without its
/// signature, with 4- or 8-byte sizes.
fn descriptor_length_at(
    reader: &mut ScanReader<'_>,
    at: u64,
    zip64: bool,
) -> Result<u64, ArchiveError> {
    let sizes = if zip64 { 16 } else { 8 };
    if reader.length.saturating_sub(at) >= 4 {
        let mut signature = [0; 4];
        reader.read(at, &mut signature)?;
        if &signature == DESCRIPTOR {
            return Ok(4 + 4 + sizes);
        }
    }
    Ok(4 + sizes)
}

/// Find the data descriptor of an entry whose header leaves its sizes to it:
/// a descriptor signature whose compressed size matches its distance from
/// the data. Returns the compressed size, size and CRC.
fn find_descriptor(
    reader: &mut ScanReader<'_>,
    record: &Recovered,
    zip64: bool,
) -> Result<Option<(u64, u64, u32)>, ArchiveError> {
    let length = reader.length;
    let record_length: u64 = if zip64 { 24 } else { 16 };
    let mut position = record.data_start;
    let mut window = vec![0; CHUNK + 24];
    while position + record_length <= length {
        let available =
            usize::try_from((length - position).min(window.len() as u64)).unwrap_or(window.len());
        reader.read(position, &mut window[..available])?;
        let mut index = 0;
        while index + record_length as usize <= available {
            if &window[index..index + 4] == DESCRIPTOR {
                let at = position + index as u64;
                let fields = &window[index + 4..];
                let crc32 = u32_at(fields, 0);
                let (compressed, size) = if zip64 {
                    (u64_at(fields, 4), u64_at(fields, 12))
                } else {
                    (u64::from(u32_at(fields, 4)), u64::from(u32_at(fields, 8)))
                };
                if at - record.data_start == compressed {
                    return Ok(Some((compressed, size, crc32)));
                }
            }
            index += 1;
        }
        // Step back so a record across the boundary is seen whole.
        position += (available as u64).saturating_sub(record_length).max(1);
    }
    Ok(None)
}

fn read_at(
    file: &mut File,
    offset: u64,
    buffer: &mut [u8],
    budget: &mut u64,
) -> Result<(), ArchiveError> {
    *budget = budget
        .checked_sub(buffer.len() as u64)
        .ok_or_else(|| ArchiveError::LimitExceeded("read".into()))?;
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buffer)?;
    Ok(())
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32_at(bytes, at)) | (u64::from(u32_at(bytes, at + 4)) << 32)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn entries(records: &[Recovered], policy: &FilenamePolicy) -> Vec<ArchiveEntry> {
    records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let id = index as EntryId;
            let mut warnings = vec![RECOVERED.to_owned()];
            if let Some(problem) = &record.problem {
                warnings.push(format!("It cannot be read: {problem}."));
            }
            let directory = record.directory();
            ArchiveEntry {
                id,
                name: resolve_names(
                    HeaderNameEvidence {
                        raw: &record.name,
                        flags: record.flags,
                        extra: &record.extra,
                    },
                    None,
                    policy.choice_for(id),
                ),
                raw_name_hex: hex(&record.name),
                raw_extra_hex: hex(&record.extra),
                raw_comment_hex: String::new(),
                flags: record.flags,
                raw_local_name_hex: hex(&record.name),
                raw_local_extra_hex: hex(&record.extra),
                local_flags: record.flags,
                compressed_size: record.compressed_size,
                size: record.size,
                compression_method: record.method,
                crc32: record.crc32,
                // Links and permissions live in the central directory, so a
                // recovered entry is a plain file or folder.
                kind: if directory {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                },
                unix_mode: None,
                is_directory: directory,
                encrypted: record.encrypted(),
                local_header_offset: record.header_offset,
                modified: dos_text(record.dos_date, record.dos_time),
                modified_time: ModifiedTime {
                    utc_seconds: super::provider::extra_utc_seconds(&record.extra),
                    dos_seconds: dos_seconds(record.dos_date, record.dos_time),
                },
                warnings,
            }
        })
        .collect()
}

fn dos_parts(date: u16, time: u16) -> (u16, u8, u8, u8, u8, u8) {
    (
        1980 + (date >> 9),
        ((date >> 5) & 0x0f) as u8,
        (date & 0x1f) as u8,
        (time >> 11) as u8,
        ((time >> 5) & 0x3f) as u8,
        ((time & 0x1f) * 2) as u8,
    )
}

fn dos_seconds(date: u16, time: u16) -> Option<i64> {
    let (year, month, day, hour, minute, second) = dos_parts(date, time);
    super::provider::civil_seconds(year, month, day, hour, minute, second)
}

fn dos_text(date: u16, time: u16) -> Option<String> {
    dos_seconds(date, time)?;
    let (year, month, day, hour, minute, second) = dos_parts(date, time);
    Some(format!(
        "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
    ))
}

/// The scanned file, read again only while it is unchanged.
#[derive(Debug)]
struct RecoveredSession {
    path: PathBuf,
    file: Mutex<File>,
    stamp: Stamp,
    records: Vec<Recovered>,
}

impl RecoveredSession {
    fn record(&self, id: EntryId) -> Result<&Recovered, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.records.get(index))
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    fn check_unchanged(&self, file: &File) -> Result<(), ArchiveError> {
        if Stamp::of(file)? == self.stamp {
            Ok(())
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }

    fn readable(&self, access: EntryAccess, id: EntryId) -> Result<&Recovered, ArchiveError> {
        let record = self.record(id)?;
        if let Some(problem) = &record.problem {
            return Err(ArchiveError::InvalidArchive(format!(
                "entry {id} cannot be read: {problem}"
            )));
        }
        if record.encrypted() {
            return Err(ArchiveError::Unsupported(format!(
                "entry {id} is encrypted"
            )));
        }
        if !matches!(record.method, 0 | 8) {
            return Err(ArchiveError::Unsupported(format!(
                "entry {id} uses compression method {}; Stored (0) and Deflate (8) can be read",
                record.method
            )));
        }
        if access == EntryAccess::Preview && record.directory() {
            return Err(ArchiveError::Unsupported(
                "directories have no file preview".into(),
            ));
        }
        Ok(record)
    }

    /// Decode one entry into `sink`, checking its size and CRC.
    fn decode(
        &self,
        record: &Recovered,
        sink: &mut dyn Write,
        max_bytes: u64,
        budget: &mut u64,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64, ArchiveError> {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_unchanged(&file)?;
        *budget = budget
            .checked_sub(record.compressed_size)
            .ok_or_else(|| ArchiveError::LimitExceeded("entry input bytes".into()))?;
        file.seek(SeekFrom::Start(record.data_start))?;
        let compressed = (&mut *file).take(record.compressed_size);
        let mut reader: Box<dyn Read + '_> = if record.method == 8 {
            Box::new(DeflateDecoder::new(compressed))
        } else {
            Box::new(compressed)
        };
        let mut hasher = crc32fast::Hasher::new();
        let mut written = 0_u64;
        let mut chunk = vec![0; CHUNK];
        loop {
            cancel.check()?;
            let count = reader.read(&mut chunk).map_err(|error| {
                ArchiveError::InvalidArchive(format!("the entry's data is damaged: {error}"))
            })?;
            if count == 0 {
                break;
            }
            written += count as u64;
            if written > record.size || written > max_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "the entry is larger than its header says".into(),
                ));
            }
            hasher.update(&chunk[..count]);
            sink.write_all(&chunk[..count])?;
            progress(written);
        }
        if written != record.size {
            return Err(ArchiveError::InvalidArchive(
                "the entry is shorter than its header says".into(),
            ));
        }
        if hasher.finalize() != record.crc32 {
            return Err(ArchiveError::InvalidArchive(
                "the entry's CRC does not match its data".into(),
            ));
        }
        drop(reader);
        self.check_unchanged(&file)?;
        Ok(written)
    }
}

impl ArchiveSession for RecoveredSession {
    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.readable(access, id).map(|_| ())
    }

    fn preview(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<EntryPreview, ArchiveError> {
        let record = self.readable(EntryAccess::Preview, entry)?;
        if record.size > limits.max_preview_bytes {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {} bytes; whole-entry preview limit is {} bytes",
                record.size, limits.max_preview_bytes
            )));
        }
        if record.compressed_size > limits.max_preview_compressed_bytes {
            return Err(ArchiveError::LimitExceeded(
                "compressed preview input bytes".into(),
            ));
        }
        let mut bytes = Vec::new();
        let mut budget = limits.max_read_bytes;
        self.decode(
            record,
            &mut bytes,
            limits.max_preview_bytes,
            &mut budget,
            cancel,
            &mut |_| {},
        )?;
        Ok(EntryPreview {
            entry_id: entry,
            data_hex: hex(&bytes),
            text: std::str::from_utf8(&bytes).ok().map(str::to_owned),
            bytes,
            crc32_verified: true,
        })
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        self.check_unchanged(&self.file.lock().unwrap_or_else(PoisonError::into_inner))?;
        Ok(Box::new(RecoveredStream {
            session: self,
            limits: limits.clone(),
            budget: limits.max_read_bytes,
            cancel: cancel.clone(),
            started: Instant::now(),
            totals: StreamTotals::default(),
            failure: None,
        }))
    }
}

struct RecoveredStream<'a> {
    session: &'a RecoveredSession,
    limits: StreamLimits,
    budget: u64,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
}

impl RecoveredStream<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        Ok(())
    }

    fn poison<T>(&mut self, result: Result<T, ArchiveError>) -> Result<T, ArchiveError> {
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }
}

impl EntryStream for RecoveredStream<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            for id in entries {
                let record = self.session.readable(EntryAccess::Extract, id)?;
                if record.size > self.limits.max_entry_bytes {
                    return Err(ArchiveError::LimitExceeded(format!(
                        "entry {id} is larger than the extraction limit"
                    )));
                }
                count += 1;
            }
            if count > self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("extraction entries".into()));
            }
            Ok(())
        })();
        self.poison(result)
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = (|| {
            self.check()?;
            let record = self.session.readable(EntryAccess::Extract, entry)?;
            let remaining = self
                .limits
                .max_total_bytes
                .saturating_sub(self.totals.bytes_written);
            let before = self.totals.bytes_written;
            let size = record.size;
            let mut budget = self.budget;
            let written = self.session.decode(
                record,
                sink,
                self.limits.max_entry_bytes.min(remaining),
                &mut budget,
                &self.cancel,
                &mut |written| {
                    progress(StreamProgress {
                        entry_id: entry,
                        entry_bytes_written: written,
                        total_bytes_written: before + written,
                        entry_size: size,
                    })
                },
            )?;
            self.budget = budget;
            self.totals.bytes_read = self.limits.max_read_bytes - budget;
            self.totals.bytes_written += written;
            self.totals.entries += 1;
            Ok(StreamedEntry {
                entry_id: entry,
                bytes_written: written,
                crc32_verified: true,
            })
        })();
        self.poison(result)
    }

    fn totals(&self) -> StreamTotals {
        self.totals
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        let file = self
            .session
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(DownloadMark::read(&file, &self.session.path)?)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.session.check_unchanged(
            &self
                .session
                .file
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )?;
        Ok(self.totals)
    }
}
