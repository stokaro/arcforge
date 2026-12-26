//! The code page of the strings in a build without Unicode. It is the one of
//! the computer that made the installer, and no field has its number.
use std::ops::RangeInclusive;

use super::super::model::{CodePage, CodePageReason};
use crate::archive::code_page;

/// The low ten bits of every language number for English.
const ENGLISH: u16 = 0x09;

/// The bytes that start a character of two bytes, and the code pages with
/// these bytes that a computer with Windows can have, the most common first.
const PAGES: [(&[RangeInclusive<u8>], &[u32]); 3] = [
    (
        &[],
        &[1252, 874, 1250, 1251, 1253, 1254, 1255, 1256, 1257, 1258],
    ),
    (&[0x81..=0x9f, 0xe0..=0xfc], &[932]),
    (&[0x81..=0xfe], &[936, 949, 950]),
];

/// Whether `byte` is in a set that has a bit for each byte.
pub(super) fn has(set: &[u8], byte: u8) -> bool {
    set.get(usize::from(byte / 8))
        .is_some_and(|bits| bits >> (byte % 8) & 1 == 1)
}

/// The most likely code page. `lead` is the set of the bytes that started a
/// character of two bytes on the computer that made the installer, and
/// `languages` are the numbers of the languages and of their code pages.
pub(super) fn guess(lead: &[u8], languages: &[(u32, u32)]) -> CodePage {
    let starts = |ranges: &[RangeInclusive<u8>]| {
        (0..=u8::MAX).all(|byte| has(lead, byte) == ranges.iter().any(|r| r.contains(&byte)))
    };
    let (_, possible) = PAGES
        .iter()
        .find(|(ranges, _)| starts(ranges))
        .unwrap_or(&PAGES[0]);
    let fits = |page: &u32| possible.contains(page);
    let pages = languages.iter().map(|&(language, page)| {
        let language = u16::try_from(language).unwrap_or(0);
        // A language can have the code page 0. Setup then offers it on
        // every computer.
        let page = Some(page)
            .filter(fits)
            .or_else(|| code_page::of_language(language).filter(fits));
        (language & 0x3ff == ENGLISH, page)
    });
    // The rule for NSIS: every script has English unless it names another
    // language, so the first one that is not English points to where the
    // author is.
    let first = pages
        .clone()
        .filter(|(english, page)| !(*english && *page == Some(1252)))
        .find_map(|(_, page)| page);
    let (number, reason) = match first {
        Some(number) if pages.clone().all(|(_, page)| page == Some(number)) => {
            (number, CodePageReason::Languages)
        }
        Some(number) => (number, CodePageReason::OneLanguage),
        None if possible[0] == 1252 => (1252, CodePageReason::MostCommon),
        None => (possible[0], CodePageReason::Computer),
    };
    CodePage { number, reason }
}
