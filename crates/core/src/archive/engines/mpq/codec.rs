//! The compression of a sector or of a whole file. The first byte is a set of
//! methods, which are undone from the last one that was applied.

use std::borrow::Cow;
use std::fmt;
use std::io::Read;

use lzma_rust2::LzmaReader;

use super::{Checked, NAME, adpcm, huffman, invalid, unsupported};
use crate::archive::ArchiveError;
use crate::archive::engines::damaged;
use crate::archive::installshield::explode_up_to;
use crate::archive::members::CHUNK;
use crate::archive::stream::{lzma_lc_lp, lzma_memory};

const HUFFMAN: u8 = 0x01;
const ZLIB: u8 = 0x02;
const PKWARE: u8 = 0x08;
const BZIP2: u8 = 0x10;
const SPARSE: u8 = 0x20;
const ADPCM_MONO: u8 = 0x40;
const ADPCM_STEREO: u8 = 0x80;
/// Versions after the first have a fixed list of sets, and this one in it is
/// a method of its own.
const LZMA: u8 = 0x12;

/// The methods, in the order in which they are undone.
const METHODS: [u8; 7] = [
    BZIP2,
    PKWARE,
    ZLIB,
    HUFFMAN,
    ADPCM_STEREO,
    ADPCM_MONO,
    SPARSE,
];
/// More than each decoder here holds, apart from the dictionary of LZMA.
pub(super) const DECODER_MEMORY: u64 = 8 << 20;
/// The start of an LZMA file: the filter, which is always none, the
/// properties, the size of the dictionary and the size of the data.
const LZMA_HEAD: usize = 14;
/// The method and the part of that start that decides the memory.
pub(super) const HEAD: usize = 7;

pub(super) type Check<'a> = &'a mut dyn FnMut() -> Result<(), ArchiveError>;

pub(super) fn wrong(problem: impl fmt::Display) -> ArchiveError {
    invalid(format_args!("the compressed data of a file {problem}"))
}

pub(super) fn too_long() -> ArchiveError {
    wrong("is longer than its recorded size")
}

/// The memory to decode a file while it is read, if its first bytes allow
/// that. Several methods need the whole result of one for the next one.
pub(super) fn stream_memory(head: [u8; HEAD], size: u32, version: u16) -> Option<u64> {
    match head[0] {
        ZLIB | BZIP2 => Some(DECODER_MEMORY),
        LZMA if version > 1 => {
            let window = dictionary([head[3], head[4], head[5], head[6]], size.into());
            Some(lzma_memory(window.into(), lzma_lc_lp(head[2])))
        }
        _ => None,
    }
}

/// The dictionary that the decoder needs. A distance cannot pass the start of
/// the data, so it is never more than the size of the data.
fn dictionary(recorded: [u8; 4], size: u64) -> u32 {
    let size = u32::try_from(size).unwrap_or(u32::MAX);
    u32::from_le_bytes(recorded).min(size).max(4096)
}

/// The decoder of LZMA, for `size` bytes of data.
fn lzma<'a>(mut input: impl Read + 'a, size: u64) -> Result<Box<dyn Read + 'a>, ArchiveError> {
    let mut head = [0; LZMA_HEAD];
    input
        .read_exact(&mut head)
        .map_err(|error| damaged(NAME, error))?;
    if head[0] != 0 {
        return Err(unsupported(
            "a file has LZMA compression with a filter, which ArcForge does not read",
        ));
    }
    let window = dictionary([head[2], head[3], head[4], head[5]], size);
    let decoder = LzmaReader::new_with_props(input, size, head[1], window, None)
        .map_err(|error| damaged(NAME, error))?;
    Ok(Box::new(decoder))
}

/// Decode a file for which [`stream_memory`] gives a value.
pub(super) fn stream(
    mut input: impl Read,
    size: u32,
    output: &mut Checked<'_>,
) -> Result<(), ArchiveError> {
    let mut methods = [0];
    input
        .read_exact(&mut methods)
        .map_err(|error| damaged(NAME, error))?;
    let mut decoder: Box<dyn Read + '_> = match methods[0] {
        ZLIB => Box::new(flate2::read::ZlibDecoder::new(input)),
        BZIP2 => Box::new(bzip2::read::BzDecoder::new(input)),
        _ => lzma(input, size.into())?,
    };
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = decoder
            .read(&mut chunk)
            .map_err(|error| damaged(NAME, error))?;
        if read == 0 {
            return Ok(());
        }
        output.take(&chunk[..read])?;
    }
}

