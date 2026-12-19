//! Research for #114: a provider protocol between ArcForge and a worker
//! process, a worker that loads one Windows WCX module, and a toy format read
//! both ways. The decision is in `docs/research/plugins.md`.
//!
//! The host side trusts nothing a worker sends. The unsafe code is in the
//! `windows` module and the reference WCX module.

pub mod frame;
pub mod host;
pub mod manifest;
pub mod message;
pub mod pe;
pub mod process;
pub mod toy;
#[cfg(windows)]
pub mod windows;
pub mod worker;

use std::fmt::Write as _;

/// Lowercase hexadecimal digits of `bytes`.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// The bytes of lowercase hexadecimal digits, or `None` for anything else.
pub fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let digits = hex.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .as_chunks()
        .0
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect()
}

/// CRC-32 as ZIP and the WCX `FileCRC` field use it.
#[derive(Clone, Copy)]
pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Self {
        Self(u32::MAX)
    }
}

impl Crc32 {
    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u32::from(byte);
            for _ in 0..8 {
                self.0 = (self.0 >> 1) ^ (0xedb8_8320 & (self.0 & 1).wrapping_neg());
            }
        }
    }

    pub fn value(self) -> u32 {
        !self.0
    }
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::default();
    crc.update(bytes);
    crc.value()
}
