//! The files of a ZIP that is a part of another file, such as what an
//! installer packs. The ZIP reader itself opens whole archives only.

use std::io::{self, Read};

use super::super::source::SourceWindow;
use super::super::{ArchiveError, ArchiveLimits};
use super::headers::{
    CentralRecord, checked_end, invalid, read_central, read_footer, read_local, u16_at, u32_at,
    zip64_extra, zip64_value,
};
use super::io::BudgetReader;
use super::{local_header_starts, room_before_next};

/// The most of an entry's data that [`walk`] passes at once.
const PIECE: usize = 64 * 1024;
const ENCRYPTED: u16 = 1;
/// The sizes and the CRC-32 follow the data.
const DESCRIPTOR: u16 = 1 << 3;
const UTF8: u16 = 1 << 11;

/// An entry of such a ZIP. Its offsets count from the start of the ZIP.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct EmbeddedFile {
    pub name: Vec<u8>,
    pub flags: u16,
    pub method: u16,
    pub time: u16,
    pub date: u16,
    pub crc32: u32,
    pub packed: u64,
    pub size: u64,
    /// Where its local header is.
    pub header: u64,
    /// Where its data is.
    pub data: u64,
}

impl EmbeddedFile {
    pub fn is_directory(&self) -> bool {
        self.name.ends_with(b"/")
    }

    pub fn is_encrypted(&self) -> bool {
        self.flags & ENCRYPTED != 0
    }

    pub fn is_utf8(&self) -> bool {
        self.flags & UTF8 != 0
    }

    /// Where its data ends.
    pub fn end(&self) -> u64 {
        self.data + self.packed
    }

    fn metadata(&self) -> u64 {
        size_of::<Self>() as u64 + self.name.len() as u64
    }
}

/// What the entries read so far may still take.
struct Allowance {
    entries: u64,
    metadata: u64,
}

impl Allowance {
    fn of(limits: &ArchiveLimits) -> Self {
        Self {
            entries: limits.max_entries,
            metadata: limits.max_metadata_bytes,
        }
    }

    fn take(&mut self, file: &EmbeddedFile) -> Result<(), ArchiveError> {
        self.entries = self
            .entries
            .checked_sub(1)
            .ok_or_else(|| ArchiveError::LimitExceeded("ZIP entry count".into()))?;
        self.metadata = self
            .metadata
            .checked_sub(file.metadata())
            .ok_or_else(|| ArchiveError::LimitExceeded("ZIP metadata bytes".into()))?;
        Ok(())
    }
}

/// The entries of the ZIP that ends where `reader` ends. A program can be
/// before its first entry when `after_program` says so. The directory and
/// the local headers have to agree.
pub(in crate::archive) fn list(
    reader: &mut BudgetReader,
    after_program: bool,
    limits: &ArchiveLimits,
) -> Result<Vec<EmbeddedFile>, ArchiveError> {
    let footer = read_footer(reader, SourceWindow::whole(reader.len()), limits)?;
    let directory_end = footer.directory_offset + footer.directory_size;
    let mut records: Vec<(CentralRecord, Option<zip::DateTime>)> = Vec::new();
    let mut allowance = Allowance::of(limits);
    let mut next = footer.directory_offset;
    // One read for many short records.
    let mut held = next;
    for _ in 0..footer.count {
        if next + 1024 > held {
            reader.prefetch(next, (PIECE as u64).min(directory_end - next))?;
            held = next + PIECE as u64;
        }
        let record = read_central(reader, next, directory_end)?;
        next = record.next_offset;
        records.push((record, None));
    }
    reader.forget_prefetched();
    if next != directory_end {
        return invalid("central-directory count and byte extent disagree");
    }
    let starts = local_header_starts(&records)?;
    if !after_program && starts.first().is_some_and(|&start| start != 0) {
        return invalid("the ZIP does not start with an entry");
    }
    let mut files = Vec::with_capacity(records.len());
    for (record, _) in records {
        reader.check()?;
        let local = read_local(
            reader,
            &record,
            footer.directory_offset,
            limits.max_metadata_bytes,
            room_before_next(&starts, record.local_offset, footer.directory_offset),
        )?;
        let next = record.local_offset
            + room_before_next(&starts, record.local_offset, footer.directory_offset);
        if local.data_end > next {
            return invalid("the data of a ZIP entry runs into the next entry");
        }
        if local.name != record.name {
            return invalid("a local header names another file than the directory");
        }
        let file = EmbeddedFile {
            flags: record.flags(),
            method: record.method(),
            time: u16_at(&record.header, 12),
            date: u16_at(&record.header, 14),
            crc32: record.crc32(),
            packed: record.compressed_size,
            size: record.size,
            header: record.local_offset,
            data: local.data_start,
            name: record.name,
        };
        allowance.take(&file)?;
        files.push(file);
    }
    Ok(files)
}

