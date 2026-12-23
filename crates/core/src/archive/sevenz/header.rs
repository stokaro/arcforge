//! Reading the 7z header. ArcForge decodes a packed or encrypted header with
//! the decoders of the archive's blocks and gives the parser of sevenz-rust2
//! the plain one. So the header's memory and password follow ArcForge's own
//! rules, and records that the parser skips are found: a save would lose
//! them.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};

use crc32fast::Hasher;
use sevenz_rust2::Archive;
use sha2::{Digest, Sha256};

use super::aes::Password;
use super::stream::Decoder;
use super::{
    BudgetReader, HEADER_BYTES, Header, SevenZipProvider, header_memory, header_memory_error,
    invalid, layout, u32_field, u64_field, unsupported,
};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveProvider, DecoderMemory, OpenPhase, OpenProgress,
    OpenProgressSink,
};

/// The IDs of the header's records.
mod id {
    pub(super) const END: u8 = 0x00;
    pub(super) const HEADER: u8 = 0x01;
    pub(super) const ARCHIVE_PROPERTIES: u8 = 0x02;
    pub(super) const MAIN_STREAMS: u8 = 0x04;
    pub(super) const FILES: u8 = 0x05;
    pub(super) const PACK: u8 = 0x06;
    pub(super) const UNPACK: u8 = 0x07;
    pub(super) const SUB_STREAMS: u8 = 0x08;
    pub(super) const SIZE: u8 = 0x09;
    pub(super) const CRC: u8 = 0x0a;
    pub(super) const FOLDER: u8 = 0x0b;
    pub(super) const UNPACK_SIZE: u8 = 0x0c;
    pub(super) const COUNT: u8 = 0x0d;
    pub(super) const ENCODED: u8 = 0x17;
    /// The properties of files that the parser reads: which are empty, the
    /// names, the times, the attributes and the start position, which it
    /// refuses. The last one only fills space.
    pub(super) const READ: [u8; 10] = [0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x18, 0x19];
}

/// The records of a header that the parser skipped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Skipped {
    /// Their IDs, in the header's order.
    Known(Vec<u8>),
    /// The parser took the header, but its records do not follow the
    /// format, so there may be some.
    Unclear,
}

impl Skipped {
    /// What the records are, or `None` when the parser read all of them.
    pub(super) fn describe(&self) -> Option<String> {
        let Self::Known(ids) = self else {
            return Some("records".to_owned());
        };
        let kinds: std::collections::BTreeSet<_> = ids
            .iter()
            .map(|id| match id {
                &id::ARCHIVE_PROPERTIES => "archive properties".to_owned(),
                0x16 => "entry comments".to_owned(),
                id => format!("file property {id:#04x}"),
            })
            .collect();
        (!kinds.is_empty()).then(|| kinds.into_iter().collect::<Vec<_>>().join(", "))
    }
}

/// A header held in pieces, so each can go once the parser has its copy.
struct Pieces {
    pieces: VecDeque<Vec<u8>>,
    size: u64,
    crc: u32,
}

impl Pieces {
    const BYTES: u64 = 1024 * 1024;

    fn read(input: &mut dyn Read, size: u64) -> io::Result<Self> {
        let mut pieces = VecDeque::new();
        let mut crc = Hasher::new();
        let mut left = size;
        while left > 0 {
            let mut piece = vec![0; left.min(Self::BYTES) as usize];
            input.read_exact(&mut piece)?;
            crc.update(&piece);
            left -= piece.len() as u64;
            pieces.push_back(piece);
        }
        Ok(Self {
            pieces,
            size,
            crc: crc.finalize(),
        })
    }

    fn first(&self) -> Option<u8> {
        self.pieces.front().map(|piece| piece[0])
    }

    /// Parse the header as the only thing in an archive.
    fn parse(self, memory: DecoderMemory) -> Result<Archive, ArchiveError> {
        let mut start = [0; HEADER_BYTES as usize];
        start[..8].copy_from_slice(b"7z\xbc\xaf\x27\x1c\0\x04");
        start[20..28].copy_from_slice(&self.size.to_le_bytes());
        start[28..].copy_from_slice(&self.crc.to_le_bytes());
        let crc = crc32fast::hash(&start[12..]);
        start[8..12].copy_from_slice(&crc.to_le_bytes());
        let mut input = Alone {
            size: HEADER_BYTES + self.size,
            start,
            pieces: self.pieces,
            taken: 0,
            position: 0,
        };
        let memory_kib = usize::try_from(memory.allowance() / 1024).unwrap_or(usize::MAX);
        Archive::read_with_memory_limit(&mut input, &sevenz_rust2::Password::empty(), memory_kib)
            .map_err(|error| header_memory_error(error, memory))
    }
}

