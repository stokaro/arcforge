//! Split ZIP sets (#491): `name.z01`, `name.z02` … and `name.zip` last, as
//! Info-ZIP's `zip -s` and zip4j write them, and PKZIP and WinZip did
//! before them. Each file is a disk of one archive (APPNOTE 8.5): a central
//! record names the disk its local header is on and the offset in that
//! disk, and the end records name the last disk and the disk and offset
//! where the central directory starts, which may run on into later disks.
//!
//! The set is read where it is, never copied. [`SplitZipSet`] reads it as
//! the one disk that would hold the same archive: every disk's bytes in
//! order up to the central directory, without the spanning signature that
//! starts the first disk, so each (disk, offset) pair is one checked `u64`
//! address; after them, a central directory rewritten with those
//! addresses, and end records of one disk. A rewritten directory of more
//! than a few MiB is written to a private file in the process session, as
//! a private copy is, so its size is not bound by the open's memory. The
//! ZIP provider reads that as it reads one file, and each read of an entry
//! goes to the files that hold it.
//!
//! The parts are found as a numbered split's are, through the sidecar
//! resolver, beside the selected file or as the user chose them, and are
//! checked before any entry's data is read: the last part's end records
//! give the disk count, every local header must be where the directory
//! places it, and every entry must end before the next one starts. A part
//! that is missing is named for Choose File… or `--sidecar`; one that is
//! out of order, a copy of another, of another set or cut short is named
//! with its problem, and a file the user chose for it is refused, so
//! another can be chosen.
//!
//! A read goes to the handle held for its part, without a check of its
//! own. A part's identity and stamp are checked when a handle closed for
//! the pool's limit is opened again, and wherever the ZIP provider checks
//! the file of a single ZIP (`check_unchanged` of the set at its
//! `check_source_identity` points): before and after an open, a preview,
//! a test or an extraction reads entries, and around each entry it
//! streams. A part rewritten in place between two checks is read as it is
//! then; as for a single ZIP, the entry's CRC or the check that ends the
//! operation fails it. The set is read only: ArcForge does not write split
//! ZIP archives.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::super::{
    ArchiveError, ArchiveLimits, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::layout::{SPANNING_SIGNATURE, ZIP_TAIL, end_record};
use super::{
    InPlaceSet, MetadataCharge, PartFile, Parts, ReadSource, Reservation, SidecarKind,
    SidecarPolicy, SidecarReference, SidecarResolver, SourceIdentity, SourceLayer, Spool,
    SpoolWriter, TraversalBudget,
};

const LOCAL: &[u8; 4] = b"PK\x03\x04";
const CENTRAL: &[u8; 4] = b"PK\x01\x02";
const ZIP64_END: &[u8; 4] = b"PK\x06\x06";
const ZIP64_LOCATOR: &[u8; 4] = b"PK\x06\x07";
const END: &[u8; 4] = b"PK\x05\x06";
/// The most a ZIP64 end record's extensible data may hold, as the ZIP
/// provider allows.
const MAX_ZIP64_EXTENSION: u64 = 64 * 1024;
/// The parts Info lists by name; a longer set lists these and the last.
const PARTS_LISTED: usize = 12;
/// The largest rewritten directory, with its end records, kept in memory.
/// A larger one is written to a private file, as a private copy is, so a
/// directory of any size opens within the open's memory budget, as the
/// directory of a ZIP of one file does.
const TAIL_IN_MEMORY: u64 = 4 << 20;
/// What a directory written to a private file gathers in memory before
/// each write.
const TAIL_CHUNK: usize = 1 << 20;
/// The longest central record: its fixed fields, and a name, an extra
/// field and a comment of 64 KiB each.
const MAX_RECORD: u64 = 46 + 3 * 0xFFFF;

#[cfg(test)]
thread_local! {
    /// A lower threshold for the sets opened on this thread, in tests.
    static TEST_TAIL_IN_MEMORY: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

/// Write the rewritten directories of the sets this thread opens to a
/// private file once they may be larger than `bytes`.
#[cfg(test)]
pub(in crate::archive) fn tail_in_memory_for_tests(bytes: Option<u64>) {
    TEST_TAIL_IN_MEMORY.with(|cell| cell.set(bytes));
}

fn tail_in_memory() -> u64 {
    #[cfg(test)]
    if let Some(bytes) = TEST_TAIL_IN_MEMORY.with(std::cell::Cell::get) {
        return bytes;
    }
    TAIL_IN_MEMORY
}

/// The rewritten central directory and end records that follow the
/// entries' bytes: in memory, or in a private file when large.
#[derive(Debug)]
enum Tail {
    Memory(Vec<u8>),
    Spooled(Box<Spool>),
}

impl Tail {
    fn len(&self) -> u64 {
        match self {
            Self::Memory(bytes) => bytes.len() as u64,
            Self::Spooled(spool) => spool.len(),
        }
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        match self {
            Self::Memory(bytes) => {
                let Some(within) = usize::try_from(offset)
                    .ok()
                    .filter(|&within| within < bytes.len())
                else {
                    return Ok(0);
                };
                let count = buffer.len().min(bytes.len() - within);
                buffer[..count].copy_from_slice(&bytes[within..within + count]);
                Ok(count)
            }
            Self::Spooled(spool) => spool.read_at(offset, buffer),
        }
    }

    /// Fill `buffer` from `offset`.
    fn read_exact(&self, offset: u64, buffer: &mut [u8]) -> Result<(), ArchiveError> {
        let mut filled = 0;
        while filled < buffer.len() {
            let count = self.read_at(offset + filled as u64, &mut buffer[filled..])?;
            if count == 0 {
                return Err(ArchiveError::SourceChanged);
            }
            filled += count;
        }
        Ok(())
    }

    /// A private file must still be the one written.
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        match self {
            Self::Memory(_) => Ok(()),
            Self::Spooled(spool) => spool.check_unchanged(),
        }
    }
}

/// Writes a [`Tail`]: into memory when it is known to be small, and
/// otherwise into a private file a chunk at a time, charged to the open's
/// temporary disk and kept off a volume short of its free-space reserve.
struct TailWriter {
    buffer: Vec<u8>,
    spool: Option<SpoolWriter>,
    /// What was written to the private file.
    flushed: u64,
    _memory: Reservation,
}

impl TailWriter {
    /// A writer for a tail of at most `bound` bytes; `name` names the
    /// private file after the set.
    fn new(bound: u64, name: &str, budget: &TraversalBudget) -> Result<Self, ArchiveError> {
        let too_large = || ArchiveError::LimitExceeded("split ZIP central directory".into());
        if bound <= tail_in_memory() {
            // The buffer, and a record and its fields as they are read.
            let memory = budget.reserve_memory(bound + 2 * MAX_RECORD)?;
            let mut buffer = Vec::new();
            buffer
                .try_reserve_exact(usize::try_from(bound).map_err(|_| too_large())?)
                .map_err(|_| too_large())?;
            return Ok(Self {
                buffer,
                spool: None,
                flushed: 0,
                _memory: memory,
            });
        }
        let memory = budget.reserve_memory(TAIL_CHUNK as u64 + 3 * MAX_RECORD)?;
        let spool = SpoolWriter::create(budget, &format!("{name} directory"), None, bound)?;
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(TAIL_CHUNK + MAX_RECORD as usize)
            .map_err(|_| too_large())?;
        Ok(Self {
            buffer,
            spool: Some(spool),
            flushed: 0,
            _memory: memory,
        })
    }

    /// The bytes written so far.
    fn len(&self) -> u64 {
        self.flushed + self.buffer.len() as u64
    }

    fn push(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() >= TAIL_CHUNK {
            self.flush()?;
        }
        Ok(())
    }

    /// Write what the buffer gathered to the private file, if there is one.
    fn flush(&mut self) -> Result<(), ArchiveError> {
        if let Some(spool) = self.spool.as_mut() {
            std::io::Write::write_all(spool, &self.buffer)?;
            self.flushed += self.buffer.len() as u64;
            self.buffer.clear();
        }
        Ok(())
    }

