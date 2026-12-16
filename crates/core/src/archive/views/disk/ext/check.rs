//! ext4 stores the uncomplemented CRC-32C state. The superblock
//! starts at all ones. The other records inherit the filesystem seed.
use super::{ArchiveError, bad, le16, le32};

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut r = i as u32;
        let mut n = 0;
        while n < 8 {
            r = if r & 1 != 0 {
                (r >> 1) ^ 0x82f6_3b78
            } else {
                r >> 1
            };
            n += 1;
        }
        table[i] = r;
        i += 1;
    }
    table
};

fn crc(seed: u32, bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(seed, |v, &b| TABLE[usize::from(v as u8 ^ b)] ^ (v >> 8))
}

pub(super) fn seed(s: &[u8]) -> Result<Option<u32>, ArchiveError> {
    let stored = le32(s, 96) & 0x2000 != 0;
    if le32(s, 100) & 0x400 == 0 {
        if stored {
            return Err(bad("ext checksum seed without metadata checksums"));
        }
        return Ok(None);
    }
    if s[373] != 1 || u64::from(crc(u32::MAX, &s[..1020])) != le32(s, 1020) {
        return Err(bad("invalid ext4 superblock checksum"));
    }
    Ok(Some(if stored {
        le32(s, 624) as u32
    } else {
        crc(u32::MAX, &s[104..120])
    }))
}

pub(super) fn descriptor(seed: u32, group: u64, b: &[u8]) -> Result<(), ArchiveError> {
    let mut state = crc(seed, &(group as u32).to_le_bytes());
    state = crc(state, &b[..30]);
    state = crc(state, &[0; 2]);
    state = crc(state, &b[32..]);
    if u64::from(state & 0xffff) != le16(b, 30) {
        return Err(bad("invalid ext4 group descriptor checksum"));
    }
    Ok(())
}

pub(super) fn bitmap(seed: u32, g: &[u8], bytes: &[u8], inode: bool) -> Result<(), ArchiveError> {
    let delta = if inode { 2 } else { 0 };
    let mut sum = u64::from(crc(seed, bytes));
    let mut expected = le16(g, 24 + delta);
    if g.len() >= 64 {
        expected |= le16(g, 56 + delta) << 16
    } else {
        sum &= 0xffff
    }
    if sum != expected {
        return Err(bad(if inode {
            "invalid ext4 inode bitmap checksum"
        } else {
            "invalid ext4 block bitmap checksum"
        }));
    }
    Ok(())
}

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
        return Err(bad("invalid ext4 inode checksum"));
    }
    Ok(seed)
}
pub(super) fn directory(seed: u32, block: &[u8]) -> Result<(), ArchiveError> {
    let split = block.len() - 12;
    let tail = &block[split..];
    if tail[..8] != [0, 0, 0, 0, 12, 0, 0, 0xde]
        || u64::from(crc(seed, &block[..split])) != le32(tail, 8)
    {
        return Err(bad("invalid ext4 directory checksum"));
    }
    Ok(())
}
pub(super) fn extent(seed: u32, data: &[u8], tail: usize) -> Result<(), ArchiveError> {
    if tail + 4 > data.len() || u64::from(crc(seed, &data[..tail])) != le32(data, tail) {
        return Err(bad("invalid ext4 extent checksum"));
    }
    Ok(())
}
