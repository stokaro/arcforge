//! The ADPCM coding of MPQ, for sound with 16 bits. Ported from `adpcm.cpp` of
//! StormLib by Ladislav Zezula (MIT); see `docs/reference/stormlib.md`. This is
//! an altered version: it is written for slices, and it has no encoder.
//!
//! The coding is lossy, so the samples are close to those of the original and
//! are the ones that a game gets.

use super::codec::{Check, too_long, wrong};
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;

const NEXT_STEP: [i8; 32] = [
    -1, 0, -1, 4, -1, 2, -1, 6, -1, 1, -1, 5, -1, 3, -1, 7, -1, 1, -1, 5, -1, 3, -1, 7, -1, 2, -1,
    4, -1, 6, -1, 8,
];

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const LAST_STEP: usize = STEPS.len() - 1;
const FIRST_STEP: usize = 0x2C;

/// The sample before, and how far the next one can be from it.
#[derive(Clone, Copy, Debug)]
struct Channel {
    sample: i16,
    step: usize,
}

/// Decode `data` with one or two channels to at most `most` bytes.
pub(super) fn decode(
    data: &[u8],
    channels: usize,
    most: usize,
    check: Check<'_>,
) -> Result<Vec<u8>, ArchiveError> {
    // The first byte is not used.
    let (Some(&shift), Some(mut codes)) = (data.get(1), data.get(2..)) else {
        return Err(wrong("is cut short"));
    };
    if shift > 31 {
        return Err(wrong("is damaged"));
    }
    let mut output = Vec::new();
    let mut write = |sample: i16| {
        if output.len() + 2 > most {
            return Err(too_long());
        }
        output.extend_from_slice(&sample.to_le_bytes());
        Ok(())
    };
    let mut states = [Channel {
        sample: 0,
        step: FIRST_STEP,
    }; 2];
    for state in &mut states[..channels] {
        let Some((sample, rest)) = codes.split_first_chunk::<2>() else {
            return Err(wrong("is cut short"));
        };
        state.sample = i16::from_le_bytes(*sample);
        codes = rest;
        write(state.sample)?;
    }
    let mut channel = channels - 1;
    for (at, &code) in codes.iter().enumerate() {
        if at.is_multiple_of(CHUNK) {
            check()?;
        }
        channel = (channel + 1) % channels;
        let state = &mut states[channel];
        match code {
            0x80 => state.step = state.step.saturating_sub(1),
            0x81 => {
                state.step = (state.step + 8).min(LAST_STEP);
                // The next code is for this channel again.
                channel = (channel + 1) % channels;
                continue;
            }
            _ => {
                let step = STEPS[state.step];
                let difference = (0..6)
                    .filter(|bit| code >> bit & 1 != 0)
                    .map(|bit| step >> bit)
                    .sum::<i32>()
                    + (step >> shift);
                let sample = i32::from(state.sample)
                    + if code & 0x40 != 0 {
                        -difference
                    } else {
                        difference
                    };
                state.sample = sample.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
                state.step = state
                    .step
                    .saturating_add_signed(NEXT_STEP[usize::from(code & 0x1F)].into())
                    .min(LAST_STEP);
            }
        }
        write(state.sample)?;
    }
    Ok(output)
}
