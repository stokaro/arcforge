//! Passphrase suggestions for a new encrypted archive (#49).
//!
//! A suggestion is [`WORDS`] words drawn uniformly and independently from
//! the EFF large word list, joined by [`SEPARATOR`]. The four words of the
//! list that contain a hyphen are left out, so a suggestion splits back into
//! its words in exactly one way; that leaves 7,772 words and about 12.92 bits
//! per word, 77.5 bits for the six. Each index comes from the operating
//! system's random source through `getrandom`, with rejection sampling so
//! that no word is more likely than another.
//!
//! The list is the unchanged file EFF published in 2016, under its Creative
//! Commons Attribution license;
//! THIRD_PARTY_NOTICES.md and docs/reference/passphrase-words.md record its
//! source, hash and license. A suggestion is a secret like a typed password:
//! it has no `Display`, `Serialize` or `Clone`, its `Debug` is redacted, and
//! its buffer is zeroed when dropped.

use std::fmt;
use std::sync::OnceLock;

use zeroize::Zeroizing;

use super::ArchivePassword;

/// The words in a suggestion.
pub const WORDS: usize = 6;
/// What joins the words. No word in the list used contains it.
pub const SEPARATOR: char = '-';

/// EFF's large word list for dice-generated passphrases, unchanged: a line
/// per word, five dice digits, a tab, then the word.
const LIST: &str = include_str!("passphrase/eff_large_wordlist.txt");

/// The words a suggestion is drawn from: the list less those that contain
/// the separator.
pub fn words() -> &'static [&'static str] {
    static WORDS: OnceLock<Vec<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        LIST.lines()
            .filter_map(|line| line.split_once('\t').map(|(_, word)| word))
            .filter(|word| !word.contains(SEPARATOR))
            .collect()
    })
}

/// The entropy of a suggestion in bits: [`WORDS`] times the base-2
/// logarithm of the number of [`words`].
pub fn entropy_bits() -> f64 {
    WORDS as f64 * (words().len() as f64).log2()
}

/// A suggested passphrase. It is shown to the user in the new-password
/// dialog and becomes the archive's password only when they accept it.
pub struct Passphrase(Zeroizing<String>);

impl Passphrase {
    /// The text, to put in the dialog's fields.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The text, for a dialog that fills its fields itself.
    pub fn into_text(self) -> Zeroizing<String> {
        self.0
    }

    /// The text as a password, moving the buffer.
    pub fn into_password(mut self) -> ArchivePassword {
        let text = std::mem::take(&mut *self.0);
        ArchivePassword::new(text).expect("a suggestion has words")
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passphrase(<redacted>)")
    }
}

/// The operating system's random source failed. The message is
/// `getrandom`'s and holds no part of a suggestion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RandomSourceError(String);

impl fmt::Display for RandomSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the system's random source failed: {}", self.0)
    }
}

impl std::error::Error for RandomSourceError {}

/// A new suggestion from the system's random source.
pub fn suggest() -> Result<Passphrase, RandomSourceError> {
    suggest_with(|bytes| getrandom::fill(bytes).map_err(|error| error.to_string()))
        .map_err(RandomSourceError)
}

/// A suggestion whose random bytes come from `fill`, for the tests.
fn suggest_with(
    mut fill: impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Passphrase, String> {
    let words = words();
    let longest = words.iter().map(|word| word.len()).max().unwrap_or(0);
    // Sized once, so the text never moves and leaves a copy behind.
    let mut text = Zeroizing::new(String::with_capacity(WORDS * (longest + 1)));
    for index in 0..WORDS {
        if index > 0 {
            text.push(SEPARATOR);
        }
        text.push_str(words[uniform(words.len(), &mut fill)?]);
    }
    Ok(Passphrase(text))
}

/// An index below `count`, every one equally likely: a 32-bit value is
/// drawn again while it falls in the last, incomplete run of `count`.
fn uniform(
    count: usize,
    fill: &mut impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<usize, String> {
    let count = u32::try_from(count).expect("the list is short");
    let limit = u32::MAX - u32::MAX % count;
    loop {
        let mut bytes = Zeroizing::new([0_u8; 4]);
        fill(&mut *bytes)?;
        let value = u32::from_le_bytes(*bytes);
        if value < limit {
            return Ok((value % count) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_the_eff_large_list_without_hyphenated_words() {
        assert_eq!(LIST.lines().count(), 7776);
        let words = words();
        assert_eq!(words.len(), 7772);
        assert_eq!(words.first(), Some(&"abacus"));
        assert_eq!(words.last(), Some(&"zoom"));
        assert!(words.iter().all(|word| {
            !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase())
        }));
        let mut sorted = words.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), words.len(), "no word repeats");
    }

    #[test]
    fn the_policy_is_six_words_and_about_77_bits() {
        assert_eq!(WORDS, 6);
        let bits = entropy_bits();
        assert!((77.5..77.6).contains(&bits), "{bits}");
    }

    #[test]
    fn a_suggestion_is_six_listed_words_joined_by_hyphens() {
        let suggestion = suggest().expect("the system has a random source");
        let parts: Vec<&str> = suggestion.as_str().split(SEPARATOR).collect();
        assert_eq!(parts.len(), WORDS);
        assert!(parts.iter().all(|part| words().contains(part)), "{parts:?}");
        // Two suggestions in a row are, with overwhelming likelihood,
        // different: 2^-77 is the chance they are not.
        assert_ne!(suggest().unwrap().as_str(), suggestion.as_str());
    }

    #[test]
    fn values_in_the_incomplete_last_run_are_drawn_again() {
        let count = words().len() as u32;
        let limit = u32::MAX - u32::MAX % count;
        // The first value is rejected; the second picks word 5.
        let mut values = [limit, limit + 1, 5].into_iter();
        let mut fill = |bytes: &mut [u8]| {
            bytes.copy_from_slice(&values.next().unwrap().to_le_bytes());
            Ok(())
        };
        assert_eq!(uniform(count as usize, &mut fill), Ok(5));
        let mut failing = |_: &mut [u8]| Err("no entropy".to_owned());
        assert_eq!(uniform(10, &mut failing), Err("no entropy".to_owned()));
    }

    #[test]
    fn a_suggestion_never_prints_and_becomes_a_password_whole() {
        let mut next = 0_u32;
        let suggestion = suggest_with(|bytes| {
            bytes.copy_from_slice(&next.to_le_bytes());
            next += 1;
            Ok(())
        })
        .unwrap();
        let words = words();
        let expected = words[..WORDS].join("-");
        assert_eq!(suggestion.as_str(), expected);
        let debug = format!("{suggestion:?}");
        assert!(!debug.contains(words[0]), "{debug}");
        let password = suggestion.into_password();
        assert!(password.matches(expected.as_bytes()));
    }
}