/// The entry whose local header is at `at`, which the directory need not
/// have. `None` when there is none, or the header leaves its sizes to the
/// end of the data. Its data ends at `end` at the latest.
pub(in crate::archive) fn local(
    reader: &mut BudgetReader,
    at: u64,
    end: u64,
) -> Result<Option<EmbeddedFile>, ArchiveError> {
    let mut header = [0; 30];
    if at.checked_add(30).is_none_or(|header| header > end) {
        return Ok(None);
    }
    reader.read_at(at, &mut header)?;
    let flags = u16_at(&header, 6);
    if header[..4] != *b"PK\x03\x04" || flags & DESCRIPTOR != 0 {
        return Ok(None);
    }
    let name = u16_at(&header, 26);
    let data = at + 30 + u64::from(name) + u64::from(u16_at(&header, 28));
    let packed = u64::from(u32_at(&header, 18));
    if data + packed > end {
        return Ok(None);
    }
    let mut name = vec![0; name.into()];
    reader.read_at(at + 30, &mut name)?;
    Ok(Some(EmbeddedFile {
        name,
        flags,
        method: u16_at(&header, 8),
        time: u16_at(&header, 10),
        date: u16_at(&header, 12),
        crc32: u32_at(&header, 14),
        packed,
        size: u64::from(u32_at(&header, 22)),
        header: at,
        data,
    }))
}

/// Bytes read forward, with their position.
struct Forward<'a> {
    input: &'a mut dyn Read,
    at: u64,
    piece: Vec<u8>,
}

impl Forward<'_> {
    fn exact(&mut self, buffer: &mut [u8]) -> Result<(), ArchiveError> {
        self.input.read_exact(buffer).map_err(cut)?;
        self.at += buffer.len() as u64;
        Ok(())
    }

    fn bytes(&mut self, count: usize) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = vec![0; count];
        self.exact(&mut bytes)?;
        Ok(bytes)
    }

    fn pass(
        &mut self,
        mut count: u64,
        progress: &mut dyn FnMut(u64) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        while count > 0 {
            let part = usize::try_from(count).unwrap_or(PIECE).min(PIECE);
            self.input
                .read_exact(&mut self.piece[..part])
                .map_err(cut)?;
            self.at += part as u64;
            count -= part as u64;
            progress(self.at)?;
        }
        Ok(())
    }
}

fn cut(error: io::Error) -> ArchiveError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        ArchiveError::InvalidArchive("the ZIP ends early".into())
    } else {
        error.into()
    }
}