/// Unpack a sector to `size` bytes, or a file that must be in memory.
pub(super) fn unpack(
    data: &[u8],
    size: usize,
    version: u16,
    check: Check<'_>,
) -> Result<Vec<u8>, ArchiveError> {
    let Some((&methods, data)) = data.split_first() else {
        return Err(wrong("has no method"));
    };
    if methods == LZMA && version > 1 {
        let data = all(lzma(data, size as u64)?, size, check)?;
        return exactly(data, size);
    }
    if methods == 0 || METHODS.iter().fold(methods, |left, method| left & !method) != 0 {
        return Err(unsupported(format_args!(
            "a file has the unknown compression method {methods:#04x}"
        )));
    }
    // A method is only applied if it makes the data shorter, so no step gives
    // more than the size of the sector.
    let mut data = Cow::Borrowed(data);
    for method in METHODS {
        if methods & method == 0 {
            continue;
        }
        check()?;
        data = match method {
            BZIP2 => all(bzip2::read::BzDecoder::new(&*data), size, check)?,
            PKWARE => pkware(&data, size, check)?,
            ZLIB => all(flate2::read::ZlibDecoder::new(&*data), size, check)?,
            HUFFMAN => huffman::decode(&data, size, check)?,
            ADPCM_STEREO => adpcm::decode(&data, 2, size, check)?,
            ADPCM_MONO => adpcm::decode(&data, 1, size, check)?,
            _ => sparse(&data, size)?,
        }
        .into();
    }
    let mut data = data.into_owned();
    if methods & (ADPCM_MONO | ADPCM_STEREO) != 0 && size % 2 == 1 && data.len() + 1 == size {
        // A sample has two bytes, so this method drops an odd one at the end.
        // StormLib gives a zero for it.
        data.push(0);
    }
    exactly(data, size)
}

fn exactly(data: Vec<u8>, size: usize) -> Result<Vec<u8>, ArchiveError> {
    if data.len() == size {
        Ok(data)
    } else {
        Err(wrong("is shorter than its recorded size"))
    }
}

/// All that a decoder gives, which is `most` bytes at most.
fn all(mut input: impl Read, most: usize, check: Check<'_>) -> Result<Vec<u8>, ArchiveError> {
    let mut output = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        if output.len().is_multiple_of(CHUNK) {
            check()?;
        }
        let read = input
            .read(&mut chunk)
            .map_err(|error| damaged(NAME, error))?;
        if read == 0 {
            return Ok(output);
        }
        if output.len() + read > most {
            return Err(too_long());
        }
        output.extend_from_slice(&chunk[..read]);
    }
}

/// Data that was compressed with PKWARE's library, `most` bytes at most.
pub(super) fn pkware(
    mut data: &[u8],
    most: usize,
    check: Check<'_>,
) -> Result<Vec<u8>, ArchiveError> {
    let mut output = Vec::new();
    let packed = data.len() as u64;
    explode_up_to(
        &mut data,
        packed,
        most as u64,
        &mut |bytes| {
            output.extend_from_slice(bytes);
            check()
        },
        invalid,
    )
    .map_err(|error| damaged(NAME, error))?;
    Ok(output)
}

/// Runs of zeros are written as a count: a control byte with the high bit
/// copies up to 128 bytes, and one without it stands for 3 to 130 zeros.
fn sparse(data: &[u8], size: usize) -> Result<Vec<u8>, ArchiveError> {
    let cut_short = || wrong("is cut short");
    let (length, mut data) = data.split_first_chunk::<4>().ok_or_else(cut_short)?;
    if u32::from_be_bytes(*length) as usize != size {
        return Err(wrong("has another size than the file"));
    }
    let mut output = Vec::with_capacity(size);
    while output.len() < size {
        let (&control, rest) = data.split_first().ok_or_else(cut_short)?;
        let count = usize::from(control & 0x7F);
        data = rest;
        if control & 0x80 == 0 {
            output.resize((output.len() + count + 3).min(size), 0);
            continue;
        }
        let (bytes, rest) = data.split_at_checked(count + 1).ok_or_else(cut_short)?;
        if output.len() + bytes.len() > size {
            return Err(too_long());
        }
        output.extend_from_slice(bytes);
        data = rest;
    }
    Ok(output)
}
