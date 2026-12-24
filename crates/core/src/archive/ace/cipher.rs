//! The password of ACE: Blowfish in CBC mode, with a key from SHA-0 that is
//! padded in a way of its own. Ported from acefile; see
//! `docs/reference/acefile.md`.

use std::io::{self, Read};

use zeroize::Zeroizing;

use super::blowfish::{BLOCK, Blowfish};

/// ACE uses no more of a password.
const LONGEST_PASSWORD: usize = 50;
const BUFFER: usize = 4096;

/// The key of `password`: one block of SHA-0, which is SHA-1 without the
/// rotation of the message words. The words have their lowest byte first.
fn key(password: &[u8]) -> Zeroizing<[u32; 5]> {
    let password = &password[..password.len().min(LONGEST_PASSWORD)];
    let mut block = Zeroizing::new([0; 60]);
    block[..password.len()].copy_from_slice(password);
    block[password.len()] = 0x80;
    let mut words = Zeroizing::new([0_u32; 80]);
    let (bytes, _) = block.as_chunks::<4>();
    for (word, &bytes) in words.iter_mut().zip(bytes) {
        *word = u32::from_le_bytes(bytes);
    }
    words[15] = password.len() as u32 * 8;
    for at in 16..words.len() {
        words[at] = words[at - 16] ^ words[at - 14] ^ words[at - 8] ^ words[at - 3];
    }
    let start = [
        0x6745_2301_u32,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut state = Zeroizing::new(start);
    for (round, word) in words.iter().enumerate() {
        let [a, b, c, d, e] = *state;
        let (mixed, constant) = match round / 20 {
            0 => (b & c | !b & d, 0x5A82_7999),
            1 => (b ^ c ^ d, 0x6ED9_EBA1),
            2 => (b & c | b & d | c & d, 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6_u32),
        };
        let next = a
            .rotate_left(5)
            .wrapping_add(mixed)
            .wrapping_add(e)
            .wrapping_add(*word)
            .wrapping_add(constant);
        *state = [next, a, b.rotate_left(30), c, d];
    }
    for (word, start) in state.iter_mut().zip(start) {
        *word = word.wrapping_add(start);
    }
    state
}

/// Decrypts the data of one file, which can go on through several volumes.
pub(super) struct Decrypt<'a> {
    input: &'a mut dyn Read,
    cipher: Blowfish,
    /// Bytes that were read. Those up to `ready` are decrypted.
    buffer: Zeroizing<Vec<u8>>,
    at: usize,
    ready: usize,
    filled: usize,
}

impl<'a> Decrypt<'a> {
    pub fn new(input: &'a mut dyn Read, password: &[u8]) -> Self {
        Self {
            input,
            cipher: Blowfish::new(&key(password)),
            buffer: Zeroizing::new(vec![0; BUFFER]),
            at: 0,
            ready: 0,
            filled: 0,
        }
    }
}

impl Read for Decrypt<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        while self.at == self.ready {
            self.buffer.copy_within(self.ready..self.filled, 0);
            self.filled -= self.ready;
            (self.at, self.ready) = (0, 0);
            let count = self.input.read(&mut self.buffer[self.filled..])?;
            if count == 0 {
                // A last block that is cut short cannot be decrypted.
                return Ok(0);
            }
            self.filled += count;
            self.ready = self.filled / BLOCK * BLOCK;
            let (blocks, _) = self.buffer[..self.ready].as_chunks_mut();
            self.cipher.decrypt_blocks(blocks);
        }
        let count = output.len().min(self.ready - self.at);
        output[..count].copy_from_slice(&self.buffer[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples in the documentation of acefile.
    #[test]
    fn the_key_and_the_blocks_are_those_of_ace() {
        assert_eq!(
            *key(b"123456789"),
            [3071200156, 3325860325, 4058316933, 1308772094, 896611998]
        );
        let mut decrypted = Vec::new();
        Decrypt::new(&mut &[b'7'; 17][..], b"123456789")
            .read_to_end(&mut decrypted)
            .unwrap();
        assert_eq!(decrypted, b"\t_\xd0a}\x1dh\xdd>h\xe7VJ*_\xea");
    }

    #[test]
    fn only_the_first_fifty_bytes_of_a_password_count() {
        assert_eq!(*key(&[b'a'; 50]), *key(&[b'a'; 60]));
        assert_ne!(*key(&[b'a'; 50]), *key(&[b'a'; 49]));
    }
}
