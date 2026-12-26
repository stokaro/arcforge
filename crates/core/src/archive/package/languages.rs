//! What the languages of an installer say about names without an encoding.
use super::model::{CodePage, CodePageReason};

/// The code page that the names of an installer are most likely in. Nothing
/// in the installer says it. `languages` has the number of each language and
/// its code page, in the order of the script.
///
/// Every script has English unless it names another language, so the first
/// language that is not English points to where the author is. That is
/// certain enough only when all languages have the same code page. `None`
/// when no language points anywhere.
pub(super) fn code_page(
    languages: impl Iterator<Item = (u16, Option<u32>)> + Clone,
) -> Option<CodePage> {
    let number = languages
        .clone()
        .filter(|(language, page)| !(language & 0x3ff == 0x09 && *page == Some(1252)))
        .find_map(|(_, page)| page)?;
    Some(CodePage {
        number,
        reason: if languages.clone().all(|(_, page)| page == Some(number)) {
            CodePageReason::Languages
        } else {
            CodePageReason::OneLanguage
        },
    })
}
