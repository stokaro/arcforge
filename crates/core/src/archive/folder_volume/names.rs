//! Names as macOS spells them on HFS+. The kernel looks a name up in this
//! spelling, so any other one shows in a listing but does not open.
//!
//! The rule and the table were compared with macOS 26: every character below
//! U+10000 and 20,000 mixed names gave the same spelling (#951).

use std::borrow::Cow;

use unicode_normalization::char::{canonical_combining_class, decompose_canonical};

/// Characters that get a new spelling in later versions of Unicode only.
const NEWER: [u32; 11] = [
    0x1b06, 0x1b08, 0x1b0a, 0x1b0c, 0x1b0e, 0x1b12, 0x1b3b, 0x1b3d, 0x1b40, 0x1b41, 0x1b43,
];

/// The combining marks of Unicode 3.2. The kernel does not sort newer ones.
#[rustfmt::skip]
const MARKS: [(u32, u32); 62] = [
    (0x0300, 0x034e), (0x0360, 0x036f), (0x0483, 0x0486), (0x0591, 0x05a1),
    (0x05a3, 0x05b9), (0x05bb, 0x05bd), (0x05bf, 0x05bf), (0x05c1, 0x05c2),
    (0x05c4, 0x05c4), (0x064b, 0x0655), (0x0670, 0x0670), (0x06d6, 0x06dc),
    (0x06df, 0x06e4), (0x06e7, 0x06e8), (0x06ea, 0x06ed), (0x0711, 0x0711),
    (0x0730, 0x074a), (0x093c, 0x093c), (0x094d, 0x094d), (0x0951, 0x0954),
    (0x09bc, 0x09bc), (0x09cd, 0x09cd), (0x0a3c, 0x0a3c), (0x0a4d, 0x0a4d),
    (0x0abc, 0x0abc), (0x0acd, 0x0acd), (0x0b3c, 0x0b3c), (0x0b4d, 0x0b4d),
    (0x0bcd, 0x0bcd), (0x0c4d, 0x0c4d), (0x0c55, 0x0c56), (0x0ccd, 0x0ccd),
    (0x0d4d, 0x0d4d), (0x0dca, 0x0dca), (0x0e38, 0x0e3a), (0x0e48, 0x0e4b),
    (0x0eb8, 0x0eb9), (0x0ec8, 0x0ecb), (0x0f18, 0x0f19), (0x0f35, 0x0f35),
    (0x0f37, 0x0f37), (0x0f39, 0x0f39), (0x0f71, 0x0f72), (0x0f74, 0x0f74),
    (0x0f7a, 0x0f7d), (0x0f80, 0x0f80), (0x0f82, 0x0f84), (0x0f86, 0x0f87),
    (0x0fc6, 0x0fc6), (0x1037, 0x1037), (0x1039, 0x1039), (0x1714, 0x1714),
    (0x1734, 0x1734), (0x17d2, 0x17d2), (0x18a9, 0x18a9), (0x20d0, 0x20dc),
    (0x20e1, 0x20e1), (0x20e5, 0x20ea), (0x302a, 0x302f), (0x3099, 0x309a),
    (0xfb1e, 0xfb1e), (0xfe20, 0xfe23),
];

fn keeps_spelling(ch: char) -> bool {
    matches!(ch as u32, 0x2000..=0x2fff | 0xf900..=0xfaff | 0x10000..)
        || NEWER.contains(&(ch as u32))
}

fn class(ch: char) -> u8 {
    let at = MARKS.partition_point(|&(_, last)| last < ch as u32);
    match MARKS.get(at) {
        Some(&(first, _)) if first <= ch as u32 => canonical_combining_class(ch),
        _ => 0,
    }
}

fn decomposed(name: &str) -> Cow<'_, str> {
    if name.is_ascii() {
        return Cow::Borrowed(name);
    }
    let mut chars: Vec<char> = Vec::with_capacity(name.len());
    let mut push = |ch: char| {
        let mut at = chars.len();
        let class_of = class(ch);
        while class_of > 0 && at > 0 && class(chars[at - 1]) > class_of {
            at -= 1;
        }
        chars.insert(at, ch);
    };
    for ch in name.chars() {
        if keeps_spelling(ch) {
            push(ch);
        } else {
            decompose_canonical(ch, &mut push);
        }
    }
    Cow::Owned(chars.into_iter().collect())
}

/// The longest name that a catalog record holds, in UTF-16 units.
pub(super) const LONGEST: usize = 255;

/// The name in the catalog, or None if it does not fit. A colon separates
/// folders on HFS+, so the kernel swaps it with the slash.
pub(super) fn on_volume(name: &str) -> Option<Vec<u16>> {
    let units: Vec<u16> = decomposed(name)
        .encode_utf16()
        .map(|unit| match unit {
            0x3a => 0x2f,
            unit => unit,
        })
        .collect();
    (units.len() <= LONGEST).then_some(units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_spelling_of_the_kernel() {
        // What macOS 26 stored for each name on an HFS+ image.
        for (name, stored) in [
            ("Read me.txt", "Read me.txt"),
            ("Caf\u{e9}", "Cafe\u{301}"),
            ("\u{1e69}", "s\u{323}\u{307}"),
            ("\u{344}", "\u{308}\u{301}"),
            (
                "\u{ac00}\u{d7a3}",
                "\u{1100}\u{1161}\u{1112}\u{1175}\u{11c2}",
            ),
            // A later version of Unicode, or a range that Apple left out.
            ("\u{1b06}", "\u{1b06}"),
            ("\u{212b}\u{f900}", "\u{212b}\u{f900}"),
            ("\u{1d15e}\u{2f800}", "\u{1d15e}\u{2f800}"),
            // Known marks are sorted, newer ones stay and separate them.
            ("a\u{301}\u{323}", "a\u{323}\u{301}"),
            ("a\u{350}\u{323}", "a\u{350}\u{323}"),
            ("a\u{345}\u{350}\u{334}", "a\u{345}\u{350}\u{334}"),
        ] {
            assert_eq!(decomposed(name), stored, "{name:?}");
        }
    }

    #[test]
    fn a_name_has_room_for_255_units() {
        assert_eq!(on_volume(&"a".repeat(255)).unwrap().len(), 255);
        assert_eq!(on_volume(&"a".repeat(256)), None);
        // Three units each after the change of spelling.
        assert_eq!(on_volume(&"\u{1d6}".repeat(85)).unwrap().len(), 255);
        assert_eq!(on_volume(&"\u{1d6}".repeat(86)), None);
        assert_eq!(on_volume("a:b").unwrap(), [0x61, 0x2f, 0x62]);
    }
}
