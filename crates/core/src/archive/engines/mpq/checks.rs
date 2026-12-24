//! The checksums that an MPQ can have for its files: CRC-32 and MD5 of each
//! file in `(attributes)`, one for each sector after the last one, and in
//! version 4 an MD5 for each part of the stored data.

use md5::{Digest as _, Md5};

use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::engines::Sums;
use crate::archive::members::CHUNK;
use crate::archive::provider::BudgetReader;

/// The version of `(attributes)`, which all archives have.
const VERSION: u32 = 100;
const HAS_CRC32: u32 = 1;
const HAS_TIME: u32 = 2;
const HAS_MD5: u32 = 4;
/// One bit for each file that is a patch.
const HAS_PATCH_BITS: u32 = 8;

/// The checksums of the file of each block, from the text of `(attributes)`.
/// `None` if the text does not fit the number of blocks, which is common in
/// maps that were changed later.
pub(super) fn attributes(text: &[u8], blocks: usize) -> Option<Vec<Sums>> {
    let word = |bytes: &[u8; 4]| u32::from_le_bytes(*bytes);
    let (version, rest) = text.split_first_chunk::<4>()?;
    let (flags, rest) = rest.split_first_chunk::<4>()?;
    let flags = word(flags);
    if word(version) != VERSION || flags & !(HAS_CRC32 | HAS_TIME | HAS_MD5 | HAS_PATCH_BITS) != 0 {
        return None;
    }
    let size = |flag: u32, size: usize| if flags & flag != 0 { size } else { 0 };
    let (crc32, time, md5) = (size(HAS_CRC32, 4), size(HAS_TIME, 8), size(HAS_MD5, 16));
    // Some writers leave out the last block, which is that of the file itself.
    // Others have the flag of the patch bits without the bits, or with a word
    // for each block.
    let bits = size(HAS_PATCH_BITS, (blocks + 6) / 8);
    let one = crc32 + time + md5;
    let count = [
        (blocks, bits),
        (blocks.checked_sub(1)?, bits),
        (blocks, 0),
        (blocks, size(HAS_PATCH_BITS, blocks * 4)),
    ]
    .into_iter()
    .find(|(count, bits)| one * count + bits == rest.len())?
    .0;
    let (values, rest) = rest.split_at(crc32 * count);
    let digests = rest.get(time * count..)?;
    // Zeros stand for a value that was not recorded.
    let mut sums = vec![Sums::default(); blocks];
    for (sums, value) in sums.iter_mut().zip(values.as_chunks::<4>().0) {
        sums.crc32 = Some(word(value)).filter(|value| *value != 0);
    }
    if md5 > 0 {
        for (sums, value) in sums.iter_mut().zip(digests.as_chunks::<16>().0).take(count) {
            sums.md5 = Some(*value).filter(|value| *value != [0; 16]);
        }
    }
    Some(sums)
}

/// The checksum of a stored sector: ADLER-32 that starts with 0 and not
/// with 1.
pub(super) fn of_sector(bytes: &[u8]) -> u32 {
    const MODULUS: u32 = 65521;
    // The sums of so many bytes fit 32 bits.
    let (mut low, mut high) = (0, 0);
    for part in bytes.chunks(5552) {
        for &byte in part {
            low += u32::from(byte);
            high += low;
        }
        low %= MODULUS;
        high %= MODULUS;
    }
    (high << 16) | low
}

/// Whether a checksum of a sector was recorded.
pub(super) fn is_known(sum: u32) -> bool {
    !matches!(sum, 0 | u32::MAX)
}

/// Compare the MD5 of each `part` bytes of the `stored` ones at `at`. The
/// values follow the data. Returns whether there was one for each part.
pub(super) fn parts(
    reader: &mut BudgetReader,
    at: u64,
    stored: u64,
    part: u64,
) -> Result<bool, ArchiveError> {
    let count = stored.div_ceil(part);
    let sums = at.saturating_add(stored);
    if sums
        .checked_add(count * 16)
        .is_none_or(|end| end > reader.len())
    {
        return Err(invalid("the data of a file lies outside it"));
    }
    let mut chunk = vec![0; CHUNK.min(stored as usize)];
    let mut all = true;
    for index in 0..count {
        let mut recorded = [0; 16];
        reader.read_at(sums + index * 16, &mut recorded)?;
        if recorded == [0; 16] {
            all = false;
            continue;
        }
        let (mut from, end) = (index * part, ((index + 1) * part).min(stored));
        let mut md5 = Md5::new();
        while from < end {
            let bytes = &mut chunk[..(end - from).min(CHUNK as u64) as usize];
            reader.check()?;
            reader.read_at(at + from, bytes)?;
            md5.update(&*bytes);
            from += bytes.len() as u64;
        }
        if <[u8; 16]>::from(md5.finalize()) != recorded {
            return Err(invalid("the MD5 of a part of a file does not match"));
        }
    }
    Ok(all && count > 0)
}
