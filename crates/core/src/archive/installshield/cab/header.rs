//! The list of files of a set: a descriptor and a table, in `data1.hdr` or,
//! in sets from before version 5, at the start of `data1.cab`. The layout
//! follows twogood/unshield (MIT); see `docs/reference/installshield.md`.

use std::io::{Read, Seek, SeekFrom};

use sha2::{Digest, Sha256};

use super::super::invalid;
use crate::archive::members::CHUNK;
use crate::archive::provider::BudgetReader;
use crate::archive::{ArchiveError, ArchiveLimits};

pub(super) const SIGNATURE: &[u8; 4] = b"ISc(";
/// What every file of a set starts with.
pub(super) const COMMON: usize = 20;
/// Bytes, or units of UTF-16. Longer than any path of Windows.
const MAX_NAME: usize = 1024;
/// The descriptor has this many lists of file groups.
const GROUP_LISTS: usize = 71;
const GROUP_LISTS_AT: usize = 0x3e;
/// Real sets have less than a hundred.
const MAX_GROUPS: usize = 4096;
/// A record from version 6 on.
const RECORD: usize = 0x57;

/// The file goes on in the next volume.
pub(super) const SPLIT: u16 = 1;
/// Its bytes are changed in a way that needs no key.
pub(super) const OBFUSCATED: u16 = 2;
pub(super) const COMPRESSED: u16 = 4;
/// A record of a file that is not in the set.
const INVALID: u16 = 8;
const KNOWN: u16 = SPLIT | OBFUSCATED | COMPRESSED | INVALID;
/// The data is that of an earlier record.
const LINK_PREVIOUS: u8 = 1;

/// What every file of a set starts with.
#[derive(Clone, Copy, Debug)]
pub(super) struct Common {
    pub version: u32,
    descriptor: u32,
    size: u32,
}

impl Common {
    pub(super) fn parse(head: &[u8]) -> Option<Self> {
        let head = head.get(..COMMON).filter(|h| h.starts_with(SIGNATURE))?;
        Some(Self {
            version: u32_at(head, 4)?,
            descriptor: u32_at(head, 12)?,
            size: u32_at(head, 16)?,
        })
    }

    /// Whether the file has the list of files. A volume of a set of version
    /// 5 or later does not.
    pub(super) fn has_list(self) -> bool {
        self.size != 0
    }

    /// The version of InstallShield. Versions before 5 give 0.
    pub(super) fn major(self) -> u32 {
        match self.version >> 24 {
            1 => (self.version >> 12) & 0xf,
            2 | 4 => (self.version & 0xffff) / 100,
            _ => 0,
        }
    }
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub(super) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    array(bytes, at).map(u16::from_le_bytes)
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    array(bytes, at).map(u32::from_le_bytes)
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    array(bytes, at).map(u64::from_le_bytes)
}

/// Where the data of a file is, and what it should be.
#[derive(Clone, Debug)]
pub(super) struct Data {
    /// The record the data belongs to, which volumes count by.
    pub index: u32,
    pub flags: u16,
    pub size: u64,
    pub packed: u64,
    pub offset: u64,
    pub md5: Option<[u8; 16]>,
    /// The volume it starts in. `None` before version 6, whose volumes say
    /// which files they have.
    pub volume: Option<u16>,
}

impl Data {
    /// The bytes it takes in the volumes.
    pub(super) fn stored(&self) -> u64 {
        if self.flags & COMPRESSED == 0 {
            self.size
        } else {
            self.packed
        }
    }

    pub(super) fn unknown_flags(&self) -> u16 {
        self.flags & !KNOWN
    }
}

#[derive(Debug)]
struct Record {
    data: Data,
    name: u32,
    directory: u16,
    attributes: u32,
    date: u16,
    time: u16,
    previous: Option<u32>,
}

/// A file as the list describes it.
#[derive(Debug)]
pub(super) struct Listed {
    pub at: u64,
    /// Its folder and its name, with a backslash between them.
    pub path: Vec<u8>,
    pub group: Option<u32>,
    pub attributes: u32,
    pub date: u16,
    pub time: u16,
    pub data: Data,
}

