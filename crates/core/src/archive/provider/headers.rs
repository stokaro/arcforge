use super::super::source::{SourceWindow, layout};
use super::super::zip_metadata::policy::is_alignment_tail;
use super::super::{ArchiveError, ArchiveLimits, UnsupportedLayout};
use super::io::BudgetReader;
use sha2::{Digest, Sha256};

/// Classic headers reserve the largest value as a ZIP64 sentinel.
pub(super) fn classic_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

pub(super) fn checked_write_end(offset: u64, length: u64) -> Result<u64, ArchiveError> {
    offset
        .checked_add(length)
        .ok_or_else(|| ArchiveError::LimitExceeded("ZIP output offset or length".into()))
}

const MAX_ZIP64_EXTENSION: u64 = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Footer {
    pub file_len: u64,
    pub directory_offset: u64,
    pub directory_size: u64,
    pub count: u64,
    pub has_zip64: bool,
    pub has_zip64_extension: bool,
    pub eocd_offset: u64,
    pub comment: Vec<u8>,
}

#[derive(Debug)]
pub(super) struct CentralRecord {
    pub header: [u8; 46],
    pub name: Vec<u8>,
    pub extra: Vec<u8>,
    pub comment: Vec<u8>,
    pub next_offset: u64,
    pub compressed_size: u64,
    pub size: u64,
    pub local_offset: u64,
}

impl CentralRecord {
    pub fn flags(&self) -> u16 {
        u16_at(&self.header, 8)
    }

    pub fn method(&self) -> u16 {
        u16_at(&self.header, 10)
    }

    pub fn crc32(&self) -> u32 {
        u32_at(&self.header, 16)
    }
}

/// Original, bounded local filename evidence retained with the central record.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct LocalRecord {
    pub header: [u8; 30],
    pub name: Vec<u8>,
    pub extra: Vec<u8>,
    pub data_start: u64,
    pub data_end: u64,
    pub fingerprint: [u8; 32],
}

impl LocalRecord {
    pub fn flags(&self) -> u16 {
        u16_at(&self.header, 6)
    }

    pub fn metadata_len(&self) -> u64 {
        30 + self.name.len() as u64 + self.extra.len() as u64
    }
}

/// Read the local header `central` points at. `room` is the distance to the
/// next entry's local header, or to the central directory: local headers of
/// an honest archive are disjoint, and refusing one that runs into the next
/// before allocating its name and extra field keeps the names and extra
/// fields an open holds within the bytes the file has.
pub(super) fn read_local(
    reader: &mut BudgetReader,
    central: &CentralRecord,
    directory_offset: u64,
    remaining_metadata: u64,
    room: u64,
) -> Result<LocalRecord, ArchiveError> {
    checked_end(central.local_offset, 30, directory_offset, "local header")?;
    // A local header usually has the central record's name and extra field
    // lengths: read the three parts in one call, never past the next
    // header.
    let expected = 30 + central.name.len() as u64 + central.extra.len() as u64;
    reader.prefetch(central.local_offset, expected.min(room).max(30))?;
    let local = read_local_parts(reader, central, directory_offset, remaining_metadata, room);
    reader.forget_prefetched();
    local
}

