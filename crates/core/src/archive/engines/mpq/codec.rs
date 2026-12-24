//! The compression of a sector or of a whole file. The first byte is a set of
//! methods, which are undone from the last one that was applied.

use std::borrow::Cow;
use std::fmt;
use std::io::Read;

use super::{Checked, NAME, invalid, unsupported};
use crate::archive::ArchiveError;
use crate::archive::engines::damaged;
use crate::archive::installshield::explode_up_to;
use crate::archive::members::CHUNK;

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

const READ: u8 = ZLIB | PKWARE | BZIP2 | SPARSE;

type Check<'a> = &'a mut dyn FnMut() -> Result<(), ArchiveError>;

fn wrong(problem: impl fmt::Display) -> ArchiveError {
    invalid(format_args!("the compressed data of a file {problem}"))
}

fn too_long() -> ArchiveError {
    wrong("is longer than its recorded size")
}

/// A set of methods that ArcForge does not read.
fn refuse(methods: u8, version: u16) -> ArchiveError {
    let names: Vec<&str> = if methods == LZMA && version > 1 {
        vec!["LZMA"]
    } else {
        [
            (HUFFMAN, "Huffman"),
            (ADPCM_MONO, "ADPCM"),
            (ADPCM_STEREO, "ADPCM"),
        ]
        .into_iter()
        .filter(|(bit, _)| methods & bit != 0)
        .map(|(_, name)| name)
        .collect()
    };
    let name = if names.is_empty() {
        format!("the unknown compression method {methods:#04x}")
    } else {
        format!("{} compression ({methods:#04x})", names.join(" and "))
    };
    unsupported(format_args!(
        "a file has {name}, which ArcForge does not read"
    ))
}

/// Whether a file with this set can be decoded while it is read. The others
/// need the whole result of one method for the next one.
pub(super) fn streams(methods: u8) -> bool {
    matches!(methods, ZLIB | BZIP2)
}

/// Decode a file that has one of the sets that [`streams`] names.
pub(super) fn stream(
    methods: u8,
    input: impl Read,
    output: &mut Checked<'_>,
) -> Result<(), ArchiveError> {
    let mut decoder: Box<dyn Read + '_> = match methods {
        ZLIB => Box::new(flate2::read::ZlibDecoder::new(input)),
        _ => Box::new(bzip2::read::BzDecoder::new(input)),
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
    if methods == 0 || methods & !READ != 0 || (methods == LZMA && version > 1) {
        return Err(refuse(methods, version));
    }
    // A method is only applied if it makes the data shorter, so no step gives
    // more than the size of the sector.
    let mut data = Cow::Borrowed(data);
    for method in [BZIP2, PKWARE, ZLIB, SPARSE] {
        if methods & method == 0 {
            continue;
        }
        check()?;
        data = match method {
            BZIP2 => all(bzip2::read::BzDecoder::new(&*data), size, check)?,
            PKWARE => pkware(&data, size)?,
            ZLIB => all(flate2::read::ZlibDecoder::new(&*data), size, check)?,
            _ => sparse(&data, size)?,
        }
        .into();
    }
    if data.len() != size {
        return Err(wrong("is shorter than its recorded size"));
    }
    Ok(data.into_owned())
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
pub(super) fn pkware(mut data: &[u8], most: usize) -> Result<Vec<u8>, ArchiveError> {
    let mut output = Vec::new();
    let packed = data.len() as u64;
    explode_up_to(
        &mut data,
        packed,
        most as u64,
        &mut |bytes| {
            output.extend_from_slice(bytes);
            Ok(())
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