    fn finish(mut self, identity: SourceIdentity) -> Result<Tail, ArchiveError> {
        self.flush()?;
        match self.spool.take() {
            None => Ok(Tail::Memory(std::mem::take(&mut self.buffer))),
            Some(spool) => Ok(Tail::Spooled(Box::new(spool.finish(identity, None)?))),
        }
    }
}

/// What a split ZIP file's name says: the set's name, and which file of
/// the set it is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct SetName {
    /// The name before the extension, as raw bytes.
    stem: Vec<u8>,
    /// Whether the extension is all in capitals, as in `NAME.Z01`.
    capitals: bool,
    /// The extension of the last file, as it was typed when it is the one
    /// that was named: `name.Zip` keeps its name.
    last: Vec<u8>,
    /// The disk the file is, from 0, or `None` for `name.zip`, the last.
    disk: Option<u32>,
}

impl SetName {
    /// `name.z03` is disk 2 of the set `name`, and `name.zip` its last
    /// disk. The number has two digits or more and is at least 1; the
    /// extension may be in either case.
    pub fn parse(path: &Path) -> Option<Self> {
        let name = path.file_name()?.as_encoded_bytes();
        let dot = name.iter().rposition(|&byte| byte == b'.')?;
        let (stem, extension) = (&name[..dot], &name[dot + 1..]);
        if stem.is_empty() {
            return None;
        }
        let capitals = !extension.iter().any(u8::is_ascii_lowercase);
        let disk = if extension.eq_ignore_ascii_case(b"zip") {
            None
        } else {
            let digits = extension
                .strip_prefix(b"z")
                .or_else(|| extension.strip_prefix(b"Z"))?;
            if digits.len() < 2 || !digits.iter().all(u8::is_ascii_digit) {
                return None;
            }
            let number: u32 = std::str::from_utf8(digits).ok()?.parse().ok()?;
            Some(number.checked_sub(1)?)
        };
        let last: &[u8] = match disk {
            None => extension,
            Some(_) if capitals => b"ZIP",
            Some(_) => b"zip",
        };
        Some(Self {
            stem: stem.to_vec(),
            capitals,
            last: last.to_vec(),
            disk,
        })
    }

    /// The set's name, before the extension, as raw bytes.
    pub fn stem(&self) -> &[u8] {
        &self.stem
    }

    /// The number of the part from 1, or `None` for `name.zip`, the last.
    pub fn number(&self) -> Option<u64> {
        self.disk.map(|disk| u64::from(disk) + 1)
    }

    /// Whether the file is named as a part before the last, `name.zNN`.
    pub fn numbered(&self) -> bool {
        self.disk.is_some()
    }

    /// The file name of disk `disk`, which is not the last: `name.z01` for
    /// disk 0, and `name.z100` after `name.z99`.
    fn part(&self, disk: u32) -> OsString {
        self.part_number(u64::from(disk) + 1)
    }

    /// The file name of part `number`, from 1, which is not the last.
    pub fn part_number(&self, number: u64) -> OsString {
        let letter = if self.capitals { 'Z' } else { 'z' };
        self.with_extension(format!("{letter}{number:02}").as_bytes())
    }

    /// The file name of the last disk, `name.zip`.
    pub fn last(&self) -> OsString {
        self.with_extension(&self.last)
    }

    fn with_extension(&self, extension: &[u8]) -> OsString {
        let mut name = self.stem.clone();
        name.push(b'.');
        name.extend_from_slice(extension);
        super::split::os_string_from_bytes(name)
    }
}

/// `wanted`, or the name in `names` that is `wanted` in other capitals: a
/// set copied from a system that ignores case may name its last file
/// `NOTES.ZIP` beside `Notes.z01`, and the name is then found on a system
/// that does not ignore case too.
fn as_listed(wanted: OsString, names: &[OsString]) -> OsString {
    if names.contains(&wanted) {
        return wanted;
    }
    let bytes = wanted.as_encoded_bytes();
    names
        .iter()
        .find(|name| name.as_encoded_bytes().eq_ignore_ascii_case(bytes))
        .cloned()
        .unwrap_or(wanted)
}

/// Where each disk's bytes are when the set is read as one disk.
#[derive(Clone, Debug, Eq, PartialEq)]
struct DiskMap {
    /// The bytes of the spanning signature that starts disk 0, which are
    /// not part of the archive.
    skip: u64,
    lengths: Vec<u64>,
    /// The address of each disk's first byte of the archive.
    starts: Vec<u64>,
    /// The address after the last disk's last byte.
    end: u64,
}

impl DiskMap {
    /// The map of disks of `lengths` bytes, the first of which starts with
    /// `skip` bytes that are not the archive's. Refused when the disks
    /// together pass 2^64 bytes.
    fn new(skip: u64, lengths: Vec<u64>) -> Result<Self, ArchiveError> {
        let mut starts = Vec::new();
        starts
            .try_reserve_exact(lengths.len())
            .map_err(|_| ArchiveError::LimitExceeded("split ZIP volume count".into()))?;
        let mut end = 0_u64;
        for (disk, &length) in lengths.iter().enumerate() {
            starts.push(end);
            let first = if disk == 0 { skip } else { 0 };
            let bytes = length.checked_sub(first).ok_or_else(|| {
                ArchiveError::InvalidArchive(
                    "the first volume is shorter than its spanning signature".into(),
                )
            })?;
            end = end.checked_add(bytes).ok_or_else(|| {
                ArchiveError::LimitExceeded("split ZIP volumes past 2^64 bytes".into())
            })?;
        }
        Ok(Self {
            skip,
            lengths,
            starts,
            end,
        })
    }

    /// The address of byte `offset` of disk `disk`, or of its end; `None`
    /// when the disk does not have that byte, or is not in the set.
    fn address(&self, disk: u32, offset: u64) -> Option<u64> {
        let index = usize::try_from(disk).ok()?;
        let length = *self.lengths.get(index)?;
        let first = if index == 0 { self.skip } else { 0 };
        if offset < first || offset > length {
            return None;
        }
        self.starts[index].checked_add(offset - first)
    }

    /// The disk that holds address `at`, and the offset in it: the last
    /// disk that starts at or before it, so an empty disk holds nothing.
    fn locate(&self, at: u64) -> Option<(usize, u64)> {
        if at >= self.end {
            return None;
        }
        let index = self
            .starts
            .partition_point(|&start| start <= at)
            .checked_sub(1)?;
        let first = if index == 0 { self.skip } else { 0 };
        Some((index, at - self.starts[index] + first))
    }
}

/// The set's files in disk order, read through the map.
#[derive(Debug)]
struct Disks {
    files: Vec<Arc<PartFile>>,
    map: DiskMap,
}

impl Disks {
    /// Read up to `buffer.len()` bytes at address `at`, from one file. A
    /// file shorter than when it was opened fails with `SourceChanged`.
    fn read(&self, at: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let Some((disk, offset)) = self.map.locate(at) else {
            return Ok(0);
        };
        let available = self.map.lengths[disk] - offset;
        let take = usize::try_from(available).map_or(buffer.len(), |left| left.min(buffer.len()));
        let mut filled = 0;
        while filled < take {
            let count =
                self.files[disk].read_at(offset + filled as u64, &mut buffer[filled..take])?;
            if count == 0 {
                return Err(ArchiveError::SourceChanged);
            }
            filled += count;
        }
        Ok(filled)
    }

    /// Fill `buffer` from address `at`, charging what is read to `budget`.
    fn read_exact(
        &self,
        at: u64,
        buffer: &mut [u8],
        budget: &TraversalBudget,
    ) -> Result<(), ArchiveError> {
        budget.check()?;
        let mut filled = 0;
        while filled < buffer.len() {
            let position = at.checked_add(filled as u64).ok_or_else(|| {
                ArchiveError::InvalidArchive("a split ZIP read passed 2^64 bytes".into())
            })?;
            let count = self.read(position, &mut buffer[filled..])?;
            if count == 0 {
                return Err(ArchiveError::InvalidArchive(
                    "a split ZIP record runs past the last volume".into(),
                ));
            }
            budget.charge_read(count as u64)?;
            filled += count;
        }
        Ok(())
    }

