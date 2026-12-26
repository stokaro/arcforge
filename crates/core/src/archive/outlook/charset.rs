//! The encoding of 8-bit text. A store with 16-bit text says nothing wrong
//! here, but an older one has text in the code page of the computer that
//! wrote it, and does not always say which one that was. Such text is read
//! by a guess, which the entry names, or in the encoding that the user chose.

use std::borrow::Cow;

use encoding_rs::{CoderResult, Encoding, UTF_16LE, WINDOWS_1252};

use crate::archive::code_page;
use crate::archive::names::{FilenameEncoding, decode};

/// An encoding in which ASCII is ASCII, as that of every 8-bit text is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Charset {
    Web(&'static Encoding),
    /// A page of DOS that `encoding_rs` does not have.
    Dos(FilenameEncoding),
}

impl Charset {
    pub const DEFAULT: Self = Self::Web(WINDOWS_1252);

    /// The code page `number`, when ArcForge can read 8-bit text in it.
    pub fn of_page(number: u32) -> Option<Self> {
        code_page::encoding(number)
            .filter(|encoding| encoding.is_ascii_compatible())
            .map(Self::Web)
            .or_else(|| code_page::filename_encoding(number).map(Self::of_choice))
    }

    fn of_choice(choice: FilenameEncoding) -> Self {
        Encoding::for_label(choice.codec().canonical_name.as_bytes())
            .map_or(Self::Dos(choice), Self::Web)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Web(encoding) => encoding.name(),
            Self::Dos(encoding) => encoding.codec().canonical_name,
        }
    }

    /// The one of the encodings that a user can choose.
    pub fn choice(self) -> Option<FilenameEncoding> {
        FilenameEncoding::ALL
            .iter()
            .copied()
            .find(|&choice| Self::of_choice(choice) == self)
    }

    fn decode(self, bytes: &[u8]) -> String {
        let mut text = String::new();
        self.decoder().feed(bytes, true, &mut text);
        text
    }

    pub fn decoder(self) -> Decoder {
        match self {
            Self::Web(encoding) => Decoder::Web(encoding.new_decoder_without_bom_handling()),
            Self::Dos(encoding) => Decoder::Dos(encoding),
        }
    }
}

/// Reads a text that comes in pieces.
pub(super) enum Decoder {
    Web(encoding_rs::Decoder),
    Dos(FilenameEncoding),
}

impl Decoder {
    /// Append the text in the next bytes to `text`, and say whether all of
    /// them are in the encoding.
    pub fn feed(&mut self, bytes: &[u8], last: bool, text: &mut String) -> bool {
        match self {
            // One byte is one character in these.
            Self::Dos(encoding) => {
                if let Some(decoded) = decode(bytes, *encoding) {
                    text.push_str(&decoded);
                    return true;
                }
                for &byte in bytes {
                    let decoded = decode(&[byte], *encoding);
                    text.push_str(decoded.as_deref().unwrap_or("\u{fffd}"));
                }
                false
            }
            Self::Web(decoder) => {
                let (mut rest, mut sound) = (bytes, true);
                loop {
                    text.reserve(rest.len().max(16) * 3);
                    let (result, read, errors) = decoder.decode_to_string(rest, text, last);
                    rest = &rest[read..];
                    sound &= !errors;
                    if result == CoderResult::InputEmpty {
                        return sound;
                    }
                }
            }
        }
    }
}

/// What the store says of the encoding of some 8-bit text.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Page {
    /// It names the encoding.
    Known(Charset),
    /// It names another one of the same letters.
    Hint(Charset),
    #[default]
    Unknown,
}

impl Page {
    /// The page of the 8-bit text of an item, from PidTagMessageCodepage and
    /// PidTagInternetCodepage. The second one is that of the message as it
    /// went over the Internet and not that of the text in the store, so it is
    /// only a hint.
    pub fn of(message: Option<u32>, internet: Option<u32>) -> Self {
        /// ASCII. A text with other letters is in some other page.
        const ASCII: u32 = 20127;
        if let Some(charset) = message
            .filter(|&page| page != ASCII)
            .and_then(Charset::of_page)
        {
            return Self::Known(charset);
        }
        [message, internet]
            .into_iter()
            .flatten()
            .find_map(ansi_page)
            .and_then(Charset::of_page)
            .map_or(Self::Unknown, Self::Hint)
    }

    /// The same page for text that does not have to be in it.
    pub fn unsure(self) -> Self {
        match self {
            Self::Known(charset) | Self::Hint(charset) => Self::Hint(charset),
            Self::Unknown => Self::Unknown,
        }
    }
}