fn read_local_parts(
    reader: &mut BudgetReader,
    central: &CentralRecord,
    directory_offset: u64,
    remaining_metadata: u64,
    room: u64,
) -> Result<LocalRecord, ArchiveError> {
    let mut header = [0; 30];
    reader.read_at(central.local_offset, &mut header)?;
    if header[..4] != *b"PK\x03\x04" {
        return invalid("entry has no local file header");
    }
    if (central.flags() | u16_at(&header, 6)) & (1 << 13) != 0 {
        return unsupported("masked local-header names require encrypted-header support");
    }
    let name_len = usize::from(u16_at(&header, 26));
    let extra_len = usize::from(u16_at(&header, 28));
    let metadata_len = 30 + name_len as u64 + extra_len as u64;
    if metadata_len > room {
        return invalid("a local header overlaps the next entry's local header");
    }
    if metadata_len > remaining_metadata {
        return Err(ArchiveError::LimitExceeded(
            "raw central and local metadata bytes".into(),
        ));
    }
    let data_start = checked_end(
        central.local_offset,
        metadata_len,
        directory_offset,
        "local filename and extra fields",
    )?;
    let data_end = checked_end(
        data_start,
        central.compressed_size,
        directory_offset,
        "entry compressed data",
    )?;
    let mut name = vec![0; name_len];
    let mut extra = vec![0; extra_len];
    reader.read_at(central.local_offset + 30, &mut name)?;
    reader.read_at(central.local_offset + 30 + name_len as u64, &mut extra)?;
    // Validate framing before a resolver inspects any Unicode field. Semantic
    // Unicode errors remain visible diagnostics; unsafe framing is structural.
    zip64_extra(&extra)?;
    let mut hash = Sha256::new();
    hash.update(header);
    hash.update(&name);
    hash.update(&extra);
    Ok(LocalRecord {
        header,
        name,
        extra,
        data_start,
        data_end,
        fingerprint: hash.finalize().into(),
    })
}

/// Validate the bounded allocation boundary before the dependency sees ZIP64.
/// This first slice accepts a single volume with absolute offsets, contiguous
/// central directory/footer, and an EOCD whose comment ends at physical EOF.
/// A split ZIP that has one volume starts with the mark of a split ZIP,
/// which `window` then has before its first entry.
pub(super) fn preflight(
    reader: &mut BudgetReader,
    window: &mut SourceWindow,
    limits: &ArchiveLimits,
) -> Result<Footer, ArchiveError> {
    let footer = read_footer(reader, *window, limits)?;
    if window.first_entry != 0 {
        // Something else is at the start. Detection found an entry where the
        // directory says, and opening reads the header of each one.
    } else if footer.count == 0 {
        if footer.directory_offset != 0 {
            return unsupported("prefixed empty ZIP archives");
        }
    } else {
        let mut signature = [0; 4];
        reader.read_at(0, &mut signature)?;
        if signature == *b"PK\x07\x08" || signature == *b"PK00" {
            // Info-ZIP leaves the mark of several volumes, and APPNOTE 8.5.4
            // has another one for a ZIP that needed only one.
            reader.read_at(4, &mut signature)?;
            window.first_entry = 4;
            window.split_mark = true;
        }
        if signature != *b"PK\x03\x04" {
            return unsupported("self-extracting or prefixed ZIP archives");
        }
    }
    Ok(footer)
}

/// How many zeros at the end of a file are passed to find a ZIP before them.
/// bsdtar fills its last block with some, and media can add more.
const PADDING_LIMIT: u64 = 64 << 20;
/// How far before the padding the end record of a ZIP is looked for: a comment
/// of the greatest length, and as much of other data behind it.
const OTHER_DATA_LIMIT: u64 = 1 << 20;
/// End records that are checked before the file is taken for no such ZIP.
const END_CANDIDATES: usize = 16;

/// What follows a ZIP in its file.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Behind {
    pub bytes: u64,
    /// Padding, and nothing that belongs to somebody.
    pub only_zeros: bool,
}

impl Behind {
    /// How many bytes follow the archive that are no padding.
    pub fn other_data(self) -> Option<u64> {
        (self.bytes != 0 && !self.only_zeros).then_some(self.bytes)
    }

    /// What a list, a test and an extraction say of them.
    pub fn caution(self) -> Option<String> {
        self.other_data().map(|count| {
            format!(
                "The file has {} of other data behind the ZIP archive. ArcForge does not read it.",
                super::bytes(count)
            )
        })
    }
}

/// No end record ends the file.
pub(in crate::archive) fn no_end_record() -> ArchiveError {
    ArchiveError::Unsupported("no ZIP EOCD that fits the archive is at its end".into())
}

