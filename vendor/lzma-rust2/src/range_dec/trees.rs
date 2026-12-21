//! Compare the optimized choices and lengths with repeated scalar bits,
//! including the complete model, decoder registers and input position.

use super::{RangeDecoder, SliceRangeReader, TOP_VALUE};
use crate::{BIT_MODEL_TOTAL, BIT_MODEL_TOTAL_BITS, PROB_INIT};

fn state(range: u32, code: u32) -> RangeDecoder<SliceRangeReader<'static>> {
    const DATA: [u8; 20] = [0x6d; 20];
    RangeDecoder {
        inner: SliceRangeReader::new(&DATA, DATA.len(), 1),
        code,
        range,
    }
}

fn registers(decoder: &RangeDecoder<SliceRangeReader<'_>>) -> (u32, u32, usize) {
    (decoder.range, decoder.code, decoder.inner.pos())
}

#[test]
fn choice_matches_the_scalar_bit_on_both_sides_of_every_model_boundary() {
    for range in [TOP_VALUE, 0x7fff_ffff, u32::MAX] {
        for p in 1..BIT_MODEL_TOTAL {
            let bound = (range >> BIT_MODEL_TOTAL_BITS) * p;
            for code in [0, bound - 1, bound, range - 1] {
                let (mut original, mut changed) = (state(range, code), state(range, code));
                let (mut a, mut b) = (p as u16, p as u16);
                assert_eq!(original.decode_bit(&mut a), changed.decode_choice(&mut b));
                assert_eq!((a, registers(&original)), (b, registers(&changed)));
            }
        }
    }
}

fn compare_tree<const N: usize>(
    read: impl Fn(&mut RangeDecoder<SliceRangeReader<'_>>, &mut [u16; N]) -> i32,
) {
    let (mut a, mut b) = ([PROB_INIT; N], [PROB_INIT; N]);
    for i in 0..2048u32 {
        // Alternate normalization and an already full range. Keep adapting
        // both models so later samples also cover uneven branch weights.
        let range = if i % 2 == 0 { TOP_VALUE - 1 } else { u32::MAX };
        let code = i.wrapping_mul(0x9e37_79b9) % range;
        let (mut original, mut changed) = (state(range, code), state(range, code));
        let mut symbol = 1;
        while symbol < N {
            symbol = symbol * 2 + original.decode_bit(&mut a[symbol]) as usize;
        }
        assert_eq!((symbol - N) as i32, read(&mut changed, &mut b));
        assert_eq!(a, b);
        assert_eq!(registers(&original), registers(&changed));
    }
}

#[test]
fn all_forward_trees_consume_exactly_the_scalar_input() {
    compare_tree::<8>(|rc, model| rc.decode_short_length(model));
    compare_tree::<8>(|rc, model| rc.decode_bit_tree(model));
    compare_tree::<64>(|rc, model| rc.decode_bit_tree(model));
    compare_tree::<256>(|rc, model| rc.decode_bit_tree(model));
}