/// The code page that Windows uses for the letters of the page `number`.
fn ansi_page(number: u32) -> Option<u32> {
    Some(match number {
        874 | 932 | 936 | 949 | 950 | 1250..=1258 => number,
        437 | 850 | 28591 | 28605 | 10000 => 1252,
        852 | 28592 | 10029 => 1250,
        855 | 866 | 20866 | 21866 | 28595 | 10007 => 1251,
        737 | 869 | 28597 | 10006 => 1253,
        857 | 28599 | 10081 => 1254,
        862 | 28598 | 38598 => 1255,
        720 | 864 | 28596 => 1256,
        775 | 28594 | 28603 => 1257,
        20932 | 50220..=50222 | 51932 => 932,
        20936 | 50227 | 51936 | 52936 | 54936 => 936,
        50225 | 51949 => 949,
        20000 | 51950 => 950,
        28601 => 874,
        _ => return None,
    })
}

/// How text is read whose encoding the store does not name.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Reading {
    /// The encoding that the user chose for names.
    pub chosen: Option<FilenameEncoding>,
    /// The one that most messages of the store name.
    pub common: Option<Charset>,
}

/// Where the encoding of a text is from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Basis {
    Store,
    User,
    /// A guess from what the same message says.
    Message,
    /// A guess from the other messages.
    Common,
    /// A guess from nothing.
    Default,
}

impl Basis {
    pub fn is_guess(self) -> bool {
        matches!(self, Self::Message | Self::Common | Self::Default)
    }

    /// Why the encoding is this one, for a text with a guess.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Store | Self::User => "",
            Self::Message => "a guess from another encoding that the message names",
            Self::Common => "the one that most messages of the store name",
            Self::Default => "a guess, because no message names one",
        }
    }
}

impl Reading {
    /// The encoding of a text with this page.
    pub fn charset(self, page: Page) -> (Charset, Basis) {
        match (page, self.chosen) {
            (Page::Known(charset), _) => (charset, Basis::Store),
            (_, Some(choice)) => (Charset::of_choice(choice), Basis::User),
            (page, None) => self.guess(page),
        }
    }

    pub fn guess(self, page: Page) -> (Charset, Basis) {
        match (page, self.common) {
            (Page::Known(charset) | Page::Hint(charset), _) => (charset, Basis::Message),
            (Page::Unknown, Some(charset)) => (charset, Basis::Common),
            (Page::Unknown, None) => (Charset::DEFAULT, Basis::Default),
        }
    }
}

/// A short text of the store, such as a subject.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Text {
    Known(String),
    /// The bytes of a text with other letters than those of ASCII, when the
    /// store does not name their encoding.
    Unsure(Box<[u8]>, Page),
}

impl Default for Text {
    fn default() -> Self {
        Self::Known(String::new())
    }
}

/// The text in 16-bit characters.
pub(super) fn wide(bytes: &[u8]) -> String {
    let (text, _) = UTF_16LE.decode_without_bom_handling(bytes);
    text.trim_end_matches('\0').to_owned()
}

impl Text {
    /// 8-bit text.
    pub fn of(bytes: &[u8], page: Page) -> Self {
        // Some writers end a text with a zero.
        let end = bytes.iter().rposition(|&byte| byte != 0);
        let bytes = &bytes[..end.map_or(0, |end| end + 1)];
        match page {
            Page::Known(charset) => Self::Known(charset.decode(bytes)),
            _ if bytes.is_ascii() => Self::Known(Charset::DEFAULT.decode(bytes)),
            page => Self::Unsure(bytes.into(), page),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 2.5.3.1.1.1: a subject with a prefix such as "RE: " starts with 1 and
    /// a character that has the length of the prefix.
    pub fn without_mark(self) -> Self {
        match self {
            Self::Known(text) => Self::Known(match text.strip_prefix('\u{1}') {
                Some(rest) => rest.chars().skip(1).collect(),
                None => text,
            }),
            Self::Unsure(bytes, page) => match bytes.strip_prefix(&[1]) {
                Some(rest) => Self::of(rest.get(1..).unwrap_or_default(), page),
                None => Self::Unsure(bytes, page),
            },
        }
    }

    pub fn raw(&self) -> &[u8] {
        match self {
            Self::Known(text) => text.as_bytes(),
            Self::Unsure(bytes, _) => bytes,
        }
    }

    /// What the text takes in memory.
    pub fn len(&self) -> usize {
        self.raw().len()
    }

    /// The text, its encoding when the store does not name it, and why it is
    /// that one. Bytes that are not in the chosen encoding are read by the
    /// guess, as the names in other archives are.
    pub fn read(&self, reading: Reading) -> (Cow<'_, str>, Option<(Charset, Basis)>) {
        match self {
            Self::Known(text) => (text.into(), None),
            Self::Unsure(bytes, page) => {
                if let Some(choice) = reading.chosen
                    && let Some(text) = decode(bytes, choice)
                {
                    let charset = Charset::of_choice(choice);
                    return (text.into(), Some((charset, Basis::User)));
                }
                let (charset, basis) = reading.guess(*page);
                (charset.decode(bytes).into(), Some((charset, basis)))
            }
        }
    }
}

/// Reads texts, and remembers a guess that one of them needed.
#[derive(Debug, Default)]
pub(super) struct Reader {
    pub reading: Reading,
    guess: Option<(Charset, Basis)>,
}

impl Reader {
    pub fn new(reading: Reading) -> Self {
        Self {
            reading,
            guess: None,
        }
    }

    pub fn read<'t>(&mut self, text: &'t Text) -> Cow<'t, str> {
        let (text, how) = text.read(self.reading);
        if let Some((charset, basis)) = how {
            self.note(charset, basis);
        }
        text
    }

