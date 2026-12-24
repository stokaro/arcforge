//! One fork: where its packed bytes are, how they were packed and the
//! checksum of what they unpack to. A fork is decoded as it is read, with
//! two buffers and what its method needs.
use super::super::super::index::{Piece, Span, bad};
use super::{arsenic, deflate, huffman, lz, lzw, runs};
use crate::archive::derived::Output;
use crate::archive::source::ReadSource;
use crate::archive::{ArchiveError, StreamTotals};
use std::ops::Range;

/// Packed bytes read, and unpacked bytes sent on, at a time.
const CHUNK: usize = 32768;

/// A compression method that ArcForge decodes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Method {
    Stored,
    Runs,
    Lzw,
    Huffman,
    Lz,
    Deflate,
    Arsenic,
}

impl Method {
    pub const ALL: [Self; 7] = [
        Self::Stored,
        Self::Runs,
        Self::Lzw,
        Self::Huffman,
        Self::Lz,
        Self::Deflate,
        Self::Arsenic,
    ];

    fn numbered(number: u8) -> Option<Self> {
        Some(match number {
            0 => Self::Stored,
            1 => Self::Runs,
            2 => Self::Lzw,
            3 => Self::Huffman,
            13 => Self::Lz,
            14 => Self::Deflate,
            15 => Self::Arsenic,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Runs => "RLE90",
            Self::Lzw => "LZW",
            Self::Huffman => "Huffman",
            Self::Lz => "LZ+Huffman",
            Self::Deflate => "Deflate",
            Self::Arsenic => "Arsenic",
        }
    }
}

/// A method that ArcForge does not decode, as a person would look it up.
fn unread_method(number: u8) -> String {
    match number {
        5 => "StuffIt method 5 (LZAH)".into(),
        6 => "StuffIt method 6 (Fixed Huffman)".into(),
        8 => "StuffIt method 8 (MW)".into(),
        _ => format!("the unknown StuffIt method {number}"),
    }
}

/// What the header of a file says about one of its forks.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Record {
    pub resource: bool,
    pub at: u64,
    pub packed: u64,
    pub unpacked: u64,
    pub method: u8,
    pub crc: u16,
    pub encrypted: bool,
}

impl Record {
    /// The fork as a piece that is read on demand, or the reason why it
    /// cannot be. The other fork and the other files do not depend on it.
    pub fn open(self, archive: Span) -> super::super::Fork {
        let name = name(self.resource);
        let size = self.unpacked;
        if size == 0 {
            return super::super::Fork {
                size,
                pieces: Vec::new(),
            };
        }
        let refused = |reason, damaged| super::super::Fork {
            size,
            pieces: vec![Piece::NotRead {
                reason,
                size: Some(size),
                damaged,
            }],
        };
        if self.encrypted {
            return refused(
                format!(
                    "The {name} is encrypted. No usable description of the encryption of StuffIt was found, so ArcForge cannot read it."
                ),
                false,
            );
        }
        if self.packed == 0 {
            return refused(
                format!("The {name} is damaged. It has a size, but no packed bytes."),
                true,
            );
        }
        let Ok(span) = archive.part(self.at, self.packed) else {
            return refused(
                format!("The {name} is cut off. The archive ends before it does."),
                true,
            );
        };
        let Some(method) = Method::numbered(self.method) else {
            return refused(
                format!(
                    "The {name} is packed with {}, which ArcForge does not read.",
                    unread_method(self.method)
                ),
                false,
            );
        };
        if method == Method::Stored && self.packed != size {
            return refused(
                format!("The {name} is damaged. It is stored, but its two sizes differ."),
                true,
            );
        }
        super::super::Fork {
            size,
            pieces: vec![Piece::StuffIt(Fork {
                span,
                size,
                method,
                crc: self.crc,
                resource: self.resource,
            })],
        }
    }

    /// The checksum in the header, when it is the one that is compared.
    pub fn checksum(self) -> Option<u16> {
        (self.unpacked != 0
            && !self.encrypted
            && Method::numbered(self.method).is_some_and(|method| method != Method::Arsenic))
        .then_some(self.crc)
    }
}

fn name(resource: bool) -> &'static str {
    if resource {
        "resource fork"
    } else {
        "data fork"
    }
}

/// One fork that ArcForge decodes.
#[derive(Clone, Debug)]
pub(in crate::archive::views) struct Fork {
    span: Span,
    size: u64,
    method: Method,
    crc: u16,
    resource: bool,
}

