//! The checksum of a data block, as MS-CAB (2.6, CSUMCompute) defines it:
//! the little-endian words of the block XORed together, the bytes past the
//! last whole word taken most significant first.

/// The checksum of `bytes`, starting from `seed`.
pub(super) fn checksum(bytes: &[u8], seed: u32) -> u32 {
    let mut words = bytes.chunks_exact(4);
    let mut value = seed;
    for word in words.by_ref() {
        value ^= u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
    }
    let tail = words
        .remainder()
        .iter()
        .fold(0_u32, |tail, &byte| tail << 8 | u32::from(byte));
    value ^ tail
}

/// The checksum a block's header records: of its data, then of the
/// header's two sizes. `reserve` is the block's reserve area, which MS-CAB
/// counts and libmspack, Wine and Windows' writers leave out.
pub(super) fn block_checksum(sizes: [u8; 4], reserve: &[u8], data: &[u8]) -> (u32, u32) {
    let without = checksum(&sizes, checksum(data, 0));
    if reserve.is_empty() {
        return (without, without);
    }
    let mut with = Vec::with_capacity(reserve.len() + data.len());
    with.extend_from_slice(reserve);
    with.extend_from_slice(data);
    (without, checksum(&sizes, checksum(&with, 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_is_taken_most_significant_byte_first() {
        assert_eq!(checksum(&[1, 2, 3, 4], 0), 0x0403_0201);
        assert_eq!(checksum(&[1, 2, 3, 4, 5], 0), 0x0403_0201 ^ 5);
        assert_eq!(checksum(&[1, 2, 3, 4, 5, 6], 0), 0x0403_0201 ^ 0x0506);
        assert_eq!(checksum(&[1, 2, 3, 4, 5, 6, 7], 0), 0x0403_0201 ^ 0x05_0607);
    }
}