    /// Some text with other letters than those of ASCII was read this way.
    pub fn note(&mut self, charset: Charset, basis: Basis) {
        if basis.is_guess() {
            self.guess.get_or_insert((charset, basis));
        }
    }

    /// The first guess since the last call.
    pub fn take_guess(&mut self) -> Option<(Charset, Basis)> {
        self.guess.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CYRILLIC: Charset = Charset::Web(encoding_rs::WINDOWS_1251);

    #[test]
    fn only_the_page_of_the_text_itself_is_no_guess() {
        assert_eq!(Page::of(Some(1251), Some(20866)), Page::Known(CYRILLIC));
        assert_eq!(
            Page::of(Some(437), None),
            Page::Known(Charset::Dos(FilenameEncoding::Cp437))
        );
        for (message, internet, expected) in [
            (None, Some(20866), Page::Hint(CYRILLIC)),
            (None, Some(28595), Page::Hint(CYRILLIC)),
            (Some(1200), Some(20866), Page::Hint(CYRILLIC)),
            (Some(20127), None, Page::Unknown),
            (Some(65000), Some(65001), Page::Unknown),
            (None, Some(1200), Page::Unknown),
            (None, None, Page::Unknown),
        ] {
            assert_eq!(Page::of(message, internet), expected, "{message:?}");
        }
        for (page, choice) in [
            (737, FilenameEncoding::Cp737),
            (775, FilenameEncoding::Cp775),
            (852, FilenameEncoding::Cp852),
            (857, FilenameEncoding::Cp857),
            (862, FilenameEncoding::Cp862),
        ] {
            assert_eq!(
                Page::of(Some(page), None),
                Page::Known(Charset::Dos(choice))
            );
        }
        assert_eq!(Page::of(Some(855), None), Page::Hint(CYRILLIC));
        // 8-bit text is never in an encoding where ASCII is something else.
        for page in [1200, 1201, 50220, 65000] {
            assert_eq!(Charset::of_page(page), None, "{page}");
        }
    }

    #[test]
    fn unsure_text_is_read_as_chosen_and_else_by_the_best_guess() {
        let bytes = b"\xcf\xeb\xe0\xed\0";
        assert_eq!(
            Text::of(bytes, Page::Known(CYRILLIC)),
            Text::Known("План".into())
        );
        assert_eq!(
            Text::of(b"Plan\0", Page::Unknown),
            Text::Known("Plan".into())
        );
        let read = |page, chosen, common| {
            let text = Text::of(bytes, page);
            let (text, basis) = text.read(Reading { chosen, common });
            (text.into_owned(), basis.unwrap().1)
        };
        assert_eq!(
            read(Page::Hint(CYRILLIC), None, None),
            ("План".into(), Basis::Message)
        );
        assert_eq!(
            read(Page::Unknown, None, Some(CYRILLIC)),
            ("План".into(), Basis::Common)
        );
        assert_eq!(
            read(Page::Unknown, None, None),
            ("Ïëàí".into(), Basis::Default)
        );
        let chosen = Some(FilenameEncoding::Windows1251);
        assert_eq!(
            read(Page::Unknown, chosen, None),
            ("План".into(), Basis::User)
        );
        // The bytes are no UTF-8, so that choice does not apply to them.
        let chosen = Some(FilenameEncoding::Utf8);
        assert_eq!(
            read(Page::Hint(CYRILLIC), chosen, None),
            ("План".into(), Basis::Message)
        );
    }

    /// CP857 does not define 0xd5.
    #[test]
    fn a_byte_that_a_page_of_dos_does_not_define_is_replaced_alone() {
        let turkish = Charset::Dos(FilenameEncoding::Cp857);
        let mut text = String::new();
        assert!(!turkish.decoder().feed(b"\xa7\xd5\x8d", true, &mut text));
        assert_eq!(text, "ğ\u{fffd}ı");
    }

    #[test]
    fn every_encoding_that_can_be_chosen_has_its_own() {
        for &choice in FilenameEncoding::ALL {
            assert_eq!(Charset::of_choice(choice).choice(), Some(choice));
        }
    }
}