/// A set of files that is installed together.
#[derive(Debug)]
struct Group {
    name: Vec<u8>,
    first: u32,
    last: u32,
}

/// What the list holds.
#[derive(Debug, Default)]
pub(super) struct Contents {
    pub files: Vec<Listed>,
    pub groups: Vec<Vec<u8>>,
    /// Records that name no file or no data.
    pub placeholders: u64,
    pub damage: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Header {
    pub common: Common,
    pub major: u32,
    /// How many records the list has, with those that are not files.
    pub files: u32,
    /// The descriptor and the table after it.
    bytes: Vec<u8>,
    /// Where `bytes` start in the file, and the table in `bytes`.
    at: u64,
    table: usize,
    directories: u32,
    records: usize,
}

impl Header {
    /// Read the list from a file that has one.
    pub(super) fn read(
        reader: &mut BudgetReader,
        common: Common,
        limits: &ArchiveLimits,
        hash: &mut Sha256,
    ) -> Result<Self, ArchiveError> {
        let at = u64::from(common.descriptor);
        let room = reader.len().saturating_sub(at);
        let size = u64::from(common.size);
        if at < COMMON as u64 || size > room {
            return Err(invalid("its list of files lies outside the file"));
        }
        let mut bytes = Vec::new();
        reader.seek(SeekFrom::Start(at))?;
        read_to(reader, &mut bytes, size, limits)?;
        let field = |bytes: &[u8], at| {
            u32_at(bytes, at).ok_or_else(|| invalid("its descriptor is too short"))
        };
        let table = u64::from(field(&bytes, 0x0c)?);
        let end = table + u64::from(field(&bytes, 0x14)?);
        if end > room {
            return Err(invalid("its table of files ends outside the file"));
        }
        read_to(reader, &mut bytes, end.max(size), limits)?;
        hash.update(at.to_le_bytes());
        hash.update(&bytes);
        let header = Self {
            common,
            major: common.major(),
            directories: field(&bytes, 0x1c)?,
            files: field(&bytes, 0x28)?,
            records: field(&bytes, 0x2c)? as usize,
            table: table as usize,
            at,
            bytes,
        };
        // Each file takes at least the four bytes of its offset.
        let rows = u64::from(header.files) + u64::from(header.directories);
        if rows * 4 > header.bytes.len() as u64 {
            return Err(invalid("it counts more files than its table can hold"));
        }
        if u64::from(header.files) > limits.max_entries {
            return Err(ArchiveError::LimitExceeded(
                "InstallShield entry count".into(),
            ));
        }
        Ok(header)
    }

    /// From version 17 on, names are UTF-16. Before, they are bytes in the
    /// code page of the system that built the set, which is not recorded.
    pub(super) fn unicode(&self) -> bool {
        self.major >= 17
    }

    /// The bytes from `at` in the table.
    fn row(&self, at: u32) -> Option<&[u8]> {
        self.bytes.get(self.table.checked_add(at as usize)?..)
    }

    /// The offset in slot `index` of the table: first those of the names of
    /// the folders and then, before version 6, those of the records.
    fn slot(&self, index: usize) -> Option<u32> {
        u32_at(self.bytes.get(self.table..)?, index.checked_mul(4)?)
    }

    /// The name at the start of `bytes`, with UTF-16 as UTF-8.
    fn name(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        if !self.unicode() {
            let end = bytes.iter().take(MAX_NAME + 1).position(|&b| b == 0)?;
            return Some(bytes[..end].to_vec());
        }
        let (units, _) = bytes.as_chunks::<2>();
        let units: Vec<u16> = units
            .iter()
            .take(MAX_NAME + 1)
            .map(|&unit| u16::from_le_bytes(unit))
            .collect();
        let end = units.iter().position(|&unit| unit == 0)?;
        Some(String::from_utf16_lossy(&units[..end]).into_bytes())
    }

