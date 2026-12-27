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
use std::time::{Duration, Instant, SystemTime};

use flate2::read::DeflateDecoder;
use same_file::Handle;
use sha2::{Digest, Sha256};

use super::registry::{
    ArchiveContents, ArchiveSession, ProviderSource, refuse_encrypted, snapshot_id,
};
use super::source::{FileState, layout, open_regular};
use super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits,
    ArchiveSnapshot, ArchiveStream, CancellationToken, DownloadMark, EntryAccess, EntryChecksum,
    EntryFacts, EntryId, EntryKind, EntryStream, FilenamePolicy, FormatCapabilities,
    HeaderNameEvidence, ModifiedTime, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderDescriptor, StreamLimits, StreamProgress, StreamTotals, StreamedEntry, resolve_names,
};

const LOCAL: &[u8; 4] = b"PK\x03\x04";
const DESCRIPTOR: &[u8; 4] = b"PK\x07\x08";
const CHUNK: usize = 64 * 1024;
/// The first window the descriptor search reads; it doubles up to
/// [`CHUNK`], so a small entry costs a small read.
const FIRST_WINDOW: usize = 512;
/// The slowest rate a scan is given time for, as a slow disk or network
/// share reads.
const SCAN_BYTES_PER_SECOND: u64 = 32 * 1024 * 1024;

/// The format ID of a listing recovered by Scan for Entries.
pub const RECOVERED_FORMAT: &str = "zip-recovered";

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

    /// Whether the bytes say that this is a folder. See
    /// [`Self::may_be_directory`].
    fn directory(&self) -> bool {
        let separator =
            self.name.ends_with(b"\\") && (self.name.is_ascii() || self.flags & (1 << 11) != 0);
        (self.name.ends_with(b"/") || separator) && self.size == 0
    }

    /// Whether it is a folder when the last byte of its name turns out to
    /// be a separator. In Shift JIS, GBK and Big5 it can be a part of the
    /// last character.
    fn may_be_directory(&self) -> bool {
        self.name.ends_with(b"\\") && self.size == 0
    }
}

