//! FILE records and INDX blocks both replace the end of each sector with
//! a sequence number. Check every one before decoding any attribute. A file
//! whose attributes do not fit in one record has a list of the others.
use super::runs::{Extent, Runs};
use super::{ArchiveError, Index, Master, Shape, bad, le16, le32, le64, number, text};

pub(super) const LIST: u32 = 0x20;
pub(super) const DATA: u32 = 0x80;
/// The blocks of the index of a folder.
pub(super) const INDEX: u32 = 0xa0;

/// The longest attribute list Windows writes.
const MAX_LIST: u64 = 256 * 1024;

/// Undo the replacement in `bytes`, and return where the header ends. The
/// sequence cannot start before `least`.
pub(super) fn restore(
    shape: &Shape,
    bytes: &mut [u8],
    kind: &[u8; 4],
    least: usize,
) -> Result<usize, ArchiveError> {
    if &bytes[..4] != kind {
        return Err(bad(match &bytes[..4] {
            b"BAAD" => "Windows marked the record as bad",
            _ => "a record has no signature",
        }));
    }
    let off = le16(bytes, 4) as usize;
    let count = le16(bytes, 6) as usize;
    let end = off + 2 * count;
    // The steps are 512 bytes also on disks with larger sectors.
    let step = [512, shape.sector as usize]
        .into_iter()
        .find(|step| count == 1 + bytes.len() / step)
        .ok_or_else(|| bad("a record has a wrong update sequence"))?;
    if off < least || !off.is_multiple_of(2) || end > step - 2 {
        return Err(bad("a record has a wrong update sequence"));
    }
    let key = le16(bytes, off);
    for i in 1..count {
        let at = i * step - 2;
        if le16(bytes, at) != key {
            return Err(bad("a record was written only in part (update sequence)"));
        }
        bytes.copy_within(off + 2 * i..off + 2 * i + 2, at);
    }
    Ok(end)
}

/// An attribute as its record has it.
struct Attribute {
    kind: u32,
    name: String,
    bytes: Vec<u8>,
}

impl Attribute {
    fn first(&self) -> u64 {
        if self.bytes[8] == 0 {
            0
        } else {
            le64(&self.bytes, 16)
        }
    }

    fn length(&self) -> u64 {
        if self.bytes[8] == 0 {
            le32(&self.bytes, 16)
        } else {
            le64(&self.bytes, 48)
        }
    }

    fn value(&self) -> Result<&[u8], ArchiveError> {
        let (len, at) = (le32(&self.bytes, 16), le16(&self.bytes, 20) as usize);
        self.bytes
            .get(at..at.saturating_add(len as usize))
            .ok_or_else(|| bad("an attribute is longer than its record"))
    }
}

struct Record {
    /// The number of the record with its sequence number.
    reference: u64,
    /// The record that this one continues, or 0.
    base: u64,
    directory: bool,
    attributes: Vec<Attribute>,
}

impl Record {
    fn parse(shape: &Shape, id: u64, mut bytes: Vec<u8>) -> Result<Self, ArchiveError> {
        let reserved = restore(shape, &mut bytes, b"FILE", 40)?;
        // Before NTFS 3.1 a record did not have its own number.
        if le16(&bytes, 4) >= 48 && le32(&bytes, 44) != id & 0xffff_ffff {
            return Err(bad("a file record has the number of another one"));
        }
        let flags = le16(&bytes, 22);
        if flags & 1 == 0 {
            return Err(bad("the file record is marked as deleted"));
        }
        let mut at = le16(&bytes, 20) as usize;
        let limit = le32(&bytes, 24) as usize;
        if limit > bytes.len() || at < reserved || !at.is_multiple_of(8) {
            return Err(bad("a file record has wrong sizes"));
        }
        let area = &bytes[..limit];
        let mut attributes = Vec::new();
        while at + 4 <= limit && le32(area, at) != 0xffff_ffff {
            let wrong = || bad("an attribute has a wrong length");
            if at + 24 > limit {
                return Err(wrong());
            }
            let len = le32(area, at + 4) as usize;
            if len < 24 || !len.is_multiple_of(8) || len > limit - at {
                return Err(wrong());
            }
            let a = &area[at..at + len];
            if a[8] > 1 || a[8] == 1 && len < 64 {
                return Err(wrong());
            }
            let name = le16(a, 10) as usize;
            let name = a
                .get(name..name + 2 * usize::from(a[9]))
                .ok_or_else(|| bad("an attribute has a wrong name"))?;
            attributes.push(Attribute {
                kind: le32(a, 0) as u32,
                name: text(name),
                bytes: a.to_vec(),
            });
            at += len;
        }
        Ok(Self {
            reference: (le16(&bytes, 16) << 48) | id,
            base: le64(&bytes, 32),
            directory: flags & 2 != 0,
            attributes,
        })
    }
}