    /// The name of disk `disk`'s file, for messages.
    fn name(&self, disk: usize) -> String {
        self.files.get(disk).map_or_else(String::new, |file| {
            file.path()
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        })
    }

    /// `volume N (“name”)`, for messages.
    fn volume(&self, disk: usize) -> String {
        format!("volume {} (“{}”)", disk + 1, self.name(disk))
    }

    /// The error for `problem`, which one of `suspects` causes: the refusal
    /// of the first of them the user chose, so another file can be chosen,
    /// or else the problem itself.
    fn fault(&self, problem: String, suspects: std::ops::Range<usize>) -> ArchiveError {
        suspects
            .filter_map(|disk| self.files.get(disk))
            .find_map(|file| {
                file.refused_choice(&format!("does not fit this split ZIP: {problem}"))
            })
            .unwrap_or(ArchiveError::InvalidArchive(problem))
    }
}

/// The end records at the end of the last file.
#[derive(Debug)]
struct EndRecords {
    /// Where the end record starts in the last file.
    offset: u64,
    record: [u8; 22],
    comment: Vec<u8>,
    /// The ZIP64 locator before it: the disk and offset of the ZIP64 end
    /// record, and the disk count.
    locator: Option<(u32, u64, u32)>,
}

impl EndRecords {
    /// Read the end records of `last`, the set's last file; `None` when it
    /// does not end with an end record.
    fn read(last: &Arc<PartFile>, budget: &TraversalBudget) -> Result<Option<Self>, ArchiveError> {
        let length = last.len();
        let tail_length = length.min(ZIP_TAIL);
        let _memory = budget.reserve_memory(tail_length)?;
        let mut tail = vec![0; usize::try_from(tail_length).unwrap_or(0)];
        let start = length - tail_length;
        read_part(last, start, &mut tail, budget)?;
        let Some(end) = end_record(&tail) else {
            return Ok(None);
        };
        let mut record = [0; 22];
        record.copy_from_slice(&tail[end..end + 22]);
        let comment = tail[end + 22..].to_vec();
        let locator = (end >= 20 && tail[end - 20..end - 16] == *ZIP64_LOCATOR).then(|| {
            let locator = &tail[end - 20..end];
            (u32_at(locator, 4), u64_at(locator, 8), u32_at(locator, 16))
        });
        Ok(Some(Self {
            offset: start + end as u64,
            record,
            comment,
            locator,
        }))
    }

    /// How many disks the set has: one more than the last disk's number,
    /// which the ZIP64 locator gives when the end record cannot hold it.
    fn disks(&self, name: &str) -> Result<u32, ArchiveError> {
        let this = u16_at(&self.record, 4);
        let from_locator = self
            .locator
            .map(|(_, _, total)| total)
            .filter(|&total| total > 0);
        let count = if this == u16::MAX {
            from_locator.ok_or_else(|| {
                ArchiveError::InvalidArchive(format!(
                    "the end records of “{name}” do not say how many volumes the set has"
                ))
            })?
        } else {
            u32::from(this) + 1
        };
        if from_locator.is_some_and(|total| total != count) {
            return Err(ArchiveError::InvalidArchive(format!(
                "the end record of “{name}” and its ZIP64 locator disagree on how many volumes the set has"
            )));
        }
        Ok(count)
    }
}

/// The ZIP64 end record's fields that the rewritten one keeps.
#[derive(Debug)]
struct Zip64End {
    made_by: u16,
    needed: u16,
    extension: Vec<u8>,
}

/// The central directory, as the end records declare it.
#[derive(Debug)]
struct Directory {
    disk: u32,
    offset: u64,
    size: u64,
    count: u64,
    /// The address where the end records start, ZIP64 or not, which the
    /// directory must end at.
    footer: u64,
    zip64: Option<Zip64End>,
}

/// Read the directory's place from `end`, and the ZIP64 end record it
/// locates, of a set of `count` disks.
fn read_directory(
    disks: &Disks,
    end: &EndRecords,
    count: u32,
    budget: &TraversalBudget,
) -> Result<Directory, ArchiveError> {
    let last = count - 1;
    let last_name = disks.name(last as usize);
    let disagree = || {
        ArchiveError::InvalidArchive(format!(
            "the end record and the ZIP64 end record of “{last_name}” disagree"
        ))
    };
    let end_at = disks.map.address(last, end.offset).ok_or_else(|| {
        ArchiveError::InvalidArchive("the end record lies outside the set".into())
    })?;
    let record = &end.record;
    let (this16, disk16, count16) = (u16_at(record, 4), u16_at(record, 6), u16_at(record, 10));
    let (size32, offset32) = (u32_at(record, 12), u32_at(record, 16));
    let Some((record_disk, record_offset, _)) = end.locator else {
        if this16 == u16::MAX
            || disk16 == u16::MAX
            || count16 == u16::MAX
            || size32 == u32::MAX
            || offset32 == u32::MAX
        {
            return Err(ArchiveError::InvalidArchive(format!(
                "the end record of “{last_name}” has ZIP64 placeholders without a ZIP64 end record"
            )));
        }
        return Ok(Directory {
            disk: u32::from(disk16),
            offset: u64::from(offset32),
            size: u64::from(size32),
            count: u64::from(count16),
            footer: end_at,
            zip64: None,
        });
    };
    let located = disks
        .map
        .address(record_disk, record_offset)
        .filter(|&at| at < disks.map.end)
        .ok_or_else(|| {
            ArchiveError::InvalidArchive(format!(
                "the ZIP64 locator of “{last_name}” points outside the set"
            ))
        })?;
    let mut fixed = [0; 56];
    disks.read_exact(located, &mut fixed, budget)?;
    if fixed[..4] != *ZIP64_END {
        return Err(ArchiveError::InvalidArchive(format!(
            "the ZIP64 locator of “{last_name}” does not point at a ZIP64 end record"
        )));
    }
    let record_size = u64_at(&fixed, 4);
    let extension_length = record_size.checked_sub(44).ok_or_else(|| {
        ArchiveError::InvalidArchive("the ZIP64 end record is shorter than its fields".into())
    })?;
    if extension_length > MAX_ZIP64_EXTENSION {
        return Err(ArchiveError::LimitExceeded(
            "ZIP64 extensible data sector exceeds 64 KiB".into(),
        ));
    }
    let locator_at = end_at.checked_sub(20).ok_or_else(disagree)?;
    if located
        .checked_add(12)
        .and_then(|at| at.checked_add(record_size))
        != Some(locator_at)
    {
        return Err(ArchiveError::InvalidArchive(format!(
            "the ZIP64 end record of “{last_name}” does not end at its locator"
        )));
    }
    let mut extension = vec![0; usize::try_from(extension_length).unwrap_or(0)];
    disks.read_exact(located + 56, &mut extension, budget)?;
    let (this, disk) = (u32_at(&fixed, 16), u32_at(&fixed, 20));
    let (entries, size, offset) = (u64_at(&fixed, 32), u64_at(&fixed, 40), u64_at(&fixed, 48));
    if this != last
        || (this16 != u16::MAX && u32::from(this16) != this)
        || (disk16 != u16::MAX && u32::from(disk16) != disk)
        || (count16 != u16::MAX && u64::from(count16) != entries)
        || (size32 != u32::MAX && u64::from(size32) != size)
        || (offset32 != u32::MAX && u64::from(offset32) != offset)
    {
        return Err(disagree());
    }
    Ok(Directory {
        disk,
        offset,
        size,
        count: entries,
        footer: located,
        zip64: Some(Zip64End {
            made_by: u16_at(&fixed, 12),
            needed: u16_at(&fixed, 14),
            extension,
        }),
    })
}

