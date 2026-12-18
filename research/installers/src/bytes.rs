//! Checked reads from an untrusted slice.

use crate::{Error, Result, damaged};

/// `len` bytes at `at`, or an error when the file does not hold them.
pub fn at(data: &[u8], at: u64, len: u64) -> Result<&[u8]> {
    let range = usize::try_from(at).ok().zip(
        at.checked_add(len)
            .and_then(|end| usize::try_from(end).ok()),
    );
    match range.and_then(|(start, end)| data.get(start..end)) {
        Some(bytes) => Ok(bytes),
        None => damaged(format!("{len} bytes at {at:#x} are outside the file")),
    }
}

/// A forward reader. Little-endian unless the name says otherwise.
#[derive(Clone)]
pub struct Cursor<'a> {
    pub data: &'a [u8],
    pub pos: u64,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8], pos: u64) -> Self {
        Cursor { data, pos }
    }

    pub fn take(&mut self, len: u64) -> Result<&'a [u8]> {
        let bytes = at(self.data, self.pos, len)?;
        self.pos += len;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self.take(N as u64)?;
        bytes
            .try_into()
            .map_err(|_| Error::Damaged("short read".into()))
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    pub fn u16_be(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    pub fn u32_be(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    pub fn u64_be(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    /// A NUL-terminated string of at most `max` bytes, without the NUL.
    pub fn cstr(&mut self, max: usize) -> Result<&'a [u8]> {
        let start = usize::try_from(self.pos).unwrap_or(usize::MAX);
        let rest = self.data.get(start..).unwrap_or_default();
        let Some(len) = rest.iter().take(max).position(|&b| b == 0) else {
            return damaged(format!("a name at {:#x} has no end", self.pos));
        };
        self.pos += len as u64 + 1;
        Ok(&rest[..len])
    }
}

pub fn u16_at(data: &[u8], pos: u64) -> Result<u16> {
    Cursor::new(data, pos).u16()
}
pub fn u32_at(data: &[u8], pos: u64) -> Result<u32> {
    Cursor::new(data, pos).u32()
}

/// A name as text. The formats here do not record a code page, so bytes above
/// 127 are shown as Latin-1; a product must let the user pick the encoding.
pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}
