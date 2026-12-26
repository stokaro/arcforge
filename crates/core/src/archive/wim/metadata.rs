//! The metadata resource of one image: its security descriptors and its tree
//! of directory entries.
//!
//! The security data comes first, then the root entry on the next 8-byte
//! boundary. An entry with children gives the place of its first child. The
//! children follow one another, each with its extra streams and on an 8-byte
//! boundary, until an entry of length 0.
//!
//! The layout is checked as it is walked. Each entry is read once: a list
//! that leads back to itself, or two folders whose lists meet, end the read
//! with an error. So the entries and their streams never take more than a
//! small multiple of the metadata's bytes.
//!
//! The entry layout follows burnout-wim 3.4.1 (MIT, Stiven Gjekaj);
//! `docs/burnout-wim-reuse.md` lists the changes.

use std::collections::HashSet;
use std::sync::Arc;

use super::super::ArchiveError;
use super::blobs::{NO_HASH, Sha1Hash};
use super::header::{u16_at, u32_at, u64_at};

/// The fixed part of an entry, before its names.
pub(super) const ENTRY_FIXED: usize = 0x66;
/// The fixed part of an extra stream, before its name.
pub(super) const STREAM_FIXED: usize = 0x26;
/// The fewest bytes an entry takes, with the padding after it.
const ENTRY_LEAST: usize = (ENTRY_FIXED + 7) & !7;
/// The deepest tree read. A Windows path has at most 32,767 characters, and
/// each level takes two of them.
const MAX_DEPTH: usize = 1024;

pub(super) const READ_ONLY: u32 = 0x1;
pub(super) const DIRECTORY: u32 = 0x10;
pub(super) const ARCHIVE: u32 = 0x20;
pub(super) const REPARSE_POINT: u32 = 0x400;
pub(super) const ENCRYPTED: u32 = 0x4000;

pub(in crate::archive) const SYMLINK_TAG: u32 = 0xA000_000C;
pub(in crate::archive) const JUNCTION_TAG: u32 = 0xA000_0003;
const NAME_SURROGATE: u32 = 0x2000_0000;

/// A stream of a file besides its main one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Stream {
    /// UTF-16 code units, empty for the file's own data.
    pub name: Box<[u16]>,
    pub hash: Sha1Hash,
}

/// One file or folder of an image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Dentry {
    /// Where the entry is in the metadata resource.
    pub at: u64,
    /// The entry's index of the folder that holds it; the root's is its own.
    pub parent: usize,
    /// How many folders hold it: 0 for the root.
    pub depth: usize,
    /// UTF-16 code units, which need not be valid UTF-16.
    pub name: Box<[u16]>,
    pub short_name: Box<[u16]>,
    pub attributes: u32,
    pub security: Option<u32>,
    /// FILETIME values: 100 ns steps since 1601.
    pub created: u64,
    pub accessed: u64,
    pub written: u64,
    /// The hash of the main stream, or zeros.
    pub hash: Sha1Hash,
    /// The reparse tag, for a reparse point.
    pub reparse: Option<u32>,
    /// Entries that share a value other than 0 are links of one file.
    pub links: u64,
    pub streams: Box<[Stream]>,
}

impl Dentry {
    pub(super) fn is_directory(&self) -> bool {
        self.attributes & DIRECTORY != 0
    }

    /// Whether the entry stands for another file or folder, as a symbolic
    /// link or a junction does: bit 29 of a reparse tag says so.
    pub(super) fn is_link(&self) -> bool {
        self.reparse.is_some_and(|tag| tag & NAME_SURROGATE != 0)
    }

    /// The data of the file: the main stream, or the unnamed extra stream a
    /// writer uses when the file has named ones. For a reparse point this is
    /// its reparse data.
    pub(super) fn data(&self) -> Option<Sha1Hash> {
        if self.hash != NO_HASH {
            return Some(self.hash);
        }
        self.streams
            .iter()
            .find(|stream| stream.name.is_empty() && stream.hash != NO_HASH)
            .map(|stream| stream.hash)
    }

    /// Every hash the entry names, once for each place that names one.
    pub(super) fn references(&self) -> impl Iterator<Item = Sha1Hash> {
        std::iter::once(self.hash)
            .chain(self.streams.iter().map(|stream| stream.hash))
            .filter(|hash| *hash != NO_HASH)
    }

    /// The alternate data streams.
    pub(super) fn named_streams(&self) -> impl Iterator<Item = &Stream> {
        self.streams.iter().filter(|stream| !stream.name.is_empty())
    }
}

