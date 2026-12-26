//! The two ciphers of Inno Setup, and how the second gets its key: ARC4,
//! XChaCha20 (RFC 8439 with a nonce of 24 bytes) and PBKDF2 with
//! HMAC-SHA-256 (RFC 8018). They only decrypt what an installer holds, with
//! the password that the user gave.
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub(in crate::archive) struct Arc4 {
    state: Zeroizing<[u8; 256]>,
    i: u8,
    j: u8,
}

impl Arc4 {
    /// `key` must not be empty.
    pub(in crate::archive) fn new(key: &[u8]) -> Self {
        let mut state = Zeroizing::new([0; 256]);
        for (value, byte) in (0..=255).zip(state.iter_mut()) {
            *byte = value;
        }
        let mut j = 0_u8;
        for i in 0..256 {
            j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
            state.swap(i, usize::from(j));
        }
        Self { state, i: 0, j: 0 }
    }

    pub(in crate::archive) fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            self.i = self.i.wrapping_add(1);
            let a = self.state[usize::from(self.i)];
            self.j = self.j.wrapping_add(a);
            let b = self.state[usize::from(self.j)];
            self.state[usize::from(self.i)] = b;
            self.state[usize::from(self.j)] = a;
            *byte ^= self.state[usize::from(a.wrapping_add(b))];
        }
    }
}

type Words = Zeroizing<[u32; 16]>;

fn words(key: &[u8; 32], rest: [u32; 4]) -> Words {
    let mut words = Zeroizing::new([0; 16]);
    words[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    for (word, bytes) in words[4..12].iter_mut().zip(key.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*bytes);
    }
    words[12..].copy_from_slice(&rest);
    words
}

fn rounds(words: &mut [u32; 16]) {
    let mut quarter = |a: usize, b: usize, c: usize, d: usize| {
        words[a] = words[a].wrapping_add(words[b]);
        words[d] = (words[d] ^ words[a]).rotate_left(16);
        words[c] = words[c].wrapping_add(words[d]);
        words[b] = (words[b] ^ words[c]).rotate_left(12);
        words[a] = words[a].wrapping_add(words[b]);
        words[d] = (words[d] ^ words[a]).rotate_left(8);
        words[c] = words[c].wrapping_add(words[d]);
        words[b] = (words[b] ^ words[c]).rotate_left(7);
    };
    for _ in 0..10 {
        quarter(0, 4, 8, 12);
        quarter(1, 5, 9, 13);
        quarter(2, 6, 10, 14);
        quarter(3, 7, 11, 15);
        quarter(0, 5, 10, 15);
        quarter(1, 6, 11, 12);
        quarter(2, 7, 8, 13);
        quarter(3, 4, 9, 14);
    }
}

