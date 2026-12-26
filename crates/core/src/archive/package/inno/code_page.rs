//! The code page of the strings in a build without Unicode. It is the one of
//! the computer that made the installer, and no field has its number.
use super::super::model::{CodePage, CodePageReason};
use crate::archive::code_page;

/// The low ten bits of every language number for English.
const ENGLISH: u16 = 0x09;

/// Whether `byte` is in a set that has a bit for each byte.
pub(super) fn has(set: &[u8], byte: u8) -> bool {
    set.get(usize::from(byte / 8))
        .is_some_and(|bits| bits >> (byte % 8) & 1 == 1)
}

/// The code pages that a computer with Windows can have when the bytes in
/// `lead` start a character of two bytes there, the most common first.
fn possible(lead: &[u8]) -> &'static [u32] {
    let same = |starts: fn(u8) -> bool| (0..=u8::MAX).all(|byte| has(lead, byte) == starts(byte));
    if same(|byte| matches!(byte, 0x81..=0x9f | 0xe0..=0xfc)) {
        &[932]
    } else if same(|byte| matches!(byte, 0x81..=0xfe)) {
        &[936, 949, 950]
    } else {
        &[1252, 874, 1250, 1251, 1253, 1254, 1255, 1256, 1257, 1258]
    }
}

/// The most likely code page. `lead` is the set of the bytes that started a
/// character of two bytes on the computer that made the installer, and
/// `languages` are the numbers of the languages and of their code pages.
pub(super) fn guess(lead: &[u8], languages: &[(u32, u32)]) -> CodePage {
    let possible = possible(lead);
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
