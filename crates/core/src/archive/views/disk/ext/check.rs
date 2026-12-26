//! ext4 stores the uncomplemented CRC-32C state. The superblock
//! starts at all ones. The other records inherit the filesystem seed.
use super::features as flag;
use super::{ArchiveError, bad, le16, le32};

use super::super::crc32c as crc;

pub(super) fn seed(
    s: &[u8],
    incompatible: u64,
    read_only: u64,
) -> Result<Option<u32>, ArchiveError> {
    if read_only & flag::METADATA_CSUM == 0 {
        return Ok(None);
    }
    if s[373] != 1 {
        return Err(ArchiveError::Unsupported(format!(
            "This ext4 volume has checksums of type {}. ArcForge reads type 1, CRC-32C.",
            s[373]
        )));
    }
    if u64::from(crc(u32::MAX, &s[..1020])) != le32(s, 1020) {
        return Err(bad("invalid ext4 superblock checksum"));
    }
    Ok(Some(if incompatible & flag::CSUM_SEED != 0 {
        le32(s, 624) as u32
    } else {
        crc(u32::MAX, &s[104..120])
    }))
}

/// CRC-16 with the reversed polynomial 0x8005, as `uninit_bg` uses it.
fn crc16(mut state: u16, bytes: &[u8]) -> u16 {
    for byte in bytes {
        state ^= u16::from(*byte);
        for _ in 0..8 {
            state = (state >> 1) ^ if state & 1 != 0 { 0xa001 } else { 0 };
        }
    }
    state
}

/// Whether the descriptor `b` of `group` has the checksum it should have.
pub(super) fn descriptor(
    seed: Option<u32>,
    read_only: u64,
    s: &[u8],
    group: u64,
    b: &[u8],
) -> bool {
    let number = (group as u32).to_le_bytes();
    let expected = if let Some(seed) = seed {
        let state = crc(crc(seed, &number), &b[..30]);
        (crc(crc(state, &[0; 2]), &b[32..]) & 0xffff) as u16
    } else if read_only & flag::GDT_CSUM != 0 {
        let state = crc16(crc16(crc16(u16::MAX, &s[104..120]), &number), &b[..30]);
        crc16(state, &b[32..])
    } else {
        return true;
    };
    u64::from(expected) == le16(b, 30)
}

/// Check an inode and return the seed of what belongs to it.
pub(super) fn inode(seed: u32, id: u64, data: &[u8]) -> Result<u32, ArchiveError> {
    let seed = crc(crc(seed, &(id as u32).to_le_bytes()), &data[100..104]);
    let high = data.len() >= 132 && le16(data, 128) >= 4;
    let mut sum = crc(crc(seed, &data[..124]), &[0; 2]);
    let mut expected = le16(data, 124);
    if high {
        sum = crc(crc(crc(sum, &data[126..130]), &[0; 2]), &data[132..]);
        expected |= le16(data, 130) << 16;
    } else {
        sum = crc(sum, &data[126..]) & 0xffff;
    }
    if u64::from(sum) != expected {
        return Err(bad("the checksum of its inode is wrong"));
    }
    Ok(seed)
}

/// Whether a block of names has the checksum it should have.
pub(super) fn directory(seed: u32, block: &[u8]) -> bool {
    let (names, tail) = block.split_at(block.len() - 12);
    tail[..8] == [0, 0, 0, 0, 12, 0, 0, 0xde] && u64::from(crc(seed, names)) == le32(tail, 8)
}

/// Whether a block of the index of a folder has the checksum it should have.
/// It is behind the space for the entries, and covers those in use. The `first`
/// block starts with two links and a header, the others with an empty record.
pub(super) fn index(seed: u32, block: &[u8], first: bool) -> bool {
    let at = if first { 32 } else { 8 };
    let (limit, count) = (le16(block, at) as usize, le16(block, at + 2) as usize);
    let tail = at + 8 * limit;
    if count > limit || tail + 8 > block.len() || first && block[29] != 8 {
        return false;
    }
    let state = crc(crc(seed, &block[..at + 8 * count]), &block[tail..tail + 4]);
    u64::from(crc(state, &[0; 4])) == le32(block, tail + 4)
}

pub(super) fn extent(seed: u32, data: &[u8], tail: usize) -> Result<(), ArchiveError> {
    if tail + 4 > data.len() || u64::from(crc(seed, &data[..tail])) != le32(data, tail) {
        return Err(bad("the checksum of its extent tree is wrong"));
    }
    Ok(())
}

/// Whether the attribute block at `number` has the checksum it should have.
pub(super) fn attributes(seed: u32, number: u64, block: &[u8]) -> bool {
    let state = crc(crc(seed, &number.to_le_bytes()), &block[..16]);
    let state = crc(crc(state, &[0; 4]), &block[20..]);
    u64::from(state) == le32(block, 16)
}
