//! Strings of the setup data, and the paths made of its destinations.
use std::ops::Range;

use encoding_rs::Encoding;

use super::super::model::CodePage;
use super::ArchiveError;
use super::code_page::has;
use super::layout::Layout;
use crate::archive::code_page;

/// How the strings of one installer are read.
pub(super) struct Strings<'a> {
    unicode: bool,
    /// The bytes that start a character of two bytes, a bit for each, in a
    /// build without Unicode.
    lead: Option<&'a [u8]>,
    /// What the text for Info of such a build is most likely in.
    encoding: &'static Encoding,
}

pub(super) const APP: &[u8] = b"{app}";

/// The bytes of a string between two looks at the limits.
const STEP: usize = 64 * 1024;

/// Looks at Cancel and the deadline.
type Poll<'a> = &'a mut dyn FnMut() -> Result<(), ArchiveError>;

/// A destination as a path of the list, with `/` between its names.
pub(super) struct Path {
    pub names: Vec<u8>,
    /// The first name is the constant `{app}`, and others follow.
    pub in_app: bool,
}

/// A path that is being put together.
#[derive(Default)]
struct Names {
    path: Vec<u8>,
    /// Where the last name starts.
    start: usize,
    /// The last name is the constant `{app}` so far.
    app: bool,
    in_app: bool,
}

impl Names {
    fn push(&mut self, bytes: &[u8]) {
        self.path.extend_from_slice(bytes);
        self.app = false;
    }

    /// End a name. What would lead out of a folder is no such name: `..` is
    /// `__` and the colon of a drive is `_`.
    fn end(&mut self) {
        match &mut self.path[self.start..] {
            [] | [b'.'] => return self.path.truncate(self.start),
            [first @ b'.', second @ b'.'] => {
                *first = b'_';
                *second = b'_';
            }
            [letter, colon @ b':', ..] if letter.is_ascii_alphabetic() => *colon = b'_',
            _ => {}
        }
        if self.start == 0 {
            self.in_app = self.app;
        }
        self.app = false;
        self.path.push(b'/');
        self.start = self.path.len();
    }

    fn finish(mut self) -> Path {
        self.end();
        self.path.pop();
        Path {
            in_app: self.in_app && self.path.len() > APP.len(),
            names: self.path,
        }
    }
}

impl<'a> Strings<'a> {
    pub(super) fn new(layout: Layout, lead: Option<&'a [u8]>, page: Option<CodePage>) -> Self {
        Self {
            unicode: layout.unicode,
            lead,
            encoding: page
                .and_then(|page| code_page::encoding(page.number))
                .unwrap_or(encoding_rs::WINDOWS_1252),
        }
    }

