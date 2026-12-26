//! The code pages of Windows and DOS by number and by language.

use encoding_rs::Encoding;

/// The code page that Windows has for a language, as in the language files of
/// NSIS 3.11. `None` for a language that has none there or is not known.
pub(super) fn of_language(language: u16) -> Option<u32> {
    Some(match (language, language & 0x3ff) {
        // Asturian, Kurdish and Valencian have numbers that only NSIS uses.
        (9997 | 0x8200, _) => 1252,
        (9999, _) => 1254,
        (0x0404 | 0x0c04 | 0x1404, _) => 950,
        // Serbian has a Cyrillic and a Latin form.
        (0x0c1a | 0x1c1a, _) => 1251,
        (_, 0x04) => 936,
        (_, 0x11) => 932,
        (_, 0x12) => 949,
        (_, 0x1e) => 874,
        (_, 0x05 | 0x0e | 0x15 | 0x18 | 0x1a | 0x1b | 0x1c | 0x24) => 1250,
        (_, 0x02 | 0x19 | 0x22 | 0x23 | 0x2f | 0x44 | 0x50) => 1251,
        (_, 0x03 | 0x06 | 0x07 | 0x09 | 0x0a | 0x0b | 0x0c | 0x0f | 0x10 | 0x13 | 0x14) => 1252,
        (_, 0x16 | 0x1d | 0x21 | 0x2d | 0x36 | 0x3c | 0x3e | 0x41 | 0x43 | 0x52 | 0x56) => 1252,
        (_, 0x6a | 0x7e | 0x83 | 0x91) => 1252,
        (_, 0x08) => 1253,
        (_, 0x1f) => 1254,
        (_, 0x0d) => 1255,
        (_, 0x01 | 0x20 | 0x29 | 0x63) => 1256,
        (_, 0x25..=0x27) => 1257,
        (_, 0x2a) => 1258,
        _ => return None,
    })
}

/// The encoding of the code page `number`, when ArcForge can decode it.
pub(super) fn encoding(number: u32) -> Option<&'static Encoding> {
    let label = match number {
        1200 => "utf-16le".to_owned(),
        1201 => "utf-16be".into(),
        65001 => "utf-8".into(),
        // ASCII, which writers use for text with other letters too.
        20127 => "windows-1252".into(),
        932 => "shift_jis".into(),
        936 => "gbk".into(),
        949 => "euc-kr".into(),
        950 => "big5".into(),
        866 => "ibm866".into(),
        20866 => "koi8-r".into(),
        21866 => "koi8-u".into(),
        10000 => "macintosh".into(),
        10007 => "x-mac-cyrillic".into(),
        50220..=50222 => "iso-2022-jp".into(),
        51932 => "euc-jp".into(),
        51949 => "euc-kr".into(),
        54936 => "gb18030".into(),
        28591..=28606 => format!("iso-8859-{}", number - 28590),
        number => format!("windows-{number}"),
    };
    Encoding::for_label(label.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::{encoding, of_language};

    /// The number and the code page in each language file of NSIS 3.11. Those
    /// with no code page or only with Unicode are not here.
    const LANGUAGE_FILES: [(u32, &[u16]); 14] = [
        (874, &[1054]),
        (932, &[1041]),
        (936, &[2052]),
        (949, &[1042]),
        (950, &[1028]),
        (
            1250,
            &[1029, 1038, 1045, 1048, 1050, 1051, 1052, 1060, 2074, 5146],
        ),
        (1251, &[1026, 1049, 1058, 1059, 1071, 1092, 1104, 3098]),
        (
            1252,
            &[
                1027, 1030, 1031, 1034, 1035, 1036, 1039, 1040, 1043, 1044, 1046, 1053, 1057, 1069,
                1078, 1086, 1089, 1091, 1106, 1110, 1130, 1150, 1155, 1169, 2068, 2070, 2108, 3082,
                4103, 9997, 33280,
            ],
        ),
        (1253, &[1032]),
        (1254, &[1055, 9999]),
        (1255, &[1037]),
        (1256, &[1025, 1065, 1123]),
        (1257, &[1061, 1062, 1063]),
        (1258, &[1066]),
    ];

    #[test]
    fn code_pages_have_the_encodings_of_their_numbers() {
        for (number, name) in [
            (1251, "windows-1251"),
            (28592, "ISO-8859-2"),
            (28605, "ISO-8859-15"),
            (932, "Shift_JIS"),
            (65001, "UTF-8"),
            (20866, "KOI8-R"),
        ] {
            assert_eq!(encoding(number).unwrap().name(), name);
        }
        assert!(encoding(437).is_none());
        assert!(encoding(0).is_none());
    }

    #[test]
    fn code_pages_are_those_of_the_language_files() {
        for (page, languages) in LANGUAGE_FILES {
            for &language in languages {
                assert_eq!(of_language(language), Some(page), "{language}");
            }
        }
        // Armenian, Georgian, Hindi, Khmer, Igbo and Efik need Unicode.
        // Malagasy, Cibemba and Esperanto take the code page of the computer.
        for language in [1067, 1079, 1081, 1107, 1136, 1538, 1536, 1537, 9998] {
            assert_eq!(of_language(language), None, "{language}");
        }
    }
}