/// What the scan found and where it stopped.
struct Scan {
    records: Vec<Recovered>,
    /// Why the scan ended before the central directory, if it did.
    stopped: Option<String>,
    revision: [u8; 32],
    compressed_size: u64,
    uncompressed_size: u64,
    /// When the scan, and the listing built from it, must end.
    deadline: Option<Instant>,
    /// Bytes of the file the scan read.
    read: u64,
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
/// writes; keeps at most `limits.max_metadata_bytes` of headers, names and
/// extras, and stops at `limits.max_entries` or a read or time limit,
/// saying so in a warning.
///
/// An entry that records its sizes after its data is found by reading that
/// data, so a scan may read the whole file, where opening reads only the
/// directory. Its read limit is `limits.max_read_bytes` plus twice the
/// file's length, and its time limit `limits.operation_timeout` plus one
/// second for every 32 MiB. With [`ArchiveLimits::user_started`] it has no
/// entry, metadata, read or time limit.
pub fn scan_entries(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    scan_entries_with_progress(path, policy, limits, cancel, &OpenProgressSink::default())
}

/// [`scan_entries`], reporting the entries found and how far into the file
/// the scan has come to `progress`.
pub fn scan_entries_with_progress(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<ArchiveSnapshot, ArchiveError> {
    cancel.check()?;
    policy.validate().map_err(ArchiveError::Unsupported)?;
    let ProviderSource { path, mut file, .. } = ProviderSource::open(path)?;
    let stamp = Stamp::of(&file)?;
    let before = FileState::new(&path, &file.metadata()?);
    let scan = scan(&mut file, stamp.length, limits, cancel, progress)
        .and_then(|scan| {
            if scan.records.is_empty() {
                return Err(ArchiveError::InvalidArchive(match &scan.stopped {
                    Some(reason) => format!("no entries were found: {reason}"),
                    None => "no entries were found".into(),
                }));
            }
            before.check()?;
            Ok(scan)
        })
        .map_err(|error| before.or_changed(error))?;
    let entries = entries(&scan.records, policy, (cancel, progress), scan.deadline)?;
    refuse_encrypted(&entries)?;
    let Scan {
        compressed_size,
        uncompressed_size,
        ..
    } = scan;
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
        opened_read: scan.read,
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

/// A read-only format: list, inspect, preview, extract, test and hash.
pub(super) fn descriptor() -> ProviderDescriptor {
    let codecs = vec!["stored".to_owned(), "deflate".to_owned()];
    ProviderDescriptor {
        id: "zip-scan".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        variants: vec![FormatCapabilities {
            id: RECOVERED_FORMAT.into(),
            label: "ZIP (recovered entries)".into(),
            extension: "zip".into(),
            operations: vec![
                ArchiveCapability::List,
                ArchiveCapability::Info,
                ArchiveCapability::Preview,
                ArchiveCapability::Extract,
                ArchiveCapability::Test,
                ArchiveCapability::Hash,
            ],
            preview_compression: codecs.clone(),
            extraction_compression: codecs,
            write_compression: Vec::new(),
            encrypted_content: false,
            multi_disk: false,
            write_encryption: Vec::new(),
            encrypted_headers: false,
            solid_streams: false,
            metadata_policies: super::zip_metadata::policy::RECOVERED_METADATA_POLICIES.to_vec(),
            write: false,
        }],
    }
}

fn scan(
    file: &mut File,
    length: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<Scan, ArchiveError> {
    // The first file of a split ZIP holds only the start of its entries;
    // a scan does not take it for a damaged ZIP of its own. One that ends
    // with an end record naming only its own disk is a ZIP of one file,
    // whose first entry follows the signature.
    let mut start = 0;
    if length >= 4 {
        let mut head = [0; 4];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut head)?;
        if head == *layout::SPANNING_SIGNATURE {
            let tail_length = length.min(layout::ZIP_TAIL);
            let mut tail = vec![0; usize::try_from(tail_length).unwrap_or(0)];
            file.seek(SeekFrom::Start(length - tail_length))?;
            file.read_exact(&mut tail)?;
            if layout::split_zip(&head, &tail) {
                return Err(ArchiveError::UnsupportedLayout(
                    super::UnsupportedLayout::SplitZip,
                ));
            }
            start = 4;
        }
    }
    // Without a time limit (`Duration::MAX`) there is no deadline.
    let deadline = limits.deadline(Instant::now()).and_then(|deadline| {
        deadline.checked_add(Duration::from_secs(length / SCAN_BYTES_PER_SECOND))
    });
    let budget = limits
        .max_read_bytes
        .saturating_add(length.saturating_mul(2));
    let mut reader = ScanReader {
        file,
        length,
        budget,
        deadline,
        cancel,
        progress,
        reached: start,
        found: 0,
    };
    let mut revision = Sha256::new();
    revision.update(length.to_le_bytes());
    let mut records = Vec::new();
    let mut kept = Kept::default();
    let mut offset = start;
    let stopped = loop {
        reader.found = records.len() as u64;
        reader.reached = reader.reached.max(offset.min(length));
        reader.report();
        if records.len() as u64 >= limits.max_entries {
            break Some(format!(
                "the limit of {} entries was reached",
                limits.max_entries
            ));
        }
        let (record, next) = match next_entry(&mut reader, offset, &mut revision) {
            Ok(Step::Entry(record, next)) => (record, Ok(next)),
            Ok(Step::Stop(None, reason)) => break reason,
            Ok(Step::Stop(Some(record), reason)) => (record, Err(reason)),
            // A limit ends the scan with what was found so far.
            Err(ArchiveError::LimitExceeded(limit)) => {
                break Some(format!("the {limit} limit was reached at byte {offset}"));
            }
            Err(error) => return Err(error),
        };
        if let Err(reason) = kept.add(&record, limits) {
            break Some(format!("{reason} at byte {offset}"));
        }
        records.push(*record);
        match next {
            Ok(next) => offset = next,
            Err(reason) => break reason,
        }
    };
    reader.found = records.len() as u64;
    progress.finish(reader.reading());
    Ok(Scan {
        records,
        stopped,
        revision: revision.finalize().into(),
        compressed_size: kept.compressed_size,
        uncompressed_size: kept.uncompressed_size,
        deadline,
        read: budget - reader.budget,
    })
}

/// What the listed entries add up to.
#[derive(Default)]
struct Kept {
    metadata_bytes: u64,
    compressed_size: u64,
    uncompressed_size: u64,
}

impl Kept {
    /// Count `record`, or say why it cannot be listed: its header, name
    /// and extra would pass the metadata limit, or its sizes, which a
    /// damaged header may set to anything, cannot be added to the others'.
    fn add(&mut self, record: &Recovered, limits: &ArchiveLimits) -> Result<(), &'static str> {
        let metadata_bytes = self
            .metadata_bytes
            .saturating_add(30 + (record.name.len() + record.extra.len()) as u64);
        if metadata_bytes > limits.max_metadata_bytes {
            return Err("the metadata limit was reached");
        }
        let (Some(compressed_size), Some(uncompressed_size)) = (
            self.compressed_size.checked_add(record.compressed_size),
            self.uncompressed_size.checked_add(record.size),
        ) else {
            return Err("an entry's sizes cannot be right");
        };
        *self = Self {
            metadata_bytes,
            compressed_size,
            uncompressed_size,
        };
        Ok(())
    }
}

/// The scanned file with the limits every read counts against.
struct ScanReader<'a> {
    file: &'a mut File,
    length: u64,
    budget: u64,
    deadline: Option<Instant>,
    cancel: &'a CancellationToken,
    progress: &'a OpenProgressSink,
    /// The furthest the scan has read into the file, for its reports: the
    /// search for a data descriptor reads a long entry in steps, and reads
    /// its data again to check a candidate.
    reached: u64,
    /// The entries found before the one being read.
    found: u64,
}

impl ScanReader<'_> {
    /// Every read checks Cancel and reports, so the search inside one
    /// streamed entry does both at each step.
    fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ArchiveError::LimitExceeded("time".into()));
        }
        read_at(self.file, offset, buffer, &mut self.budget)?;
        self.reached = self
            .reached
            .max(offset.saturating_add(buffer.len() as u64).min(self.length));
        self.report();
        Ok(())
    }

    fn reading(&self) -> OpenProgress {
        OpenProgress {
            entries: self.found,
            ..OpenProgress::bytes(OpenPhase::Reading, self.reached, Some(self.length))
        }
    }

    fn report(&self) {
        self.progress.report(self.reading());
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
/// Returns whether the entry uses ZIP64. A local header's ZIP64 field holds
/// both sizes, the uncompressed one first (APPNOTE 4.5.3); a writer that
/// stores only the size it needs gives one value, which belongs to the
/// first size that asks for it.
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
            let values: Vec<u64> = data
                .as_chunks::<8>()
                .0
                .iter()
                .copied()
                .map(u64::from_le_bytes)
                .take(2)
                .collect();
            if let [size, compressed_size] = values[..] {
                if wants_size {
                    record.size = size;
                }
                if wants_compressed {
                    record.compressed_size = compressed_size;
                }
            } else if let [value] = values[..] {
                if wants_size {
                    record.size = value;
                } else if wants_compressed {
                    record.compressed_size = value;
                }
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

/// Find the data descriptor of an entry whose header leaves its sizes to it,
/// and return its compressed size, size and CRC. A signed descriptor is a
/// `PK\x07\x08` record whose compressed size matches its distance from the
/// data. APPNOTE 4.3.9 also allows the record without its signature; one
/// counts only when the next ZIP record or the end of the file follows it
/// and the data it closes decodes to its size and CRC, since nothing else
/// marks it.
fn find_descriptor(
    reader: &mut ScanReader<'_>,
    record: &Recovered,
    zip64: bool,
) -> Result<Option<(u64, u64, u32)>, ArchiveError> {
    let length = reader.length;
    let sizes: usize = if zip64 { 16 } else { 8 };
    // An unsigned record and the signature after it are as long as a
    // signed record.
    let unsigned = 4 + sizes;
    let record_length = 4 + unsigned;
    let fields = |bytes: &[u8]| -> (u64, u64, u32) {
        let crc32 = u32_at(bytes, 0);
        if zip64 {
            (u64_at(bytes, 4), u64_at(bytes, 12), crc32)
        } else {
            (
                u64::from(u32_at(bytes, 4)),
                u64::from(u32_at(bytes, 8)),
                crc32,
            )
        }
    };
    let mut position = record.data_start;
    let mut window = vec![0; CHUNK + record_length];
    let mut size = FIRST_WINDOW;
    while position + unsigned as u64 <= length {
        let span = size + record_length;
        let available = usize::try_from((length - position).min(span as u64)).unwrap_or(span);
        reader.read(position, &mut window[..available])?;
        let at_end = position + available as u64 == length;
        let mut index = 0;
        while index + unsigned <= available {
            let at = position + index as u64;
            let distance = at - record.data_start;
            let rest = &window[index..available];
            if rest.len() >= record_length && &rest[..4] == DESCRIPTOR {
                let (compressed, size, crc32) = fields(&rest[4..]);
                if compressed == distance {
                    return Ok(Some((compressed, size, crc32)));
                }
            }
            let (compressed, size, crc32) = fields(rest);
            let follows = if rest.len() >= record_length {
                ZIP_RECORDS.contains(&&rest[unsigned..record_length])
            } else {
                at_end && rest.len() == unsigned
            };
            if compressed == distance && follows && data_matches(reader, record, at, size, crc32)? {
                return Ok(Some((compressed, size, crc32)));
            }
            index += 1;
        }
        if at_end {
            break;
        }
        // Step back so a record across the boundary is seen whole.
        position += (available as u64)
            .saturating_sub(record_length as u64)
            .max(1);
        size = (size * 2).min(CHUNK);
    }
    Ok(None)
}

/// The records that may follow an entry: another entry, the central
/// directory, or the ZIP64 or classic end of the directory.
const ZIP_RECORDS: [&[u8]; 4] = [b"PK\x03\x04", b"PK\x01\x02", b"PK\x06\x06", b"PK\x05\x06"];

/// Whether the entry's data up to `end` decodes to `size` bytes with
/// `crc32`. An entry ArcForge cannot decode (encrypted, or another method)
/// cannot vouch for its record, which is then taken as it is; reading the
/// entry checks it again.
fn data_matches(
    reader: &mut ScanReader<'_>,
    record: &Recovered,
    end: u64,
    size: u64,
    crc32: u32,
) -> Result<bool, ArchiveError> {
    if record.encrypted() || !matches!(record.method, 0 | 8) {
        return Ok(true);
    }
    let mut range = RangeReader {
        reader,
        position: record.data_start,
        end,
        error: None,
    };
    let decoded = if record.method == 8 {
        hash_until(&mut DeflateDecoder::new(&mut range), size)
    } else {
        hash_until(&mut range, size)
    };
    if let Some(error) = range.error {
        return Err(error);
    }
    Ok(decoded == Some((size, crc32)))
}

/// The length and CRC of what `input` yields, or None when it is damaged or
/// longer than `limit`.
fn hash_until(input: &mut dyn Read, limit: u64) -> Option<(u64, u32)> {
    let mut hasher = crc32fast::Hasher::new();
    let mut length = 0_u64;
    let mut chunk = vec![0; CHUNK];
    loop {
        let count = input.read(&mut chunk).ok()?;
        if count == 0 {
            return Some((length, hasher.finalize()));
        }
        length += count as u64;
        if length > limit {
            return None;
        }
        hasher.update(&chunk[..count]);
    }
}

/// A byte range of the scanned file, read through the scan's limits. The
/// first limit or read error is kept for the caller.
struct RangeReader<'a, 'b> {
    reader: &'a mut ScanReader<'b>,
    position: u64,
    end: u64,
    error: Option<ArchiveError>,
}

impl Read for RangeReader<'_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = usize::try_from(self.end - self.position)
            .unwrap_or(usize::MAX)
            .min(buffer.len())
            .min(CHUNK);
        if count == 0 {
            return Ok(0);
        }
        if let Err(error) = self.reader.read(self.position, &mut buffer[..count]) {
            self.error = Some(error);
            return Err(std::io::Error::other("the scan stopped"));
        }
        self.position += count as u64;
        Ok(count)
    }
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

/// The listing of the scanned records, within the scan's time limit.
fn entries(
    records: &[Recovered],
    policy: &FilenamePolicy,
    (cancel, progress): (&CancellationToken, &OpenProgressSink),
    deadline: Option<Instant>,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let total = Some(records.len() as u64);
    let entries = records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            cancel.check()?;
            progress.report(OpenProgress::entries(
                OpenPhase::Listing,
                index as u64,
                total,
            ));
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(ArchiveError::LimitExceeded(
                    "filename interpretation time budget".into(),
                ));
            }
            let id = index as EntryId;
            let mut warnings = vec![RECOVERED.to_owned()];
            if let Some(problem) = &record.problem {
                warnings.push(format!("It cannot be read: {problem}."));
            }
            let mut name = resolve_names(
                HeaderNameEvidence {
                    raw: &record.name,
                    flags: record.flags,
                    extra: &record.extra,
                },
                None,
                policy.choice_for(id),
            );
            // A local header does not say which system made the entry. Names
            // with a backslash as a separator are far more common.
            name.separate_backslashes();
            name.leave_out_current_folder();
            let directory =
                record.directory() || (record.may_be_directory() && name.display.ends_with('/'));
            Ok(ArchiveEntry {
                id,
                name,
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
                posix_permissions: None,
                is_directory: directory,
                encrypted: record.encrypted(),
                local_header_offset: record.header_offset,
                modified: dos_text(record.dos_date, record.dos_time),
                modified_time: ModifiedTime {
                    utc_seconds: super::provider::extra_utc_seconds(&record.extra),
                    dos_seconds: dos_seconds(record.dos_date, record.dos_time),
                },
                warnings,
                // The local header's values, which a data descriptor may
                // have replaced; extraction checks them against the data.
                container: EntryFacts {
                    size: Some(record.size),
                    packed_size: Some(record.compressed_size),
                    // A header that defers its CRC to a data descriptor may
                    // hold zero instead of the value.
                    checksums: if record.flags & 8 != 0 && record.crc32 == 0 {
                        Vec::new()
                    } else {
                        vec![EntryChecksum::crc32(record.crc32)]
                    },
                    codec: Some(super::provider::codec_name(record.method)),
                },
                link: None,
            })
        })
        .collect::<Result<Vec<_>, ArchiveError>>()?;
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        records.len() as u64,
        total,
    ));
    Ok(entries)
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
    /// Bytes of the file the scan read.
    opened_read: u64,
}