/// The part of `window` that is a ZIP, when no end record ends the window but
/// one with other bytes behind it is there. The end record has to agree with
/// the directory before it, which one of a ZIP inside the data of this one
/// does not.
pub(super) fn before_other_data(
    reader: &mut BudgetReader,
    window: SourceWindow,
    limits: &ArchiveLimits,
) -> Result<Option<(SourceWindow, Behind)>, ArchiveError> {
    let file_len = window.len();
    if let Some(record) = window.end_record {
        // Detection found the archive behind a script or a header.
        return behind_record(reader, window, record).map(Some);
    }
    if window != SourceWindow::new(window.start(), file_len)? || file_len < 22 {
        return Ok(None);
    }
    let mut start = [0; 4];
    reader.read_at(0, &mut start)?;
    // Only what starts with an entry, or with the end record of an empty ZIP.
    // The first file of a split ZIP is not whole.
    if start != *b"PK\x03\x04" && start != *b"PK\x05\x06" {
        return Ok(None);
    }
    let mut chunk = vec![0; 64 * 1024];
    let mut data_end = file_len;
    while data_end > 0 {
        if file_len - data_end > PADDING_LIMIT {
            return Ok(None);
        }
        reader.check()?;
        let size = data_end.min(chunk.len() as u64);
        let part = &mut chunk[..size as usize];
        reader.read_at(data_end - size, part)?;
        if let Some(last) = part.iter().rposition(|&byte| byte != 0) {
            data_end = data_end - size + last as u64 + 1;
            break;
        }
        data_end -= size;
    }
    // The end record itself can end with zeros.
    let tail_end = file_len.min(data_end + 22);
    let tail_start = data_end.saturating_sub(OTHER_DATA_LIMIT + 22 + u64::from(u16::MAX));
    let mut tail = vec![0; (tail_end - tail_start) as usize];
    reader.read_at(tail_start, &mut tail)?;
    let mut candidates = 0;
    for position in (0..=tail.len().saturating_sub(22)).rev() {
        if !tail[position..].starts_with(b"PK\x05\x06") {
            continue;
        }
        let record = tail_start + position as u64;
        let end = record + 22 + u64::from(u16_at(&tail, position + 20));
        if end > file_len {
            continue;
        }
        let mut part = window.narrow(0, end)?;
        part.end_record = Some(record);
        reader.show_only(end);
        let checked = preflight(reader, &mut part, limits).and_then(|footer| {
            let mut signature = [0; 4];
            reader.read_at(footer.directory_offset, &mut signature)?;
            Ok(footer.count == 0 || signature == *b"PK\x01\x02")
        });
        reader.show_only(file_len);
        match checked {
            Ok(true) => {
                let behind = Behind {
                    bytes: file_len - end,
                    only_zeros: data_end <= end,
                };
                return Ok(Some((part, behind)));
            }
            Ok(false)
            | Err(
                ArchiveError::InvalidArchive(_)
                | ArchiveError::Unsupported(_)
                | ArchiveError::UnsupportedLayout(_),
            ) => {}
            Err(error) => return Err(error),
        }
        candidates += 1;
        if candidates == END_CANDIDATES {
            break;
        }
    }
    Ok(None)
}

/// The part of `window` that ends with the end record at `record`, and what is
/// behind it.
fn behind_record(
    reader: &mut BudgetReader,
    window: SourceWindow,
    record: u64,
) -> Result<(SourceWindow, Behind), ArchiveError> {
    let mut fixed = [0; 22];
    reader.read_at(record, &mut fixed)?;
    let end = record + 22 + u64::from(u16_at(&fixed, 20));
    let mut part = window.narrow(0, end)?;
    part.end_record = Some(record);
    part.first_entry = window.first_entry;
    let bytes = window.len() - end;
    let mut only_zeros = bytes <= PADDING_LIMIT;
    let mut at = end;
    let mut chunk = vec![0; 64 * 1024];
    while only_zeros && at < window.len() {
        reader.check()?;
        let size = (window.len() - at).min(chunk.len() as u64);
        let part = &mut chunk[..size as usize];
        reader.read_at(at, part)?;
        only_zeros = part.iter().all(|&byte| byte == 0);
        at += size;
    }
    Ok((part, Behind { bytes, only_zeros }))
}