/// The entries of a ZIP that `input` gives from its start to its end, such
/// as a compressed one that cannot be read from its end. Entries have to
/// state their sizes before their data, and the directory has to repeat
/// them in the same order. `progress` gets the bytes read so far.
pub(in crate::archive) fn walk(
    input: &mut dyn Read,
    limits: &ArchiveLimits,
    progress: &mut dyn FnMut(u64) -> Result<(), ArchiveError>,
) -> Result<Vec<EmbeddedFile>, ArchiveError> {
    let mut input = Forward {
        input,
        at: 0,
        piece: vec![0; PIECE],
    };
    let mut allowance = Allowance::of(limits);
    let mut files: Vec<EmbeddedFile> = Vec::new();
    let mut listed = 0;
    let directory = loop {
        progress(input.at)?;
        let start = input.at;
        let mut signature = [0; 4];
        input.exact(&mut signature)?;
        match &signature {
            b"PK\x03\x04" if listed == 0 => {
                let mut rest = [0; 26];
                input.exact(&mut rest)?;
                let name = input.bytes(u16_at(&rest, 22).into())?;
                let extra = input.bytes(u16_at(&rest, 24).into())?;
                let flags = u16_at(&rest, 2);
                if flags & DESCRIPTOR != 0 {
                    return Err(ArchiveError::Unsupported(
                        "a compressed ZIP whose entries have their sizes after their data".into(),
                    ));
                }
                let zip64 = zip64_extra(&extra)?;
                let mut position = 0;
                let size = zip64_value(u32_at(&rest, 18), zip64, &mut position)?;
                let packed = zip64_value(u32_at(&rest, 14), zip64, &mut position)?;
                let file = EmbeddedFile {
                    flags,
                    method: u16_at(&rest, 4),
                    time: u16_at(&rest, 6),
                    date: u16_at(&rest, 8),
                    crc32: u32_at(&rest, 10),
                    packed,
                    size,
                    header: start,
                    data: input.at,
                    name,
                };
                checked_end(file.data, packed, u64::MAX, "entry compressed data")?;
                allowance.take(&file)?;
                files.push(file);
                input.pass(packed, progress)?;
            }
            b"PK\x01\x02" => {
                let mut record = CentralRecord {
                    header: [0; 46],
                    name: Vec::new(),
                    extra: Vec::new(),
                    comment: Vec::new(),
                    next_offset: 0,
                    compressed_size: 0,
                    size: 0,
                    local_offset: 0,
                };
                record.header[..4].copy_from_slice(&signature);
                input.exact(&mut record.header[4..])?;
                record.name = input.bytes(u16_at(&record.header, 28).into())?;
                record.extra = input.bytes(u16_at(&record.header, 30).into())?;
                input.pass(u16_at(&record.header, 32).into(), progress)?;
                let zip64 = zip64_extra(&record.extra)?;
                let mut position = 0;
                let size = zip64_value(u32_at(&record.header, 24), zip64, &mut position)?;
                let packed = zip64_value(u32_at(&record.header, 20), zip64, &mut position)?;
                let header = zip64_value(u32_at(&record.header, 42), zip64, &mut position)?;
                let same = files.get(listed).is_some_and(|file| {
                    (file.method, file.crc32, file.packed, file.size, file.header)
                        == (record.method(), record.crc32(), packed, size, header)
                        && file.name == record.name
                });
                if !same {
                    return invalid("the ZIP directory does not repeat its entries");
                }
                listed += 1;
            }
            b"PK\x05\x06" | b"PK\x06\x06" if listed == files.len() => break signature,
            _ => return invalid("the ZIP has something else than an entry"),
        }
    };
    if directory == *b"PK\x06\x06" {
        let mut record = [0; 8];
        input.exact(&mut record)?;
        let rest = u64::from_le_bytes(record);
        // The locator, and the signature of the end record.
        input.pass(rest, progress)?;
        let mut locator = [0; 24];
        input.exact(&mut locator)?;
        if locator[..4] != *b"PK\x06\x07" || locator[20..] != *b"PK\x05\x06" {
            return invalid("the ZIP has no end record");
        }
    }
    let mut end = [0; 18];
    input.exact(&mut end)?;
    let count = u16_at(&end, 6);
    if count != u16::MAX && usize::from(count) != files.len() {
        return invalid("the end record counts other entries");
    }
    input.pass(u16_at(&end, 16).into(), progress)?;
    if input.input.read(&mut [0])? != 0 {
        return invalid("the ZIP has bytes after its end");
    }
    progress(input.at)?;
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::CancellationToken;
    use crate::archive::installers::tests::{Zipped, program, zip};
    use crate::archive::members::test_support::Folder;

    fn listed(bytes: &[u8], after_program: bool) -> Result<Vec<EmbeddedFile>, ArchiveError> {
        let folder = Folder::new();
        let file = std::fs::File::open(folder.write("test", bytes)).unwrap();
        let limits = ArchiveLimits::default();
        let mut reader = BudgetReader::windowed(
            file,
            SourceWindow::whole(bytes.len() as u64),
            None,
            &limits,
            &CancellationToken::new(),
        );
        list(&mut reader, after_program, &limits)
    }

    fn walked(mut bytes: &[u8]) -> Result<Vec<EmbeddedFile>, ArchiveError> {
        walk(&mut bytes, &ArchiveLimits::default(), &mut |_| Ok(()))
    }

    fn sample() -> Vec<u8> {
        zip(&[
            Zipped::new("a.txt", b"first"),
            Zipped::new("b/", b""),
            Zipped::new("b/c.txt", &[b'c'; 90_000]).deflated(),
        ])
    }

    #[test]
    fn both_ways_give_the_same_entries_and_places() {
        let bytes = sample();
        let files = walked(&bytes).unwrap();
        assert_eq!(files, listed(&bytes, false).unwrap());
        let places: Vec<_> = files
            .iter()
            .map(|file| (file.name.as_slice(), file.size, file.method))
            .collect();
        assert_eq!(
            places,
            [
                (b"a.txt".as_slice(), 5, 0),
                (b"b/", 0, 0),
                (b"b/c.txt", 90_000, 8)
            ]
        );
        let first = files[0].data as usize;
        assert_eq!(&bytes[first..first + 5], b"first");
        assert!(files[1].is_directory());
    }

    #[test]
    fn a_program_in_front_is_only_allowed_where_the_caller_says_so() {
        let mut bytes = program(b"");
        let base = bytes.len() as u32;
        let mut archive = zip(&[Zipped::new("a.txt", b"first")]);
        let end = archive.len() - 22;
        let directory = archive.windows(4).position(|part| part == b"PK\x01\x02");
        for at in [directory.unwrap() + 42, end + 16] {
            let value = u32_at(&archive, at) + base;
            archive[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes.extend(archive);
        assert_eq!(listed(&bytes, true).unwrap()[0].header, u64::from(base));
        assert!(listed(&bytes, false).is_err());
    }

    /// The directory has to say what the entries say, and nothing follows.
    #[test]
    fn a_zip_that_does_not_agree_with_itself_is_refused() {
        let bytes = sample();
        let directory = bytes.windows(4).position(|part| part == b"PK\x01\x02");
        let directory = directory.unwrap();
        for at in [0, 27, 31, directory + 16, directory + 42, bytes.len() - 12] {
            let mut bytes = bytes.clone();
            bytes[at] ^= 1;
            let error = walked(&bytes).unwrap_err();
            assert!(
                matches!(error, ArchiveError::InvalidArchive(_)),
                "{at}: {error:?}"
            );
        }
        for length in (0..bytes.len()).step_by(7) {
            assert!(walked(&bytes[..length]).is_err(), "{length}");
        }
        assert!(walked(&[&bytes, b"x".as_slice()].concat()).is_err());
    }

    #[test]
    fn sizes_after_the_data_are_named() {
        let mut bytes = sample();
        bytes[6] |= 8;
        let error = walked(&bytes).unwrap_err();
        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    }

    #[test]
    fn entries_and_names_are_limited() {
        let bytes = sample();
        for limits in [
            ArchiveLimits {
                max_entries: 2,
                ..ArchiveLimits::default()
            },
            ArchiveLimits {
                max_metadata_bytes: 100,
                ..ArchiveLimits::default()
            },
        ] {
            let error = walk(&mut bytes.as_slice(), &limits, &mut |_| Ok(())).unwrap_err();
            assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
        }
    }

    /// Sizes in the ZIP64 fields, with the end records that go with them.
    #[test]
    fn zip64_sizes_are_read() {
        let mut extra = vec![1, 0, 16, 0];
        extra.extend(5_u64.to_le_bytes());
        extra.extend(5_u64.to_le_bytes());
        let fields = |signature: &[u8], extra: &[u8]| {
            let mut bytes = signature.to_vec();
            bytes.extend([45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            bytes.extend(crc32fast::hash(b"first").to_le_bytes());
            bytes.extend([0xff; 8]);
            bytes.extend([1, 0]);
            bytes.extend((extra.len() as u16).to_le_bytes());
            bytes
        };
        let mut bytes = fields(b"PK\x03\x04", &extra);
        bytes.push(b'a');
        bytes.extend(&extra);
        bytes.extend(b"first");
        bytes.extend(fields(b"PK\x01\x02\x2d\0", &extra));
        bytes.extend([0; 14]);
        bytes.push(b'a');
        bytes.extend(&extra);
        let end = [b"PK\x06\x06".as_slice(), &44_u64.to_le_bytes(), &[0; 44]].concat();
        bytes.extend(end);
        bytes.extend(b"PK\x06\x07");
        bytes.extend([0; 16]);
        bytes.extend(b"PK\x05\x06\0\0\0\0");
        bytes.extend([0xff; 12]);
        bytes.extend([0; 2]);
        let files = walked(&bytes).unwrap();
        assert_eq!((files[0].size, files[0].packed), (5, 5));
        // A size that no file can have ends the walk without memory for it.
        let at = bytes
            .windows(8)
            .position(|part| part == [5, 0, 0, 0, 0, 0, 0, 0]);
        let at = at.unwrap() + 8;
        bytes[at..at + 8].fill(0xff);
        assert!(matches!(
            walked(&bytes),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
}
