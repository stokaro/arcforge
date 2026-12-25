//! The headers of ACE. The layout is ported from acefile; see
//! `docs/reference/acefile.md`.

use sha2::{Digest, Sha256};

use super::blocks;
use crate::archive::ArchiveError;
use crate::archive::members::held::Held;
use crate::archive::provider::BudgetReader;

pub(super) const MAGIC: &[u8; 7] = b"**ACE**";
/// The CRC and the size before a header.
const BEFORE: usize = 4;
/// Its size has 16 bits.
pub(super) const LONGEST_HEADER: usize = BEFORE + u16::MAX as usize;
/// The fields of a main header before the text that a program adds.
const MAIN_FIELDS: usize = 27;

const TYPE_MAIN: u8 = 0;
const TYPE_FILE: u8 = 1;
/// A file with sizes of 64 bits.
const TYPE_FILE_64: u8 = 3;

const FLAG_DATA: u16 = 0x0001;
const FLAG_COMMENT: u16 = 0x0002;
const FLAG_64: u16 = 0x0004;
const FLAG_SECURITY: u16 = 0x0400;
const FLAG_VOLUME: u16 = 0x0800;
const FLAG_BEFORE: u16 = 0x1000;
const FLAG_AFTER: u16 = 0x2000;
const FLAG_RECOVERY: u16 = 0x2000;
const FLAG_LOCKED: u16 = 0x4000;
const FLAG_PASSWORD: u16 = 0x4000;
const FLAG_SOLID: u16 = 0x8000;

const ATTRIBUTE_FOLDER: u32 = 0x10;

/// ACE leaves out the last step of a usual CRC-32.
pub(super) fn crc32(bytes: &[u8]) -> u32 {
    !crc32fast::hash(bytes)
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

/// Takes the fields of a header one after another.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn bytes(&mut self, count: usize) -> Result<&'a [u8], &'static str> {
        let (bytes, rest) = self
            .0
            .split_at_checked(count)
            .ok_or("ends before its last field")?;
        self.0 = rest;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, &'static str> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, &'static str> {
        self.bytes(2).map(le16)
    }

    fn u32(&mut self) -> Result<u32, &'static str> {
        let bytes = self.bytes(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// A size of 32 or 64 bits.
    fn size(&mut self, wide: bool) -> Result<u64, &'static str> {
        let low = u64::from(self.u32()?);
        let high = if wide { u64::from(self.u32()?) } else { 0 };
        Ok(high << 32 | low)
    }

    /// A text or a table with its length in front.
    fn block(&mut self) -> Result<&'a [u8], &'static str> {
        let count = self.u16()?;
        self.bytes(count.into())
    }

    fn comment(&mut self, flags: u16) -> Result<Comment, &'static str> {
        if flags & FLAG_COMMENT == 0 {
            return Ok(Comment::default());
        }
        Ok(Comment {
            packed: self.block()?.to_vec(),
        })
    }
}

/// A comment as the archive has it. Each file can have one, and 160 bytes can
/// unpack to 32 KiB, so it is unpacked only when it is shown.
#[derive(Clone, Debug, Default)]
pub(super) struct Comment {
    pub packed: Vec<u8>,
}

