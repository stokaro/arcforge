//! The decoded header of an installer: tables one after another, with their
//! offsets and counts at the start. Builds of NSIS differ in the width of
//! these offsets, in the characters of strings and in the longest string.
//! All three are found from the tables themselves.

use std::ops::Range;

use super::super::installer::u32_at;
use super::super::model::{CodePage, CodePageReason};
use super::strings::Strings;
use super::{ArchiveError, unsupported};

/// The words of one instruction: its number and six operands.
pub(super) const INSTRUCTION: usize = 28;
/// A section without its name, which has the size of the longest string.
const SECTION: usize = 24;

pub(super) struct Header<'a> {
    /// The program has 64-bit addresses.
    pub wide: bool,
    /// Where the instructions start in the header.
    pub code: usize,
    pub instructions: &'a [[u8; INSTRUCTION]],
    /// The instructions of each section, in the order of the code.
    pub sections: Vec<Range<usize>>,
    pub strings: Strings<'a>,
    /// The Windows language numbers of the language tables, in the order of
    /// the script. The compiler writes the last one first.
    pub languages: Vec<u16>,
}

fn unknown(what: &str) -> ArchiveError {
    unsupported(&format!(
        "its header has {what}, so it is from a build of NSIS that ArcForge does not know"
    ))
}

impl<'a> Header<'a> {
    pub(super) fn read(header: &'a [u8]) -> Result<Self, ArchiveError> {
        // The flags, then an offset and a count for each of eight tables.
        // Only a 64-bit offset has a zero where the third 32-bit one is.
        let word = |index: usize| {
            header
                .get(index * 4..index * 4 + 4)
                .map(|bytes| u32_at(bytes, 0) as usize)
                .ok_or_else(|| unknown("no list of tables"))
        };
        let wide = word(5)? == 0;
        let table = |index: usize| {
            let at = 1 + index * if wide { 3 } else { 2 };
            if wide && word(at + 1)? != 0 {
                return Err(unknown("an impossible table offset"));
            }
            Ok((word(at)?, word(at + if wide { 2 } else { 1 })?))
        };
        let fixed = if wide { 100 } else { 68 };
        let (pages, _) = table(0)?;
        let (sections, section_count) = table(1)?;
        let (code, count) = table(2)?;
        let (strings, _) = table(3)?;
        let (languages, language_count) = table(4)?;
        // Builds without some feature have another value here.
        let (after, _) = table(5)?;
        let end = if (languages..=header.len()).contains(&after) {
            after
        } else {
            header.len()
        };
        let starts = [fixed, pages, sections, code, strings, languages, end];
        if !starts.is_sorted() {
            return Err(unknown("tables in another order"));
        }
        if count.checked_mul(INSTRUCTION) != Some(strings - code) {
            return Err(unknown("instructions of another size"));
        }
        let size = (code - sections).checked_div(section_count).unwrap_or(0);
        if size * section_count != code - sections || section_count > 0 && size < SECTION {
            return Err(unknown("sections of another size"));
        }
        let mut ranges: Vec<_> = (0..section_count)
            .map(|index| {
                let section = sections + index * size;
                let at = u32_at(header, section + 12) as usize;
                at..at.saturating_add(u32_at(header, section + 16) as usize)
            })
            // A line of the list without instructions, such as a group.
            .filter(|range| !range.is_empty())
            .collect();
        if ranges.iter().any(|range| range.end > count) {
            return Err(unknown("a section outside its instructions"));
        }
        ranges.sort_unstable_by_key(|range| range.start);
        let size = (end - languages).checked_div(language_count).unwrap_or(0);
        let languages = (0..if size < 2 { 0 } else { language_count })
            .rev()
            .map(|index| languages + index * size)
            .map(|at| u16::from_le_bytes([header[at], header[at + 1]]))
            .collect();
        Ok(Self {
            wide,
            code,
            instructions: header[code..strings].as_chunks().0,
            sections: ranges,
            strings: Strings::new(&header[strings..starts[5]], wide)?,
            languages,
        })
    }

    /// The code page that the names of an ANSI installer are most likely in.
    /// Nothing in the installer says it.
    ///
    /// Every script has English unless it names another language, so the first
    /// language that is not English points to where the author is. That is
    /// certain enough only when all languages have the same code page.
    pub(super) fn code_page(&self) -> CodePage {
        let mut others = self.languages.iter().filter(|number| !english(**number));
        let Some(number) = others.find_map(|number| ansi_code_page(*number)) else {
            return CodePage {
                number: 1252,
                reason: CodePageReason::MostCommon,
            };
        };
        let same = |language: &u16| ansi_code_page(*language) == Some(number);
        CodePage {
            number,
            reason: if self.languages.iter().all(same) {
                CodePageReason::Languages
            } else {
                CodePageReason::OneLanguage
            },
        }
    }
}

const fn english(language: u16) -> bool {
    language & 0x3ff == 0x09
}

/// The code page that Windows has for a language, as in the language files of
/// NSIS 3.11. `None` for a language that has none there or is not known.
fn ansi_code_page(language: u16) -> Option<u32> {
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

#[cfg(test)]
mod tests {
    use super::ansi_code_page;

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
    fn code_pages_are_those_of_the_language_files() {
        for (page, languages) in LANGUAGE_FILES {
            for &language in languages {
                assert_eq!(ansi_code_page(language), Some(page), "{language}");
            }
        }
        // Armenian, Georgian, Hindi, Khmer, Igbo and Efik need Unicode.
        // Malagasy, Cibemba and Esperanto take the code page of the computer.
        for language in [1067, 1079, 1081, 1107, 1136, 1538, 1536, 1537, 9998] {
            assert_eq!(ansi_code_page(language), None, "{language}");
        }
    }
}
