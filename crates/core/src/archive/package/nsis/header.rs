//! The decoded header of an installer: tables one after another, with their
//! offsets and counts at the start. Builds of NSIS differ in the width of
//! these offsets, in the characters of strings and in the longest string.
//! All three are found from the tables themselves.

use std::ops::Range;

use super::super::super::code_page;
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
        let Some(number) = others.find_map(|number| code_page::of_language(*number)) else {
            return CodePage {
                number: 1252,
                reason: CodePageReason::MostCommon,
            };
        };
        let same = |language: &u16| code_page::of_language(*language) == Some(number);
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
