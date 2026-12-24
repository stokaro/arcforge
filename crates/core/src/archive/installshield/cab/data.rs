//! The data of one file: pieces of volumes, which can be obfuscated, with
//! chunks of raw Deflate in them.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use flate2::{Decompress, FlushDecompress, Status};
use md5::{Digest, Md5};

use super::super::invalid;
use super::header::{COMPRESSED, Data, OBFUSCATED};
use crate::archive::ArchiveError;
use crate::archive::members::{CHUNK, Decoded};
use crate::archive::provider::BudgetReader;

/// The buffers for the packed and the unpacked bytes, and the window and the
/// tables of Deflate.
pub(super) const MEMORY: u64 = 4 * CHUNK as u64;

/// Bytes of a file that are together in a volume.
#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub at: u64,
    pub length: u64,
}

/// The stored bytes of a file, joined over its pieces and without the
/// obfuscation.
pub(super) struct Stored<'a> {
    reader: &'a mut BudgetReader,
    pieces: Vec<Piece>,
    /// The piece that is read, where it starts in the stored bytes, and how
    /// much of it was read.
    piece: usize,
    start: u64,
    within: u64,
    length: u64,
    obfuscated: bool,
}

impl<'a> Stored<'a> {
    pub(super) fn new(reader: &'a mut BudgetReader, pieces: Vec<Piece>, flags: u16) -> Self {
        Self {
            reader,
            length: pieces.iter().map(|piece| piece.length).sum(),
            pieces,
            piece: 0,
            start: 0,
            within: 0,
            obfuscated: flags & OBFUSCATED != 0,
        }
    }
}

impl Read for Stored<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while let Some(piece) = self.pieces.get(self.piece) {
            let left = piece.length - self.within;
            if left == 0 {
                self.piece += 1;
                self.start += piece.length;
                self.within = 0;
                continue;
            }
            let count = usize::try_from(left).unwrap_or(usize::MAX);
            let count = count.min(buffer.len());
            self.reader.seek(SeekFrom::Start(piece.at + self.within))?;
            self.reader.read_exact(&mut buffer[..count])?;
            if self.obfuscated {
                let seeds = (0..0x47_u8)
                    .cycle()
                    .skip(((self.start + self.within) % 0x47) as usize);
                for (byte, seed) in buffer[..count].iter_mut().zip(seeds) {
                    *byte = (*byte ^ 0xd5).rotate_right(2).wrapping_sub(seed);
                }
            }
            self.within += count as u64;
            return Ok(count);
        }
        Ok(0)
    }
}

impl Seek for Stored<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let SeekFrom::Start(to) = to else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        (self.piece, self.start, self.within) = (0, 0, 0);
        for piece in &self.pieces {
            if to - self.start < piece.length {
                break;
            }
            self.piece += 1;
            self.start += piece.length;
        }
        self.within = to.saturating_sub(self.start);
        Ok(to)
    }
}

/// What a file decodes to so far.
struct Unpacked<'a> {
    output: &'a mut dyn Decoded,
    hash: Option<Md5>,
    written: u64,
    size: u64,
}

impl Unpacked<'_> {
    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.written += bytes.len() as u64;
        if self.written > self.size {
            return Err(invalid("a file has more data than its size"));
        }
        if let Some(hash) = &mut self.hash {
            hash.update(bytes);
        }
        self.output.take(bytes)
    }
}

/// Decode a file and compare its size, and its MD5 when the set has one.
pub(super) fn decode(
    mut stored: Stored<'_>,
    data: &Data,
    major: u32,
    output: &mut dyn Decoded,
) -> Result<(), ArchiveError> {
    let mut unpacked = Unpacked {
        output,
        hash: data.md5.is_some().then(Md5::new),
        written: 0,
        size: data.size,
    };
    if data.flags & COMPRESSED == 0 {
        let mut chunk = vec![0; CHUNK];
        loop {
            match stored.read(&mut chunk)? {
                0 => break,
                count => unpacked.take(&chunk[..count])?,
            }
        }
    } else {
        // The oldest sets can be without the lengths, and nothing in them
        // says so.
        let lengths = major >= 5 || has_lengths(&mut stored)?;
        inflate(stored, lengths, &mut unpacked)?;
    }
    if unpacked.written != data.size {
        return Err(invalid(format!(
            "a file has {} bytes and its size is {}",
            unpacked.written, data.size
        )));
    }
    let sum = unpacked.hash.map(|hash| <[u8; 16]>::from(hash.finalize()));
    if sum != data.md5 {
        return Err(invalid("the MD5 of a file is not the one in the list"));
    }
    Ok(())
}

/// Whether the bytes are chunks with their lengths before them. If the
/// lengths do not fill the data, it is one stream of Deflate.
fn has_lengths(stored: &mut Stored<'_>) -> Result<bool, ArchiveError> {
    let mut at = 0;
    while at < stored.length {
        if stored.length - at < 2 {
            break;
        }
        let mut length = [0; 2];
        stored.seek(SeekFrom::Start(at))?;
        stored.read_exact(&mut length)?;
        let length = u64::from(u16::from_le_bytes(length));
        if length == 0 || length > stored.length - at - 2 {
            break;
        }
        at += 2 + length;
    }
    let filled = at == stored.length;
    stored.seek(SeekFrom::Start(0))?;
    Ok(filled)
}

/// Decode chunks that are each a stream of their own, or one stream. A chunk
/// is flushed and not finished, so its end is where its bytes end.
fn inflate(
    stored: Stored<'_>,
    lengths: bool,
    unpacked: &mut Unpacked<'_>,
) -> Result<(), ArchiveError> {
    let mut left = stored.length;
    let mut stored = BufReader::with_capacity(CHUNK, stored);
    let mut packed = vec![0; CHUNK];
    let mut chunk = vec![0; CHUNK];
    let mut decoder = Decompress::new(false);
    while left > 0 {
        let mut length = left;
        if lengths {
            let mut bytes = [0; 2];
            if left < 2 {
                return Err(invalid("a chunk of a file has no length"));
            }
            stored.read_exact(&mut bytes)?;
            left -= 2;
            length = u16::from_le_bytes(bytes).into();
            if length == 0 || length > left {
                return Err(invalid("a chunk of a file ends outside its data"));
            }
        }
        left -= length;
        decoder.reset(false);
        let mut ended = false;
        while length > 0 {
            let count = length.min(CHUNK as u64) as usize;
            stored.read_exact(&mut packed[..count])?;
            length -= count as u64;
            let mut used = 0;
            // What comes after the end of a stream is dropped. The size and
            // the MD5 tell whether anything is missing.
            while !ended {
                let (read, written) = (decoder.total_in(), decoder.total_out());
                let status = decoder
                    .decompress(&packed[used..count], &mut chunk, FlushDecompress::None)
                    .map_err(|_| invalid("a chunk of a file is not valid Deflate data"))?;
                let read = (decoder.total_in() - read) as usize;
                let written = (decoder.total_out() - written) as usize;
                used += read;
                unpacked.take(&chunk[..written])?;
                ended = status == Status::StreamEnd;
                if read == 0 && written == 0 {
                    break;
                }
            }
        }
    }
    Ok(())
}
