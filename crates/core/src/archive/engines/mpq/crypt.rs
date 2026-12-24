//! The hash and the cipher of MPQ. Both use one table that a small generator
//! makes. The key of a table is the hash of a fixed name, and the key of a
//! file is the hash of its own name, so nothing here is secret.

use std::sync::LazyLock;

static TABLE: LazyLock<[u32; 0x500]> = LazyLock::new(|| {
    let mut table = [0; 0x500];
    let mut seed = 0x0010_0001_u32;
    let mut next = || {
        seed = (seed * 125 + 3) % 0x002A_AAAB;
        seed & 0xFFFF
    };
    for column in 0..0x100 {
        for row in 0..5 {
            table[row * 0x100 + column] = (next() << 16) | next();
        }
    }
    table
});

/// What a hash is for. The value picks a part of the table.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive::engines) enum Purpose {
    /// The two values that the hash table has for a name.
    NameA = 1,
    NameB = 2,
    /// The key of a file or of a table.
    Key = 3,
}

/// Names differ neither by case nor by the direction of a slash.
pub(in crate::archive::engines) fn hash(name: &[u8], purpose: Purpose) -> u32 {
    let part = purpose as usize * 0x100;
    let (mut first, mut second) = (0x7FED_7FED_u32, 0xEEEE_EEEE_u32);
    for &byte in name {
        let byte = match byte {
            b'/' => b'\\',
            _ => byte.to_ascii_uppercase(),
        };
        first = TABLE[part + usize::from(byte)] ^ first.wrapping_add(second);
        second = u32::from(byte)
            .wrapping_add(first)
            .wrapping_add(second)
            .wrapping_add(second << 5)
            .wrapping_add(3);
    }
    first
}

/// Decrypts words one after another. Bytes after the last whole word are not
/// encrypted.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive::engines) struct Cipher {
    key: u32,
    seed: u32,
}

impl Cipher {
    pub(in crate::archive::engines) fn new(key: u32) -> Self {
        Self {
            key,
            seed: 0xEEEE_EEEE,
        }
    }

    pub(in crate::archive::engines) fn decrypt(&mut self, bytes: &mut [u8]) {
        for word in bytes.as_chunks_mut::<4>().0 {
            self.seed = self
                .seed
                .wrapping_add(TABLE[0x400 + (self.key & 0xFF) as usize]);
            let plain = u32::from_le_bytes(*word) ^ self.key.wrapping_add(self.seed);
            self.key = ((!self.key << 21).wrapping_add(0x1111_1111)) | (self.key >> 11);
            self.seed = plain
                .wrapping_add(self.seed)
                .wrapping_add(self.seed << 5)
                .wrapping_add(3);
            *word = plain.to_le_bytes();
        }
    }
}

/// Encrypts, for the archives that the tests build.
#[cfg(test)]
pub(in crate::archive::engines) fn encrypt(bytes: &mut [u8], key: u32) {
    let mut cipher = Cipher::new(key);
    for word in bytes.as_chunks_mut::<4>().0 {
        // The same steps, with the plain word known instead of the other.
        let plain = u32::from_le_bytes(*word);
        cipher.seed = cipher
            .seed
            .wrapping_add(TABLE[0x400 + (cipher.key & 0xFF) as usize]);
        *word = (plain ^ cipher.key.wrapping_add(cipher.seed)).to_le_bytes();
        cipher.key = ((!cipher.key << 21).wrapping_add(0x1111_1111)) | (cipher.key >> 11);
        cipher.seed = plain
            .wrapping_add(cipher.seed)
            .wrapping_add(cipher.seed << 5)
            .wrapping_add(3);
    }
}
