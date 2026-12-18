//! A folder of frames from arbitrary bytes: the first byte picks the
//! window, then each frame is a declared size and a length, both 16-bit
//! little-endian, and that many bytes. A decode gives the declared size or
//! an error, and nothing reads on after an error.

#![no_main]

use arcforge_quantum::{Decoder, FRAME_SIZE};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    let Some((&first, mut rest)) = input.split_first() else {
        return;
    };
    let mut decoder = Decoder::new(10 + first % 12).unwrap();
    let mut output = Vec::new();
    let mut failed = false;
    while rest.len() >= 4 {
        let size = usize::from(u16::from_le_bytes([rest[0], rest[1]])) % (FRAME_SIZE + 2);
        let length = usize::from(u16::from_le_bytes([rest[2], rest[3]])).min(rest.len() - 4);
        let frame = &rest[4..4 + length];
        rest = &rest[4 + length..];
        match decoder.decode_frame(frame, size, &mut output) {
            Ok(()) => {
                assert!(!failed, "a frame read after an error");
                assert_eq!(output.len(), size);
            }
            Err(_) => {
                assert!(output.is_empty());
                failed = true;
            }
        }
    }
});