/// The value of an attribute.
pub(super) enum Stream {
    Inline(Vec<u8>),
    Mapped(Runs),
}

impl Stream {
    pub fn len(&self) -> u64 {
        match self {
            Self::Inline(bytes) => bytes.len() as u64,
            Self::Mapped(runs) => runs.size,
        }
    }

    /// Check that the image has all of its clusters.
    pub fn present(&self, shape: &Shape) -> Result<(), ArchiveError> {
        match self {
            Self::Inline(_) => Ok(()),
            Self::Mapped(runs) => runs.present(shape),
        }
    }

    /// A small value as a whole.
    pub fn bytes(
        self,
        ix: &mut Index<'_>,
        shape: &Shape,
        most: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        if self.len() > most {
            return Err(bad("an attribute is too long"));
        }
        match self {
            Self::Inline(bytes) => Ok(bytes),
            Self::Mapped(runs) => runs.read(ix, shape, 0, runs.size),
        }
    }
}

/// How the data of an attribute is stored.
#[derive(Clone, Copy)]
pub(super) struct Form {
    pub compression: u64,
    pub encrypted: bool,
}

/// Reads a record by its number.
type Read<'a> = dyn FnMut(&mut Index<'_>, u64) -> Result<Vec<u8>, ArchiveError> + 'a;

/// A file or folder: its record, and the attributes in other records.
pub(super) struct File {
    pub reference: u64,
    pub directory: bool,
    attributes: Vec<Attribute>,
    /// Attributes in records that cannot be read, with the first reason.
    lost: Vec<(u32, String)>,
    reason: Option<ArchiveError>,
}

impl File {
    /// The file in `bytes`, record `id`, without what other records hold.
    pub fn parse(shape: &Shape, id: u64, bytes: Vec<u8>) -> Result<Self, ArchiveError> {
        let record = Record::parse(shape, id, bytes)?;
        if record.base != 0 {
            return Err(bad("the record is a part of another file"));
        }
        Ok(Self {
            reference: record.reference,
            directory: record.directory,
            attributes: record.attributes,
            lost: Vec::new(),
            reason: None,
        })
    }

    /// Read record `id` and all that belongs to it.
    pub fn read(
        ix: &mut Index<'_>,
        shape: &Shape,
        master: &mut Master,
        id: u64,
    ) -> Result<Self, ArchiveError> {
        let bytes = master.record(ix, shape, id)?;
        let mut file = Self::parse(shape, id, bytes)?;
        file.collect(ix, shape, &mut |ix, id| master.record(ix, shape, id))?;
        Ok(file)
    }

