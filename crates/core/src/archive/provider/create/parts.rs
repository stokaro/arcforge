//! A new ZIP in several parts: a split ZIP as APPNOTE 8.5 defines it, or
//! the bytes of an ordinary ZIP cut into numbered parts.
//!
//! The ZIP writer knows one run of bytes. In a split ZIP every record names
//! the disk it is on and its offset there, and no record is cut, so where a
//! part ends decides what the records after it say. This follows the
//! records in what the writer writes, before they reach a part: it puts each
//! one into a part that has room for it, remembers where, and gives the
//! central directory those places as it goes through. Nothing is written
//! twice, and no staged part is changed afterward.
//!
//! `zip -s 0` of Info-ZIP, which joins a split ZIP, stops copying an entry
//! when its last read of a part fills its buffer of 16 KiB: every size that
//! is a multiple of it breaks an entry that goes over a whole part, also in
//! the sets that `zip -s` writes. Such a part ends one byte earlier here.
//!
//! The writer also leaves some fields to be set right once the archive is
//! complete ([`super::normalize_creation_headers`] and its end records). In
//! parts that happens here too, so numbered parts join into the bytes of
//! the ZIP that is written as one file.

use std::io::{self, Seek, SeekFrom, Write};

use super::super::super::creation::VolumeKind;
use super::super::super::creation::parts::{
    PartsTarget, PartsWriter, StagedPart, check_room, joined, publish, stage_budget,
};
use super::super::super::creation::volumes::most_split_zip_volumes;
use super::super::super::source::{ReadSource, group_digits, split_zip};
use super::super::headers::{u16_at, u32_at, u64_at};
use super::*;

const LOCAL: &[u8; 4] = b"PK\x03\x04";
const DESCRIPTOR: &[u8; 4] = b"PK\x07\x08";
const CENTRAL: &[u8; 4] = b"PK\x01\x02";
/// The mark at the start of a split ZIP.
const SPANNED: &[u8; 4] = DESCRIPTOR;
/// An extra field that only takes room.
const PADDING_FIELD: u16 = 0xa11e;
/// The length of a data descriptor with sizes of 8 bytes, the longer one.
const LONGEST_DESCRIPTOR: usize = 24;
/// The flag of an entry with a data descriptor.
const DESCRIBED: u16 = 1 << 3;
/// The buffer that Info-ZIP copies the data of an entry with.
const INFO_ZIP_BUFFER: u64 = 16 * 1024;
const WIDE: u32 = u32::MAX;

/// What the ZIP writer writes next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Next {
    /// A local header, a central record or the end records.
    Record,
    /// The data of an entry, and its descriptor.
    Data,
    /// The end records, which are written here instead.
    End,
}

/// The central directory as it is written.
#[derive(Clone, Copy, Debug, Default)]
struct Directory {
    count: u64,
    size: u64,
    /// The part and the offset in it, and the offset in all parts, where it
    /// starts.
    start: Option<((u64, u64), u64)>,
    /// The part of the last record, how many records it has, and how many
    /// bytes of the directory.
    part: u64,
    count_in_part: u64,
    size_in_part: u64,
    /// The last bytes, where a reader looks for a ZIP64 locator.
    tail: [u8; 20],
}

/// Takes the bytes of the ZIP writer and writes the parts.
pub(super) struct ZipParts<'s, 'a> {
    parts: PartsWriter<'s, 'a>,
    size: u64,
    split: bool,
    allow_zip64: bool,
    /// Whether each entry has a time that DOS fields cannot hold.
    without_date: Vec<bool>,
    next: Next,
    /// The record being gathered.
    record: Vec<u8>,
    /// The last bytes of the entry's data so far, which may be its
    /// descriptor, and how many bytes came after its header.
    held: Vec<u8>,
    data: u64,
    /// The part of its first byte, and the offset there.
    data_start: (u64, u64),
    /// The part, from 0, and the offset in it of each local header.
    places: Vec<(u32, u32)>,
    /// The first local header, which comes after the mark.
    first: Vec<u8>,
    entries: usize,
    directory: Directory,
    zip64: bool,
    /// Stop writing: the ZIP writer completes its archive when it is
    /// dropped, also after a failure.
    failed: bool,
}