/// An archive of a header alone. The parser reads the header once, from
/// start to end, and a piece goes when it was read.
struct Alone {
    start: [u8; HEADER_BYTES as usize],
    pieces: VecDeque<Vec<u8>>,
    /// How much of the first piece was read.
    taken: usize,
    size: u64,
    position: u64,
}

impl Read for Alone {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = if self.position < HEADER_BYTES {
            (&self.start[self.position as usize..]).read(output)?
        } else {
            let Some(piece) = self.pieces.front() else {
                return Ok(0);
            };
            let count = (&piece[self.taken..]).read(output)?;
            self.taken += count;
            if self.taken == piece.len() {
                self.pieces.pop_front();
                self.taken = 0;
            }
            count
        };
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for Alone {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        // The parser asks for the size, and moves inside the start.
        self.position = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(offset) => self.size.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

/// The header's records in order, without building anything from them.
/// `None` stands for a header that does not follow the format.
struct Records<'a> {
    pieces: std::collections::vec_deque::Iter<'a, Vec<u8>>,
    piece: &'a [u8],
    left: u64,
}

impl<'a> Records<'a> {
    fn new(header: &'a Pieces) -> Self {
        Self {
            pieces: header.pieces.iter(),
            piece: &[],
            left: header.size,
        }
    }

    fn byte(&mut self) -> Option<u8> {
        while self.piece.is_empty() {
            self.piece = self.pieces.next()?;
        }
        let (&byte, rest) = self.piece.split_first()?;
        self.piece = rest;
        self.left -= 1;
        Some(byte)
    }

    fn number(&mut self) -> Option<u64> {
        let first = self.byte()?;
        let extra = first.leading_ones() as usize;
        let mut bytes = [0; 8];
        for byte in &mut bytes[..extra] {
            *byte = self.byte()?;
        }
        if extra < bytes.len() {
            bytes[extra] = first & (0x7f >> extra);
        }
        Some(u64::from_le_bytes(bytes))
    }

    fn skip(&mut self, count: u64) -> Option<()> {
        self.left = self.left.checked_sub(count)?;
        let mut count = usize::try_from(count).ok()?;
        while count > self.piece.len() {
            count -= self.piece.len();
            self.piece = self.pieces.next()?;
        }
        self.piece = &self.piece[count..];
        Some(())
    }

    /// A count of things that take at least one byte each.
    fn count(&mut self) -> Option<usize> {
        let count = self.number()?;
        (count <= self.left).then_some(count as usize)
    }

    fn numbers(&mut self, count: u64) -> Option<()> {
        (0..count).try_for_each(|_| self.number().map(|_| ()))
    }

    fn expect(&mut self, id: u8) -> Option<()> {
        (self.byte()? == id).then_some(())
    }

    /// The checksums of `count` streams. Which of them have one.
    fn checksums(&mut self, count: u64) -> Option<Vec<bool>> {
        let defined = if self.byte()? != 0 {
            (count.checked_mul(4)? <= self.left).then(|| vec![true; count as usize])?
        } else {
            let bytes = count.div_ceil(8);
            (bytes <= self.left).then_some(())?;
            let mut defined = Vec::with_capacity(count as usize);
            for _ in 0..bytes {
                let byte = self.byte()?;
                defined.extend((0..8).map(|bit| byte & (0x80 >> bit) != 0));
            }
            defined.truncate(count as usize);
            defined
        };
        self.skip(4 * defined.iter().filter(|&&defined| defined).count() as u64)?;
        Some(defined)
    }

    /// A folder, as the format calls a block. How many sizes it has.
    fn folder(&mut self) -> Option<u64> {
        let (mut inputs, mut outputs) = (0_u64, 0_u64);
        for _ in 0..self.count()? {
            let flags = self.byte()?;
            self.skip(u64::from(flags & 0x0f))?;
            let (input, output) = if flags & 0x10 != 0 {
                (self.number()?, self.number()?)
            } else {
                (1, 1)
            };
            inputs = inputs.checked_add(input)?;
            outputs = outputs.checked_add(output)?;
            if flags & 0x20 != 0 {
                let size = self.number()?;
                self.skip(size)?;
            }
        }
        let bound = outputs.checked_sub(1)?;
        self.numbers(bound.checked_mul(2)?)?;
        let packed = inputs.checked_sub(bound)?;
        if packed > 1 {
            self.numbers(packed)?;
        }
        Some(outputs)
    }