    fn record(&self, index: u32) -> Option<(u64, Record)> {
        let of = |row: &[u8]| self.at + (self.bytes.len() - row.len()) as u64;
        let index_at = index as usize;
        if self.major <= 5 {
            let slot = self.slot(self.directories as usize + index_at)?;
            let row = self.row(slot)?;
            let md5 = match self.major {
                5 => Some(array(row, 42)?),
                _ => None,
            };
            let record = Record {
                name: u32_at(row, 0)?,
                directory: u16_at(row, 4)?,
                attributes: u32_at(row, 18)?,
                date: u16_at(row, 22)?,
                time: u16_at(row, 26)?,
                previous: None,
                data: Data {
                    index,
                    flags: u16_at(row, 8)?,
                    size: u32_at(row, 10)?.into(),
                    packed: u32_at(row, 14)?.into(),
                    offset: u32_at(row, 38)?.into(),
                    md5: md5.filter(|sum| sum.iter().any(|&byte| byte != 0)),
                    volume: None,
                },
            };
            return Some((of(row), record));
        }
        let at = index_at.checked_mul(RECORD)?.checked_add(self.records)?;
        let row = self.row(u32::try_from(at).ok()?)?;
        let linked = row.get(84)? & LINK_PREVIOUS != 0;
        let record = Record {
            name: u32_at(row, 58)?,
            directory: u16_at(row, 62)?,
            attributes: u32_at(row, 64)?,
            date: u16_at(row, 68)?,
            time: u16_at(row, 70)?,
            previous: linked.then_some(u32_at(row, 76)?),
            data: Data {
                index,
                flags: u16_at(row, 0)?,
                size: u64_at(row, 2)?,
                packed: u64_at(row, 10)?,
                offset: u64_at(row, 18)?,
                md5: Some(array(row, 26)?).filter(|sum| sum.iter().any(|&byte| byte != 0)),
                volume: Some(u16_at(row, 85)?),
            },
        };
        Some((of(row), record))
    }