/// Read `buffer.len()` bytes of `file` at `offset`, charging them.
fn read_part(
    file: &Arc<PartFile>,
    offset: u64,
    buffer: &mut [u8],
    budget: &TraversalBudget,
) -> Result<(), ArchiveError> {
    let mut filled = 0;
    while filled < buffer.len() {
        budget.check()?;
        let count = file.read_at(offset + filled as u64, &mut buffer[filled..])?;
        if count == 0 {
            return Err(ArchiveError::SourceChanged);
        }
        budget.charge_read(count as u64)?;
        filled += count;
    }
    Ok(())
}

/// The ZIP64 values of a central record, in the order APPNOTE 4.5.3 gives
/// them, each present only when its field in the record is a placeholder,
/// and the bytes after them.
#[derive(Debug, Default, Eq, PartialEq)]
struct Zip64Values {
    size: Option<u64>,
    compressed: Option<u64>,
    offset: Option<u64>,
    disk: Option<u32>,
    rest: Vec<u8>,
}

/// The extra field's blocks, and the ZIP64 values of the record `header`.
fn zip64_values(header: &[u8; 46], extra: &[u8]) -> Result<Zip64Values, ArchiveError> {
    let mut block = None;
    let mut position = 0;
    while position < extra.len() {
        if extra.len() - position < 4 {
            return Err(ArchiveError::InvalidArchive(
                "a central record's extra field is cut short".into(),
            ));
        }
        let tag = u16_at(extra, position);
        let length = usize::from(u16_at(extra, position + 2));
        position += 4;
        if length > extra.len() - position {
            return Err(ArchiveError::InvalidArchive(
                "a central record's extra field is cut short".into(),
            ));
        }
        if tag == 1 {
            if block.is_some() {
                return Err(ArchiveError::InvalidArchive(
                    "a central record has two ZIP64 extra fields".into(),
                ));
            }
            block = Some(&extra[position..position + length]);
        }
        position += length;
    }
    let mut values = Zip64Values::default();
    let mut body = block.unwrap_or_default();
    let short =
        || ArchiveError::InvalidArchive("a central record's ZIP64 extra field is cut short".into());
    let mut take = |width: usize| -> Result<u64, ArchiveError> {
        let (value, rest) = body.split_at_checked(width).ok_or_else(short)?;
        body = rest;
        let mut bytes = [0; 8];
        bytes[..width].copy_from_slice(value);
        Ok(u64::from_le_bytes(bytes))
    };
    if u32_at(header, 24) == u32::MAX {
        values.size = Some(take(8)?);
    }
    if u32_at(header, 20) == u32::MAX {
        values.compressed = Some(take(8)?);
    }
    if u32_at(header, 42) == u32::MAX {
        values.offset = Some(take(8)?);
    }
    if u16_at(header, 34) == u16::MAX {
        values.disk = Some(u32::try_from(take(4)?).unwrap_or(u32::MAX));
    }
    values.rest = body.to_vec();
    Ok(values)
}

/// Append the central record `header` with `name`, `extra` and `comment`
/// to `tail`, rewritten for one disk: its local header on disk 0 at
/// `address`. The ZIP64 extra field keeps its sizes and gains or loses the
/// offset as `address` needs; the disk number goes.
fn rewrite_record(
    tail: &mut Vec<u8>,
    header: &[u8; 46],
    (name, extra, comment): (&[u8], &[u8], &[u8]),
    values: &Zip64Values,
    address: u64,
) -> Result<(), ArchiveError> {
    let mut rewritten = *header;
    rewritten[34..36].copy_from_slice(&0_u16.to_le_bytes());
    let wide = address >= u64::from(u32::MAX);
    let offset32 = if wide {
        u32::MAX
    } else {
        // Below u32::MAX, so it fits.
        address as u32
    };
    rewritten[42..46].copy_from_slice(&offset32.to_le_bytes());
    let mut block = Vec::new();
    for value in [values.size, values.compressed, wide.then_some(address)]
        .into_iter()
        .flatten()
    {
        block.extend_from_slice(&value.to_le_bytes());
    }
    block.extend_from_slice(&values.rest);
    let mut fields = Vec::with_capacity(extra.len() + 12);
    let mut placed = false;
    let mut position = 0;
    // The framing was checked when the values were read.
    while position + 4 <= extra.len() {
        let tag = u16_at(extra, position);
        let length = usize::from(u16_at(extra, position + 2));
        let end = position + 4 + length;
        if tag == 1 {
            placed = true;
            if !block.is_empty() {
                push_block(&mut fields, &block)?;
            }
        } else {
            fields.extend_from_slice(&extra[position..end]);
        }
        position = end;
    }
    if !placed && !block.is_empty() {
        push_block(&mut fields, &block)?;
    }
    let length = u16::try_from(fields.len()).map_err(|_| {
        ArchiveError::LimitExceeded("a central record's extra field grows past 64 KiB".into())
    })?;
    rewritten[30..32].copy_from_slice(&length.to_le_bytes());
    tail.try_reserve(46 + name.len() + fields.len() + comment.len())
        .map_err(|_| ArchiveError::LimitExceeded("split ZIP central directory".into()))?;
    tail.extend_from_slice(&rewritten);
    tail.extend_from_slice(name);
    tail.extend_from_slice(&fields);
    tail.extend_from_slice(comment);
    Ok(())
}

fn push_block(fields: &mut Vec<u8>, block: &[u8]) -> Result<(), ArchiveError> {
    let length = u16::try_from(block.len()).map_err(|_| {
        ArchiveError::LimitExceeded("a central record's ZIP64 field grows past 64 KiB".into())
    })?;
    fields.extend_from_slice(&1_u16.to_le_bytes());
    fields.extend_from_slice(&length.to_le_bytes());
    fields.extend_from_slice(block);
    Ok(())
}

/// Append to `tail` the end records of one disk for the rewritten
/// directory of `count` records and `size` bytes from address
/// `directory`: ZIP64 ones when the set had them or a value needs them,
/// then the end record with the set's comment.
fn end_records(
    tail: &mut Vec<u8>,
    (directory, size): (u64, u64),
    count: u64,
    zip64: Option<&Zip64End>,
    comment: &[u8],
) -> Result<(), ArchiveError> {
    let footer = directory
        .checked_add(size)
        .ok_or_else(|| ArchiveError::LimitExceeded("split ZIP past 2^64 bytes".into()))?;
    let wide = count >= u64::from(u16::MAX)
        || size >= u64::from(u32::MAX)
        || directory >= u64::from(u32::MAX);
    if zip64.is_some() || wide {
        let (made_by, needed, extension) = zip64.map_or((45, 45, &[][..]), |end| {
            (end.made_by, end.needed, &end.extension[..])
        });
        tail.extend_from_slice(ZIP64_END);
        tail.extend_from_slice(&(44 + extension.len() as u64).to_le_bytes());
        tail.extend_from_slice(&made_by.to_le_bytes());
        tail.extend_from_slice(&needed.to_le_bytes());
        tail.extend_from_slice(&[0; 8]);
        tail.extend_from_slice(&count.to_le_bytes());
        tail.extend_from_slice(&count.to_le_bytes());
        tail.extend_from_slice(&size.to_le_bytes());
        tail.extend_from_slice(&directory.to_le_bytes());
        tail.extend_from_slice(extension);
        tail.extend_from_slice(ZIP64_LOCATOR);
        tail.extend_from_slice(&0_u32.to_le_bytes());
        tail.extend_from_slice(&footer.to_le_bytes());
        tail.extend_from_slice(&1_u32.to_le_bytes());
    }
    let count16 = u16::try_from(count).unwrap_or(u16::MAX);
    tail.extend_from_slice(END);
    tail.extend_from_slice(&[0; 4]);
    tail.extend_from_slice(&count16.to_le_bytes());
    tail.extend_from_slice(&count16.to_le_bytes());
    tail.extend_from_slice(&u32::try_from(size).unwrap_or(u32::MAX).to_le_bytes());
    tail.extend_from_slice(&u32::try_from(directory).unwrap_or(u32::MAX).to_le_bytes());
    let comment_length = u16::try_from(comment.len())
        .map_err(|_| ArchiveError::InvalidArchive("the archive comment is too long".into()))?;
    tail.extend_from_slice(&comment_length.to_le_bytes());
    tail.extend_from_slice(comment);
    Ok(())
}