/// The metadata of one image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Metadata {
    pub security: Arc<[Box<[u8]>]>,
    /// The root first, then each folder before what it holds.
    pub entries: Vec<Dentry>,
}

pub(super) fn align8(at: usize) -> usize {
    at.saturating_add(7) & !7
}

fn bad(reason: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(reason.to_string())
}

/// Security descriptors as the image stores them.
pub(super) type Descriptors = Vec<Box<[u8]>>;

/// The security descriptors, and where the security data ends.
pub(super) fn security_data(bytes: &[u8]) -> Result<(Descriptors, usize), ArchiveError> {
    if bytes.len() < 8 {
        return Err(bad("the metadata ends inside its security data"));
    }
    let total = u32_at(bytes, 0) as usize;
    let count = u32_at(bytes, 4) as usize;
    // Some writers record 0 for security data without descriptors.
    if total == 0 && count == 0 {
        return Ok((Vec::new(), 8));
    }
    if total < 8 || total > bytes.len() || count > (total - 8) / 8 {
        return Err(bad(format!(
            "the security data gives {count} descriptors in {total} bytes"
        )));
    }
    let mut at = 8 + 8 * count;
    let mut descriptors = Vec::with_capacity(count);
    for index in 0..count {
        let end = usize::try_from(u64_at(bytes, 8 + 8 * index))
            .ok()
            .and_then(|size| at.checked_add(size))
            .filter(|end| *end <= total)
            .ok_or_else(|| {
                bad(format!(
                    "security descriptor {index} ends past the security data"
                ))
            })?;
        descriptors.push(bytes[at..end].into());
        at = end;
    }
    Ok((descriptors, total))
}

fn units(bytes: &[u8]) -> Box<[u16]> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect()
}

/// An entry as stored, with where its first child and the entry after it are.
pub(super) struct Read {
    pub entry: Dentry,
    pub children: u64,
    pub next: usize,
}

/// The entry at `at`, or `None` for the end of a list.
pub(super) fn read_entry(bytes: &[u8], at: usize) -> Result<Option<Read>, ArchiveError> {
    let fault = |what: String| bad(format!("the directory entry at byte {at} {what}"));
    let rest = bytes
        .get(at..)
        .filter(|rest| rest.len() >= 8)
        .ok_or_else(|| fault("is past the end of the metadata".into()))?;
    let length = u64_at(rest, 0);
    if length <= 8 {
        return Ok(None);
    }
    let entry = usize::try_from(length)
        .ok()
        .filter(|length| *length >= ENTRY_FIXED)
        .and_then(|length| rest.get(..length))
        .ok_or_else(|| fault(format!("has a length of {length} bytes")))?;
    let attributes = u32_at(entry, 0x08);
    let reparse = attributes & REPARSE_POINT != 0;
    let (short_bytes, name_bytes) = (
        usize::from(u16_at(entry, 0x62)),
        usize::from(u16_at(entry, 0x64)),
    );
    // Each name has a NUL after it that its length leaves out.
    let after = |bytes: usize| if bytes == 0 { 0 } else { bytes + 2 };
    let short_at = ENTRY_FIXED + after(name_bytes);
    if name_bytes % 2 != 0
        || short_bytes % 2 != 0
        || short_at + short_bytes > entry.len()
        || ENTRY_FIXED + name_bytes > entry.len()
    {
        return Err(fault(format!(
            "has names of {name_bytes} and {short_bytes} bytes, which do not fit in it"
        )));
    }
    let count = usize::from(u16_at(entry, 0x60));
    let mut next = align8(at + entry.len());
    let mut streams = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let stream = bytes
            .get(next..)
            .filter(|rest| rest.len() >= STREAM_FIXED)
            .and_then(|rest| {
                let length = usize::try_from(u64_at(rest, 0)).ok()?;
                rest.get(..length)
            })
            .filter(|stream| {
                stream.len() >= STREAM_FIXED
                    && STREAM_FIXED + usize::from(u16_at(stream, 0x24)) <= stream.len()
            })
            .ok_or_else(|| fault("has an extra stream that does not fit in the metadata".into()))?;
        let name_bytes = usize::from(u16_at(stream, 0x24));
        streams.push(Stream {
            name: units(&stream[STREAM_FIXED..STREAM_FIXED + name_bytes]),
            hash: stream[0x10..0x24].try_into().expect("twenty bytes"),
        });
        next = align8(next + stream.len());
    }
    let security = u32_at(entry, 0x0c);
    Ok(Some(Read {
        children: u64_at(entry, 0x10),
        next,
        entry: Dentry {
            at: at as u64,
            parent: 0,
            depth: 0,
            name: units(&entry[ENTRY_FIXED..ENTRY_FIXED + name_bytes]),
            short_name: units(&entry[short_at..short_at + short_bytes]),
            attributes,
            security: (security != u32::MAX).then_some(security),
            created: u64_at(entry, 0x28),
            accessed: u64_at(entry, 0x30),
            written: u64_at(entry, 0x38),
            hash: entry[0x40..0x54].try_into().expect("twenty bytes"),
            reparse: reparse.then(|| u32_at(entry, 0x58)),
            links: if reparse { 0 } else { u64_at(entry, 0x58) },
            streams: streams.into(),
        },
    }))
}