impl<'s, 'a> ZipParts<'s, 'a> {
    pub(super) fn new(
        parts: PartsWriter<'s, 'a>,
        size: u64,
        split: bool,
        allow_zip64: bool,
        without_date: Vec<bool>,
    ) -> Self {
        Self {
            parts,
            size,
            split,
            allow_zip64,
            without_date,
            next: Next::Record,
            record: Vec::new(),
            held: Vec::with_capacity(2 * LONGEST_DESCRIPTOR),
            data: 0,
            data_start: (0, 0),
            places: Vec::new(),
            first: Vec::new(),
            entries: 0,
            directory: Directory::default(),
            zip64: false,
            failed: false,
        }
    }

    fn take(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            match self.next {
                Next::End => return Ok(()),
                Next::Data => return self.take_data(bytes),
                Next::Record => {
                    let wanted = self.record_length() - self.record.len();
                    let (now, rest) = bytes.split_at(wanted.min(bytes.len()));
                    self.record.extend_from_slice(now);
                    bytes = rest;
                    if self.record.len() == self.record_length() {
                        self.end_record()?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The length of the record being gathered, as far as it is known.
    fn record_length(&self) -> usize {
        let record = &self.record;
        let field = |at| usize::from(u16_at(record, at));
        match record.get(..4) {
            None => 4,
            Some(signature) if signature == LOCAL => match record.len() {
                ..30 => 30,
                _ => 30 + field(26) + field(28),
            },
            Some(signature) if signature == CENTRAL => match record.len() {
                ..46 => 46,
                _ => 46 + field(28) + field(30) + field(32),
            },
            Some(_) => 4,
        }
    }

    fn end_record(&mut self) -> io::Result<()> {
        let mut record = std::mem::take(&mut self.record);
        if record.starts_with(LOCAL) {
            self.local(&mut record)?;
        } else if record.starts_with(CENTRAL) {
            self.central(&mut record)?;
        } else {
            self.next = Next::End;
        }
        record.clear();
        self.record = record;
        Ok(())
    }

    fn local(&mut self, record: &mut [u8]) -> io::Result<()> {
        if self.split && self.entries == 0 {
            self.parts.write_all(SPANNED)?;
        }
        let wide = u32_at(record, 18) == WIDE || u32_at(record, 22) == WIDE;
        self.zip64 |= wide;
        if wide && u16_at(record, 4) < 45 {
            record[4..6].copy_from_slice(&45_u16.to_le_bytes());
        }
        if self.is_without_date(self.entries)? {
            record[10..14].fill(0);
        }
        let described = u16_at(record, 6) & DESCRIBED != 0;
        if self.split && self.entries == 0 {
            self.first = record.to_vec();
        }
        // `zip -s 0` loses the data of an entry that all comes after the
        // part with its header, as it does after a multiple of its buffer.
        let (part, offset) = self.write_record_before(record, u64::from(described))?;
        if self.split {
            self.check_count(part)?;
            self.places.push((
                u32::try_from(part).map_err(io::Error::other)?,
                // A part has less than 4 GiB.
                u32::try_from(offset).map_err(io::Error::other)?,
            ));
        }
        self.entries += 1;
        self.data = 0;
        self.data_start = self.parts.place();
        if described {
            self.next = Next::Data;
        } else if u32_at(record, 18) != 0 {
            return Err(io::Error::other("a new ZIP entry has no data descriptor"));
        }
        Ok(())
    }

    /// Refuse part number `part`, from 0, where the records cannot hold it.
    fn check_count(&self, part: u64) -> io::Result<()> {
        let mode = if self.allow_zip64 {
            ZipSizeMode::AllowZip64
        } else {
            ZipSizeMode::Classic
        };
        let most = most_split_zip_volumes(mode);
        if part < most {
            return Ok(());
        }
        Err(io::Error::other(ArchiveError::LimitExceeded(format!(
            "a split ZIP of this kind has at most {} parts; choose a larger part size",
            group_digits(most)
        ))))
    }

    /// Write data of an entry, over the ends of the parts.
    fn write_data(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        if !self.split {
            return self.parts.write_all(bytes);
        }
        while !bytes.is_empty() {
            let (part, length) = self.parts.place();
            let from = if self.data_start.0 == part {
                self.data_start.1
            } else {
                0
            };
            let early = u64::from((self.size - from).is_multiple_of(INFO_ZIP_BUFFER));
            let room = (self.size - early).saturating_sub(length);
            if room == 0 {
                self.check_count(part + 1)?;
                self.parts.start_part()?;
                continue;
            }
            let count = usize::try_from(room).map_or(bytes.len(), |room| room.min(bytes.len()));
            let (now, rest) = bytes.split_at(count);
            self.parts.write_all(now)?;
            bytes = rest;
        }
        Ok(())
    }

    fn is_without_date(&self, entry: usize) -> io::Result<bool> {
        self.without_date
            .get(entry)
            .copied()
            .ok_or_else(|| io::Error::other("the new ZIP has more entries than its plan"))
    }

    /// Pass on data, except for the last bytes, which can be the descriptor.
    fn take_data(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.data += bytes.len() as u64;
        if bytes.len() >= LONGEST_DESCRIPTOR {
            let (data, last) = bytes.split_at(bytes.len() - LONGEST_DESCRIPTOR);
            let held = std::mem::take(&mut self.held);
            self.write_data(&held)?;
            self.write_data(data)?;
            self.held = held;
            self.held.clear();
            self.held.extend_from_slice(last);
        } else {
            self.held.extend_from_slice(bytes);
            let data = self.held.len().saturating_sub(LONGEST_DESCRIPTOR);
            let mut held = std::mem::take(&mut self.held);
            self.write_data(&held[..data])?;
            held.drain(..data);
            self.held = held;
        }
        Ok(())
    }

    /// The length of the descriptor that ends the entry. It counts the bytes
    /// before it.
    fn descriptor_length(&self) -> Option<usize> {
        [16, LONGEST_DESCRIPTOR].into_iter().find(|&length| {
            let Some(start) = self.held.len().checked_sub(length) else {
                return false;
            };
            let descriptor = &self.held[start..];
            let compressed = if length == 16 {
                u64::from(u32_at(descriptor, 8))
            } else {
                u64_at(descriptor, 8)
            };
            descriptor.starts_with(DESCRIPTOR) && compressed == self.data - length as u64
        })
    }

    /// The entry is complete.
    fn end_data(&mut self) -> io::Result<()> {
        let length = self
            .descriptor_length()
            .ok_or_else(|| io::Error::other("a new ZIP entry ends without its descriptor"))?;
        let held = std::mem::take(&mut self.held);
        let (data, descriptor) = held.split_at(held.len() - length);
        self.write_data(data)?;
        self.write_record(descriptor)?;
        self.held = held;
        self.held.clear();
        self.next = Next::Record;
        Ok(())
    }

    /// Write one record, whole in one part of a split ZIP. Returns the part
    /// and the offset in it.
    fn write_record(&mut self, record: &[u8]) -> io::Result<(u64, u64)> {
        self.write_record_before(record, 0)
    }

    /// [`Self::write_record`], with room for `more` bytes after it.
    fn write_record_before(&mut self, record: &[u8], more: u64) -> io::Result<(u64, u64)> {
        let length = record.len() as u64 + more;
        if self.split && self.parts.room() < length {
            if length > self.size {
                return Err(io::Error::other("a ZIP record is larger than a part"));
            }
            self.parts.start_part()?;
        }
        let place = self.parts.place();
        self.parts.write_all(record)?;
        Ok(place)
    }

    fn central(&mut self, record: &mut Vec<u8>) -> io::Result<()> {
        let index = usize::try_from(self.directory.count).map_err(io::Error::other)?;
        if self.is_without_date(index)? {
            record[12..16].fill(0);
        }
        if self.split {
            let &(part, offset) = self
                .places
                .get(index)
                .ok_or_else(|| io::Error::other("the new ZIP lists more entries than it has"))?;
            place_central(record, part, offset)?;
        }
        let wide = [20, 24, 42].iter().any(|&at| u32_at(record, at) == WIDE)
            || u16_at(record, 34) == u16::MAX;
        self.zip64 |= wide;
        if wide && u16_at(record, 6) < 45 {
            record[6..8].copy_from_slice(&45_u16.to_le_bytes());
        }
        let offset = self.position()?;
        let place = self.write_record(record)?;
        let directory = &mut self.directory;
        if directory.start.is_none() {
            directory.start = Some((place, offset));
        }
        if directory.part != place.0 {
            directory.part = place.0;
            directory.count_in_part = 0;
            directory.size_in_part = 0;
        }
        let length = record.len() as u64;
        directory.count += 1;
        directory.count_in_part += 1;
        directory.size += length;
        directory.size_in_part += length;
        directory.tail.copy_from_slice(&record[record.len() - 20..]);
        Ok(())
    }

    /// The bytes in all parts so far.
    fn position(&mut self) -> io::Result<u64> {
        self.parts.stream_position()
    }

    /// Write the end records of `count` entries and complete the parts.
    /// Returns them, and whether the archive uses ZIP64.
    pub(super) fn finish(
        mut self,
        count: u64,
        cancel: &CancellationToken,
    ) -> Result<(Vec<StagedPart>, bool), ArchiveError> {
        if self.failed || self.next != Next::End || self.directory.count != count {
            return Err(ArchiveError::InvalidArchive(
                "written ZIP entry count differs from the plan".into(),
            ));
        }
        let lookalike = self.allow_zip64
            && self.directory.size_in_part >= 20
            && self.directory.tail.starts_with(b"PK\x06\x07");
        if self.split {
            let mut footer = self.split_footer(lookalike);
            if self.parts.room() < footer.len() as u64 {
                self.parts.start_part()?;
                footer = self.split_footer(false);
            }
            self.check_count(self.parts.place().0)?;
            if footer.len() > 22 {
                if !self.allow_zip64 {
                    return Err(needs_zip64().into());
                }
                self.zip64 = true;
            }
            self.parts.write_all(&footer)?;
            if self.parts.place().0 == 0 {
                self.drop_mark()?;
            }
        } else {
            let end = self.position()?;
            let offset = self.directory.start.map_or(end, |(_, offset)| offset);
            let footer = archive_footer(offset, self.directory.size, count, &[], lookalike)?;
            let wide = footer.len() > 22;
            if !self.allow_zip64 && (wide || end + footer.len() as u64 > MAX_CLASSIC_FILE_BYTES) {
                return Err(needs_zip64().into());
            }
            self.zip64 |= wide;
            self.parts.write_all(&footer)?;
        }
        Ok((self.parts.finish(cancel)?, self.zip64))
    }

    /// One part held everything, so the archive is an ordinary ZIP. The mark
    /// goes: the first header moves over it, and an extra field without
    /// data fills its last four bytes.
    fn drop_mark(&mut self) -> io::Result<()> {
        let (Some((_, directory)), false) = (self.directory.start, self.first.is_empty()) else {
            return Ok(());
        };
        let mut header = std::mem::take(&mut self.first);
        let extra = 30 + usize::from(u16_at(&header, 26));
        let length = u16_at(&header, 28)
            .checked_add(4)
            .ok_or_else(|| io::Error::other("the first ZIP header has no room for a field"))?;
        header[28..30].copy_from_slice(&length.to_le_bytes());
        header.splice(
            extra..extra,
            PADDING_FIELD.to_le_bytes().into_iter().chain([0, 0]),
        );
        self.parts.seek(SeekFrom::Start(0))?;
        self.parts.write_all(&header)?;
        // The first record of the directory is that of the first entry.
        self.parts.seek(SeekFrom::Start(directory + 42))?;
        self.parts.write_all(&[0; 4])
    }

    /// The end records of a split ZIP, which all go to its last part.
    fn split_footer(&self, lookalike: bool) -> Vec<u8> {
        let directory = &self.directory;
        let (this, _) = self.parts.place();
        let ((part, offset), _) = directory.start.unwrap_or((self.parts.place(), 0));
        let here = if directory.part == this {
            directory.count_in_part
        } else {
            0
        };
        let short = |value: u64| u16::try_from(value).unwrap_or(u16::MAX).to_le_bytes();
        let long = |value: u64| u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes();
        let mut end = [0_u8; 22];
        end[..4].copy_from_slice(b"PK\x05\x06");
        end[4..6].copy_from_slice(&short(this));
        end[6..8].copy_from_slice(&short(part));
        end[8..10].copy_from_slice(&short(here));
        end[10..12].copy_from_slice(&short(directory.count));
        end[12..16].copy_from_slice(&long(directory.size));
        end[16..20].copy_from_slice(&long(offset));
        let wide = lookalike
            || this >= u64::from(u16::MAX)
            || directory.count >= u64::from(u16::MAX)
            || directory.size >= u64::from(u32::MAX);
        if !wide {
            return end.to_vec();
        }
        let mut footer = vec![0_u8; 76];
        footer[..4].copy_from_slice(b"PK\x06\x06");
        footer[4..12].copy_from_slice(&44_u64.to_le_bytes());
        footer[12..14].copy_from_slice(&0x032d_u16.to_le_bytes());
        footer[14..16].copy_from_slice(&45_u16.to_le_bytes());
        footer[16..20].copy_from_slice(&long(this));
        footer[20..24].copy_from_slice(&long(part));
        footer[24..32].copy_from_slice(&here.to_le_bytes());
        footer[32..40].copy_from_slice(&directory.count.to_le_bytes());
        footer[40..48].copy_from_slice(&directory.size.to_le_bytes());
        footer[48..56].copy_from_slice(&offset.to_le_bytes());
        footer[56..60].copy_from_slice(b"PK\x06\x07");
        footer[60..64].copy_from_slice(&long(this));
        footer[64..72].copy_from_slice(&self.parts.place().1.to_le_bytes());
        footer[72..76].copy_from_slice(&long(this + 1));
        footer.extend_from_slice(&end);
        footer
    }
}

impl Write for ZipParts<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.failed {
            let taken = self.take(bytes);
            self.failed = taken.is_err();
            taken?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.failed || self.next != Next::Data {
            return Ok(());
        }
        let ended = self.end_data();
        self.failed = ended.is_err();
        ended
    }
}

fn needs_zip64() -> io::Error {
    io::Error::other(ArchiveError::LimitExceeded(
        "archive would require ZIP64".into(),
    ))
}

/// Give the central `record` the place of its local header: a part, from
/// 0, and the offset there, which always fits its field. Its ZIP64 field
/// keeps the sizes that the record has there, loses the offset, and gets
/// the number of a part that needs more than two bytes.
fn place_central(record: &mut Vec<u8>, part: u32, offset: u32) -> io::Result<()> {
    let name = usize::from(u16_at(record, 28));
    let extra = usize::from(u16_at(record, 30));
    let sizes = [24, 20]
        .iter()
        .filter(|&&at| u32_at(record, at) == WIDE)
        .count();
    let mut zip64 = Vec::with_capacity(20);
    let mut kept = Vec::with_capacity(extra + 8);
    let fields = &record[46 + name..46 + name + extra];
    let mut at = 0;
    while at + 4 <= fields.len() {
        let end = at + 4 + usize::from(u16_at(fields, at + 2));
        let field = fields
            .get(at..end)
            .ok_or_else(|| io::Error::other("a new ZIP record has a cut extra field"))?;
        if u16_at(field, 0) == 1 {
            let sizes = field
                .get(4..4 + 8 * sizes)
                .ok_or_else(|| io::Error::other("a new ZIP record lacks its ZIP64 sizes"))?;
            zip64.extend_from_slice(sizes);
        } else {
            kept.extend_from_slice(field);
        }
        at = end;
    }
    record[42..46].copy_from_slice(&offset.to_le_bytes());
    match u16::try_from(part) {
        Ok(part) if part != u16::MAX => record[34..36].copy_from_slice(&part.to_le_bytes()),
        _ => {
            record[34..36].copy_from_slice(&u16::MAX.to_le_bytes());
            zip64.extend_from_slice(&part.to_le_bytes());
        }
    }
    let mut fields = Vec::with_capacity(kept.len() + 4 + zip64.len());
    if !zip64.is_empty() {
        fields.extend_from_slice(&1_u16.to_le_bytes());
        fields.extend_from_slice(&(zip64.len() as u16).to_le_bytes());
        fields.extend_from_slice(&zip64);
    }
    fields.extend_from_slice(&kept);
    let length = u16::try_from(fields.len()).map_err(io::Error::other)?;
    record[30..32].copy_from_slice(&length.to_le_bytes());
    record.splice(46 + name..46 + name + extra, fields);
    Ok(())
}

/// The most bytes the ZIP can have, whatever its files hold.
fn largest_size(entries: &[(&str, &StagedInput)]) -> u64 {
    entries.iter().fold(1024, |total, (name, input)| {
        // Deflate adds five bytes for each 16 KiB that it cannot shrink.
        let data = input
            .link
            .as_ref()
            .map_or(input.size, |link| link.len() as u64);
        total
            .saturating_add(data)
            .saturating_add(data / 1024)
            .saturating_add(256 + 2 * name.len() as u64)
    })
}

/// Create the ZIP in parts at `place`. A split ZIP that has one part
/// whatever its files hold is an ordinary ZIP; its document is returned
/// too. Any other set is opened by the caller.
#[allow(clippy::too_many_arguments)] // ZIP configuration, as for one file.
pub(in crate::archive) fn create_zip_parts(
    inputs: &NewArchiveInputs,
    place: &PartsTarget,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<(CreateReport, Option<ArchiveSnapshot>, u64), ArchiveError> {
    cancel.check()?;
    remaining_time(started, limits)?;
    let entries: Vec<_> = inputs.staged().collect();
    let split = options
        .volumes
        .is_some_and(|volumes| volumes.kind == VolumeKind::Native);
    if split && largest_size(&entries) <= place.size {
        let (mut created, reads) = create_zip_at(
            inputs,
            &place.target,
            options,
            encryption,
            limits,
            started,
            cancel,
            progress,
        )?;
        created.report.volumes = vec![place.target.path.clone()];
        return Ok((created.report, Some(created.snapshot), reads));
    }
    if options.compression == CreateCompression::Stored {
        check_room(&place.target, inputs.preview().summary().bytes)?;
    }
    let staging = StagingZip::new(&place.target)?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: entries.len() as u64,
        bytes_done: 0,
        bytes_total: inputs.preview().summary().bytes,
    };
    progress(sample);
    let auto_zip64 = options.size_mode == ZipSizeMode::AllowZip64;
    let without_date = entries
        .iter()
        .map(|(_, input)| !input.zip_time().has_dos_date())
        .collect();
    let mut writer = ZipWriter::new_stream(ZipParts::new(
        PartsWriter::new(&staging, &place.set, place.size),
        place.size,
        split,
        auto_zip64,
        without_date,
    ));
    if auto_zip64 {
        writer = writer.set_auto_large_file();
    }
    let checksums = parallel::Ordered {
        writer: &mut writer,
        // A flush tells the parts that an entry ended.
        flush_entries: true,
        started,
        limits,
        cancel,
        sample,
        progress,
    }
    .write(&entries, options, encryption)?;
    cancel.check()?;
    remaining_time(started, limits)?;
    let (parts, zip64) = writer
        .finish()
        .map_err(zip_error)?
        .into_inner()
        .finish(entries.len() as u64, cancel)?;

    sample.phase = CreatePhase::Verifying;
    progress(sample);
    let mut verifier_limits = limits.clone();
    let source = staged_source(&staging, place, &parts, split, &mut verifier_limits, cancel)?;
    let opened = read_staged_parts(&staging, &source, &parts, &verifier_limits, started, cancel)?;
    opened
        .source
        .set_password(encryption.map(|encryption| SessionPassword {
            password: encryption.password.share(),
            checked: true,
        }));
    verifier_limits.operation_timeout = remaining_time(started, limits)?;
    verifier_limits.max_read_bytes =
        verification_remaining(verifier_limits.max_read_bytes, opened.source.opened_read)?;
    let metadata_reads = limits.max_read_bytes - verifier_limits.max_read_bytes;
    let verification_reads = verify_contents(
        &opened,
        &entries,
        &checksums,
        // The reader numbers a split ZIP as one disk, and an offset past
        // 4 GiB there is not one of the archive.
        !split,
        &verifier_limits,
        cancel,
        &mut |entries_done, bytes_done| {
            sample.entries_done = entries_done;
            sample.bytes_done = bytes_done;
            progress(sample);
        },
    )?;
    source.check_unchanged().map_err(staged_error)?;
    drop(opened);
    drop(source);

    sample.phase = CreatePhase::Publishing;
    progress(sample);
    remaining_time(started, limits)?;
    let bytes_written = parts.iter().map(|part| part.length).sum();
    let published = publish(place, staging, &parts, cancel)?;
    let folders = entries.iter().filter(|(_, entry)| entry.directory).count();
    let links = entries
        .iter()
        .filter(|(_, entry)| entry.link.is_some())
        .count();
    let opens = if split {
        published.paths.last()
    } else {
        published.paths.first()
    };
    Ok((
        CreateReport {
            destination: opens
                .unwrap_or(&place.target.path)
                .to_string_lossy()
                .into_owned(),
            format: if zip64 { "zip64" } else { "zip" }.into(),
            files: entries.len() - folders - links,
            links,
            folders,
            skipped: inputs.preview().summary().skipped,
            bytes_written,
            post_commit_warnings: published.warnings,
            volumes: published.paths,
            recovery_volumes: Vec::new(),
            self_extracting: None,
        },
        None,
        metadata_reads + verification_reads,
    ))
}

/// The staged parts as the one ZIP they are, read where they are. What
/// finding a split ZIP's directory reads is taken from `limits`.
fn staged_source(
    staging: &StagingZip<'_>,
    place: &PartsTarget,
    parts: &[StagedPart],
    split: bool,
    limits: &mut StreamLimits,
    cancel: &CancellationToken,
) -> Result<Arc<dyn ReadSource>, ArchiveError> {
    if !split {
        return joined(staging, parts, &place.set, cancel);
    }
    let last = parts
        .last()
        .ok_or_else(|| ArchiveError::Io("the archive has no parts".into()))?;
    let path = staging.named_path(&last.name);
    if parts.len() == 1 {
        return Ok(Arc::new(
            super::super::super::source::HostFile::open_selected(&path)?,
        ));
    }
    let budget = stage_budget(cancel);
    let (set, _charge) = split_zip::open_set(
        &path,
        None,
        &ArchiveLimits::user_started(),
        &budget,
        &super::super::super::OpenProgressSink::default(),
    )?
    .ok_or(ArchiveError::DestinationChanged)?;
    if set.joined_parts() != parts.len() {
        return Err(ArchiveError::DestinationChanged);
    }
    limits.max_read_bytes =
        verification_remaining(limits.max_read_bytes, budget.usage().read_bytes)?;
    Ok(Arc::new(set))
}

fn read_staged_parts(
    staging: &StagingZip<'_>,
    source: &Arc<dyn ReadSource>,
    parts: &[StagedPart],
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
) -> Result<OpenedZip, ArchiveError> {
    let first = &parts[0];
    let file = staging.open_named(&first.name)?;
    let read_limits = ArchiveLimits {
        max_entries: limits.max_entries,
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: remaining_time(started, limits)?,
        ..ArchiveLimits::user_started()
    };
    super::super::read_zip_set(
        staging.named_path(&first.name),
        file,
        source,
        &FilenamePolicy::default(),
        &read_limits,
        cancel,
    )
    .map_err(staged_error)
}
