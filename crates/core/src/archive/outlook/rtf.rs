//! The HTML or the text that Outlook made a message's RTF from
//! ([MS-OXRTFEX] 2.2.3). Outlook marks such RTF at its start and hides in it
//! what is not in the original. Nothing is rendered: RTF from another source
//! stays as it is.

use std::collections::HashMap;

use super::charset::{Charset, Decoder};
use super::database::{Each, Result, damaged};
use super::store::tag;

/// Tokens that are read to find what an RTF was made from.
const FIRST_TOKENS: usize = 10;
/// The start of an RTF that has them.
pub(super) const START: usize = 512;
/// A group in more groups than any document has.
const MAX_DEPTH: usize = 4096;
/// More fonts than any document has. The text of the others has the
/// encoding of the document.
const MAX_FONTS: usize = 4096;
/// The longest control word that means something here.
const MAX_WORD: usize = 32;
/// The text that is kept before it is written.
const KEPT: usize = 4096;

/// The memory of the groups, the fonts and the text of one RTF.
pub(super) const WORKSPACE: u64 = 512 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Origin {
    Html,
    Text,
}

impl Origin {
    /// The property that has the original, when the store has one.
    pub fn tag(self) -> u16 {
        match self {
            Self::Html => tag::HTML,
            Self::Text => tag::BODY,
        }
    }
}

/// What an RTF with this start was made from, when it was not written as RTF.
pub(super) fn origin(start: &[u8]) -> Option<Origin> {
    let mut rest = start.strip_prefix(b"{\\rtf1")?;
    for _ in 0..FIRST_TOKENS {
        rest = rest.trim_ascii_start();
        if let Some(inner) = rest.strip_prefix(b"{") {
            rest = inner;
            continue;
        }
        let word = rest.strip_prefix(b"\\")?;
        let end = word.iter().position(|byte| !byte.is_ascii_alphanumeric())?;
        match &word[..end] {
            b"fromhtml1" | b"fromhtml" => return Some(Origin::Html),
            b"fromtext" => return Some(Origin::Text),
            b"" => return None,
            _ => rest = &word[end..],
        }
    }
    None
}

/// The code page that an RTF with this start names for its 8-bit text.
pub(super) fn page(start: &[u8]) -> Option<Charset> {
    const WORD: &[u8] = b"\\ansicpg";
    let at = start.windows(WORD.len()).position(|word| word == WORD)?;
    let number = &start[at + WORD.len()..];
    let end = number.iter().position(|byte| !byte.is_ascii_digit())?;
    let number = std::str::from_utf8(&number[..end]).ok()?;
    Charset::of_page(number.parse().ok()?)
}

/// Where the text of a group goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Destination {
    /// The document. Its text is a part of the original.
    Body,
    /// `\*\htmltag`: a part of the HTML as it was.
    Tag,
    Fonts,
    Nowhere,
}

/// What a group takes from the one around it and changes for itself.
#[derive(Clone, Copy, Debug)]
struct Group {
    destination: Destination,
    /// `\htmlrtf`: what follows is not in the original.
    hidden: bool,
    font: Option<i32>,
    /// `\uc`: how many characters stand for a Unicode one.
    fallback: u32,
}

/// The place in a token. The input can end anywhere.
#[derive(Clone, Copy, Debug)]
enum Lexer {
    Text,
    /// After a backslash.
    Escape,
    Word,
    /// In the number after a word.
    Number,
    /// In the two digits after `\'`.
    Hex(Option<u8>),
    /// `\bin`: this many bytes are no RTF.
    Binary(u32),
}

pub(super) struct Original {
    origin: Origin,
    lexer: Lexer,
    word: Vec<u8>,
    number: Option<i64>,
    negative: bool,
    /// `\*` was the last token.
    ignorable: bool,
    group: Group,
    around: Vec<Group>,
    /// The outermost group has ended.
    ended: bool,
    /// The encoding of the document, whether the document names it, and the
    /// encodings of its fonts.
    ansi: Charset,
    named: bool,
    /// Whether a byte that is not ASCII was read in an encoding that the
    /// document does not name.
    guessed: bool,
    fonts: HashMap<i32, Charset>,
    first_font: Option<i32>,
    /// The font that the font table describes.
    described: i32,
    /// How many characters to leave out after a Unicode one.
    skip: u32,
    /// The first half of a character in UTF-16.
    high: Option<u32>,
    /// Bytes in the encoding `with`, which can end inside a character.
    run: Vec<u8>,
    with: Option<(Charset, Decoder)>,
    text: String,
}

