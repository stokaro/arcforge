//! The Windows code pages that mail names by number.

use encoding_rs::Encoding;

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
    use super::encoding;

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
}