/// Where one entry's local header and data are, to check that each entry
/// ends before the next one starts.
#[derive(Clone, Copy, Debug)]
struct Span {
    header: u64,
    data_end: u64,
    /// Where its central record starts in the rewritten directory.
    record: u64,
}

/// The files of a split ZIP, read where they are as the one disk that
/// would hold the same archive.
#[derive(Debug)]
pub(in crate::archive) struct SplitZipSet {
    parts: Arc<Parts>,
    disks: Disks,
    /// Where the directory starts: the end of the entries' bytes.
    directory: u64,
    /// The rewritten central directory and end records.
    tail: Tail,
    length: u64,
    identity: SourceIdentity,
    set: InPlaceSet,
    name: String,
}

impl SplitZipSet {
    /// The last file's name, by which the set is detected: `name.zip`.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Whether `path` is a file of a split ZIP as an open recognizes one: by
/// its own bytes, or by its `name.zNN` name with another file of its set
/// beside it. Reads at most its first 8 bytes and its last 64 KiB.
pub(in crate::archive) fn recognized(path: &Path) -> bool {
    if SetName::parse(path).is_none() {
        return false;
    }
    let Ok(host) = super::HostFile::open_selected(path) else {
        return false;
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source: Arc<dyn ReadSource> = Arc::new(host);
    let cancel = super::super::CancellationToken::new();
    let budget = TraversalBudget::new(super::TraversalLimits::default(), &cancel);
    let folder = SidecarPolicy::siblings_of(path);
    matches!(
        super::layout::recognize(&source, &name, Some(&folder), &budget),
        Ok(Some(super::super::UnsupportedLayout::SplitZip))
    )
}

/// Open the split ZIP that `selected` belongs to, finding its other files
/// as [`SetName`] names them beside it or as the user chose them, under
/// `limits` and `budget`. `None` when the file is not named as a split
/// ZIP's file is. Reading the central directory across the files, which
/// comes before the ZIP is read, reports Reading to `progress`: bytes of
/// the directory.
pub(in crate::archive) fn open_set(
    selected: &Path,
    sidecars: Option<&SidecarPolicy>,
    limits: &ArchiveLimits,
    budget: &TraversalBudget,
    progress: &OpenProgressSink,
) -> Result<Option<(SplitZipSet, MetadataCharge)>, ArchiveError> {
    let Some(name) = SetName::parse(selected) else {
        return Ok(None);
    };
    let policy = sidecars
        .cloned()
        .unwrap_or_else(|| SidecarPolicy::siblings_of(selected));
    let parts = Parts::new(
        Arc::new(SidecarResolver::new(policy)),
        Arc::new(AtomicU64::new(0)),
        budget,
    );
    let file = super::open_for_reading(selected, true)?;
    if !file.metadata()?.is_file() {
        return Err(ArchiveError::Unsupported(
            "source is not a regular file".into(),
        ));
    }
    let chosen = parts.push_selected(selected, file)?;
    let mut chain = vec![chosen.key()];
    let names = parts.resolver().names(budget)?;
    let listed = |wanted: OsString| as_listed(wanted, &names);
    // The last file says how many files the set has.
    let last = match name.disk {
        None => Arc::clone(&chosen),
        Some(_) => {
            let last = parts.resolve(
                SidecarKind::LastVolume,
                SidecarReference::Derived(listed(name.last())),
                &chain,
                budget,
            )?;
            chain.push(last.key());
            last
        }
    };
    let last_name = last
        .path()
        .file_name()
        .map_or_else(String::new, |file| file.to_string_lossy().into_owned());
    // A selected `name.zip` whose end records do not say how many files its
    // set has is not a set's last file, whatever made it look like one: it
    // is refused as a layout ArcForge does not read. A `name.zip` found for
    // a `name.zNN` is named with its problem instead.
    let not_last = |problem: String| match name.disk {
        None => Ok(None),
        Some(_) => Err(last
            .refused_choice(&format!("is not this split ZIP's last volume: {problem}"))
            .unwrap_or(ArchiveError::InvalidArchive(problem))),
    };
    let Some(end) = EndRecords::read(&last, budget)? else {
        return not_last(format!(
            "the last volume “{last_name}” has no ZIP end record at its end: it is cut short, or not the last volume of a split ZIP"
        ));
    };
    let count = match end.disks(&last_name) {
        Ok(count) if count >= 2 => count,
        Ok(_) => {
            return not_last(format!(
                "“{last_name}” is a ZIP archive of one volume, not the last volume of a split ZIP"
            ));
        }
        Err(ArchiveError::InvalidArchive(problem)) => return not_last(problem),
        Err(error) => return Err(error),
    };
    if let Some(disk) = name.disk
        && disk >= count - 1
    {
        return Err(ArchiveError::InvalidArchive(format!(
            "the set ends at volume {count} (“{last_name}”), but “{}” is named as volume {}",
            Path::new(&name.part(disk)).display(),
            u64::from(disk) + 1
        )));
    }
    let mut files = Vec::new();
    for disk in 0..count - 1 {
        budget.check()?;
        if name.disk == Some(disk) {
            files.push(Arc::clone(&chosen));
            continue;
        }
        let part = parts.resolve(
            SidecarKind::Volume {
                index: u64::from(disk),
            },
            SidecarReference::Derived(listed(name.part(disk))),
            &chain,
            budget,
        )?;
        chain.push(part.key());
        files.push(part);
    }
    files.push(last);
    let disks = map_disks(files, budget)?;
    let total = disks
        .map
        .lengths
        .iter()
        .try_fold(0_u64, |total, length| total.checked_add(*length))
        .ok_or_else(|| ArchiveError::LimitExceeded("split ZIP volumes past 2^64 bytes".into()))?;
    let identity = SourceIdentity {
        layers: vec![SourceLayer::File {
            path: format!(
                "{} of {} ({} volumes)",
                selected.display(),
                last_name,
                disks.files.len()
            ),
            length: total,
            native: selected.to_owned(),
        }],
    };
    let directory = read_directory(&disks, &end, count, budget)?;
    let (start, tail) = rewrite_directory(
        &disks,
        &directory,
        (&end.comment, &last_name, &identity),
        limits,
        (budget, progress),
    )?;
    let length = start
        .checked_add(tail.len())
        .ok_or_else(|| ArchiveError::LimitExceeded("split ZIP past 2^64 bytes".into()))?;
    let charge = budget.charge_pending_metadata(tail.len())?;
    let selected_disk = name
        .disk
        .map_or(disks.files.len() - 1, |disk| disk as usize);
    let set = InPlaceSet {
        volumes: disks.files.len(),
        total,
        details: details(&disks, selected_disk),
        selected: Arc::clone(&chosen),
    };
    let set = SplitZipSet {
        parts,
        disks,
        directory: start,
        tail,
        length,
        identity,
        set,
        name: last_name,
    };
    Ok(Some((set, charge)))
}

/// The map of `files`, the set's files in disk order. Disk 0 starts with
/// the spanning signature or with its first local header; a later disk
/// that starts with both is a copy of disk 0, or another set's disk 0.
fn map_disks(files: Vec<Arc<PartFile>>, budget: &TraversalBudget) -> Result<Disks, ArchiveError> {
    let mut lengths = Vec::new();
    lengths
        .try_reserve_exact(files.len())
        .map_err(|_| ArchiveError::LimitExceeded("split ZIP volume count".into()))?;
    lengths.extend(files.iter().map(|file| file.len()));
    let starts_spanned = |file: &Arc<PartFile>| -> Result<bool, ArchiveError> {
        if file.len() < 8 {
            return Ok(false);
        }
        let mut head = [0; 8];
        read_part(file, 0, &mut head, budget)?;
        Ok(head[..4] == *SPANNING_SIGNATURE && head[4..] == *LOCAL)
    };
    let first_spanned = starts_spanned(&files[0])?;
    let disks = Disks {
        map: DiskMap::new(if first_spanned { 4 } else { 0 }, lengths)?,
        files,
    };
    // Only the first bytes of the disks after the first are read here,
    // once each: their headers are checked against the directory.
    for disk in 1..disks.files.len() - 1 {
        if !starts_spanned(&disks.files[disk])? {
            continue;
        }
        let problem = if first_spanned {
            format!(
                "{} starts as a split ZIP's first volume does: it is a copy of volume 1, or a volume of another set",
                disks.volume(disk)
            )
        } else {
            format!(
                "{} starts as a split ZIP's first volume does, and {} does not: the volumes are out of order",
                disks.volume(disk),
                disks.volume(0)
            )
        };
        let suspects = if first_spanned {
            disk..disk + 1
        } else {
            0..disk + 1
        };
        return Err(disks.fault(problem, suspects));
    }
    Ok(disks)
}

/// Read the central directory of `directory` across the disks, check each
/// entry's local header and extent, and rewrite the directory for one
/// disk. Returns the address where the directory starts, which ends the
/// entries' bytes, and the rewritten directory with its end records,
/// which carry the set's `comment`; `name` and `identity` name a private
/// file that holds a large one.
fn rewrite_directory(
    disks: &Disks,
    directory: &Directory,
    (comment, name, identity): (&[u8], &str, &SourceIdentity),
    limits: &ArchiveLimits,
    (budget, progress): (&TraversalBudget, &OpenProgressSink),
) -> Result<(u64, Tail), ArchiveError> {
    let last = disks.files.len() - 1;
    if directory.count > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "central-directory entry count".into(),
        ));
    }
    if directory.size > limits.max_central_directory_bytes {
        return Err(ArchiveError::LimitExceeded(
            "central-directory bytes".into(),
        ));
    }
    if directory.count > directory.size / 46 || (directory.count == 0 && directory.size != 0) {
        return Err(ArchiveError::InvalidArchive(
            "central-directory count cannot fit its declared size".into(),
        ));
    }
    let directory_disk = usize::try_from(directory.disk).unwrap_or(usize::MAX);
    let start = disks
        .map
        .address(directory.disk, directory.offset)
        .ok_or_else(|| {
            if directory_disk >= disks.files.len() {
                ArchiveError::InvalidArchive(format!(
                    "the end record places the central directory on volume {}, but the set has {}",
                    u64::from(directory.disk) + 1,
                    disks.files.len()
                ))
            } else {
                disks.fault(
                    format!(
                        "{} ends before byte {}, where the end record places the central directory: it is cut short or replaced",
                        disks.volume(directory_disk),
                        directory.offset
                    ),
                    directory_disk..directory_disk + 1,
                )
            }
        })?;
    if start.checked_add(directory.size) != Some(directory.footer) {
        let problem = if directory_disk == last {
            format!(
                "the central directory in “{}” does not end where its end records start",
                disks.name(last)
            )
        } else {
            format!(
                "the central directory starts in {} and does not end where the end records in “{}” start: a volume from {} on is cut short or replaced",
                disks.volume(directory_disk),
                disks.name(last),
                directory_disk + 1
            )
        };
        return Err(disks.fault(problem, directory_disk..last + 1));
    }
    // What the rewritten directory takes at most: each record may gain a
    // ZIP64 field with the offset, and the end records follow.
    let bound = directory
        .size
        .saturating_add(directory.count.saturating_mul(12))
        .saturating_add(56 + MAX_ZIP64_EXTENSION + 20 + 22)
        .saturating_add(comment.len() as u64);
    let mut tail = TailWriter::new(bound, name, budget)?;
    // Like the entries the open lists, which take more, the spans are
    // held for every entry, outside the budget's memory for buffers.
    let mut spans: Vec<Span> = Vec::new();
    spans
        .try_reserve_exact(usize::try_from(directory.count).unwrap_or(usize::MAX))
        .map_err(|_| ArchiveError::LimitExceeded("split ZIP central directory".into()))?;
    let mut fields = Vec::new();
    let mut record = Vec::new();
    let mut at = start;
    let reading =
        |at: u64| OpenProgress::bytes(OpenPhase::Joining, at - start, Some(directory.size));
    for _ in 0..directory.count {
        // Each record's reads check Cancel through the budget.
        progress.report(reading(at));
        let mut header = [0; 46];
        disks.read_exact(at, &mut header, budget)?;
        let here = disks.map.locate(at).map_or(last, |(disk, _)| disk);
        if header[..4] != *CENTRAL {
            return Err(disks.fault(
                format!(
                    "{} has no central record where the central directory goes on: it is out of order, cut short or replaced",
                    disks.volume(here)
                ),
                here..here + 1,
            ));
        }
        let (name_length, extra_length, comment_length) = (
            usize::from(u16_at(&header, 28)),
            usize::from(u16_at(&header, 30)),
            usize::from(u16_at(&header, 32)),
        );
        let next = at
            .checked_add((46 + name_length + extra_length + comment_length) as u64)
            .filter(|&next| next <= directory.footer)
            .ok_or_else(|| {
                ArchiveError::InvalidArchive(
                    "a central record runs past the central directory".into(),
                )
            })?;
        fields.clear();
        fields.resize(name_length + extra_length + comment_length, 0);
        disks.read_exact(at + 46, &mut fields, budget)?;
        let (name, rest) = fields.split_at(name_length);
        let (extra, record_comment) = rest.split_at(extra_length);
        let values = zip64_values(&header, extra)?;
        let disk = values
            .disk
            .unwrap_or_else(|| u32::from(u16_at(&header, 34)));
        let offset = values
            .offset
            .unwrap_or_else(|| u64::from(u32_at(&header, 42)));
        let compressed = values
            .compressed
            .unwrap_or_else(|| u64::from(u32_at(&header, 20)));
        let entry = String::from_utf8_lossy(name);
        let index = usize::try_from(disk).unwrap_or(usize::MAX);
        if index >= disks.files.len() {
            return Err(ArchiveError::InvalidArchive(format!(
                "the central directory places “{entry}” on volume {}, but the set has {}",
                u64::from(disk) + 1,
                disks.files.len()
            )));
        }
        let header_at = disks
            .map
            .address(disk, offset)
            .filter(|_| offset < disks.map.lengths[index])
            .ok_or_else(|| {
                disks.fault(
                    format!(
                        "{} is {} bytes, but the central directory places “{entry}” at byte {offset}: it is cut short or replaced",
                        disks.volume(index),
                        disks.map.lengths[index]
                    ),
                    index..index + 1,
                )
            })?;
        if header_at.checked_add(30).is_none_or(|end| end > start) {
            return Err(ArchiveError::InvalidArchive(format!(
                "the local header of “{entry}” runs into the central directory"
            )));
        }
        let mut local = [0; 30];
        disks.read_exact(header_at, &mut local, budget)?;
        if local[..4] != *LOCAL {
            return Err(disks.fault(
                format!(
                    "{} has no file header where the central directory places “{entry}”: it is out of order, a copy of another volume, or a volume of another set",
                    disks.volume(index)
                ),
                index..index + 1,
            ));
        }
        let data_end = header_at
            .checked_add(30)
            .and_then(|end| end.checked_add(u64::from(u16_at(&local, 26))))
            .and_then(|end| end.checked_add(u64::from(u16_at(&local, 28))))
            .and_then(|end| end.checked_add(compressed))
            .ok_or_else(|| {
                ArchiveError::InvalidArchive(format!("the data of “{entry}” passes 2^64 bytes"))
            })?;
        spans.push(Span {
            header: header_at,
            data_end,
            record: tail.len(),
        });
        record.clear();
        rewrite_record(
            &mut record,
            &header,
            (name, extra, record_comment),
            &values,
            header_at,
        )?;
        tail.push(&record)?;
        at = next;
    }
    if at != directory.footer {
        return Err(ArchiveError::InvalidArchive(
            "central-directory count and byte extent disagree".into(),
        ));
    }
    progress.finish(reading(at));
    record.clear();
    end_records(
        &mut record,
        (start, tail.len()),
        directory.count,
        directory.zip64.as_ref(),
        comment,
    )?;
    tail.push(&record)?;
    let tail = tail.finish(identity.clone())?;
    check_extents(disks, &mut spans, &tail, start, directory_disk)?;
    Ok((start, tail))
}