impl Comment {
    /// The text, which is empty without a comment. It fails for a damaged
    /// one, on which no file depends.
    pub fn text(&self) -> Result<Vec<u8>, ArchiveError> {
        if self.packed.is_empty() {
            return Ok(Vec::new());
        }
        blocks::comment(&self.packed)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Main {
    flags: u16,
    /// Ten times the version that is needed, and the one that wrote it.
    pub needs_version: u8,
    pub version: u8,
    pub host: u8,
    /// The number of this volume, without its higher bits.
    pub volume: u8,
    pub time: u32,
    /// What an unregistered program says of itself.
    pub note: Vec<u8>,
    pub comment: Comment,
}

impl Main {
    fn parse(flags: u16, fields: &mut Fields<'_>) -> Result<Self, &'static str> {
        if fields.bytes(MAGIC.len())? != MAGIC {
            return Err("does not have the ACE signature");
        }
        let (needs_version, version) = (fields.u8()?, fields.u8()?);
        let (host, volume) = (fields.u8()?, fields.u8()?);
        let time = fields.u32()?;
        fields.bytes(8)?;
        let length = fields.u8()?;
        let note = fields.bytes(length.into())?.to_vec();
        Ok(Self {
            flags,
            needs_version,
            version,
            host,
            volume,
            time,
            note,
            comment: fields.comment(flags)?,
        })
    }

    pub fn is_volume(&self) -> bool {
        self.flags & FLAG_VOLUME != 0
    }
    pub fn is_solid(&self) -> bool {
        self.flags & FLAG_SOLID != 0
    }
    pub fn is_locked(&self) -> bool {
        self.flags & FLAG_LOCKED != 0
    }
    pub fn has_recovery(&self) -> bool {
        self.flags & FLAG_RECOVERY != 0
    }
}

/// A file, or the part of it that one volume has.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    flags: u16,
    pub packed: u64,
    /// The size of the whole file.
    pub size: u64,
    pub time: u32,
    pub attributes: u32,
    /// The CRC-32 of the file up to the end of this part.
    pub crc: u32,
    pub method: u8,
    pub quality: u8,
    parameters: u16,
    pub name: Vec<u8>,
    pub comment: Comment,
    pub has_security: bool,
}

impl Entry {
    fn parse(flags: u16, wide: bool, fields: &mut Fields<'_>) -> Result<Self, &'static str> {
        let (packed, size) = (fields.size(wide)?, fields.size(wide)?);
        let (time, attributes, crc) = (fields.u32()?, fields.u32()?, fields.u32()?);
        let (method, quality, parameters) = (fields.u8()?, fields.u8()?, fields.u16()?);
        fields.u16()?;
        let name = fields.block()?.to_vec();
        let comment = fields.comment(flags)?;
        let has_security = flags & FLAG_SECURITY != 0;
        if has_security {
            fields.block()?;
        }
        Ok(Self {
            flags,
            packed,
            size,
            time,
            attributes,
            crc,
            method,
            quality,
            parameters,
            name,
            comment,
            has_security,
        })
    }

    pub fn is_directory(&self) -> bool {
        self.attributes & ATTRIBUTE_FOLDER != 0
    }
    /// Whether the volume before has the start of the file.
    pub fn continues(&self) -> bool {
        self.flags & FLAG_BEFORE != 0
    }
    pub fn goes_on(&self) -> bool {
        self.flags & FLAG_AFTER != 0
    }
    pub fn has_password(&self) -> bool {
        self.flags & FLAG_PASSWORD != 0
    }
    /// Whether it can need the files before it.
    pub fn is_solid(&self) -> bool {
        self.flags & FLAG_SOLID != 0
    }
    /// The size of the dictionary that the program used.
    pub fn dictionary(&self) -> u32 {
        1 << ((self.parameters & 15) + 10)
    }
}

/// What a header is for. The data of the file, or of a record that is not
/// read, comes after it.
pub(super) enum Kind {
    Main(Main),
    File(Entry),
    /// Data to repair the archive with, or a later kind of record.
    Other {
        kind: u8,
        packed: u64,
    },
}

impl Kind {
    /// Take a header apart that starts with its type.
    fn parse(header: &[u8]) -> Result<Self, &'static str> {
        let mut fields = Fields(header);
        let (kind, flags) = (fields.u8()?, fields.u16()?);
        let wide = flags & FLAG_64 != 0;
        Ok(match kind {
            TYPE_MAIN => Self::Main(Main::parse(flags, &mut fields)?),
            TYPE_FILE | TYPE_FILE_64 => {
                Self::File(Entry::parse(flags, kind == TYPE_FILE_64, &mut fields)?)
            }
            kind => Self::Other {
                kind,
                packed: if flags & FLAG_DATA == 0 {
                    0
                } else {
                    fields.size(wide)?
                },
            },
        })
    }

    pub fn packed(&self) -> u64 {
        match self {
            Self::Main(_) => 0,
            Self::File(entry) => entry.packed,
            Self::Other { packed, .. } => *packed,
        }
    }
}

/// What the start of a file says about it being an ACE archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Start {
    /// A main header that matches its CRC.
    Checked,
    /// A main header by its signature, which is damaged or goes on past the
    /// bytes given.
    Likely,
    No,
}

/// Look for a main header in the first bytes of a file, or of what is after a
/// program.
pub(super) fn start(prefix: &[u8]) -> Start {
    let Some(&[crc1, crc2, size1, size2]) = prefix.first_chunk() else {
        return Start::No;
    };
    let size = usize::from(u16::from_le_bytes([size1, size2]));
    let header = &prefix[BEFORE..];
    if size < MAIN_FIELDS || header.first() != Some(&TYPE_MAIN) || header.get(3..10) != Some(MAGIC)
    {
        return Start::No;
    }
    let checked = header.get(..size).is_some_and(|header| {
        crc32(header) as u16 == u16::from_le_bytes([crc1, crc2]) && Kind::parse(header).is_ok()
    });
    if checked {
        Start::Checked
    } else {
        Start::Likely
    }
}

pub(super) enum Next {
    /// A header, and where the data after it starts.
    Header(Kind, u64),
    /// The archive ends here. Its format has no mark for that.
    End,
    /// Zeros, which are no header, or nothing but padding.
    Filler,
    /// No header that can be read is here, and why, after "the header at
    /// byte N".
    Damaged(&'static str),
}

/// Reads headers one after another.
pub(super) struct Headers<'a> {
    held: Held<'a>,
    /// Every header read goes into the fingerprint of the archive.
    pub hash: Sha256,
}

impl<'a> Headers<'a> {
    pub fn new(reader: &'a mut BudgetReader, hash: Sha256) -> Self {
        Self {
            held: Held::new(reader),
            hash,
        }
    }

    pub fn read(&mut self, at: u64) -> Result<Next, ArchiveError> {
        Ok(match self.read_header(at)? {
            Next::Damaged(_) if self.held.reader.ends_in_padding(at)? => Next::Filler,
            next => next,
        })
    }

    fn read_header(&mut self, at: u64) -> Result<Next, ArchiveError> {
        self.held.reader.check()?;
        if at >= self.held.reader.len() {
            return Ok(Next::End);
        }
        let Some(before) = self.held.bytes(at, BEFORE)? else {
            return Ok(Next::Damaged("is cut short"));
        };
        let (crc, size) = (le16(before), usize::from(le16(&before[2..])));
        if crc == 0 && size == 0 {
            return Ok(Next::Filler);
        }
        let Some(header) = self.held.bytes(at, BEFORE + size)? else {
            return Ok(Next::Damaged("is cut short"));
        };
        let header = &header[BEFORE..];
        if crc32(header) as u16 != crc {
            return Ok(Next::Damaged("does not match its CRC"));
        }
        let kind = match Kind::parse(header) {
            Ok(kind) => kind,
            Err(problem) => return Ok(Next::Damaged(problem)),
        };
        self.hash.update(at.to_le_bytes());
        self.hash.update(header);
        Ok(Next::Header(kind, at + (BEFORE + size) as u64))
    }
}
