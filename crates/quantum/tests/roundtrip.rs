//! Streams from the test encoder decode to what it encoded. This checks
//! the decoder against an encoder of the same author, so it is not
//! evidence of compatibility by itself: the cabinet corpus, which
//! cabextract, 7-Zip and expand.exe read too, is (see docs/cab.md).

mod support;

use arcforge_quantum::{Decoder, Error, FRAME_SIZE};
use support::encoder::{Random, Token, decode_tokens, encode, random_tokens, tokenize};

fn decode(window_bits: u8, frames: &[support::encoder::Encoded]) -> Result<Vec<u8>, Error> {
    let mut decoder = Decoder::new(window_bits)?;
    let mut data = Vec::new();
    let mut output = Vec::new();
    for frame in frames {
        decoder.decode_frame(&frame.data, frame.size, &mut output)?;
        assert_eq!(output.len(), frame.size);
        data.extend_from_slice(&output);
    }
    Ok(data)
}

#[test]
fn random_tokens_decode_in_every_window() {
    for window_bits in 10..=21 {
        let mut random = Random(u64::from(window_bits));
        let size = (3 << window_bits).min(300_000);
        let (tokens, data) = random_tokens(&mut random, window_bits, size, 30);
        let frames = encode(window_bits, &tokens);
        assert_eq!(
            decode(window_bits, &frames).unwrap(),
            data,
            "window 2^{window_bits}"
        );
    }
}

#[test]
fn text_tokenized_by_matches_decodes() {
    let mut text = Vec::new();
    for line in 0..20_000 {
        text.extend_from_slice(
            format!("Line {line} of a text with {} words.\n", line % 97).as_bytes(),
        );
    }
    for window_bits in [10, 15, 21] {
        let tokens = tokenize(&text, window_bits);
        assert_eq!(decode_tokens(&tokens), text);
        let frames = encode(window_bits, &tokens);
        assert!(frames.len() > 1);
        let packed: usize = frames.iter().map(|frame| frame.data.len()).sum();
        assert!(packed < text.len() / 4, "{packed} of {}", text.len());
        assert_eq!(decode(window_bits, &frames).unwrap(), text);
    }
}

#[test]
fn a_match_before_the_folder_start_is_refused() {
    let frames = encode(
        10,
        &[
            Token::Literal(b'a'),
            Token::Match {
                length: 3,
                offset: 2,
            },
        ],
    );
    assert_eq!(
        decode(10, &frames),
        Err(Error::BeforeStart {
            offset: 2,
            decoded: 1
        })
    );
}

#[test]
fn a_match_past_the_frame_is_refused() {
    let frames = encode(
        10,
        &[
            Token::Literal(b'a'),
            Token::Match {
                length: 9,
                offset: 1,
            },
        ],
    );
    let mut decoder = Decoder::new(10).unwrap();
    let mut output = Vec::new();
    assert_eq!(
        decoder.decode_frame(&frames[0].data, 5, &mut output),
        Err(Error::PastFrame { length: 9, left: 4 })
    );
    assert!(output.is_empty());
    // The decoder refuses the rest of the folder until it is reset.
    assert_eq!(
        decoder.decode_frame(&frames[0].data, 10, &mut output),
        Err(Error::Failed)
    );
    decoder.reset();
    decoder
        .decode_frame(&frames[0].data, 10, &mut output)
        .unwrap();
    assert_eq!(output, b"aaaaaaaaaa");
}

#[test]
fn a_frame_cut_short_is_reported() {
    let (tokens, data) = random_tokens(&mut Random(7), 15, FRAME_SIZE, 50);
    let frames = encode(15, &tokens);
    assert_eq!(decode(15, &frames).unwrap(), data);
    let frame = &frames[0];
    let mut decoder = Decoder::new(15).unwrap();
    let mut output = Vec::new();
    assert_eq!(
        decoder.decode_frame(&frame.data[..frame.data.len() / 2], frame.size, &mut output),
        Err(Error::Truncated)
    );
}