/// Check that every entry's data ends before the next local header, or
/// before the directory at `start` on disk `directory_disk`. Data that runs
/// past it is missing bytes: a part it spans is cut short or replaced.
fn check_extents(
    disks: &Disks,
    spans: &mut [Span],
    tail: &Tail,
    start: u64,
    directory_disk: usize,
) -> Result<(), ArchiveError> {
    spans.sort_unstable_by_key(|span| span.header);
    for (index, span) in spans.iter().enumerate() {
        let (next, next_disk) = match spans.get(index + 1) {
            Some(next) => (
                next.header,
                disks
                    .map
                    .locate(next.header)
                    .map_or(directory_disk, |(disk, _)| disk),
            ),
            None => (start, directory_disk),
        };
        if span.data_end <= next {
            continue;
        }
        let entry = record_name(tail, span.record)?;
        let disk = disks.map.locate(span.header).map_or(0, |(disk, _)| disk);
        let missing = span.data_end - next;
        let problem = if disk >= next_disk {
            format!("the data of “{entry}” runs {missing} bytes into the next file's header")
        } else if disk + 1 == next_disk {
            format!(
                "{} is {missing} bytes short of the data of “{entry}”: it is cut short or replaced",
                disks.volume(disk)
            )
        } else {
            format!(
                "volumes {} to {} (“{}” to “{}”) are {missing} bytes short of the data of “{entry}”: one of them is cut short or replaced",
                disk + 1,
                next_disk,
                disks.name(disk),
                disks.name(next_disk - 1)
            )
        };
        return Err(disks.fault(problem, disk..next_disk.max(disk)));
    }
    Ok(())
}

