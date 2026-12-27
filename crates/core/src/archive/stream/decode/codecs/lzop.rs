//! Files of lzop: a header with the name of the file and blocks of LZO1X. The
//! layout is the one that lzop 1.04 wrote with each of its options; no source
//! of it was read.

use std::io::BufRead as _;

use super::super::super::super::lzo;
use super::super::{
    CHUNK, Input, LZOP_MAGIC, LzopHeader, Output, Place, StreamFailure, adler32, next_member,
};

/// The most data that a block has: lzop writes 256 KiB.
const MOST: usize = 64 << 20;

/// What a header says about the blocks behind it.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct LzopBlocks {
    flags: u32,
    /// Each byte is stored as the difference to the one this far before it.
    /// Zero is no filter.
    distance: usize,
}

/// Decode every file up to the end of the input, one behind the other, as
/// `lzop -dc` does.
pub(super) fn decode(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    let mut data = Vec::new();
    let (mut members, mut checked) = (0, true);
    if let Some(Place::Lzop(kind)) = from {
        checked = kind.run(input, output, &mut data)?;
        members = 1;
        if !next_member(input, &LZOP_MAGIC)? {
            return Ok((members, checked));
        }
    }
    loop {
        output.point(input.position, || Place::Member);
        checked &= header(input)?.run(input, output, &mut data)?;
        members += 1;
        if !next_member(input, &LZOP_MAGIC)? {
            return Ok((members, checked));
        }
    }
}

/// Read a header. The input is at its magic number.
fn header(input: &mut Input<'_>) -> Result<LzopBlocks, StreamFailure> {
    let head = input.peek(LzopHeader::MAX_LENGTH)?;
    if head.len() < LZOP_MAGIC.len() && LZOP_MAGIC.starts_with(head) {
        return Err(StreamFailure::Truncated);
    }
    if !head.starts_with(&LZOP_MAGIC) {
        return Err(StreamFailure::damaged(
            "the file does not start with an lzop header",
        ));
    }
    let header = LzopHeader::parse(head).ok_or(StreamFailure::Truncated)?;
    if header.version < LzopHeader::OLDEST {
        return Err(StreamFailure::Unsupported {
            detail: "the file is of an lzop version before 0.94".into(),
        });
    }
    let (covered, sum) =
        head[LZOP_MAGIC.len()..header.length].split_at(header.length - LZOP_MAGIC.len() - 4);
    if check(header.flags & LzopHeader::HEADER_CRC32 != 0, covered).to_be_bytes() != sum {
        return Err(StreamFailure::CheckMismatch {
            check: "lzop header checksum",
        });
    }
    let unsupported = |detail: String| Err(StreamFailure::Unsupported { detail });
    if !(1..=3).contains(&header.method) {
        return unsupported(format!(
            "lzop compression method {} is not LZO1X",
            header.method
        ));
    }
    if header.flags & LzopHeader::EXTRA != 0 {
        return unsupported("the lzop header has an extra field".into());
    }
    let distance = match header.filter {
        None => 0,
        Some(distance @ 1..=16) => distance as usize,
        Some(other) => return unsupported(format!("lzop filter {other} is not known")),
    };
    input.consume(header.length);
    Ok(LzopBlocks {
        flags: header.flags,
        distance,
    })
}

fn check(crc: bool, bytes: &[u8]) -> u32 {
    if crc {
        return crc32fast::hash(bytes);
    }
    let mut state = (1, 0);
    adler32(&mut state, bytes);
    state.1 << 16 | state.0
}

fn word(input: &mut Input<'_>) -> Result<u32, StreamFailure> {
    let mut bytes = [0; 4];
    input.read_exact_or_truncated(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

impl LzopBlocks {
    /// Whether a checksum covers the data of each block.
    fn checked(self) -> bool {
        self.flags & (LzopHeader::DATA_ADLER32 | LzopHeader::DATA_CRC32) != 0
    }

    /// The checksum of a block, when the header says that it has one.
    fn sum(self, input: &mut Input<'_>, bit: u32) -> Result<Option<u32>, StreamFailure> {
        (self.flags & bit != 0).then(|| word(input)).transpose()
    }

    /// Decode the blocks of one file. The result says whether a checksum
    /// covers all of its data.
    fn run(
        self,
        input: &mut Input<'_>,
        output: &mut Output<'_>,
        data: &mut Vec<u8>,
    ) -> Result<bool, StreamFailure> {
        let mismatch = || {
            Err(StreamFailure::CheckMismatch {
                check: "lzop block checksum",
            })
        };
        loop {
            output.point(input.position, || Place::Lzop(self));
            let size = word(input)? as usize;
            if size == 0 {
                return Ok(self.checked());
            }
            let packed = word(input)? as usize;
            if size > MOST || !(1..=size).contains(&packed) {
                return Err(StreamFailure::damaged("a block has an impossible size"));
            }
            let stored = packed == size;
            let of_data = [
                (false, self.sum(input, LzopHeader::DATA_ADLER32)?),
                (true, self.sum(input, LzopHeader::DATA_CRC32)?),
            ];
            // A stored block has no checksums for its packed form.
            let of_packed = if stored {
                [(false, None), (true, None)]
            } else {
                [
                    (false, self.sum(input, LzopHeader::PACKED_ADLER32)?),
                    (true, self.sum(input, LzopHeader::PACKED_CRC32)?),
                ]
            };
            if data.len() < size {
                output
                    .budget
                    .take((size + packed.next_multiple_of(CHUNK)) as u64)?;
                *data = vec![0; size];
                input.reserve(packed);
            }
            let data = &mut data[..size];
            let bytes = input.peek(packed)?;
            if bytes.len() < packed {
                return Err(StreamFailure::Truncated);
            }
            let wrong = |sums: [(bool, Option<u32>); 2], bytes: &[u8]| {
                sums.iter()
                    .any(|(crc, sum)| sum.is_some_and(|sum| sum != check(*crc, bytes)))
            };
            if wrong(of_packed, bytes) {
                return mismatch();
            }
            if stored {
                data.copy_from_slice(bytes);
            } else if lzo::decode(bytes, data) != Ok((packed, size)) {
                return Err(StreamFailure::damaged("a block is not valid LZO1X"));
            }
            if self.distance > 0 {
                for at in self.distance..size {
                    data[at] = data[at].wrapping_add(data[at - self.distance]);
                }
            }
            if wrong(of_data, data) {
                return mismatch();
            }
            input.consume(packed);
            data.chunks(CHUNK)
                .try_for_each(|chunk| output.write(chunk))?;
        }
    }
}

#[cfg(test)]
pub(in crate::archive) mod tests;