/// The encoding of `\fcharset`.
fn of_charset(charset: i64) -> Option<Charset> {
    Charset::of_page(match charset {
        0 => 1252,
        77 => 10000,
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    })
}

/// 2.1.3.1.4.2: the characters that have a control word.
fn character(word: &[u8]) -> Option<char> {
    Some(match word {
        b"tab" => '\t',
        b"lquote" => '\u{2018}',
        b"rquote" => '\u{2019}',
        b"ldblquote" => '\u{201c}',
        b"rdblquote" => '\u{201d}',
        b"bullet" => '\u{2022}',
        b"endash" => '\u{2013}',
        b"emdash" => '\u{2014}',
        b"enspace" => '\u{2002}',
        b"emspace" => '\u{2003}',
        _ => return None,
    })
}

/// Groups with nothing that a reader of the document sees.
fn is_hidden_group(word: &[u8]) -> bool {
    matches!(
        word,
        b"colortbl"
            | b"stylesheet"
            | b"info"
            | b"pict"
            | b"filetbl"
            | b"listtable"
            | b"revtbl"
            | b"header"
            | b"headerl"
            | b"headerr"
            | b"headerf"
            | b"footer"
            | b"footerl"
            | b"footerr"
            | b"footerf"
            | b"footnote"
            | b"xe"
            | b"tc"
    )
}

impl Original {
    /// `ansi` is the encoding of 8-bit text when the RTF names none that such
    /// text can have.
    pub fn new(origin: Origin, ansi: Charset) -> Self {
        Self {
            origin,
            lexer: Lexer::Text,
            word: Vec::with_capacity(MAX_WORD),
            number: None,
            negative: false,
            ignorable: false,
            group: Group {
                destination: Destination::Body,
                hidden: false,
                font: None,
                fallback: 1,
            },
            around: Vec::new(),
            ended: false,
            ansi,
            named: false,
            guessed: false,
            fonts: HashMap::new(),
            first_font: None,
            described: 0,
            skip: 0,
            high: None,
            run: Vec::with_capacity(KEPT),
            with: None,
            text: String::new(),
        }
    }

    /// Give the part of the original in the next bytes of the RTF to `each`.
    pub fn feed(&mut self, rtf: &[u8], each: Each<'_>) -> Result<()> {
        for &byte in rtf {
            if self.ended {
                break;
            }
            self.byte(byte)?;
            if self.text.len() >= KEPT {
                self.write(each)?;
            }
        }
        Ok(())
    }

    /// Says whether some text was read in the encoding of [`new`](Self::new).
    pub fn finish(mut self, each: Each<'_>) -> Result<bool> {
        if matches!(self.lexer, Lexer::Word | Lexer::Number) {
            self.control();
        }
        self.end_run();
        self.lone_half();
        self.write(each)?;
        Ok(self.guessed)
    }

    fn write(&mut self, each: Each<'_>) -> Result<()> {
        if !self.text.is_empty() {
            each(self.text.as_bytes())?;
            self.text.clear();
        }
        Ok(())
    }

