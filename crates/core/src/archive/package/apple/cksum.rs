//! POSIX cksum includes the file length, least significant byte first.
//! CKS stores the resulting number in little-endian order.

use super::super::digest::Recorded;

#[derive(Clone, Default)]
pub(in crate::archive::package) struct Cksum {
    value: u32,
    bytes: u64,
}

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut word = (n as u32) << 24;
        let mut k = 0;
        while k < 8 {
            word = (word << 1) ^ if word >> 31 == 1 { 0x04c1_1db7 } else { 0 };
            k += 1;
        }
        table[n] = word;
        n += 1;
    }
    table
};

impl Cksum {
    fn push(&mut self, byte: u8) {
        let index = (self.value >> 24) as u8 ^ byte;
        self.value = (self.value << 8) ^ TABLE[usize::from(index)];
    }

    pub(in crate::archive::package) fn update(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len() as u64;
        for &byte in bytes {
            self.push(byte);
        }
    }

    pub(in crate::archive::package) fn matches(mut self, check: &Recorded) -> bool {
        while self.bytes > 0 {
            self.push(self.bytes as u8);
            self.bytes >>= 8;
        }
        (!self.value).to_le_bytes()[..] == check.value[..]
    }
}