    /// Every file, in the order of the list. A damaged record is left out
    /// and named.
    pub(super) fn contents(
        &self,
        reader: &BudgetReader,
        limits: &ArchiveLimits,
    ) -> Result<Contents, ArchiveError> {
        let mut contents = Contents::default();
        let mut metadata = self.bytes.len() as u64;
        let mut charge = |count: usize| {
            metadata += count as u64;
            if metadata > limits.max_metadata_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "InstallShield table bytes".into(),
                ));
            }
            Ok(())
        };
        let groups = match self.groups() {
            Ok(groups) => groups,
            Err(problem) => {
                contents.damage.push(problem);
                Vec::new()
            }
        };
        let owners = self.owners(&groups);
        charge(8 * owners.len())?;
        // The record that has the data of each one. A link leads to an
        // earlier record, so a chain of them is followed one step at a time.
        let mut data: Vec<Option<Data>> = Vec::new();
        let mut damaged = 0_u64;
        for index in 0..self.files {
            if index % 1024 == 0 {
                reader.check()?;
            }
            let Some((at, record)) = self.record(index) else {
                damaged += 1;
                if damaged == 1 {
                    contents.damage.push(format!(
                        "the record of file {} lies outside the table",
                        index + 1
                    ));
                }
                data.push(None);
                continue;
            };
            let found = match record.previous {
                None => Some(record.data.clone()),
                Some(earlier) => data.get(earlier as usize).cloned().flatten(),
            };
            charge(size_of::<Option<Data>>())?;
            data.push(found.clone());
            if record.data.flags & INVALID != 0 || record.name == 0 || record.data.offset == 0 {
                contents.placeholders += 1;
                continue;
            }
            let listed = found
                .ok_or("a file links to no earlier one")
                .and_then(|found| {
                    let path = self.path(&record).ok_or("the name of a file is damaged")?;
                    Ok((found, path))
                });
            let (data, path) = match listed {
                Ok(listed) => listed,
                Err(problem) => {
                    damaged += 1;
                    if damaged == 1 {
                        contents.damage.push(format!("{problem}, at byte {at}"));
                    }
                    continue;
                }
            };
            charge(size_of::<Listed>() + path.len())?;
            contents.files.push(Listed {
                at,
                path,
                group: owners.get(index as usize).copied().filter(|&g| g != NONE),
                attributes: record.attributes,
                date: record.date,
                time: record.time,
                data,
            });
        }
        if damaged > 1 {
            contents
                .damage
                .push(format!("{} more records of files are damaged", damaged - 1));
        }
        contents.groups = groups.into_iter().map(|group| group.name).collect();
        Ok(contents)
    }

    fn path(&self, record: &Record) -> Option<Vec<u8>> {
        if u32::from(record.directory) >= self.directories {
            return None;
        }
        let mut path = self.name(self.row(self.slot(record.directory.into())?)?)?;
        let name = self.name(self.row(record.name)?)?;
        if !path.is_empty() {
            path.push(b'\\');
        }
        path.extend_from_slice(&name);
        Some(path)
    }

    /// The groups, from the lists the descriptor starts them in.
    fn groups(&self) -> Result<Vec<Group>, String> {
        let damaged = || "its list of file groups is damaged".to_owned();
        let mut groups = Vec::new();
        // Before version 6 the numbers of the files come later.
        let range = if self.major <= 5 { 0x4c } else { 0x16 };
        for list in 0..GROUP_LISTS {
            // The oldest descriptors can end before the lists.
            let Some(mut next) = u32_at(&self.bytes, GROUP_LISTS_AT + 4 * list) else {
                break;
            };
            while next != 0 {
                if groups.len() == MAX_GROUPS {
                    return Err(damaged());
                }
                let node = next as usize;
                let read = || {
                    let group = u32_at(&self.bytes, node.checked_add(4)?)? as usize;
                    let name = u32_at(&self.bytes, group)? as usize;
                    Some(Group {
                        name: self.name(self.bytes.get(name..)?)?,
                        first: u32_at(&self.bytes, group.checked_add(range)?)?,
                        last: u32_at(&self.bytes, group.checked_add(range + 4)?)?,
                    })
                };
                groups.push(read().ok_or_else(damaged)?);
                next = u32_at(&self.bytes, node + 8).ok_or_else(damaged)?;
            }
        }
        Ok(groups)
    }

    /// The group of each file. When two have the same file, the first does.
    fn owners(&self, groups: &[Group]) -> Vec<u32> {
        let mut owners = vec![NONE; self.files as usize];
        // The next file from each one on that has no group yet.
        let mut free: Vec<u32> = (0..=self.files).collect();
        for (number, group) in (0_u32..).zip(groups) {
            // A group without files has -1 for both.
            if group.first > group.last {
                continue;
            }
            let mut file = next_free(&mut free, group.first);
            while file < self.files && file <= group.last {
                owners[file as usize] = number;
                free[file as usize] = file + 1;
                file = next_free(&mut free, file + 1);
            }
        }
        owners
    }
}

/// A file without a group.
const NONE: u32 = u32::MAX;

fn next_free(free: &mut [u32], from: u32) -> u32 {
    let Some(mut at) = (free.len() as u32).checked_sub(1).map(|end| from.min(end)) else {
        return 0;
    };
    while free[at as usize] != at {
        let next = free[at as usize];
        free[at as usize] = free[next as usize];
        at = next;
    }
    at
}

/// Read on until `bytes` has `length` bytes, within the limit on metadata.
fn read_to(
    reader: &mut BudgetReader,
    bytes: &mut Vec<u8>,
    length: u64,
    limits: &ArchiveLimits,
) -> Result<(), ArchiveError> {
    if length > limits.max_metadata_bytes {
        return Err(ArchiveError::LimitExceeded(
            "InstallShield table bytes".into(),
        ));
    }
    let length = length as usize;
    while bytes.len() < length {
        let at = bytes.len();
        bytes.resize(length.min(at + CHUNK), 0);
        reader.read_exact(&mut bytes[at..])?;
    }
    Ok(())
}