impl Fork {
    pub fn len(&self) -> u64 {
        self.size
    }
    pub fn source(&self) -> Span {
        self.span
    }
    pub fn codec(&self) -> &'static str {
        self.method.name()
    }

    /// The most memory that one copy takes.
    pub fn workspace(&self) -> u64 {
        2 * CHUNK as u64
            + match self.method {
                Method::Stored | Method::Runs => 0,
                Method::Lzw => lzw::WORKSPACE,
                Method::Huffman => huffman::WORKSPACE,
                Method::Lz => lz::WORKSPACE,
                Method::Deflate => deflate::WORKSPACE,
                Method::Arsenic => arsenic::workspace(self.size),
            }
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let name = name(self.resource);
        let mut io = Io {
            source,
            at: self.span.at,
            end: self.span.end(),
            input: vec![0; CHUNK],
            unused: 0..0,
            totals,
            out,
            output: Vec::with_capacity(CHUNK),
            size: self.size,
            left: self.size,
            crc: 0,
            crc32: (self.method == Method::Arsenic).then(crc32fast::Hasher::new),
        };
        let decoded = match self.method {
            Method::Stored => io.stored(),
            Method::Runs => runs::decode(&mut io),
            Method::Lzw => lzw::decode(&mut io),
            Method::Huffman => huffman::decode(&mut io),
            Method::Lz => lz::decode(&mut io),
            Method::Deflate => deflate::decode(&mut io),
            Method::Arsenic => arsenic::decode(&mut io),
        }
        .and_then(|()| io.flush())
        .and_then(|()| {
            if io.left > 0 {
                return Err(Stop::Damaged("it unpacks to less than its size"));
            }
            Ok(())
        });
        match decoded {
            Err(Stop::Damaged(reason)) => {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the {name} is damaged ({}): {reason}",
                    self.method.name()
                )));
            }
            Err(Stop::Other(error)) => return Err(error),
            Ok(()) => {}
        }
        // Arsenic compared the CRC-32 at the end of its own data. StuffIt
        // leaves the field in the header unset then.
        if self.method != Method::Arsenic && io.crc != self.crc {
            return Err(ArchiveError::InvalidArchive(format!(
                "the {name} does not match its StuffIt checksum"
            )));
        }
        Ok(())
    }
}

/// Why a decoder stops before the end of its fork.
#[derive(Debug)]
pub(super) enum Stop {
    /// The packed bytes are not what the method writes.
    Damaged(&'static str),
    /// A cancel, a limit or a failed read. It says nothing about the fork.
    Other(ArchiveError),
}

impl From<ArchiveError> for Stop {
    fn from(error: ArchiveError) -> Self {
        Self::Other(error)
    }
}

/// The packed bytes of a fork and the place for its unpacked ones.
pub(super) struct Io<'a, 'o> {
    source: &'a dyn ReadSource,
    at: u64,
    end: u64,
    input: Vec<u8>,
    /// The part of `input` that no decoder has taken yet.
    unused: Range<usize>,
    totals: &'a mut StreamTotals,
    out: &'a mut Output<'o>,
    /// Unpacked bytes that are not sent on yet.
    output: Vec<u8>,
    size: u64,
    left: u64,
    crc: u16,
    crc32: Option<crc32fast::Hasher>,
}

impl Io<'_, '_> {
    /// The unpacked size of the fork.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// How many of its bytes are still to come.
    pub fn left(&self) -> u64 {
        self.left
    }
    pub fn written(&self) -> u64 {
        self.size - self.left
    }

    /// Notice a cancel in a loop that neither reads nor writes for long.
    pub fn check(&mut self) -> Result<(), Stop> {
        self.out.check()?;
        Ok(self.out.send(&[], self.totals.bytes_discarded)?)
    }

    /// The packed bytes that come next, without taking them. It is empty at
    /// the end of the fork.
    pub fn peek(&mut self) -> Result<&[u8], Stop> {
        if self.unused.is_empty() && self.at < self.end {
            self.check()?;
            let length = (self.end - self.at).min(self.input.len() as u64) as usize;
            let count = self.source.read_counted(
                self.at,
                &mut self.input[..length],
                &mut self.totals.bytes_read,
            )?;
            if count == 0 {
                return Err(bad("short StuffIt read").into());
            }
            self.at += count as u64;
            self.unused = 0..count;
        }
        Ok(&self.input[self.unused.clone()])
    }
    pub fn take(&mut self, count: usize) {
        self.unused.start = (self.unused.start + count).min(self.unused.end);
    }

