//! The decoded header of an installer: tables one after another, with their
//! offsets and counts at the start. Builds of NSIS differ in the width of
//! these offsets, in the characters of strings and in the longest string.
//! All three are found from the tables themselves.

use std::ops::Range;

use super::super::installer::u32_at;
use super::super::model::CodePage;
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
    /// The Windows language numbers of the language tables. The first is the
    /// language that the script names first.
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

    /// The code page that Windows has for the first language. The strings of
    /// an ANSI installer do not say which one they are in.
    ///
    /// Every script has English unless it names another language, so that one
    /// says nothing about the names.
    pub(super) fn code_page(&self) -> CodePage {
        let language = self.languages.first().map_or(0x0409, |language| *language);
        let number = match (language & 0x3ff, language) {
            (0x04, 0x0404 | 0x0c04 | 0x1404) => 950,
            (0x04, _) => 936,
            (0x11, _) => 932,
            (0x12, _) => 949,
            (0x1e, _) => 874,
            // Serbian has a Cyrillic and a Latin form.
            (0x1a, 0x0c1a | 0x1c1a) | (0x02 | 0x19 | 0x22 | 0x23 | 0x2f, _) => 1251,
            (0x05 | 0x0e | 0x15 | 0x18 | 0x1a | 0x1b | 0x1c | 0x24, _) => 1250,
            (0x08, _) => 1253,
            (0x1f, _) => 1254,
            (0x0d, _) => 1255,
            (0x01 | 0x20 | 0x29, _) => 1256,
            (0x25..=0x27, _) => 1257,
            (0x2a, _) => 1258,
            _ => 1252,
        };
        CodePage {
            number,
            guess: language & 0x3ff == 0x09,
        }
    }
}