    fn streams(&mut self) -> Option<()> {
        let mut next = self.byte()?;
        if next == id::PACK {
            self.number()?;
            let count = self.number()?;
            next = self.byte()?;
            if next == id::SIZE {
                self.numbers(count)?;
                next = self.byte()?;
            }
            if next == id::CRC {
                self.checksums(count)?;
                next = self.byte()?;
            }
            (next == id::END).then_some(())?;
            next = self.byte()?;
        }
        let mut checked = Vec::new();
        if next == id::UNPACK {
            self.expect(id::FOLDER)?;
            let count = self.count()?;
            // The folders are in the header, not in another stream.
            self.expect(0)?;
            let mut sizes = 0_u64;
            for _ in 0..count {
                sizes = sizes.checked_add(self.folder()?)?;
            }
            self.expect(id::UNPACK_SIZE)?;
            self.numbers(sizes)?;
            checked = vec![false; count];
            next = self.byte()?;
            if next == id::CRC {
                checked = self.checksums(count as u64)?;
                next = self.byte()?;
            }
            (next == id::END).then_some(())?;
            next = self.byte()?;
        }
        if next == id::SUB_STREAMS {
            let mut counts = vec![1; checked.len()];
            next = self.byte()?;
            if next == id::COUNT {
                for count in &mut counts {
                    *count = self.number()?;
                }
                next = self.byte()?;
            }
            if next == id::SIZE {
                for count in &counts {
                    // The last size is what is left of the folder.
                    self.numbers(count.saturating_sub(1))?;
                }
                next = self.byte()?;
            }
            if next == id::CRC {
                let missing = counts
                    .iter()
                    .zip(&checked)
                    .filter(|&(&count, &checked)| count != 1 || !checked)
                    .try_fold(0_u64, |total, (&count, _)| total.checked_add(count))?;
                self.checksums(missing)?;
                next = self.byte()?;
            }
            (next == id::END).then_some(())?;
            next = self.byte()?;
        }
        (next == id::END).then_some(())
    }

    /// The IDs of the records the parser skips.
    fn skipped(mut self) -> Option<Vec<u8>> {
        let mut found = Vec::new();
        self.expect(id::HEADER)?;
        let mut next = self.byte()?;
        if next == id::ARCHIVE_PROPERTIES {
            found.push(next);
            while self.byte()? != id::END {
                let size = self.number()?;
                self.skip(size)?;
            }
            next = self.byte()?;
        }
        if next == id::MAIN_STREAMS {
            self.streams()?;
            next = self.byte()?;
        }
        if next == id::FILES {
            self.number()?;
            loop {
                let property = self.byte()?;
                if property == id::END {
                    break;
                }
                if !id::READ.contains(&property) && !found.contains(&property) {
                    found.push(property);
                }
                let size = self.number()?;
                self.skip(size)?;
            }
            next = self.byte()?;
        }
        (next == id::END).then_some(found)
    }
}

/// Hash the bytes that reading the header takes from the source, wherever a
/// writer put the packed header, and report them.
struct HeaderReader<'a> {
    input: &'a mut BudgetReader,
    digest: Sha256,
    consumed: u64,
    /// The bytes to read in all, as far as they are known.
    total: u64,
    progress: &'a OpenProgressSink,
}

impl Read for HeaderReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(output)?;
        self.consumed += count as u64;
        self.digest.update(&output[..count]);
        self.progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            self.consumed,
            Some(self.total),
        ));
        Ok(count)
    }
}

impl HeaderReader<'_> {
    fn seek_to(&mut self, offset: u64) -> io::Result<()> {
        self.input.seek(SeekFrom::Start(offset))?;
        self.digest.update(offset.to_le_bytes());
        Ok(())
    }
}