/// The name of the rewritten central record at `record` of `tail`.
fn record_name(tail: &Tail, record: u64) -> Result<String, ArchiveError> {
    let mut header = [0; 46];
    tail.read_exact(record, &mut header)?;
    let mut name = vec![0; usize::from(u16_at(&header, 28))];
    tail.read_exact(record + 46, &mut name)?;
    Ok(String::from_utf8_lossy(&name).into_owned())
}

/// The "Volume files" row of a set of several files: each file, numbered
/// from 1, with its size as the other size rows give it; past `listed`,
/// how many more there are, to the last.
fn volume_files(
    files: impl ExactSizeIterator<Item = (String, u64)>,
    listed: usize,
) -> FormatDetail {
    let count = files.len();
    let row = |index: usize, name: String, length: u64| {
        format!(
            "{}. {name}, {}",
            index + 1,
            super::super::free_space::size_with_bytes(length)
        )
    };
    let mut items = Vec::new();
    for (index, (name, length)) in files.enumerate() {
        if index < listed {
            items.push(row(index, name, length));
        } else if index + 1 == count {
            items.push(format!(
                "… {} more, to {}",
                count - listed,
                row(index, name, length)
            ));
        }
    }
    FormatDetail::list("Volume files", items)
}

/// The set's rows for Info: each file with its size, the size of all of
/// them, and which one was opened.
fn details(disks: &Disks, selected: usize) -> Vec<FormatDetail> {
    let files = (0..disks.files.len()).map(|disk| (disks.name(disk), disks.map.lengths[disk]));
    set_details(files.collect(), selected)
}

/// The rows of [`details`] for `files`, the name and the size of each.
pub(super) fn set_details(files: Vec<(String, u64)>, selected: usize) -> Vec<FormatDetail> {
    let total = files.iter().map(|(_, length)| length).sum();
    let opened = format!("volume {} ({})", selected + 1, files[selected].0);
    vec![
        volume_files(files.into_iter(), PARTS_LISTED),
        FormatDetail::new(
            "Size of all volumes",
            super::super::free_space::size_with_bytes(total),
        ),
        FormatDetail::new("Opened from", opened),
    ]
}