    /// UTF-8, or the stored bytes of a build without Unicode, whose encoding
    /// the installer does not name.
    pub(super) fn bytes(&self, stored: &[u8], poll: Poll<'_>) -> Result<Vec<u8>, ArchiveError> {
        if !self.unicode {
            return Ok(stored.to_vec());
        }
        let units = stored.as_chunks::<2>().0.iter().copied();
        let mut text = String::with_capacity(stored.len() / 2);
        for (at, letter) in char::decode_utf16(units.map(u16::from_le_bytes)).enumerate() {
            if at % STEP == 0 {
                poll()?;
            }
            text.push(letter.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        Ok(text.into_bytes())
    }

    /// The string for Info. The encoding of a build without Unicode is only a
    /// guess for the letters beyond ASCII.
    pub(super) fn text(&self, stored: &[u8], poll: Poll<'_>) -> Result<String, ArchiveError> {
        let bytes = self.bytes(stored, poll)?;
        poll()?;
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => self
                .encoding
                .decode_without_bom_handling(error.as_bytes())
                .0
                .into_owned(),
        };
        Ok(if text.contains(char::is_control) {
            text.replace(char::is_control, " ")
        } else {
            text
        })
    }

    fn is_lead(&self, byte: u8) -> bool {
        self.lead.is_some_and(|set| has(set, byte))
    }

    /// The path of a destination, as [`Self::bytes`] gives it. A constant
    /// such as `{app}` or `{code:Folder|x}` stays as it is written, and is
    /// one name with what follows it: a separator inside is `_`. Two braces
    /// outside a constant stand for one.
    pub(super) fn path(&self, destination: &[u8], poll: Poll<'_>) -> Result<Path, ArchiveError> {
        let mut constants = self.constants(destination, poll)?.into_iter().peekable();
        let mut names = Names::default();
        let mut at = 0;
        let mut inside = 0;
        let mut looked = 0;
        while at < destination.len() {
            if at >= looked {
                poll()?;
                looked = at + STEP;
            }
            if let Some(constant) = constants.next_if(|constant| constant.start == at) {
                inside = constant.end;
                if destination[constant] == *APP && names.path.len() == names.start {
                    names.path.extend_from_slice(APP);
                    names.app = true;
                    at = inside;
                    continue;
                }
            }
            let count = if self.is_lead(destination[at]) { 2 } else { 1 };
            let letter = &destination[at..destination.len().min(at + count)];
            at += count;
            match letter {
                [b'\\' | b'/'] if at <= inside => names.push(b"_"),
                [b'\\' | b'/'] => names.end(),
                [b'{'] if at > inside && destination.get(at) == Some(&b'{') => {
                    names.push(b"{");
                    at += 1;
                }
                _ => names.push(letter),
            }
        }
        Ok(names.finish())
    }

    /// The constants that are in no other, in their order. They end where
    /// the author's `SkipPastConst` finds the end: two braces are none, and
    /// one that nothing closes is a letter.
    fn constants(&self, text: &[u8], poll: Poll<'_>) -> Result<Vec<Range<usize>>, ArchiveError> {
        let mut open = Vec::new();
        let mut closed: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        let mut looked = 0;
        while at < text.len() {
            if at >= looked {
                poll()?;
                looked = at + STEP;
            }
            match text[at] {
                b'{' if text.get(at + 1) == Some(&b'{') => at += 1,
                b'{' => open.push(at),
                b'}' => {
                    if let Some(start) = open.pop() {
                        while closed.last().is_some_and(|inner| inner.start > start) {
                            closed.pop();
                        }
                        closed.push(start..at + 1);
                    }
                }
                byte if self.is_lead(byte) => at += 1,
                _ => {}
            }
            at += 1;
        }
        Ok(closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(unicode: bool, lead: Option<&[u8]>) -> Strings<'_> {
        Strings {
            unicode,
            lead,
            encoding: encoding_rs::WINDOWS_1252,
        }
    }

    fn path(strings: &Strings<'_>, destination: &[u8]) -> (String, bool) {
        let path = strings.path(destination, &mut || Ok(())).unwrap();
        let names = String::from_utf8_lossy(&path.names).into_owned();
        (names, path.in_app)
    }

    #[test]
    fn a_path_keeps_its_constants_and_stays_inside() {
        let strings = kept(true, None);
        for (destination, path) in [
            (r"{app}\bin\a.exe", "{app}/bin/a.exe"),
            (r"{app}\\bin/a.exe", "{app}/bin/a.exe"),
            (r"{code:Folder|C:\x}\a", "{code:Folder|C:_x}/a"),
            (
                r"{reg:HKLM\Software\{#Name},Path|{pf}\Old}\a",
                "{reg:HKLM_Software_{#Name},Path|{pf}_Old}/a",
            ),
            (r"{app}\{{name}\a", "{app}/{name}/a"),
            (r"{app}\{{{{0F2A}.dat", "{app}/{{0F2A}.dat"),
            (r"{app}\{{{tmp}\x}\a", "{app}/{{tmp}/x}/a"),
            (r"{app}\{{a\b}", "{app}/{a/b}"),
            (r"{a\{b\{c\d}\{e\f}", "{a/{b/{c_d}/{e_f}"),
            (r"{app}\a}\{x\{y\z}\}\b", "{app}/a}/{x_{y_z}_}/b"),
            (r"{param:x|{{y\}}\a", "{param:x|{{y_}}/a"),
            (r"{app\a", "{app/a"),
            (r"{app}\..\a", "{app}/__/a"),
            (r"..\..\a", "__/__/a"),
            (r"C:\Windows\a", "C_/Windows/a"),
            (r"{app}\c:\a", "{app}/c_/a"),
            (r"\\server\share\.\a", "server/share/a"),
            (r"/etc/passwd", "etc/passwd"),
            ("", ""),
        ] {
            assert_eq!(super::tests::path(&strings, destination.as_bytes()).0, path);
        }
    }

    /// `SkipPastConst` as the author writes it: where the constant at `start`
    /// ends. It reads on to the end of the string for each brace.
    fn skip_past_const(strings: &Strings<'_>, text: &[u8], start: usize) -> Option<usize> {
        if text.get(start + 1) == Some(&b'{') {
            return Some(start + 2);
        }
        let mut level = 1;
        let mut last_open = None;
        let mut at = start + 1;
        while at < text.len() {
            match text[at] {
                b'{' if last_open == Some(at - 1) => level -= 1,
                b'{' => {
                    level += 1;
                    last_open = Some(at);
                }
                b'}' => {
                    level -= 1;
                    if level == 0 {
                        return Some(at + 1);
                    }
                }
                byte if strings.is_lead(byte) => at += 1,
                _ => {}
            }
            at += 1;
        }
        None
    }

    #[test]
    fn constants_end_where_the_author_ends_them() {
        let mut lead = [0_u8; 32];
        lead[0x83 / 8] = 1 << (0x83 % 8);
        let mut seed = 7_u32;
        for lead in [None, Some(&lead[..])] {
            let strings = kept(lead.is_none(), lead);
            for _ in 0..20_000 {
                let text: Vec<u8> = (0..seed >> 28)
                    .map(|_| {
                        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                        b"{{{}}a\x83"[(seed >> 16) as usize % 7]
                    })
                    .collect();
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let mut expected = Vec::new();
                let mut at = 0;
                while at < text.len() {
                    let end = match text[at] {
                        b'{' => skip_past_const(&strings, &text, at),
                        byte if strings.is_lead(byte) => Some(at + 2),
                        _ => None,
                    };
                    let end = end.unwrap_or(at + 1);
                    if end > at + 2 && text[at] == b'{' {
                        expected.push(at..end);
                    }
                    at = end;
                }
                let found = strings.constants(&text, &mut || Ok(())).unwrap();
                // `{}` is no constant that a compiler takes.
                let found = found.into_iter().filter(|range| range.len() > 2);
                assert!(found.eq(expected.iter().cloned()), "{text:?} {expected:?}");
            }
        }
    }

    #[test]
    fn only_the_constant_is_the_application_folder() {
        for unicode in [false, true] {
            let strings = kept(unicode, None);
            for (destination, in_app) in [
                (r"{app}\a", true),
                (r"\.\{app}/a", true),
                (r"{app}\..\a", true),
                (r"{{app}\a", false),
                (r"{app}x\a", false),
                (r"x{app}\a", false),
                (r"{{{app}\a", false),
                (r"{app}{app}\a", false),
                (r"{app}", false),
                (r"{app}\.\", false),
                (r"{tmp}\{app}\a", false),
                (r"{app", false),
            ] {
                let found = path(&strings, destination.as_bytes()).1;
                assert_eq!(found, in_app, "{destination}");
            }
        }
    }

    #[test]
    fn a_long_string_can_be_stopped() {
        let strings = kept(true, None);
        let text = "{a".repeat(5 * STEP);
        let stored: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        // The first look that says stop ends the work.
        let looks = |stop: usize, convert: bool| {
            let mut looks = 0;
            let mut poll = || {
                looks += 1;
                if looks == stop {
                    return Err(ArchiveError::Cancelled);
                }
                Ok(())
            };
            let result = if convert {
                strings.bytes(&stored, &mut poll).map(drop)
            } else {
                strings.path(text.as_bytes(), &mut poll).map(drop)
            };
            (looks, result)
        };
        for (convert, all) in [(true, 10), (false, 20)] {
            assert_eq!(looks(usize::MAX, convert), (all, Ok(())));
            assert_eq!(looks(7, convert), (7, Err(ArchiveError::Cancelled)));
        }
    }

    #[test]
    fn the_second_byte_of_a_character_is_no_separator() {
        // Shift JIS: 0x81-0x9f and 0xe0-0xfc start a character.
        let mut lead = [0_u8; 32];
        for byte in (0x81..=0x9f).chain(0xe0..=0xfc_usize) {
            lead[byte / 8] |= 1 << (byte % 8);
        }
        let strings = kept(false, Some(&lead));
        let name = b"{app}\\\x95\x5c\\\x83\x5c.txt";
        let names = |text| strings.path(text, &mut || Ok(())).unwrap().names;
        assert_eq!(names(name), b"{app}/\x95\x5c/\x83\x5c.txt");
        assert_eq!(names(b"a\\\x95"), b"a/\x95");
        // The second byte of a letter can be a brace too.
        assert_eq!(
            names(b"{\x83\x7d\\a}\\\x83\x7b\\b"),
            b"{\x83\x7d_a}/\x83\x7b/b"
        );
    }

    #[test]
    fn text_for_info_is_always_readable() {
        let text =
            |strings: &Strings<'_>, stored: &[u8]| strings.text(stored, &mut || Ok(())).unwrap();
        let strings = kept(true, None);
        assert_eq!(text(&strings, b"a\0\0\0\x0d\xd8b\0c"), "a \u{fffd}b");
        let strings = kept(false, None);
        assert_eq!(text(&strings, b"caf\xe9\x01"), "caf\u{e9} ");
    }
}