/// [`preflight`] for a ZIP that can have a program before its first entry.
pub(super) fn read_footer(
    reader: &mut BudgetReader,
    window: SourceWindow,
    limits: &ArchiveLimits,
) -> Result<Footer, ArchiveError> {
    let file_len = window.len();
    reader.check()?;
    if file_len < 22 {
        if starts_spanned(reader, file_len)? {
            return split_zip();
        }
        return invalid("missing end-of-central-directory record");
    }
    let tail_len = usize::try_from(file_len.min(22 + u64::from(u16::MAX)))
        .map_err(|_| ArchiveError::LimitExceeded("EOCD tail length".into()))?;
    let tail_start = file_len - tail_len as u64;
    let mut tail = vec![0; tail_len];
    reader.read_at(tail_start, &mut tail)?;
    let Some(end) = (0..=tail_len - 22).rev().find(|&position| {
        window
            .end_record
            .is_none_or(|expected| expected == tail_start + position as u64)
            && tail[position..position + 4] == *b"PK\x05\x06"
            && position + 22 + usize::from(u16_at(&tail, position + 20)) == tail_len
    }) else {
        // The first file of a split ZIP starts with the spanning signature,
        // and the end record is in its last file. A file that starts so and
        // has an end record of its own names its disks there.
        if starts_spanned(reader, file_len)? {
            return split_zip();
        }
        return Err(no_end_record());
    };
    let eocd = &tail[end..end + 22];
    let eocd_offset = tail_start + end as u64;
    let count32 = u16_at(eocd, 10);
    let directory_size32 = u32_at(eocd, 12);
    let directory_offset32 = u32_at(eocd, 16);
    let needs_zip64 = count32 == u16::MAX
        || u16_at(eocd, 8) == u16::MAX
        || directory_size32 == u32::MAX
        || directory_offset32 == u32::MAX;
    let mut locator = [0; 20];
    let has_zip64 = if eocd_offset >= 20 {
        reader.read_at(eocd_offset - 20, &mut locator)?;
        locator[..4] == *b"PK\x06\x07"
    } else {
        false
    };
    let (directory_offset, directory_size, count, footer_start, has_zip64_extension) = if has_zip64
    {
        if layout::locator_names_another_disk(&locator) {
            return split_zip();
        }
        if u32_at(&locator, 4) != 0 || u32_at(&locator, 16) > 1 {
            return invalid("ZIP64 locator disk fields are damaged");
        }
        let zip64_offset = u64_at(&locator, 8);
        checked_end(zip64_offset, 56, eocd_offset - 20, "ZIP64 end record")?;
        let mut fixed = [0; 56];
        reader.read_at(zip64_offset, &mut fixed)?;
        if fixed[..4] != *b"PK\x06\x06" {
            return invalid("ZIP64 locator does not identify a ZIP64 end record");
        }
        let record_size = u64_at(&fixed, 4);
        if record_size < 44 {
            return invalid("ZIP64 end record is shorter than its fixed fields");
        }
        if record_size - 44 > MAX_ZIP64_EXTENSION {
            return Err(ArchiveError::LimitExceeded(
                "ZIP64 extensible data sector exceeds 64 KiB".into(),
            ));
        }
        let record_end = zip64_offset
            .checked_add(12)
            .and_then(|offset| offset.checked_add(record_size))
            .ok_or_else(|| ArchiveError::InvalidArchive("ZIP64 size overflow".into()))?;
        if record_end != eocd_offset - 20 {
            return unsupported("noncontiguous ZIP64 end record and locator");
        }
        let (this_disk, directory_disk) = (u32_at(&fixed, 16), u32_at(&fixed, 20));
        if layout::another_disk(this_disk)
            || layout::another_disk(directory_disk)
            || layout::another_disk(u16_at(eocd, 4).into())
            || layout::another_disk(u16_at(eocd, 6).into())
        {
            return split_zip();
        }
        if this_disk != 0 || directory_disk != 0 {
            return invalid("ZIP64 end record disk fields are damaged");
        }
        // One file holds every entry. Counts that differ are damage, which
        // Scan for Entries can read past.
        if u64_at(&fixed, 24) != u64_at(&fixed, 32) {
            return invalid("ZIP64 end record entry counts disagree");
        }
        let count = u64_at(&fixed, 32);
        let size = u64_at(&fixed, 40);
        let offset = u64_at(&fixed, 48);
        if (count32 != u16::MAX && u64::from(count32) != count)
            || (u16_at(eocd, 8) != u16::MAX && u64::from(u16_at(eocd, 8)) != count)
            || (directory_size32 != u32::MAX && u64::from(directory_size32) != size)
            || (directory_offset32 != u32::MAX && u64::from(directory_offset32) != offset)
        {
            return invalid("ZIP32 and ZIP64 footer declarations disagree");
        }
        (offset, size, count, zip64_offset, record_size != 44)
    } else {
        if needs_zip64 {
            return invalid("ZIP64 placeholders require a ZIP64 end record and locator");
        }
        let (this_disk, directory_disk) = (u16_at(eocd, 4), u16_at(eocd, 6));
        if layout::another_disk(this_disk.into()) || layout::another_disk(directory_disk.into()) {
            return split_zip();
        }
        if this_disk != 0 || directory_disk != 0 {
            return invalid("ZIP64 placeholders require a ZIP64 end record and locator");
        }
        if u16_at(eocd, 8) != count32 {
            return invalid("EOCD entry counts disagree");
        }
        (
            u64::from(directory_offset32),
            u64::from(directory_size32),
            u64::from(count32),
            eocd_offset,
            false,
        )
    };
    if count > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "central-directory entry count".into(),
        ));
    }
    if directory_size > limits.max_central_directory_bytes {
        return Err(ArchiveError::LimitExceeded(
            "central-directory bytes".into(),
        ));
    }
    if count > directory_size / 46 || (count == 0 && directory_size != 0) {
        return invalid("central-directory count cannot fit its declared size");
    }
    if checked_end(
        directory_offset,
        directory_size,
        file_len,
        "central directory",
    )? != footer_start
    {
        return unsupported("central directory must end immediately at the ZIP footer");
    }
    let comment = tail[end + 22..].to_vec();
    if directory_size
        .checked_add(comment.len() as u64)
        .is_none_or(|total| total > limits.max_metadata_bytes)
    {
        return Err(ArchiveError::LimitExceeded("raw metadata bytes".into()));
    }
    Ok(Footer {
        file_len,
        directory_offset,
        directory_size,
        count,
        has_zip64,
        has_zip64_extension,
        eocd_offset,
        comment,
    })
}

