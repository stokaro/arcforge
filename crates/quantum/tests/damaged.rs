//! Damaged frames: flipped bits, cut frames, sizes that do not match and
//! noise. Each decode ends with the declared size or an error, never a
//! panic, and an error stops the folder until a reset. The fuzz target in
//! `fuzz/` runs the same checks on inputs libFuzzer chooses.

mod support;

use arcforge_quantum::{Decoder, Error, FRAME_SIZE};
use support::encoder::{Random, encode, random_tokens};

/// Decode `frames` in order; the data and the first error, if any.
fn decode(window_bits: u8, frames: &[(Vec<u8>, usize)]) -> (Vec<u8>, Option<Error>) {
    let mut decoder = Decoder::new(window_bits).unwrap();
    let mut data = Vec::new();
    let mut output = Vec::new();
    for (frame, size) in frames {
        match decoder.decode_frame(frame, *size, &mut output) {
            Ok(()) => {
                assert_eq!(output.len(), *size);
                data.extend_from_slice(&output);
            }
            Err(error) => {
                assert!(output.is_empty());
                // Nothing reads on after an error.
                assert_eq!(
                    decoder.decode_frame(frame, *size, &mut output),
                    Err(Error::Failed)
                );
                return (data, Some(error));
            }
        }
    }
    (data, None)
}

fn valid(seed: u64, window_bits: u8, size: usize) -> (Vec<(Vec<u8>, usize)>, Vec<u8>) {
    let (tokens, data) = random_tokens(&mut Random(seed), window_bits, size, 40);
    let frames = encode(window_bits, &tokens)
        .into_iter()
        .map(|frame| (frame.data, frame.size))
        .collect();
    (frames, data)
}

#[test]
fn flipped_bits_decode_to_the_declared_size_or_fail() {
    let mut random = Random(828);
    for window_bits in [10, 12, 15, 17, 21] {
        let (frames, data) = valid(u64::from(window_bits), window_bits, 3 * FRAME_SIZE + 999);
        assert_eq!(decode(window_bits, &frames), (data.clone(), None));
        for _ in 0..60 {
            let mut damaged = frames.clone();
            let frame = random.below(damaged.len() as u64) as usize;
            let bytes = &mut damaged[frame].0;
            for _ in 0..1 + random.below(4) {
                let at = random.below(bytes.len() as u64) as usize;
                bytes[at] ^= 1 << random.below(8);
            }
            let (decoded, _) = decode(window_bits, &damaged);
            // Frames before the damaged one are untouched.
            let before: usize = damaged[..frame].iter().map(|(_, size)| size).sum();
            assert_eq!(
                decoded[..before.min(decoded.len())],
                data[..before.min(decoded.len())]
            );
        }
    }
}

#[test]
fn a_cut_frame_is_truncated_or_fails_and_never_reads_on() {
    let (frames, _) = valid(5, 16, 2 * FRAME_SIZE);
    for keep in [0, 1, 2, 3, 10, frames[0].0.len() / 2, frames[0].0.len() - 1] {
        let cut = vec![(frames[0].0[..keep].to_vec(), frames[0].1)];
        let (decoded, error) = decode(16, &cut);
        assert!(decoded.is_empty());
        assert!(error.is_some(), "kept {keep} bytes");
    }
}

#[test]
fn sizes_that_do_not_match_the_data_fail_or_read_garbage_of_that_size() {
    let (frames, _) = valid(9, 14, FRAME_SIZE);
    for size in [0, 1, 100, FRAME_SIZE - 1, FRAME_SIZE] {
        let frame = vec![(frames[0].0.clone(), size)];
        let (decoded, error) = decode(14, &frame);
        assert!(error.is_some() || decoded.len() == size, "size {size}");
    }
    let (_, error) = decode(14, &[(frames[0].0.clone(), FRAME_SIZE + 1)]);
    assert_eq!(error, Some(Error::FrameSize(FRAME_SIZE + 1)));
}

#[test]
fn noise_never_panics() {
    let mut random = Random(0x0828);
    for _ in 0..400 {
        let window_bits = 10 + random.below(12) as u8;
        let frames: Vec<(Vec<u8>, usize)> = (0..1 + random.below(3))
            .map(|_| {
                let length = random.below(3000) as usize;
                let bytes = (0..length).map(|_| random.next() as u8).collect();
                (bytes, random.below(FRAME_SIZE as u64 + 1) as usize)
            })
            .collect();
        decode(window_bits, &frames);
    }
}