impl ReadSource for SplitZipSet {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if offset < self.directory {
            let take = usize::try_from(self.directory - offset)
                .map_or(buffer.len(), |left| left.min(buffer.len()));
            return self.disks.read(offset, &mut buffer[..take]);
        }
        self.tail.read_at(offset - self.directory, buffer)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.parts.check_unchanged()?;
        self.tail.check_unchanged()
    }

    fn check_unchanged_in(&self, offset: u64, length: u64) -> Result<(), ArchiveError> {
        let end = offset.saturating_add(length.max(1));
        let first = self.disks.map.locate(offset).map_or(0, |(disk, _)| disk);
        self.disks.files[first..]
            .iter()
            .zip(&self.disks.map.starts[first..])
            .take_while(|&(_, &start)| start < end)
            .try_for_each(|(file, _)| file.check_unchanged())
    }

    fn joined_parts(&self) -> usize {
        self.disks.files.len()
    }

    fn set_files(&self) -> Vec<std::path::PathBuf> {
        self.disks
            .files
            .iter()
            .map(|file| file.path().to_owned())
            .collect()
    }

    fn in_place_set(&self) -> Option<&InPlaceSet> {
        Some(&self.set)
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut value = [0; 8];
    value.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_zip_names_number_from_z01_and_end_with_zip() {
        let part = SetName::parse(Path::new("/x/Field Notes.z02")).unwrap();
        assert_eq!(part.disk, Some(1));
        assert_eq!(part.part(0), "Field Notes.z01");
        assert_eq!(part.part(98), "Field Notes.z99");
        assert_eq!(part.part(99), "Field Notes.z100");
        assert_eq!(part.last(), "Field Notes.zip");
        let capitals = SetName::parse(Path::new("NOTES.Z05")).unwrap();
        assert_eq!(capitals.part(0), "NOTES.Z01");
        assert_eq!(capitals.last(), "NOTES.ZIP");
        // The last file keeps the name that was given to it.
        for (name, first) in [("a.Zip", "a.z01"), ("a.zIP", "a.z01"), ("A.ZIP", "A.Z01")] {
            let last = SetName::parse(Path::new(name)).unwrap();
            assert_eq!(
                (last.disk, last.last(), last.part(0)),
                (None, name.into(), first.into())
            );
        }
        assert_eq!(SetName::parse(Path::new("a.z100")).unwrap().disk, Some(99));
        for name in ["a.z1", "a.z00", ".z01", "a.z0x", "a.zip.001", "a.zipx", "a"] {
            assert_eq!(SetName::parse(Path::new(name)), None, "{name}");
        }
    }

    #[test]
    fn info_lists_each_file_with_one_size_form_and_then_how_many_more() {
        let few = volume_files(
            [("a.z01".to_owned(), 900_u64), ("a.zip".to_owned(), 2048)].into_iter(),
            PARTS_LISTED,
        );
        assert_eq!(few.label, "Volume files");
        assert_eq!(
            few.items,
            ["1. a.z01, 900 bytes", "2. a.zip, 2 KiB (2,048 bytes)"]
        );
        assert_eq!(
            few.value,
            "1. a.z01, 900 bytes; 2. a.zip, 2 KiB (2,048 bytes)"
        );
        let many = volume_files(
            (1..15).map(|number| (format!("Set.z{number:02}"), 65_512_u64)),
            PARTS_LISTED,
        );
        assert_eq!(many.items.len(), PARTS_LISTED + 1);
        assert_eq!(many.items[0], "1. Set.z01, 64.0 KiB (65,512 bytes)");
        assert_eq!(
            many.items[PARTS_LISTED],
            "… 2 more, to 14. Set.z14, 64.0 KiB (65,512 bytes)"
        );
    }

    #[test]
    fn a_listed_name_may_differ_from_the_derived_one_in_case() {
        let names: Vec<OsString> = ["NOTES.ZIP", "notes.z02", "Notes.z02", "Notes.Z01"]
            .into_iter()
            .map(OsString::from)
            .collect();
        assert_eq!(as_listed("Notes.zip".into(), &names), "NOTES.ZIP");
        assert_eq!(as_listed("Notes.z01".into(), &names), "Notes.Z01");
        // The name itself comes first.
        assert_eq!(as_listed("Notes.z02".into(), &names), "Notes.z02");
        assert_eq!(as_listed("Notes.z03".into(), &names), "Notes.z03");
    }

    #[test]
    fn disk_offsets_map_to_one_checked_address_space() {
        let map = DiskMap::new(4, vec![100, 50, 0, 30]).unwrap();
        assert_eq!(map.end, 96 + 50 + 30);
        // Disk 0's offsets count the spanning signature.
        assert_eq!(map.address(0, 4), Some(0));
        assert_eq!(map.address(0, 3), None);
        assert_eq!(map.address(0, 100), Some(96));
        assert_eq!(map.address(1, 0), Some(96));
        assert_eq!(map.address(1, 51), None);
        assert_eq!(map.address(3, 30), Some(176));
        assert_eq!(map.address(4, 0), None);
        assert_eq!(map.address(u32::MAX, 0), None);
        assert_eq!(map.locate(0), Some((0, 4)));
        assert_eq!(map.locate(95), Some((0, 99)));
        // An empty disk holds no address.
        assert_eq!(map.locate(146), Some((3, 0)));
        assert_eq!(map.locate(175), Some((3, 29)));
        assert_eq!(map.locate(176), None);
        assert_eq!(map.locate(u64::MAX), None);
    }

    #[test]
    fn disks_near_two_to_the_64_bytes_map_or_are_refused() {
        let map = DiskMap::new(0, vec![u64::MAX - 10, 10]).unwrap();
        assert_eq!(map.end, u64::MAX);
        assert_eq!(map.address(1, 10), Some(u64::MAX));
        assert_eq!(map.address(1, 9), Some(u64::MAX - 1));
        assert_eq!(map.locate(u64::MAX - 1), Some((1, 9)));
        assert_eq!(map.locate(u64::MAX), None);
        assert!(matches!(
            DiskMap::new(0, vec![u64::MAX - 10, 11]),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(matches!(
            DiskMap::new(0, vec![u64::MAX, u64::MAX]),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(matches!(
            DiskMap::new(4, vec![3, 10]),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }

    fn record(size: u32, compressed: u32, disk: u16, offset: u32) -> [u8; 46] {
        let mut header = [0; 46];
        header[..4].copy_from_slice(CENTRAL);
        header[20..24].copy_from_slice(&compressed.to_le_bytes());
        header[24..28].copy_from_slice(&size.to_le_bytes());
        header[34..36].copy_from_slice(&disk.to_le_bytes());
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        header
    }

    fn block(values: &[&[u8]]) -> Vec<u8> {
        let body: Vec<u8> = values.concat();
        let mut extra = 1_u16.to_le_bytes().to_vec();
        extra.extend_from_slice(&(body.len() as u16).to_le_bytes());
        extra.extend_from_slice(&body);
        extra
    }

    fn rewritten(header: &[u8; 46], extra: &[u8], address: u64) -> (Vec<u8>, Vec<u8>) {
        let values = zip64_values(header, extra).unwrap();
        let mut tail = Vec::new();
        rewrite_record(&mut tail, header, (b"a", extra, b""), &values, address).unwrap();
        let extra_length = usize::from(u16_at(&tail, 30));
        (tail[..46].to_vec(), tail[47..47 + extra_length].to_vec())
    }

    #[test]
    fn a_rewritten_record_names_disk_0_and_takes_a_zip64_offset_only_when_it_needs_one() {
        let header = record(5, 5, 3, 1234);
        let (fixed, extra) = rewritten(&header, &[], u64::from(u32::MAX) - 1);
        assert_eq!(u16_at(&fixed, 34), 0);
        assert_eq!(u32_at(&fixed, 42), u32::MAX - 1);
        assert!(extra.is_empty());
        let (fixed, extra) = rewritten(&header, &[], u64::from(u32::MAX));
        assert_eq!(u32_at(&fixed, 42), u32::MAX);
        assert_eq!(extra, block(&[&u64::from(u32::MAX).to_le_bytes()]));
        let (_, extra) = rewritten(&header, &[], u64::MAX);
        assert_eq!(extra, block(&[&u64::MAX.to_le_bytes()]));
    }

    #[test]
    fn a_rewritten_zip64_field_keeps_its_sizes_and_drops_the_disk() {
        // Sizes, offset and disk all in the ZIP64 field, then another field.
        let header = record(u32::MAX, u32::MAX, u16::MAX, u32::MAX);
        let mut extra = block(&[
            &7_u64.to_le_bytes(),
            &6_u64.to_le_bytes(),
            &(1_u64 << 40).to_le_bytes(),
            &2_u32.to_le_bytes(),
        ]);
        extra.extend_from_slice(&[0x55, 0x54, 1, 0, 9]);
        let values = zip64_values(&header, &extra).unwrap();
        assert_eq!(
            values,
            Zip64Values {
                size: Some(7),
                compressed: Some(6),
                offset: Some(1 << 40),
                disk: Some(2),
                rest: Vec::new(),
            }
        );
        let (fixed, rewritten_extra) = rewritten(&header, &extra, 100);
        assert_eq!((u16_at(&fixed, 34), u32_at(&fixed, 42)), (0, 100));
        let mut expected = block(&[&7_u64.to_le_bytes(), &6_u64.to_le_bytes()]);
        expected.extend_from_slice(&[0x55, 0x54, 1, 0, 9]);
        assert_eq!(rewritten_extra, expected);
        // A field that held only the disk goes.
        let header = record(1, 1, u16::MAX, 10);
        let (_, rewritten_extra) = rewritten(&header, &block(&[&1_u32.to_le_bytes()]), 10);
        assert!(rewritten_extra.is_empty());
        // A placeholder without its value is damage.
        assert!(matches!(
            zip64_values(&record(1, 1, u16::MAX, 10), &[]),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert!(matches!(
            zip64_values(&header, &[1, 0, 9, 0, 1]),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }

    #[test]
    fn end_records_of_one_disk_grow_zip64_ones_when_a_value_needs_them() {
        let mut tail = vec![0; 46];
        end_records(&mut tail, (100, 46), 1, None, b"hi").unwrap();
        assert_eq!(tail.len(), 46 + 22 + 2);
        let end = &tail[46..];
        assert_eq!(&end[..4], END);
        assert_eq!((u16_at(end, 4), u16_at(end, 6)), (0, 0));
        assert_eq!((u16_at(end, 8), u16_at(end, 10)), (1, 1));
        assert_eq!((u32_at(end, 12), u32_at(end, 16)), (46, 100));
        assert_eq!(&end[22..], b"hi");
        let mut tail = vec![0; 46];
        end_records(&mut tail, (u64::from(u32::MAX), 46), 1, None, b"").unwrap();
        let record = &tail[46..];
        assert_eq!(&record[..4], ZIP64_END);
        assert_eq!(u64_at(record, 48), u64::from(u32::MAX));
        let locator = &record[56..76];
        assert_eq!(&locator[..4], ZIP64_LOCATOR);
        assert_eq!(u64_at(locator, 8), u64::from(u32::MAX) + 46);
        assert_eq!(u32_at(locator, 16), 1);
        assert_eq!(u32_at(&record[76..], 16), u32::MAX);
        assert!(matches!(
            end_records(&mut vec![0; 46], (u64::MAX - 10, 46), 1, None, b""),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}
