//! The headers and the directory of a CHM file, ported from chm-rs 0.3.0
//! (Apache-2.0); see `docs/reference/chm-rs-reuse.md`. The layout and its
//! checks are chm-rs's. The pages are read one at a time here, within the
//! limits on entries and metadata.

use std::io::{Read, Seek, SeekFrom};

use sha2::{Digest, Sha256};

use super::invalid;
use crate::archive::provider::BudgetReader;
use crate::archive::{ArchiveError, ArchiveLimits, OpenPhase, OpenProgress, OpenProgressSink};

const SIGNATURE: &[u8; 4] = b"ITSF";
/// The header of version 3. Version 2 ends eight bytes earlier.
const HEADER: usize = 0x60;
const HEADER_2: usize = 0x58;
/// The header of the directory.
const DIRECTORY_HEADER: usize = 0x54;
/// The header of a page that lists files.
const PAGE_HEADER: usize = 0x14;
const LAST_PAGE: u32 = u32::MAX;
/// More than this is no version of the format but damage.
const HIGHEST_VERSION: u32 = 15;

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*field))
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(u64::from_le_bytes(*field))
}

/// Whether `prefix` starts a CHM file of any version. One that ArcForge
/// does not read is refused by name when it opens.
pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
        && u32_at(prefix, 4).is_some_and(|version| (1..=HIGHEST_VERSION).contains(&version))
}

/// Where the bytes of a file are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Section {
    Stored,
    Lzx,
    Other(u64),
}

/// One entry of the directory.
#[derive(Clone, Debug)]
pub(super) struct Record {
    pub name: Vec<u8>,
    pub section: Section,
    pub offset: u64,
    pub size: u64,
}

impl Record {
    /// Streams for the help viewer: `/#SYSTEM`, `/$OBJINST`,
    /// `::DataSpace/NameList` and others. chm-rs also counts every name
    /// without a slash at its start. Here such a name is listed, so that
    /// nothing in a strange file goes unseen.
    pub(super) fn is_internal(&self) -> bool {
        matches!(
            self.name.as_slice(),
            [b'/', b'#' | b'$', ..] | [b':', b':', ..]
        )
    }
}

#[derive(Debug)]
pub(super) struct Contents {
    pub version: u32,
    /// The Windows language ID of the program that wrote the file.
    pub language: u32,
    /// Where section 0 starts, which every offset of [`Section::Stored`]
    /// counts from.
    pub data_at: u64,
    pub records: Vec<Record>,
    pub revision: String,
}

/// Read `bytes` at `at`, which must be inside the file.
pub(super) fn read_at(
    reader: &mut BudgetReader,
    at: u64,
    bytes: &mut [u8],
    what: &str,
) -> Result<(), ArchiveError> {
    let inside = at
        .checked_add(bytes.len() as u64)
        .is_some_and(|end| end <= reader.len());
    if !inside {
        return Err(invalid(format!("{what} goes on past the end of the file")));
    }
    reader.seek(SeekFrom::Start(at))?;
    reader.read_exact(bytes)?;
    Ok(())
}