/// The key of a long nonce's stream, from the first 16 bytes of the nonce.
fn subkey(key: &[u8; 32], nonce: [u32; 4]) -> Zeroizing<[u8; 32]> {
    let mut mixed = words(key, nonce);
    rounds(&mut mixed);
    let mut out = Zeroizing::new([0; 32]);
    let taken = mixed[..4].iter().chain(&mixed[12..]);
    for (bytes, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(taken) {
        *bytes = word.to_le_bytes();
    }
    out
}

pub(in crate::archive) struct XChaCha20 {
    words: Words,
    block: Zeroizing<[u8; 64]>,
    used: usize,
}

impl XChaCha20 {
    pub(in crate::archive) fn new(key: &[u8; 32], nonce: &[u8; 24]) -> Self {
        let mut parts = [0; 6];
        for (part, bytes) in parts.iter_mut().zip(nonce.as_chunks::<4>().0) {
            *part = u32::from_le_bytes(*bytes);
        }
        let [a, b, c, d, e, f] = parts;
        let key = subkey(key, [a, b, c, d]);
        Self {
            words: words(&key, [0, 0, e, f]),
            block: Zeroizing::new([0; 64]),
            used: 64,
        }
    }

    pub(in crate::archive) fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            if self.used == 64 {
                let mut mixed = self.words.clone();
                rounds(&mut mixed);
                let blocks = self.block.as_chunks_mut::<4>().0.iter_mut();
                for (bytes, (mixed, word)) in blocks.zip(mixed.iter().zip(self.words.iter())) {
                    *bytes = mixed.wrapping_add(*word).to_le_bytes();
                }
                let (count, carry) = self.words[12].overflowing_add(1);
                self.words[12] = count;
                self.words[13] = self.words[13].wrapping_add(u32::from(carry));
                self.used = 0;
            }
            *byte ^= self.block[self.used];
            self.used += 1;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many keys this thread derived.
    pub(super) static DERIVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One block of PBKDF2 with HMAC-SHA-256. `poll` can stop it: the installer
/// says how many iterations there are.
pub(in crate::archive) fn pbkdf2<E>(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    poll: &mut dyn FnMut() -> Result<(), E>,
) -> Result<Zeroizing<[u8; 32]>, E> {
    #[cfg(test)]
    DERIVED.with(|count| count.set(count.get() + 1));
    let mut key = Zeroizing::new([0; 64]);
    if password.len() > key.len() {
        key[..32].copy_from_slice(&Sha256::digest(password));
    } else {
        key[..password.len()].copy_from_slice(password);
    }
    let keyed = |pad: u8| Sha256::new_with_prefix(Zeroizing::new(key.map(|byte| byte ^ pad)));
    let (inner, outer) = (keyed(0x36), keyed(0x5c));
    let mac = |text: &[&[u8]]| -> [u8; 32] {
        let mut hash = inner.clone();
        for part in text {
            hash.update(part);
        }
        outer
            .clone()
            .chain_update(hash.finalize())
            .finalize()
            .into()
    };
    let mut last = Zeroizing::new(mac(&[salt, &1_u32.to_be_bytes()]));
    let mut out = last.clone();
    for round in 1..iterations {
        if round.is_multiple_of(1024) {
            poll()?;
        }
        *last = mac(&[last.as_slice()]);
        for (byte, next) in out.iter_mut().zip(last.iter()) {
            *byte ^= next;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn counting() -> [u8; 32] {
        std::array::from_fn(|at| at as u8)
    }

    #[test]
    fn arc4_gives_its_published_vector() {
        let mut data = *b"Plaintext";
        let (first, rest) = data.split_at_mut(4);
        let mut cipher = Arc4::new(b"Key");
        cipher.apply(first);
        cipher.apply(rest);
        assert_eq!(hex(&data), "bbf316e8d940af0ad3");
    }

    /// The draft-irtf-cfrg-xchacha vector for the key of the long nonce.
    #[test]
    fn a_long_nonce_makes_the_published_key() {
        let nonce = [0x0900_0000, 0x4a00_0000, 0, 0x2759_4131];
        assert_eq!(
            hex(subkey(&counting(), nonce).as_slice()),
            "82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc"
        );
    }

    /// RFC 8439, 2.3.2, which sets the counter and a nonce of 12 bytes.
    #[test]
    fn chacha20_gives_the_published_block() {
        let mut cipher = XChaCha20 {
            words: words(&counting(), [1, 0x0900_0000, 0x4a00_0000, 0]),
            block: Zeroizing::new([0; 64]),
            used: 64,
        };
        let mut data = [0; 64];
        for part in data.chunks_mut(7) {
            cipher.apply(part);
        }
        assert_eq!(
            hex(&data),
            "10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e\
             d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e"
        );
    }

    #[test]
    fn a_derived_key_gives_the_published_vectors_and_can_be_stopped() {
        let mut go = || Ok::<_, Infallible>(());
        let key = |iterations, go: &mut dyn FnMut() -> Result<(), Infallible>| {
            hex(pbkdf2(b"password", b"salt", iterations, go)
                .unwrap()
                .as_slice())
        };
        assert_eq!(
            key(1, &mut go),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            key(4096, &mut go),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
        let long = pbkdf2(&[b'x'; 65], b"salt", 1, &mut go).unwrap();
        let hashed = pbkdf2(&Sha256::digest([b'x'; 65]), b"salt", 1, &mut go).unwrap();
        assert_eq!(long, hashed);
        let mut calls = 0;
        let stopped = pbkdf2(b"password", b"salt", u32::MAX, &mut || {
            calls += 1;
            if calls == 3 { Err(()) } else { Ok(()) }
        });
        assert!(stopped.is_err());
    }
}
