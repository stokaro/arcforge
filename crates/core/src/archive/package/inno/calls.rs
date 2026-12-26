//! The filter that Inno Setup puts on programs before it compresses them.
//!
//! The target of an x86 CALL or JMP is stored as an address in the file
//! instead of a distance, which compresses better. The checksum is of the
//! file as it was, so the filter has to be undone on the way. The author's
//! code works on blocks of 64 KiB and changes nothing across their borders.
use super::ArchiveError;

const BLOCK: usize = 64 * 1024;

pub(in crate::archive::package) struct Calls {
    block: Vec<u8>,
    /// Where the block starts in the file, in the 32 bits that count.
    offset: u32,
}

impl Calls {
    pub(in crate::archive::package) fn new() -> Self {
        Self {
            block: Vec::with_capacity(BLOCK),
            offset: 0,
        }
    }

    /// Take the next bytes of the file, and give every full block to `sink`.
    pub(in crate::archive::package) fn push(
        &mut self,
        mut bytes: &[u8],
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        while !bytes.is_empty() {
            let count = bytes.len().min(BLOCK - self.block.len());
            let (taken, rest) = bytes.split_at(count);
            self.block.extend_from_slice(taken);
            bytes = rest;
            if self.block.len() == BLOCK {
                self.finish(sink)?;
            }
        }
        Ok(())
    }

    /// Give what is left at the end of the file.
    pub(in crate::archive::package) fn finish(
        &mut self,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        if self.block.is_empty() {
            return Ok(());
        }
        restore(&mut self.block, self.offset);
        self.offset = self.offset.wrapping_add(self.block.len() as u32);
        sink(&self.block)?;
        self.block.clear();
        Ok(())
    }
}

/// Turn the addresses in a block back into distances.
fn restore(block: &mut [u8], offset: u32) {
    let end = block.len().saturating_sub(4);
    let mut at = 0;
    while at < end {
        let code = block[at];
        at += 1;
        if !matches!(code, 0xe8 | 0xe9) {
            continue;
        }
        // Only targets less than 16 MiB away were changed.
        if matches!(block[at + 3], 0 | 0xff) {
            let next = offset.wrapping_add(at as u32 + 4);
            let stored = u32::from_le_bytes([block[at], block[at + 1], block[at + 2], 0]);
            let distance = stored.wrapping_sub(next & 0x00ff_ffff);
            if distance & 0x0080_0000 != 0 {
                block[at + 3] = !block[at + 3];
            }
            block[at..at + 3].copy_from_slice(&distance.to_le_bytes()[..3]);
        }
        at += 4;
    }
}

#[cfg(test)]
pub(in crate::archive) mod tests {
    use super::*;

    /// What the compiler does, from the same description.
    pub(in crate::archive) fn encode(file: &[u8]) -> Vec<u8> {
        let mut file = file.to_vec();
        for (index, block) in file.chunks_mut(BLOCK).enumerate() {
            let offset = (index * BLOCK) as u32;
            let mut at = 0;
            while at + 4 < block.len() {
                let code = block[at];
                at += 1;
                if !matches!(code, 0xe8 | 0xe9) {
                    continue;
                }
                if matches!(block[at + 3], 0 | 0xff) {
                    let next = offset.wrapping_add(at as u32 + 4) & 0x00ff_ffff;
                    let distance = u32::from_le_bytes([block[at], block[at + 1], block[at + 2], 0]);
                    if distance & 0x0080_0000 != 0 {
                        block[at + 3] = !block[at + 3];
                    }
                    let address = distance.wrapping_add(next);
                    block[at..at + 3].copy_from_slice(&address.to_le_bytes()[..3]);
                }
                at += 4;
            }
        }
        file
    }

    fn decode(stored: &[u8], step: usize) -> Vec<u8> {
        let mut calls = Calls::new();
        let mut out = Vec::new();
        let mut sink = |bytes: &[u8]| {
            out.extend_from_slice(bytes);
            Ok(())
        };
        for part in stored.chunks(step) {
            calls.push(part, &mut sink).unwrap();
        }
        calls.finish(&mut sink).unwrap();
        out
    }

    #[test]
    fn a_near_call_gets_its_distance_back() {
        // CALL to 0x1000 from the start of the file: the next instruction
        // is at 5, so the distance is 0xffb.
        let mut plain = vec![0xe8, 0xfb, 0x0f, 0, 0];
        plain.extend([0x90; 8]);
        let stored = encode(&plain);
        assert_eq!(stored[..5], [0xe8, 0, 0x10, 0, 0]);
        assert_eq!(decode(&stored, 3), plain);
    }

    #[test]
    fn programs_come_back_in_any_step_and_across_blocks() {
        let mut seed = 7_u32;
        let mut file: Vec<u8> = (0..200_003)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                match (seed >> 16) % 8 {
                    0 => 0xe8,
                    1 => 0xe9,
                    2 | 3 => 0,
                    4 => 0xff,
                    _ => (seed >> 24) as u8,
                }
            })
            .collect();
        // A call over the border of two blocks stays as it is.
        file[BLOCK - 2..BLOCK + 3].copy_from_slice(&[0xe8, 1, 2, 3, 0]);
        let stored = encode(&file);
        assert_ne!(stored, file);
        for step in [1, 4097, BLOCK, 200_003] {
            assert_eq!(decode(&stored, step), file, "steps of {step}");
        }
        for short in 0..9 {
            assert_eq!(decode(&encode(&file[..short]), 2), &file[..short]);
        }
    }
}