pub(super) fn read_central(
    reader: &mut BudgetReader,
    offset: u64,
    directory_end: u64,
) -> Result<CentralRecord, ArchiveError> {
    checked_end(offset, 46, directory_end, "central header")?;
    let mut header = [0; 46];
    reader.read_at(offset, &mut header)?;
    if header[..4] != *b"PK\x01\x02" {
        return invalid("central directory contains a non-entry record");
    }
    let name_len = usize::from(u16_at(&header, 28));
    let extra_len = usize::from(u16_at(&header, 30));
    let comment_len = usize::from(u16_at(&header, 32));
    let total = 46 + name_len + extra_len + comment_len;
    let next_offset = checked_end(offset, total as u64, directory_end, "central metadata")?;
    let mut name = vec![0; name_len];
    let mut extra = vec![0; extra_len];
    let mut comment = vec![0; comment_len];
    reader.read_at(offset + 46, &mut name)?;
    reader.read_at(offset + 46 + name_len as u64, &mut extra)?;
    reader.read_at(
        offset + 46 + name_len as u64 + extra_len as u64,
        &mut comment,
    )?;
    let zip64 = zip64_extra(&extra)?;
    let mut position = 0;
    let size = zip64_value(u32_at(&header, 24), zip64, &mut position)?;
    let compressed_size = zip64_value(u32_at(&header, 20), zip64, &mut position)?;
    let local_offset = zip64_value(u32_at(&header, 42), zip64, &mut position)?;
    let disk = u16_at(&header, 34);
    if disk == u16::MAX {
        let body = zip64.ok_or_else(|| {
            ArchiveError::InvalidArchive("missing ZIP64 disk-number field".into())
        })?;
        if body.len().saturating_sub(position) < 4 {
            return invalid("truncated ZIP64 disk-number field");
        }
        if u32_at(body, position) != 0 {
            return unsupported("entries spanning multiple volumes");
        }
    } else if disk != 0 {
        return unsupported("entries spanning multiple volumes");
    }
    Ok(CentralRecord {
        header,
        name,
        extra,
        comment,
        next_offset,
        compressed_size,
        size,
        local_offset,
    })
}

