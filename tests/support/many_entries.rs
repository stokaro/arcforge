//! A large ZIP written at test time, shared by the core, desktop and CLI
//! tests through `#[path]`: more entries and a larger central directory than
//! the short budgets of background work allow, without a committed fixture.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// CRC-32 of the one-byte payload `x` every entry holds.
const PAYLOAD_CRC32: u32 = 0x8cdc_1683;

/// The name of entry `index`: a thousand files to a folder.
pub fn many_entries_name(index: u32) -> String {
    format!("d{:04}/f{index:07}.txt", index / 1000)
}

/// Write a store-only ZIP of `count` one-byte entries to `path`. Each
/// central record carries a `comment_len`-byte entry comment, which only
/// the central directory holds, so the directory can pass 32 MiB with few
/// local bytes. A ZIP64 end record follows when the count needs one.
/// Returns the size of the central directory.
pub fn write_many_entries(path: &Path, count: u32, comment_len: u16) -> io::Result<u64> {
    write_named_entries(path, count, comment_len, many_entries_name)
}

/// [`write_many_entries`] with entry `index` named `name(index)`, which
/// must be ASCII and unique.
#[allow(dead_code)] // Each test crate that includes this file uses a part.
pub fn write_named_entries(
    path: &Path,
    count: u32,
    comment_len: u16,
    name: impl Fn(u32) -> String,
) -> io::Result<u64> {
    let mut file = BufWriter::with_capacity(1 << 20, File::create(path)?);
    let mut offsets = Vec::with_capacity(count as usize);
    let mut offset = 0_u64;
    for index in 0..count {
        let name = name(index);
        offsets.push(offset);
        file.write_all(&0x0403_4b50_u32.to_le_bytes())?;
        file.write_all(&10_u16.to_le_bytes())?; // version needed
        file.write_all(&0_u16.to_le_bytes())?; // flags
        file.write_all(&0_u16.to_le_bytes())?; // stored
        file.write_all(&0x6000_u16.to_le_bytes())?; // 12:00
        file.write_all(&0x5921_u16.to_le_bytes())?; // 2024-09-01
        file.write_all(&PAYLOAD_CRC32.to_le_bytes())?;
        file.write_all(&1_u32.to_le_bytes())?;
        file.write_all(&1_u32.to_le_bytes())?;
        file.write_all(&(name.len() as u16).to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?;
        file.write_all(name.as_bytes())?;
        file.write_all(b"x")?;
        offset += 30 + name.len() as u64 + 1;
    }
    let directory_offset = offset;
    let comment = vec![b'c'; usize::from(comment_len)];
    let mut directory_size = 0_u64;
    for (index, local_offset) in offsets.into_iter().enumerate() {
        let name = name(index as u32);
        file.write_all(&0x0201_4b50_u32.to_le_bytes())?;
        file.write_all(&0x031e_u16.to_le_bytes())?; // made by Unix, 3.0
        file.write_all(&10_u16.to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?;
        file.write_all(&0x6000_u16.to_le_bytes())?;
        file.write_all(&0x5921_u16.to_le_bytes())?;
        file.write_all(&PAYLOAD_CRC32.to_le_bytes())?;
        file.write_all(&1_u32.to_le_bytes())?;
        file.write_all(&1_u32.to_le_bytes())?;
        file.write_all(&(name.len() as u16).to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?; // extra
        file.write_all(&comment_len.to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?; // disk
        file.write_all(&0_u16.to_le_bytes())?; // internal attributes
        file.write_all(&(0o100_644_u32 << 16).to_le_bytes())?;
        let local_offset = u32::try_from(local_offset)
            .map_err(|_| io::Error::other("local headers past 4 GiB need ZIP64 fields"))?;
        file.write_all(&local_offset.to_le_bytes())?;
        file.write_all(name.as_bytes())?;
        file.write_all(&comment)?;
        directory_size += 46 + name.len() as u64 + u64::from(comment_len);
    }
    let classic = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    if count >= 0xffff
        || classic(directory_size) == u32::MAX
        || classic(directory_offset) == u32::MAX
    {
        let zip64_end = directory_offset + directory_size;
        file.write_all(&0x0606_4b50_u32.to_le_bytes())?;
        file.write_all(&44_u64.to_le_bytes())?;
        file.write_all(&45_u16.to_le_bytes())?;
        file.write_all(&45_u16.to_le_bytes())?;
        file.write_all(&0_u32.to_le_bytes())?;
        file.write_all(&0_u32.to_le_bytes())?;
        file.write_all(&u64::from(count).to_le_bytes())?;
        file.write_all(&u64::from(count).to_le_bytes())?;
        file.write_all(&directory_size.to_le_bytes())?;
        file.write_all(&directory_offset.to_le_bytes())?;
        file.write_all(&0x0706_4b50_u32.to_le_bytes())?;
        file.write_all(&0_u32.to_le_bytes())?;
        file.write_all(&zip64_end.to_le_bytes())?;
        file.write_all(&1_u32.to_le_bytes())?;
        file.write_all(&0x0605_4b50_u32.to_le_bytes())?;
        file.write_all(&[0; 4])?;
        file.write_all(&u16::MAX.to_le_bytes())?;
        file.write_all(&u16::MAX.to_le_bytes())?;
        file.write_all(&classic(directory_size).to_le_bytes())?;
        file.write_all(&classic(directory_offset).to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?;
    } else {
        file.write_all(&0x0605_4b50_u32.to_le_bytes())?;
        file.write_all(&[0; 4])?;
        file.write_all(&(count as u16).to_le_bytes())?;
        file.write_all(&(count as u16).to_le_bytes())?;
        file.write_all(&classic(directory_size).to_le_bytes())?;
        file.write_all(&classic(directory_offset).to_le_bytes())?;
        file.write_all(&0_u16.to_le_bytes())?;
    }
    file.flush()?;
    Ok(directory_size)
}