    /// Follow the attribute list, if there is one. A record that cannot be
    /// read loses only its own attributes.
    pub fn collect(
        &mut self,
        ix: &mut Index<'_>,
        shape: &Shape,
        read: &mut Read<'_>,
    ) -> Result<(), ArchiveError> {
        let Some(list) = self.stream(ix, shape, LIST, "")? else {
            return Ok(());
        };
        let list = list.bytes(ix, shape, MAX_LIST)?;
        let mut done = vec![self.reference];
        let mut rest = &list[..];
        while rest.len() >= 26 {
            ix.check()?;
            let len = le16(rest, 4) as usize;
            let name = usize::from(rest[7]);
            let name = rest.get(name..name + 2 * usize::from(rest[6]));
            let (Some(name), true) = (name, (26..=rest.len()).contains(&len)) else {
                return Err(bad("its list of attributes is damaged"));
            };
            let (kind, name) = (le32(rest, 0) as u32, text(name));
            let (first, reference) = (le64(rest, 8), le64(rest, 16));
            rest = &rest[len..];
            if done.contains(&reference) {
                self.miss(kind, name, first);
                continue;
            }
            done.push(reference);
            // All of its records are in memory at the same time.
            ix.with_scratch(done.len() as u64 * shape.record, |_| Ok(()))?;
            let record = read(ix, number(reference))
                .and_then(|bytes| Record::parse(shape, number(reference), bytes))
                .and_then(|record| {
                    if record.reference != reference || record.base != self.reference {
                        return Err(bad("a record of its attributes belongs to another file"));
                    }
                    Ok(record)
                });
            match record {
                Ok(record) => self.attributes.extend(record.attributes),
                Err(error @ (ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))) => {
                    self.reason.get_or_insert(error);
                }
                Err(error) => return Err(error),
            }
            self.miss(kind, name, first);
        }
        Ok(())
    }

    /// Note an attribute that the list names and no record has.
    fn miss(&mut self, kind: u32, name: String, first: u64) {
        let has = |a: &Attribute| a.kind == kind && a.name == name && a.first() == first;
        if !self.attributes.iter().any(has) {
            self.lost.push((kind, name));
        }
    }

    /// The value of an attribute, `None` when the file has no such one.
    pub fn stream(
        &self,
        ix: &mut Index<'_>,
        shape: &Shape,
        kind: u32,
        name: &str,
    ) -> Result<Option<Stream>, ArchiveError> {
        if self.lost.iter().any(|(k, n)| *k == kind && n == name) {
            return Err(self
                .reason
                .clone()
                .unwrap_or_else(|| bad("a part of its attributes is missing")));
        }
        let mut parts = Vec::new();
        for a in self.all(kind).filter(|a| a.name == name) {
            if a.bytes[8] == 0 {
                return Ok(Some(Stream::Inline(a.value()?.to_vec())));
            }
            parts.push(Extent::decode(ix, &a.bytes)?);
        }
        if parts.is_empty() {
            return Ok(None);
        }
        let runs = Runs::join(shape, parts)?.complete()?;
        Ok(Some(Stream::Mapped(runs)))
    }

    /// The attributes that have clusters of their own, each once.
    pub fn mapped(&self) -> Vec<(u32, String)> {
        self.attributes
            .iter()
            .filter(|a| a.bytes[8] == 1 && a.first() == 0)
            .map(|a| (a.kind, a.name.clone()))
            .collect()
    }

    /// The parts of a map that the records at hand have, in any order.
    pub fn extents(&self, ix: &mut Index<'_>, kind: u32) -> Result<Vec<Extent>, ArchiveError> {
        self.all(kind)
            .filter(|a| a.name.is_empty() && a.bytes[8] == 1)
            .map(|a| Extent::decode(ix, &a.bytes))
            .collect()
    }

    fn all(&self, kind: u32) -> impl Iterator<Item = &Attribute> {
        self.attributes.iter().filter(move |a| a.kind == kind)
    }

    /// How a stream of data is stored.
    pub fn form(&self, name: &str) -> Form {
        let flags = self
            .all(DATA)
            .find(|a| a.name == name && a.first() == 0)
            .map_or(0, |a| le16(&a.bytes, 12));
        Form {
            compression: flags & 0xff,
            encrypted: flags & 0x4000 != 0,
        }
    }

    /// The size of a stream of data, `None` when the file has no such one.
    pub fn length(&self, name: &str) -> Option<u64> {
        let first = |a: &&Attribute| a.name == name && a.first() == 0;
        self.all(DATA).find(first).map(Attribute::length)
    }

    /// The names and sizes of its alternate data streams.
    pub fn streams(&self) -> Vec<(String, u64)> {
        self.all(DATA)
            .filter(|a| !a.name.is_empty() && a.first() == 0)
            .map(|a| (a.name.clone(), a.length()))
            .collect()
    }

    /// The resident values of `kind`, such as the names of a file.
    pub fn values(&self, kind: u32) -> impl Iterator<Item = &[u8]> {
        self.all(kind)
            .filter(|a| a.bytes[8] == 0)
            .filter_map(|a| a.value().ok())
    }
}