/// One read of the header, with `password` for an encrypted one.
pub(super) fn read_once(
    reader: &mut BudgetReader,
    limits: &ArchiveLimits,
    password: Option<&Password>,
    progress: &OpenProgressSink,
) -> Result<(Archive, Header, Skipped), ArchiveError> {
    let source_len = reader.seek(SeekFrom::End(0))?;
    reader.rewind()?;
    let mut signature = [0; HEADER_BYTES as usize];
    reader.read_exact(&mut signature)?;
    if !SevenZipProvider.recognizes(&signature) {
        return Err(invalid("missing the 7z signature"));
    }
    if signature[6] != 0 {
        return Err(unsupported("major version"));
    }
    if crc32fast::hash(&signature[12..]) != u32_field(&signature[8..12]) {
        return Err(invalid("start header checksum mismatch"));
    }
    let data_end = HEADER_BYTES
        .checked_add(u64_field(&signature[12..20]))
        .ok_or_else(|| invalid("next header offset overflows"))?;
    let size = u64_field(&signature[20..28]);
    let crc = u32_field(&signature[28..32]);
    data_end
        .checked_add(size)
        .filter(|&end| end <= source_len)
        .ok_or_else(|| invalid("next header lies outside the source file"))?;
    let memory = header_memory(limits);
    memory.check(size)?;
    let mut input = HeaderReader {
        input: reader,
        digest: Sha256::new(),
        consumed: HEADER_BYTES,
        total: HEADER_BYTES + size,
        progress,
    };
    input.digest.update(source_len.to_le_bytes());
    input.digest.update(signature);
    input.digest.update([u8::from(password.is_some())]);
    let (archive, skipped) = if size == 0 {
        // A reference empty 7z has no next header. There is nothing to parse.
        if data_end != HEADER_BYTES || crc != 0 {
            return Err(invalid("inconsistent empty next header"));
        }
        (Archive::default(), Skipped::Known(Vec::new()))
    } else {
        input.seek_to(data_end)?;
        let mut header = Pieces::read(&mut input, size)?;
        if header.crc != crc {
            return Err(invalid("header checksum mismatch"));
        }
        if header.first() == Some(id::ENCODED) {
            header = decode(header, &mut input, data_end, memory, password)?;
        }
        let skipped = Records::new(&header)
            .skipped()
            .map_or(Skipped::Unclear, Skipped::Known);
        (header.parse(memory)?, skipped)
    };
    input.input.check()?;
    Ok((
        archive,
        Header {
            revision: input.digest.finalize(),
            data_end,
            size,
            encrypted: password.is_some(),
        },
        skipped,
    ))
}

/// Decode a packed or encrypted header. `stored` describes the one stream
/// it is in.
fn decode(
    stored: Pieces,
    input: &mut HeaderReader<'_>,
    data_end: u64,
    memory: DecoderMemory,
    password: Option<&Password>,
) -> Result<Pieces, ArchiveError> {
    let archive = described(stored, memory)?;
    let blocks = layout(&archive, data_end)?;
    let ([block], [file]) = (&blocks[..], &archive.files[..]) else {
        return Err(invalid("a packed header in more than one block"));
    };
    let spec = block.decoder.clone()?;
    if spec.filter.is_some() {
        return Err(unsupported("a filter on the packed header"));
    }
    if spec.encryption.is_some() && password.is_none() {
        return Err(ArchiveError::PasswordRequired { entry_id: None });
    }
    // The decoded header and its decoder are held together.
    memory.check(block.size.saturating_add(spec.method.memory(block.size)))?;
    input.total = input.total.saturating_add(block.packed_size);
    input.seek_to(block.start)?;
    let mut decoder = Decoder::new(&spec, block, input, password)?;
    let header = Pieces::read(&mut decoder, block.size).map_err(super::decoder_error)?;
    let crc = block.crc.or(file.has_crc.then_some(file.crc as u32));
    if crc.is_some_and(|crc| crc != header.crc) {
        return Err(invalid("header checksum mismatch"));
    }
    Ok(header)
}

/// The description of a packed header, as an archive whose only file is that
/// header. The streams info of both is the same record.
fn described(stored: Pieces, memory: DecoderMemory) -> Result<Archive, ArchiveError> {
    let bytes: Vec<u8> = stored.pieces.into_iter().flatten().collect();
    let [id::ENCODED, streams @ .., id::END] = &bytes[..] else {
        return Err(invalid("the packed header's description is cut off"));
    };
    let parse = |sub_streams: &[u8]| {
        let header = [
            &[id::HEADER, id::MAIN_STREAMS],
            streams,
            sub_streams,
            &[id::END, id::FILES, 1, id::END, id::END],
        ]
        .concat();
        Pieces::read(&mut &header[..], header.len() as u64)?.parse(memory)
    };
    // 7-Zip gives no substreams info for a header, some writers do. The
    // parser needs it for a file, and refuses two of them.
    parse(&[id::SUB_STREAMS, id::END]).or_else(|error| match error {
        ArchiveError::InvalidArchive(_) => parse(&[]),
        error => Err(error),
    })
}