    /// The next packed byte.
    pub fn byte(&mut self) -> Result<u8, Stop> {
        if let Some(&byte) = self.input[self.unused.clone()].first() {
            self.unused.start += 1;
            return Ok(byte);
        }
        match self.peek()?.first() {
            Some(&byte) => {
                self.take(1);
                Ok(byte)
            }
            None => Err(Stop::Damaged("its packed bytes end too early")),
        }
    }

    /// Add one unpacked byte.
    pub fn put(&mut self, byte: u8) -> Result<(), Stop> {
        self.owe(1)?;
        self.output.push(byte);
        if self.output.len() == CHUNK {
            self.flush()?;
        }
        Ok(())
    }

    /// Add one byte `count` times.
    pub fn run(&mut self, byte: u8, count: u64) -> Result<(), Stop> {
        let mut count = self.owe(count)?;
        while count > 0 {
            let part = count.min((CHUNK - self.output.len()) as u64) as usize;
            self.output.resize(self.output.len() + part, byte);
            count -= part as u64;
            if self.output.len() == CHUNK {
                self.flush()?;
            }
        }
        Ok(())
    }

    pub fn write(&mut self, mut bytes: &[u8]) -> Result<(), Stop> {
        self.owe(bytes.len() as u64)?;
        while !bytes.is_empty() {
            let (part, rest) = bytes.split_at(bytes.len().min(CHUNK - self.output.len()));
            self.output.extend_from_slice(part);
            bytes = rest;
            if self.output.len() == CHUNK {
                self.flush()?;
            }
        }
        Ok(())
    }

    /// No method may write past the size that the limits were checked for.
    fn owe(&mut self, count: u64) -> Result<u64, Stop> {
        self.left = self
            .left
            .checked_sub(count)
            .ok_or(Stop::Damaged("it unpacks to more than its size"))?;
        Ok(count)
    }

    fn flush(&mut self) -> Result<(), Stop> {
        self.crc = crc16(self.crc, &self.output);
        if let Some(crc32) = &mut self.crc32 {
            crc32.update(&self.output);
        }
        self.out.check()?;
        self.out.send(&self.output, self.totals.bytes_discarded)?;
        self.output.clear();
        Ok(())
    }

    /// The CRC-32 of everything added so far.
    pub fn crc32(&mut self) -> Result<u32, Stop> {
        self.flush()?;
        Ok(self.crc32.clone().unwrap_or_default().finalize())
    }

    fn stored(&mut self) -> Result<(), Stop> {
        while self.left > 0 {
            let count = self.peek()?.len();
            if count == 0 {
                return Err(Stop::Damaged("its packed bytes end too early"));
            }
            let bytes = std::mem::take(&mut self.input);
            let result = self.write(&bytes[self.unused.clone()]);
            self.input = bytes;
            result?;
            self.take(count);
        }
        Ok(())
    }
}

/// CRC-16 with the reflected polynomial 0xA001 and a zero start, continued
/// from `crc`. The envelopes use another one.
pub(super) fn crc16(crc: u16, bytes: &[u8]) -> u16 {
    const TABLE: [u16; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u16;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ if value & 1 != 0 { 0xA001 } else { 0 };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    bytes.iter().fold(crc, |crc, &byte| {
        (crc >> 8) ^ TABLE[usize::from(crc as u8 ^ byte)]
    })
}

/// Bits from the lowest one of each byte up, as methods 2 and 13 store them.
#[derive(Default)]
pub(super) struct LowBits {
    held: u64,
    count: u32,
}

impl LowBits {
    /// The next `count` bits, at most 32, the first one lowest.
    pub fn read(&mut self, io: &mut Io<'_, '_>, count: u32) -> Result<u32, Stop> {
        while self.count < count {
            self.held |= u64::from(io.byte()?) << self.count;
            self.count += 8;
        }
        let value = self.held & ((1 << count) - 1);
        self.held >>= count;
        self.count -= count;
        Ok(value as u32)
    }
}

/// Bits from the highest one of each byte down, as methods 3 and 15 store
/// them.
#[derive(Default)]
pub(super) struct HighBits {
    held: u64,
    count: u32,
}

impl HighBits {
    /// The next `count` bits, at most 32, the first one highest.
    pub fn read(&mut self, io: &mut Io<'_, '_>, count: u32) -> Result<u32, Stop> {
        while self.count < count {
            self.held = self.held << 8 | u64::from(io.byte()?);
            self.count += 8;
        }
        self.count -= count;
        let value = self.held >> self.count;
        self.held &= (1 << self.count) - 1;
        Ok(value as u32)
    }
}