/// Read the headers and every page of the directory.
pub(super) fn read(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
    progress: &OpenProgressSink,
) -> Result<Contents, ArchiveError> {
    let length = reader.len();
    let mut hash = Sha256::new();
    hash.update(b"ArcForge CHM v1");
    hash.update(length.to_le_bytes());

    let mut header = [0; HEADER];
    read_at(reader, 0, &mut header[..HEADER_2], "the header")?;
    let word = |bytes: &[u8], at| u32_at(bytes, at).unwrap_or_default();
    let long = |bytes: &[u8], at| u64_at(bytes, at).unwrap_or_default();
    if !recognizes(&header) {
        return Err(invalid("it has no valid header"));
    }
    let version = word(&header, 4);
    let header_len = word(&header, 8) as usize;
    let directory_at = long(&header, 0x48);
    let directory_len = long(&header, 0x50);
    let directory_end = directory_at
        .checked_add(directory_len)
        .filter(|&end| end <= length)
        .ok_or_else(|| invalid("its directory goes on past the end of the file"))?;
    let data_at = match version {
        2 if header_len >= HEADER_2 => directory_end,
        3 if header_len >= HEADER => {
            read_at(reader, 0, &mut header, "the header")?;
            long(&header, HEADER_2)
        }
        2 | 3 => return Err(invalid("its header is too short")),
        _ => {
            return Err(ArchiveError::Unsupported(format!(
                "the CHM file has version {version}, and ArcForge reads versions 2 and 3"
            )));
        }
    };
    if directory_at < header_len as u64 || data_at > length {
        return Err(invalid("its header points outside the file"));
    }
    hash.update(header);

    let mut directory = [0; DIRECTORY_HEADER];
    if directory_len < directory.len() as u64 {
        return Err(invalid("its directory is too short"));
    }
    read_at(reader, directory_at, &mut directory, "the directory")?;
    hash.update(directory);
    if &directory[..4] != b"ITSP"
        || word(&directory, 4) != 1
        || word(&directory, 8) as usize != DIRECTORY_HEADER
    {
        return Err(invalid("its directory has no valid header"));
    }
    let page_len = word(&directory, 0x10) as usize;
    let pages = word(&directory, 0x2c);
    // The tables at the end of a page have offsets of 16 bits.
    if !(PAGE_HEADER + 2..=0x1_0000).contains(&page_len)
        || u64::from(pages) * page_len as u64 > directory_len - directory.len() as u64
    {
        return Err(invalid("the pages of its directory do not fit in it"));
    }

    let mut contents = Contents {
        version,
        language: word(&header, 0x14),
        data_at,
        records: Vec::new(),
        revision: String::new(),
    };
    let mut page = vec![0; page_len];
    let mut metadata = 0_u64;
    let mut index = word(&directory, 0x20);
    let mut seen = 0;
    while index != LAST_PAGE {
        // A chain longer than the directory has pages leads back to itself.
        if index >= pages || seen == pages {
            return Err(invalid(
                "the pages of its directory are not linked correctly",
            ));
        }
        seen += 1;
        let at = directory_at + DIRECTORY_HEADER as u64 + u64::from(index) * page_len as u64;
        read_at(reader, at, &mut page, "the directory")?;
        hash.update(&page);
        read_page(&page, &mut contents.records, |records, name| {
            metadata += (size_of::<Record>() + name) as u64;
            if records as u64 > limits.max_entries {
                return Err(ArchiveError::LimitExceeded("CHM entry count".into()));
            }
            if metadata > limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded("CHM directory bytes".into()));
            }
            Ok(())
        })?;
        index = word(&page, 0x10);
        progress.report(OpenProgress {
            entries: contents.records.len() as u64,
            ..OpenProgress::bytes(
                OpenPhase::Reading,
                u64::from(seen) * page_len as u64,
                Some(u64::from(pages) * page_len as u64),
            )
        });
    }
    contents.revision = format!("{:x}", hash.finalize());
    Ok(contents)
}

/// Add the entries of a page. `allow` gets their number so far and the
/// length of the last name.
fn read_page(
    page: &[u8],
    records: &mut Vec<Record>,
    mut allow: impl FnMut(usize, usize) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let damaged = || invalid("a page of its directory is damaged");
    if !page.starts_with(b"PMGL") {
        return Err(damaged());
    }
    let free = u32_at(page, 4).ok_or_else(damaged)? as usize;
    let count = page
        .last_chunk()
        .map_or(0, |last| u16::from_le_bytes(*last));
    let end = page.len().checked_sub(free).ok_or_else(damaged)?;
    if free < 2 || end < PAGE_HEADER {
        return Err(damaged());
    }
    let mut data = &page[PAGE_HEADER..end];
    for _ in 0..count {
        let length =
            usize::try_from(number(&mut data).ok_or_else(damaged)?).map_err(|_| damaged())?;
        let (name, rest) = data
            .split_at_checked(length)
            .filter(|(name, _)| !name.is_empty() && !name.contains(&0))
            .ok_or_else(damaged)?;
        data = rest;
        let section = match number(&mut data).ok_or_else(damaged)? {
            0 => Section::Stored,
            1 => Section::Lzx,
            other => Section::Other(other),
        };
        let offset = number(&mut data).ok_or_else(damaged)?;
        let size = number(&mut data).ok_or_else(damaged)?;
        offset.checked_add(size).ok_or_else(damaged)?;
        allow(records.len() + 1, name.len())?;
        records.push(Record {
            name: name.to_vec(),
            section,
            offset,
            size,
        });
    }
    if data.is_empty() {
        Ok(())
    } else {
        Err(damaged())
    }
}

/// A number of seven bits a byte, the most significant first. The top bit
/// says that another byte follows.
fn number(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0_u64;
    for _ in 0..10 {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value = value.checked_mul(128)? | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}
