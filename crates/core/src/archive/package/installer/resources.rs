//! Locate only the Inno Setup offset table (RCDATA 11111). Follow the
//! resource directory by numeric ID. Never search the whole program for
//! magic text or use an RVA directly as a file offset.
use super::{ArchiveError, u32_at};

type ReadAt<'a> = dyn FnMut(u64, &mut [u8]) -> Result<bool, ArchiveError> + 'a;

pub(super) fn directory(
    read: &mut ReadAt<'_>,
    pe: u64,
    image: &[u8],
) -> Result<Option<(u64, u64)>, ArchiveError> {
    let base = if u16::from_le_bytes([image[24], image[25]]) == 0x20b {
        112u16
    } else {
        96
    };
    if u16::from_le_bytes([image[20], image[21]]) < base + 24 {
        return Ok(None);
    }
    let mut fields = [0; 28];
    if !read(pe + 24 + u64::from(base) - 4, &mut fields)? || u32_at(&fields, 0) < 3 {
        return Ok(None);
    }
    let rva = u64::from(u32_at(&fields, 20));
    let size = u64::from(u32_at(&fields, 24));
    Ok((rva != 0 && size >= 16).then_some((rva, size)))
}

/// File-backed bytes of the section containing the resource directory.
pub(super) struct Resources {
    start: u64,
    rva: u64,
    size: u64,
}
impl Resources {
    pub(super) fn at(section: &[u8; 12], directory: (u64, u64)) -> Option<Self> {
        let (rva, size) = directory;
        let delta = rva.checked_sub(u64::from(u32_at(section, 0)))?;
        if delta + size > u64::from(u32_at(section, 4)) {
            return None;
        }
        Some(Self {
            start: u64::from(u32_at(section, 8)) + delta,
            rva,
            size,
        })
    }

    fn read(&self, read: &mut ReadAt<'_>, at: u64, buf: &mut [u8]) -> Result<bool, ArchiveError> {
        if at + buf.len() as u64 > self.size {
            return Ok(false);
        }
        read(self.start + at, buf)
    }

    fn entry(
        &self,
        read: &mut ReadAt<'_>,
        at: u64,
        id: Option<u32>,
    ) -> Result<Option<u64>, ArchiveError> {
        let mut dir = [0; 16];
        if !self.read(read, at, &mut dir)? {
            return Ok(None);
        }
        let names = u64::from(u16::from_le_bytes([dir[12], dir[13]]));
        let ids = u64::from(u16::from_le_bytes([dir[14], dir[15]]));
        let first = at + 16 + names * 8;
        if first + ids * 8 > self.size || id.is_none() && (names != 0 || ids != 1) {
            return Ok(None);
        }
        let mut item = [0; 8];
        for i in 0..ids {
            if !self.read(read, first + i * 8, &mut item)? {
                return Ok(None);
            }
            if id.is_none_or(|id| id == u32_at(&item, 0)) {
                let pointer = u32_at(&item, 4);
                if (pointer >> 31 == 1) != id.is_some() {
                    return Ok(None);
                }
                return Ok(Some(u64::from(pointer & 0x7fff_ffff)));
            }
        }
        Ok(None)
    }

    pub(super) fn offset_table(&self, read: &mut ReadAt<'_>) -> Result<Option<u64>, ArchiveError> {
        let mut at = 0;
        for id in [Some(10), Some(11111), None] {
            let Some(found) = self.entry(read, at, id)? else {
                return Ok(None);
            };
            at = found;
        }
        let mut entry = [0; 16];
        if !self.read(read, at, &mut entry)? {
            return Ok(None);
        }
        // The record before Inno Setup 6.5, and the one since.
        let length = u64::from(u32_at(&entry, 4));
        if !matches!(length, 44 | 64) {
            return Ok(None);
        }
        let Some(delta) = u64::from(u32_at(&entry, 0)).checked_sub(self.rva) else {
            return Ok(None);
        };
        let mut signature = [0; 6];
        if delta + length <= self.size
            && self.read(read, delta, &mut signature)?
            && &signature == b"rDlPtS"
        {
            return Ok(Some(self.start + delta));
        }
        Ok(None)
    }
}