/// Validate TLV framing and return the unique ZIP64 extra field, if present.
pub(super) fn zip64_extra(extra: &[u8]) -> Result<Option<&[u8]>, ArchiveError> {
    let mut position = 0;
    let mut zip64 = None;
    while position < extra.len() {
        if extra.len() - position < 4 {
            if is_alignment_tail(&extra[position..]) {
                break;
            }
            return invalid("truncated extra-field header");
        }
        let tag = u16_at(extra, position);
        let length = usize::from(u16_at(extra, position + 2));
        position += 4;
        if length > extra.len() - position {
            return invalid("extra-field length exceeds available metadata");
        }
        if tag == 1 {
            if zip64.is_some() {
                return invalid("duplicate ZIP64 extra fields are ambiguous");
            }
            zip64 = Some(&extra[position..position + length]);
        }
        position += length;
    }
    Ok(zip64)
}

pub(super) fn zip64_value(
    value: u32,
    extra: Option<&[u8]>,
    position: &mut usize,
) -> Result<u64, ArchiveError> {
    if value != u32::MAX {
        return Ok(u64::from(value));
    }
    let extra = extra.ok_or_else(|| {
        ArchiveError::InvalidArchive("ZIP64 placeholder lacks a ZIP64 extra field".into())
    })?;
    if extra.len().saturating_sub(*position) < 8 {
        return invalid("truncated ZIP64 extra-field value");
    }
    let value = u64_at(extra, *position);
    *position += 8;
    Ok(value)
}

pub(super) fn checked_end(
    offset: u64,
    size: u64,
    bound: u64,
    description: &str,
) -> Result<u64, ArchiveError> {
    offset
        .checked_add(size)
        .filter(|end| *end <= bound)
        .ok_or_else(|| {
            ArchiveError::InvalidArchive(format!("{description} exceeds its byte range"))
        })
}

pub(super) fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

pub(super) fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

pub(super) fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

pub(super) fn invalid<T>(message: &str) -> Result<T, ArchiveError> {
    Err(ArchiveError::InvalidArchive(message.into()))
}

fn unsupported<T>(message: &str) -> Result<T, ArchiveError> {
    Err(ArchiveError::Unsupported(message.into()))
}

/// Whether the file starts with the spanning signature of a split ZIP's
/// first file.
fn starts_spanned(reader: &mut BudgetReader, file_len: u64) -> Result<bool, ArchiveError> {
    if file_len < 4 {
        return Ok(false);
    }
    let mut signature = [0; 4];
    reader.read_at(0, &mut signature)?;
    Ok(signature == *layout::SPANNING_SIGNATURE)
}

/// A footer that names another disk belongs to a split ZIP, which is
/// refused as one: never read as a single file, joined or not.
fn split_zip<T>() -> Result<T, ArchiveError> {
    Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip))
}