/// A folder whose list is being read.
struct Level {
    folder: usize,
    at: usize,
}

/// Read the metadata of one image from its decoded bytes. `progress` hears how
/// many entries have been read.
pub(super) fn parse(
    bytes: &[u8],
    cancel: &dyn Fn() -> Result<(), ArchiveError>,
    progress: &mut dyn FnMut(usize) -> Result<(), ArchiveError>,
) -> Result<Metadata, ArchiveError> {
    let (security, end) = security_data(bytes)?;
    let root_at = align8(end);
    let root = read_entry(bytes, root_at)?.ok_or_else(|| bad("the metadata has no root folder"))?;
    if !root.entry.is_directory() {
        return Err(bad("the root of the image is not a folder"));
    }
    let most = bytes.len() / ENTRY_LEAST;
    let offset = |children: u64| {
        usize::try_from(children)
            .ok()
            .filter(|at| *at < bytes.len())
            .ok_or_else(|| {
                bad(format!(
                    "a folder's list starts at byte {children}, past the end"
                ))
            })
    };
    let mut levels = Vec::new();
    if root.children != 0 {
        levels.push(Level {
            folder: 0,
            at: offset(root.children)?,
        });
    }
    let mut entries = vec![root.entry];
    // Where each entry was read. A list that another folder's list reaches
    // would be read again for every folder that lists it, with all of its
    // streams.
    let mut read_at = HashSet::from([root_at]);
    while let Some(level) = levels.last_mut() {
        let at = level.at;
        let Some(read) = read_entry(bytes, at)? else {
            levels.pop();
            continue;
        };
        if !read_at.insert(at) {
            return Err(bad(format!(
                "the directory entry at byte {at} is listed a second time: a list is used twice or leads back to itself"
            )));
        }
        if entries.len() >= most {
            return Err(bad(format!(
                "the folders list more than the {most} entries the metadata has room for: a list is used twice or leads back to itself"
            )));
        }
        if entries.len().is_multiple_of(1024) {
            cancel()?;
            progress(entries.len())?;
        }
        level.at = read.next;
        let folder = level.folder;
        let mut entry = read.entry;
        entry.parent = folder;
        entry.depth = entries[folder].depth + 1;
        check_name(&entry)?;
        let index = entries.len();
        let holds = entry.is_directory() && !entry.is_link();
        entries.push(entry);
        if read.children != 0 {
            if !holds {
                return Err(bad(format!(
                    "the directory entry at byte {} lists files and is not a folder",
                    entries[index].at
                )));
            }
            if levels.len() >= MAX_DEPTH {
                return Err(bad(format!(
                    "the folders nest deeper than {MAX_DEPTH} levels"
                )));
            }
            levels.push(Level {
                folder: index,
                at: offset(read.children)?,
            });
        }
    }
    Ok(Metadata {
        security: security.into(),
        entries,
    })
}

/// Refuse a name that is not one component of a path on Windows.
fn check_name(entry: &Dentry) -> Result<(), ArchiveError> {
    let dots: &[u16] = &[0x2e, 0x2e];
    if entry.name.is_empty()
        || *entry.name == dots[..1]
        || *entry.name == *dots
        || entry
            .name
            .iter()
            .any(|unit| matches!(unit, 0 | 0x2f | 0x5c))
    {
        return Err(bad(format!(
            "the directory entry at byte {} has the name {:?}, which is not a file name",
            entry.at,
            String::from_utf16_lossy(&entry.name)
        )));
    }
    Ok(())
}
