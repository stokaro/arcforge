//! Strings of the setup data, and the paths made of its destinations.
use super::layout::Layout;

/// How the strings of one installer are read.
pub(super) struct Strings<'a> {
    unicode: bool,
    /// The bytes that start a character of two bytes, a bit for each, in a
    /// build without Unicode.
    lead: Option<&'a [u8]>,
}

/// A folder or file name of a path.
pub(super) type Name = Vec<u8>;

pub(super) const APP: &[u8] = b"{app}";

impl<'a> Strings<'a> {
    pub(super) fn new(layout: Layout, lead: Option<&'a [u8]>) -> Self {
        Self {
            unicode: layout.unicode,
            lead,
        }
    }

    /// UTF-8, or the stored bytes of a build without Unicode, whose encoding
    /// the installer does not name.
    pub(super) fn bytes(&self, stored: &[u8]) -> Vec<u8> {
        if !self.unicode {
            return stored.to_vec();
        }
        let units = stored.as_chunks::<2>().0.iter().copied();
        String::from_utf16_lossy(&units.map(u16::from_le_bytes).collect::<Vec<_>>()).into_bytes()
    }

    /// The string for Info. A build without Unicode is taken as Windows
    /// Latin text, which is only a guess for the letters beyond ASCII.
    pub(super) fn text(&self, stored: &[u8]) -> String {
        let bytes = self.bytes(stored);
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(error.as_bytes())
                .0
                .into_owned(),
        };
        if text.contains(char::is_control) {
            text.replace(char::is_control, " ")
        } else {
            text
        }
    }

    fn is_lead(&self, byte: u8) -> bool {
        self.lead
            .and_then(|table| table.get(usize::from(byte / 8)))
            .is_some_and(|bits| bits >> (byte % 8) & 1 == 1)
    }

    /// The names of a destination, as [`Self::bytes`] gives it. A constant
    /// such as `{app}` or `{code:Folder|x}` stays as it is written, and is
    /// one name with what follows it: a separator inside is `_`. What would
    /// lead out of a folder is no such name: `..` is `__` and the colon of
    /// a drive is `_`.
    pub(super) fn path(&self, destination: &[u8]) -> Vec<Name> {
        let mut names = Vec::new();
        let mut name = Vec::new();
        let mut at = 0;
        while at < destination.len() {
            let byte = destination[at];
            let count = match byte {
                b'{' => self.constant(&destination[at..]),
                _ if self.is_lead(byte) => 2,
                _ => 1,
            };
            let taken = &destination[at..destination.len().min(at + count)];
            at += count;
            match taken {
                [b'\\' | b'/'] => add(&mut names, std::mem::take(&mut name)),
                [b'{', b'{'] | [_] => name.extend_from_slice(taken),
                [b'{', ..] => {
                    let mut inside = 0;
                    while inside < taken.len() {
                        let step = if self.is_lead(taken[inside]) { 2 } else { 1 };
                        let bytes = &taken[inside..taken.len().min(inside + step)];
                        match bytes {
                            [b'\\' | b'/'] => name.push(b'_'),
                            _ => name.extend_from_slice(bytes),
                        }
                        inside += step;
                    }
                }
                _ => name.extend_from_slice(taken),
            }
        }
        add(&mut names, name);
        names
    }

    /// The length of the constant that `text` starts with, as the author's
    /// `SkipPastConst` finds it. A brace that nothing closes is a letter,
    /// and two are one that was escaped.
    fn constant(&self, text: &[u8]) -> usize {
        if text.get(1) == Some(&b'{') {
            return 2;
        }
        let mut level = 1;
        let mut last_open = 0;
        let mut at = 1;
        while at < text.len() {
            match text[at] {
                b'{' if last_open != 0 && last_open + 1 == at => level -= 1,
                b'{' => {
                    level += 1;
                    last_open = at;
                }
                b'}' => {
                    level -= 1;
                    if level == 0 {
                        return at + 1;
                    }
                }
                byte if self.is_lead(byte) => at += 1,
                _ => {}
            }
            at += 1;
        }
        1
    }
}

fn add(names: &mut Vec<Name>, mut name: Name) {
    match name.as_mut_slice() {
        [] | [b'.'] => return,
        [first @ b'.', second @ b'.'] => {
            *first = b'_';
            *second = b'_';
        }
        [letter, colon @ b':', ..] if letter.is_ascii_alphabetic() => *colon = b'_',
        _ => {}
    }
    names.push(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(strings: &Strings<'_>, destination: &[u8]) -> String {
        let names = strings.path(destination);
        String::from_utf8_lossy(&names.join(&b'/')).into_owned()
    }

    #[test]
    fn a_path_keeps_its_constants_and_stays_inside() {
        let strings = Strings {
            unicode: true,
            lead: None,
        };
        for (destination, path) in [
            (r"{app}\bin\a.exe", "{app}/bin/a.exe"),
            (r"{app}\\bin/a.exe", "{app}/bin/a.exe"),
            (r"{code:Folder|C:\x}\a", "{code:Folder|C:_x}/a"),
            (
                r"{reg:HKLM\Software\{#Name},Path|{pf}\Old}\a",
                "{reg:HKLM_Software_{#Name},Path|{pf}_Old}/a",
            ),
            (r"{app}\{{name}\a", "{app}/{{name}/a"),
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
            assert_eq!(joined(&strings, destination.as_bytes()), path);
        }
    }

    #[test]
    fn the_second_byte_of_a_character_is_no_separator() {
        // Shift JIS: 0x81-0x9f and 0xe0-0xfc start a character.
        let mut lead = [0_u8; 32];
        for byte in (0x81..=0x9f).chain(0xe0..=0xfc_usize) {
            lead[byte / 8] |= 1 << (byte % 8);
        }
        let strings = Strings {
            unicode: false,
            lead: Some(&lead),
        };
        let name = b"{app}\\\x95\x5c\\\x83\x5c.txt";
        assert_eq!(
            strings.path(name),
            [&b"{app}"[..], b"\x95\x5c", b"\x83\x5c.txt"]
        );
        assert_eq!(strings.path(b"a\\\x95"), [&b"a"[..], b"\x95"]);
    }

    #[test]
    fn text_for_info_is_always_readable() {
        let strings = Strings {
            unicode: true,
            lead: None,
        };
        assert_eq!(strings.text(b"a\0\0\0\x0d\xd8b\0c"), "a \u{fffd}b");
        let strings = Strings {
            unicode: false,
            lead: None,
        };
        assert_eq!(strings.text(b"caf\xe9\x01"), "caf\u{e9} ");
    }
}
