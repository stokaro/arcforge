//! The four checksums that a Btrfs volume can have.
use super::super::crc32c;
use sha2::{Digest, Sha256};
use twox_hash::XxHash64;

/// How long the longest one is.
pub(super) const LONGEST: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Crc32c,
    XxHash,
    Sha256,
    Blake2b,
}

impl Kind {
    pub fn of(number: u64) -> Option<Self> {
        Some(match number {
            0 => Self::Crc32c,
            1 => Self::XxHash,
            2 => Self::Sha256,
            3 => Self::Blake2b,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Crc32c => "CRC-32C",
            Self::XxHash => "xxHash (64 bits)",
            Self::Sha256 => "SHA-256",
            Self::Blake2b => "BLAKE2b (256 bits)",
        }
    }

    pub fn len(self) -> usize {
        match self {
            Self::Crc32c => 4,
            Self::XxHash => 8,
            Self::Sha256 | Self::Blake2b => LONGEST,
        }
    }

    /// Whether `stored` starts with the checksum of `bytes`.
    pub fn matches(self, bytes: &[u8], stored: &[u8]) -> bool {
        match self {
            Self::Crc32c => stored.starts_with(&(!crc32c(u32::MAX, bytes)).to_le_bytes()),
            Self::XxHash => stored.starts_with(&XxHash64::oneshot(0, bytes).to_le_bytes()),
            Self::Sha256 => stored.starts_with(&Sha256::digest(bytes)),
            Self::Blake2b => stored.starts_with(&blake2b(bytes)),
        }
    }
}

/// BLAKE2b with 256 bits and no key, as RFC 7693 describes it.
fn blake2b(bytes: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 128;
    const START: [u64; 8] = [
        0x6a09_e667_f3bc_c908,
        0xbb67_ae85_84ca_a73b,
        0x3c6e_f372_fe94_f82b,
        0xa54f_f53a_5f1d_36f1,
        0x510e_527f_ade6_82d1,
        0x9b05_688c_2b3e_6c1f,
        0x1f83_d9ab_fb41_bd6b,
        0x5be0_cd19_137e_2179,
    ];
    let mut state = START;
    // The parameters: the length, no key, one leaf.
    state[0] ^= 0x0101_0000 ^ 32;
    let blocks = bytes.len().div_ceil(BLOCK).max(1);
    for n in 0..blocks {
        let part = &bytes[n * BLOCK..bytes.len().min((n + 1) * BLOCK)];
        let mut block = [0; BLOCK];
        block[..part.len()].copy_from_slice(part);
        let count = (n * BLOCK + part.len()) as u128;
        compress(&mut state, &START, &block, count, n + 1 == blocks);
    }
    let mut sum = [0; 32];
    for (part, word) in sum.as_chunks_mut::<8>().0.iter_mut().zip(state) {
        *part = word.to_le_bytes();
    }
    sum
}

fn compress(state: &mut [u64; 8], start: &[u64; 8], block: &[u8; 128], count: u128, last: bool) {
    const ORDER: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    const MIXED: [[usize; 4]; 8] = [
        [0, 4, 8, 12],
        [1, 5, 9, 13],
        [2, 6, 10, 14],
        [3, 7, 11, 15],
        [0, 5, 10, 15],
        [1, 6, 11, 12],
        [2, 7, 8, 13],
        [3, 4, 9, 14],
    ];
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks::<8>().0) {
        *word = u64::from_le_bytes(*bytes);
    }
    let mut v = [0; 16];
    v[..8].copy_from_slice(state);
    v[8..].copy_from_slice(start);
    v[12] ^= count as u64;
    v[13] ^= (count >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    for round in 0..12 {
        let order = &ORDER[round % 10];
        for (n, [a, b, c, d]) in MIXED.into_iter().enumerate() {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(words[order[2 * n]]);
            v[d] = (v[d] ^ v[a]).rotate_right(32);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(24);
            v[a] = v[a]
                .wrapping_add(v[b])
                .wrapping_add(words[order[2 * n + 1]]);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(63);
        }
    }
    for n in 0..8 {
        state[n] ^= v[n] ^ v[n + 8];
    }
}

#[cfg(test)]
mod tests {
    use super::Kind;

    /// What `hashlib` of Python and the description of each algorithm give.
    #[test]
    fn checksums_are_the_known_ones() {
        let bytes: Vec<u8> = (0..300_u32).map(|n| n as u8).collect();
        for (kind, len, wanted) in SUMS {
            let stored: Vec<u8> = (0..wanted.len() / 2)
                .map(|n| u8::from_str_radix(&wanted[2 * n..2 * n + 2], 16).unwrap())
                .collect();
            assert_eq!(stored.len(), kind.len());
            assert!(kind.matches(&bytes[..len], &stored), "{kind:?} {len}");
            assert!(!kind.matches(&bytes[..len + 1], &stored), "{kind:?} {len}");
        }
    }

    const SUMS: [(Kind, usize, &str); 7] = [
        (Kind::Crc32c, 9, "a8c54471"),
        (Kind::XxHash, 9, "5b8cc7a78457d867"),
        (Kind::XxHash, 299, "21188cbb811033d2"),
        (
            Kind::Sha256,
            9,
            "f8348e0b1df00833cbbbd08f07abdecc10c0efb78829d7828c62a7f36d0cc549",
        ),
        (
            Kind::Blake2b,
            0,
            "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8",
        ),
        (
            Kind::Blake2b,
            128,
            "c3582f71ebb2be66fa5dd750f80baae97554f3b015663c8be377cfcb2488c1d1",
        ),
        (
            Kind::Blake2b,
            299,
            "f351d21f2efb4cc36ee826688ca45042adec157b37432a1e3b3e5384b8c2a831",
        ),
    ];
}