    fn byte(&mut self, byte: u8) -> Result<()> {
        match self.lexer {
            Lexer::Text => self.plain(byte)?,
            Lexer::Escape => self.escape(byte),
            Lexer::Word if byte.is_ascii_alphabetic() => {
                // A longer word is none that is known, and stays none.
                if self.word.len() <= MAX_WORD {
                    self.word.push(byte);
                }
            }
            Lexer::Word if byte == b'-' => {
                self.negative = true;
                self.lexer = Lexer::Number;
            }
            Lexer::Word | Lexer::Number if byte.is_ascii_digit() => {
                let digit = i64::from(byte - b'0');
                let number = self.number.unwrap_or(0);
                self.number = Some((number * 10 + digit).min(i64::from(u32::MAX)));
                self.lexer = Lexer::Number;
            }
            Lexer::Word | Lexer::Number => {
                self.lexer = Lexer::Text;
                self.control();
                if self.negative && self.number.is_none() {
                    // The hyphen was text after the word.
                    self.stored(b'-');
                    self.byte(byte)?;
                } else if byte != b' ' {
                    // One space belongs to the word.
                    self.byte(byte)?;
                }
            }
            Lexer::Hex(first) => {
                let digit = char::from(byte).to_digit(16);
                match (first, digit) {
                    (None, Some(digit)) => self.lexer = Lexer::Hex(Some(digit as u8)),
                    (Some(first), Some(digit)) => {
                        self.lexer = Lexer::Text;
                        self.stored(first << 4 | digit as u8);
                    }
                    (_, None) => {
                        self.lexer = Lexer::Text;
                        self.plain(byte)?;
                    }
                }
            }
            Lexer::Binary(left) => {
                self.lexer = if left > 1 {
                    Lexer::Binary(left - 1)
                } else {
                    Lexer::Text
                };
            }
        }
        Ok(())
    }

    fn plain(&mut self, byte: u8) -> Result<()> {
        match byte {
            b'\\' => self.lexer = Lexer::Escape,
            b'{' => {
                self.skip = 0;
                self.ignorable = false;
                if self.around.len() >= MAX_DEPTH {
                    return damaged("the RTF has too many groups in each other");
                }
                self.around.push(self.group);
            }
            b'}' => {
                self.skip = 0;
                self.ignorable = false;
                if let Some(group) = self.around.pop() {
                    self.group = group;
                }
                self.ended = self.around.is_empty();
            }
            // Line ends are only there to break up the RTF.
            b'\r' | b'\n' | 0 => {}
            byte => self.stored(byte),
        }
        Ok(())
    }