impl RecoveredSession {
    fn record(&self, id: EntryId) -> Result<&Recovered, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.records.get(index))
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    fn check_unchanged(&self, file: &File) -> Result<(), ArchiveError> {
        // The path has to name the file that is read.
        let named = open_regular(&self.path)
            .map_err(|error| super::source::look_failed(&self.path, true, error))?;
        if Stamp::of(file)? == self.stamp
            && Handle::from_file(named)? == Handle::from_file(file.try_clone()?)?
        {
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

    /// Decode one entry into `sink`, checking its size and CRC. The caller
    /// has refused an entry whose declared size passes `max_bytes`; output
    /// past the declared size is damage. `deadline` names its limit; without
    /// one, only `cancel` stops it.
    #[expect(clippy::too_many_arguments, reason = "one private decoder")]
    fn decode(
        &self,
        record: &Recovered,
        sink: &mut dyn Write,
        max_bytes: u64,
        budget: &mut u64,
        (deadline, time_limit): (Option<Instant>, &str),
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
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(ArchiveError::LimitExceeded(time_limit.into()));
            }
            // The decoder's own errors are damage in this entry. An error
            // from the system is a failed read of the file, which says
            // nothing about the entry and must not look like damage.
            let count = reader.read(&mut chunk).map_err(|error| {
                if error.raw_os_error().is_none() {
                    ArchiveError::InvalidArchive(format!("the entry's data is damaged: {error}"))
                } else {
                    ArchiveError::Io(error.to_string())
                }
            })?;
            if count == 0 {
                break;
            }
            written += count as u64;
            if written > record.size {
                return Err(ArchiveError::InvalidArchive(
                    "the entry is larger than its header says".into(),
                ));
            }
            if written > max_bytes {
                return Err(ArchiveError::LimitExceeded("entry output bytes".into()));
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
    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.readable(access, id).map(|_| ())
    }

    fn preview(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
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
            (
                Instant::now().checked_add(limits.operation_timeout),
                "preview time",
            ),
            cancel,
            &mut |_| {},
        )?;
        cancel.check()?;
        Ok(bytes)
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
            if self.totals.entries >= self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
            }
            // Refuse by the declared size before writing anything.
            if record.size > self.limits.max_entry_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "per-entry streamed output bytes".into(),
                ));
            }
            if self
                .totals
                .bytes_written
                .checked_add(record.size)
                .is_none_or(|total| total > self.limits.max_total_bytes)
            {
                return Err(ArchiveError::LimitExceeded(
                    "cumulative streamed output bytes".into(),
                ));
            }
            let before = self.totals.bytes_written;
            let size = record.size;
            let mut budget = self.budget;
            let mut partial = 0;
            let decoded = self.session.decode(
                record,
                sink,
                size,
                &mut budget,
                (self.limits.deadline(self.started), "extraction time"),
                &self.cancel,
                &mut |written| {
                    partial = written;
                    progress(StreamProgress {
                        entry_id: entry,
                        bytes_discarded: 0,
                        entry_bytes_written: written,
                        total_bytes_written: before + written,
                        entry_size: size,
                    })
                },
            );
            // A failed entry's reads and partial output count too.
            self.budget = budget;
            self.totals.bytes_read = self.limits.max_read_bytes - budget;
            let written = match decoded {
                Ok(written) => written,
                Err(error) => {
                    self.totals.bytes_written += partial;
                    return Err(error);
                }
            };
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

    /// Each entry is decoded from its own offset, so after damage in one
    /// the others can still be read.
    fn resume_after_entry_error(&mut self) -> bool {
        match &self.failure {
            None => true,
            Some(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => {
                let failure = self.failure.take();
                if self.check().is_ok() {
                    true
                } else {
                    self.failure = failure;
                    false
                }
            }
            Some(_) => false,
        }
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