    fn escape(&mut self, byte: u8) {
        self.lexer = Lexer::Text;
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' => {
                self.word.clear();
                self.word.push(byte);
                (self.number, self.negative) = (None, false);
                self.lexer = Lexer::Word;
            }
            b'\'' => self.lexer = Lexer::Hex(None),
            b'\\' | b'{' | b'}' => self.stored(byte),
            b'*' => self.ignorable = true,
            b'~' => self.char('\u{a0}'),
            b'_' if self.origin == Origin::Text => self.char('\u{2011}'),
            b'_' | b'-' => self.char('\u{ad}'),
            b'\r' | b'\n' => self.line_end(),
            _ => {}
        }
    }

    /// Whether text is a part of the original now.
    fn is_shown(&self) -> bool {
        !self.group.hidden && matches!(self.group.destination, Destination::Body | Destination::Tag)
    }

    /// Whether the next character stands for the Unicode one before it.
    fn is_skipped(&mut self) -> bool {
        let skipped = self.skip > 0;
        self.skip = self.skip.saturating_sub(1);
        skipped
    }

    /// A byte of text in the encoding of its place.
    fn stored(&mut self, byte: u8) {
        self.ignorable = false;
        if self.is_skipped() || !self.is_shown() {
            return;
        }
        let font = match (self.group.destination, self.group.font) {
            (Destination::Body, Some(font)) => self.fonts.get(&font).copied(),
            _ => None,
        };
        self.guessed |= !byte.is_ascii() && font.is_none() && !self.named;
        let charset = font.unwrap_or(self.ansi);
        if self.with.as_ref().is_none_or(|with| with.0 != charset) {
            self.end_run();
            self.with = Some((charset, charset.decoder()));
        }
        self.lone_half();
        self.run.push(byte);
        if self.run.len() >= KEPT {
            self.decode(false);
        }
    }

    /// A character that does not depend on an encoding.
    fn char(&mut self, char: char) {
        if !self.is_skipped() && self.is_shown() {
            self.end_run();
            self.lone_half();
            self.text.push(char);
        }
    }

    fn line_end(&mut self) {
        if !self.is_skipped() && self.is_shown() {
            self.end_run();
            self.lone_half();
            self.text.push_str("\r\n");
        }
    }

    fn decode(&mut self, last: bool) {
        let Some((_, with)) = &mut self.with else {
            return;
        };
        with.feed(&self.run, last, &mut self.text);
        self.run.clear();
    }

    fn end_run(&mut self) {
        self.decode(true);
        self.with = None;
    }

    /// The first half of a character that got no second one.
    fn lone_half(&mut self) {
        if self.high.take().is_some() {
            self.text.push(char::REPLACEMENT_CHARACTER);
        }
    }

    /// `\u`: a number in UTF-16, which is below 0 from 32,768.
    fn unicode(&mut self, number: i64) {
        self.skip = 0;
        if self.is_shown() {
            let unit = if number < 0 {
                number + 0x1_0000
            } else {
                number
            };
            let unit = u32::try_from(unit).unwrap_or(u32::from(char::REPLACEMENT_CHARACTER));
            self.end_run();
            match (self.high.take(), unit) {
                (Some(high), 0xdc00..=0xdfff) => {
                    let whole = 0x1_0000 + ((high - 0xd800) << 10) + (unit - 0xdc00);
                    self.text.extend(char::from_u32(whole));
                }
                (high, unit) => {
                    if high.is_some() {
                        self.text.push(char::REPLACEMENT_CHARACTER);
                    }
                    if (0xd800..0xdc00).contains(&unit) {
                        self.high = Some(unit);
                    } else {
                        let char = char::from_u32(unit);
                        self.text.push(char.unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                }
            }
        }
        self.skip = self.group.fallback;
    }

    /// The word in `word` is complete.
    fn control(&mut self) {
        let word = std::mem::take(&mut self.word);
        let number = self.number.map(|n| if self.negative { -n } else { n });
        let ignorable = std::mem::take(&mut self.ignorable);
        if self.group.destination != Destination::Nowhere {
            self.meaning(&word, number, ignorable);
        }
        if word == b"bin"
            && let Some(length) = number.and_then(|number| u32::try_from(number).ok())
            && length > 0
        {
            self.lexer = Lexer::Binary(length);
        }
        self.word = word;
    }

    fn meaning(&mut self, word: &[u8], number: Option<i64>, ignorable: bool) {
        let group = &mut self.group;
        if ignorable {
            group.destination = match (word, group.destination) {
                (b"htmltag", Destination::Body) if self.origin == Origin::Html => Destination::Tag,
                _ => Destination::Nowhere,
            };
            return;
        }
        let small = number.and_then(|number| i32::try_from(number).ok());
        match word {
            b"htmlrtf" => group.hidden = number != Some(0),
            b"fonttbl" => group.destination = Destination::Fonts,
            word if is_hidden_group(word) => group.destination = Destination::Nowhere,
            b"ansicpg" => {
                let page = number.and_then(|number| u32::try_from(number).ok());
                if let Some(charset) = page.and_then(Charset::of_page) {
                    self.ansi = charset;
                    self.named = true;
                }
            }
            b"deff" => self.first_font = small,
            b"plain" => group.font = self.first_font,
            b"f" if group.destination == Destination::Fonts => {
                self.described = small.unwrap_or(0);
            }
            b"f" => group.font = small,
            b"fcharset" | b"cpg" if group.destination == Destination::Fonts => {
                let charset = match word {
                    b"cpg" => number
                        .and_then(|number| u32::try_from(number).ok())
                        .and_then(Charset::of_page),
                    _ => number.and_then(of_charset),
                };
                if let Some(charset) = charset
                    && self.fonts.len() < MAX_FONTS
                {
                    self.fonts.insert(self.described, charset);
                }
            }
            b"uc" => group.fallback = number.and_then(|n| u32::try_from(n).ok()).unwrap_or(1),
            b"u" => self.unicode(number.unwrap_or(0)),
            b"par" | b"line" => self.line_end(),
            word => {
                if let Some(char) = character(word) {
                    self.char(char);
                }
            }
        }
    }
}
