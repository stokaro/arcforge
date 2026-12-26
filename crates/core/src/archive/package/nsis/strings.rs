//! The strings of an installer. A code in a string stands for a variable, a
//! folder of Windows or a text of the chosen language, which are known only
//! while the installer runs. They keep their name in a path, such as
//! `$PLUGINSDIR`.
//!
//! The codes, the variables and the folders are those of `fileform.h`,
//! `util.c` and `build.cpp` in NSIS 3.11 (`docs/reference/nsis.md`).

use super::super::model::MAX_NAME;
use super::{ArchiveError, bad, unsupported};

pub(super) const INSTDIR: u16 = 21;
pub(super) const OUTDIR: u16 = 22;
pub(super) const EXEDIR: u16 = 23;
pub(super) const TEMP: u16 = 25;
pub(super) const PLUGINSDIR: u16 = 26;

/// The variables after `$0` to `$9` and `$R0` to `$R9`. A script has its own
/// ones after them, without their names.
const VARIABLES: [&str; 12] = [
    "CMDLINE",
    "INSTDIR",
    "OUTDIR",
    "EXEDIR",
    "LANGUAGE",
    "TEMP",
    "PLUGINSDIR",
    "EXEPATH",
    "EXEFILE",
    "HWNDPARENT",
    "_CLICK",
    "_OUTDIR",
];

/// A folder has two numbers in Windows, for one user and for all users.
const FOLDERS: [(u8, u8, &str); 39] = [
    (0x24, 0x24, "WINDIR"),
    (0x25, 0x25, "SYSDIR"),
    (0x02, 0x17, "SMPROGRAMS"),
    (0x07, 0x18, "SMSTARTUP"),
    (0x10, 0x19, "DESKTOP"),
    (0x0b, 0x16, "STARTMENU"),
    (0x1a, 0x1a, "QUICKLAUNCH"),
    (0x05, 0x2e, "DOCUMENTS"),
    (0x09, 0x09, "SENDTO"),
    (0x08, 0x08, "RECENT"),
    (0x06, 0x1f, "FAVORITES"),
    (0x0d, 0x35, "MUSIC"),
    (0x27, 0x36, "PICTURES"),
    (0x0e, 0x37, "VIDEOS"),
    (0x13, 0x13, "NETHOOD"),
    (0x14, 0x14, "FONTS"),
    (0x15, 0x2d, "TEMPLATES"),
    (0x1a, 0x23, "APPDATA"),
    (0x1c, 0x23, "LOCALAPPDATA"),
    (0x1b, 0x1b, "PRINTHOOD"),
    (0x20, 0x20, "INTERNET_CACHE"),
    (0x21, 0x21, "COOKIES"),
    (0x22, 0x22, "HISTORY"),
    (0x28, 0x28, "PROFILE"),
    (0x30, 0x2f, "ADMINTOOLS"),
    (0x38, 0x38, "RESOURCES"),
    (0x39, 0x39, "RESOURCES_LOCALIZED"),
    (0x3b, 0x3b, "CDBURN_AREA"),
    (0x1a, 0x5a, "USERAPPDATA"),
    (0x1c, 0x1c, "USERLOCALAPPDATA"),
    (0x15, 0x15, "USERTEMPLATES"),
    (0x0b, 0x0b, "USERSTARTMENU"),
    (0x02, 0x02, "USERSMPROGRAMS"),
    (0x10, 0x10, "USERDESKTOP"),
    (0x23, 0x23, "COMMONPROGRAMDATA"),
    (0x2d, 0x2d, "COMMONTEMPLATES"),
    (0x16, 0x16, "COMMONSTARTMENU"),
    (0x17, 0x17, "COMMONSMPROGRAMS"),
    (0x19, 0x19, "COMMONDESKTOP"),
];

/// The numbers of the four codes: a text of the language, a folder, a
/// variable, and a character that is not a code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Codes {
    language: u8,
    folder: u8,
    variable: u8,
    literal: u8,
}

const NSIS_3: Codes = Codes {
    language: 1,
    folder: 2,
    variable: 3,
    literal: 4,
};

const NSIS_2: Codes = Codes {
    language: 255,
    folder: 254,
    variable: 253,
    literal: 252,
};

/// What a string starts with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum First {
    Text,
    Variable(u16),
    Folder,
    Language,
}

/// One string. The bytes are UTF-8 or, in an ANSI installer, in a code page
/// that nothing names.
#[derive(Clone, Debug)]
pub(super) struct Text {
    pub bytes: Vec<u8>,
    pub first: First,
    /// The length of a variable at the start.
    pub prefix: usize,
    /// It has characters that are no valid UTF-16.
    pub lossy: bool,
}

impl Text {
    /// Whether it is this variable and nothing else.
    pub(super) fn is(&self, variable: u16) -> bool {
        self.first == First::Variable(variable) && self.bytes.len() == self.prefix
    }
}

pub(super) struct Strings<'a> {
    table: &'a [u8],
    unicode: bool,
    codes: Codes,
    /// The program has 64-bit addresses.
    wide: bool,
}

/// The end of the default value of `$COMMONFILES`, which each compiler
/// writes near the start of the table. A folder code is before it.
const COMMON_FILES: &[u8] = b"\\Common Files\0";

fn ansi_codes(table: &[u8]) -> Codes {
    let default = table
        .windows(COMMON_FILES.len() + 3)
        .find(|bytes| bytes.ends_with(COMMON_FILES))
        .map(|bytes| bytes[0]);
    match default {
        Some(2) => return NSIS_3,
        Some(254) => return NSIS_2,
        _ => {}
    }
    // The number of a variable or of a text takes two bytes from 128 on.
    let has = |codes: Codes| {
        table.windows(3).any(|bytes| {
            [codes.language, codes.variable].contains(&bytes[0])
                && bytes[1] >= 0x80
                && bytes[2] >= 0x80
        })
    };
    if !has(NSIS_3) && has(NSIS_2) {
        NSIS_2
    } else {
        NSIS_3
    }
}

impl<'a> Strings<'a> {
    pub(super) fn new(table: &'a [u8], wide: bool) -> Result<Self, ArchiveError> {
        // The first string is empty.
        if table.first() != Some(&0) {
            return Err(unsupported("its strings have another form"));
        }
        let unicode = table.starts_with(&[0, 0]) && table.len().is_multiple_of(2);
        if unicode {
            let units = || {
                let pairs = table.as_chunks::<2>().0.iter();
                pairs.map(|pair| u16::from_le_bytes(*pair))
            };
            // The Unicode builds of NSIS 2 have their codes in this range.
            if units().any(|unit| (0xe000..=0xe003).contains(&unit))
                && !units().any(|unit| (1..=3).contains(&unit))
            {
                return Err(unsupported(
                    "it is from a Unicode build of NSIS 2, whose names ArcForge does not read",
                ));
            }
        }
        Ok(Self {
            table,
            unicode,
            codes: if unicode { NSIS_3 } else { ansi_codes(table) },
            wide,
        })
    }

    pub(super) const fn unicode(&self) -> bool {
        self.unicode
    }

    pub(super) fn nsis_2(&self) -> bool {
        self.codes == NSIS_2
    }

    pub(super) fn label(&self) -> &'static str {
        match (self.unicode, self.codes == NSIS_3) {
            (true, _) => "NSIS 3 Unicode",
            (false, true) => "NSIS 3 ANSI",
            (false, false) => "NSIS 2 ANSI",
        }
    }

    /// The characters from `address` on, each with the byte or the two bytes
    /// that it has in the table.
    fn units(&self, address: usize) -> Result<impl Iterator<Item = u16>, ArchiveError> {
        let size = if self.unicode { 2 } else { 1 };
        let raw = address
            .checked_mul(size)
            .and_then(|start| self.table.get(start..))
            .filter(|raw| !raw.is_empty())
            .ok_or_else(|| bad("string offset outside the table"))?;
        Ok(raw.chunks_exact(size).map(|unit| match *unit {
            [low, high] => u16::from_le_bytes([low, high]),
            [byte] => byte.into(),
            _ => 0,
        }))
    }

    /// Whether the string at `address` is `text`, for a name in the registry.
    fn is(&self, address: usize, text: &str) -> bool {
        self.units(address)
            .is_ok_and(|units| units.take(text.len()).eq(text.bytes().map(u16::from)))
    }

    fn folder(&self, one: u8, all: u8) -> String {
        if one & 0x80 != 0 {
            // A value in the registry, by the offset of its name, and
            // whether it is that of the other kind of programs.
            let name = usize::from(one & 0x3f);
            let other = match (one & 0x40 != 0, self.wide) {
                (false, _) => "",
                (true, false) => "64",
                (true, true) => "32",
            };
            for (value, folder) in [
                ("ProgramFilesDir", "PROGRAMFILES"),
                ("CommonFilesDir", "COMMONFILES"),
            ] {
                if self.is(name, value) {
                    return format!("${folder}{other}");
                }
            }
            return format!("$(FOLDER_{one}_{all})");
        }
        FOLDERS
            .iter()
            .find(|(user, common, _)| (*user, *common) == (one, all))
            .map_or_else(
                || format!("$(FOLDER_{one}_{all})"),
                |(_, _, name)| format!("${name}"),
            )
    }

    fn variable(number: u16) -> String {
        match number {
            0..=9 => format!("${number}"),
            10..=19 => format!("$R{}", number - 10),
            _ => match VARIABLES.get(usize::from(number) - 20) {
                Some(name) => format!("${name}"),
                None => format!("$_{}_", usize::from(number) - 20 - VARIABLES.len()),
            },
        }
    }

    /// The string that an instruction names. A negative number is a text of
    /// the language. `read` counts the characters that this goes through,
    /// also for a string that turns out to be none.
    pub(super) fn text(&self, address: u32, read: &mut u64) -> Result<Text, ArchiveError> {
        let mut text = Text {
            bytes: Vec::new(),
            first: First::Text,
            prefix: 0,
            lossy: false,
        };
        let number = address.cast_signed();
        if number < 0 {
            text.bytes = format!("$(LSTR_{})", -(i64::from(number) + 1)).into_bytes();
            text.first = First::Language;
            return Ok(text);
        }
        let mut units = self.units(address as usize)?.inspect(|_| *read += 1);
        let unterminated = || bad("unterminated string");
        let mut plain: Vec<u16> = Vec::new();
        loop {
            let unit = units.next().ok_or_else(unterminated)?;
            let code = |own: u8| unit == u16::from(own);
            if unit == 0 {
                break;
            }
            if text.bytes.len() + plain.len() > MAX_NAME as usize {
                return Err(bad("string that is too long for a path"));
            }
            if code(self.codes.literal) {
                match units.next().ok_or_else(unterminated)? {
                    0 => return Err(bad("incomplete code in a string")),
                    unit => plain.push(unit),
                }
                continue;
            }
            let [language, folder, variable] =
                [self.codes.language, self.codes.folder, self.codes.variable].map(code);
            if !(language || folder || variable) {
                plain.push(unit);
                continue;
            }
            let [low, high] = if self.unicode {
                units.next().ok_or_else(unterminated)?.to_le_bytes()
            } else {
                let mut byte = || units.next().ok_or_else(unterminated);
                [byte()? as u8, byte()? as u8]
            };
            if !folder && (low == 0 || high == 0) {
                return Err(bad("incomplete code in a string"));
            }
            let number = u16::from(high & 0x7f) << 7 | u16::from(low & 0x7f);
            let (first, name) = if folder {
                (First::Folder, self.folder(low, high))
            } else if variable {
                (First::Variable(number), Self::variable(number))
            } else {
                (First::Language, format!("$(LSTR_{number})"))
            };
            if text.bytes.is_empty() && plain.is_empty() {
                text.first = first;
                text.prefix = name.len();
            }
            self.flush(&mut plain, &mut text);
            text.bytes.extend_from_slice(name.as_bytes());
        }
        self.flush(&mut plain, &mut text);
        Ok(text)
    }

    fn flush(&self, plain: &mut Vec<u16>, text: &mut Text) {
        if self.unicode {
            for character in char::decode_utf16(plain.drain(..)) {
                text.lossy |= character.is_err();
                let character = character.unwrap_or(char::REPLACEMENT_CHARACTER);
                let mut bytes = [0; 4];
                (text.bytes).extend_from_slice(character.encode_utf8(&mut bytes).as_bytes());
            }
        } else {
            text.bytes.extend(plain.drain(..).map(|unit| unit as u8));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ansi(table: &[u8]) -> Strings<'_> {
        Strings::new(table, false).unwrap()
    }

    fn at(strings: &Strings<'_>, address: u32) -> String {
        String::from_utf8(strings.text(address, &mut 0).unwrap().bytes).unwrap()
    }

    #[test]
    fn the_codes_of_nsis_2_and_3_are_told_apart() {
        let old = ansi(b"\0\xfe\x81\x20\\Common Files\0\xfd\x95\x80\\bin\0\xfc\xfe\0");
        assert_eq!(old.label(), "NSIS 2 ANSI");
        assert_eq!(at(&old, 18), "$INSTDIR\\bin");
        assert_eq!(old.text(26, &mut 0).unwrap().bytes, [0xfe]);
        // The last Cyrillic letters of Windows-1251 are the codes of NSIS 2.
        let new = ansi(b"\0\xfd\xfe\xff\0\x03\x95\x80\\\xfd\xfe\xff\0");
        assert_eq!(new.label(), "NSIS 3 ANSI");
        assert_eq!(
            new.text(5, &mut 0).unwrap().bytes,
            b"$INSTDIR\\\xfd\xfe\xff"
        );
        // Without the default folders, a variable shows the version.
        assert_eq!(ansi(b"\0\xfd\x95\x80\0").label(), "NSIS 2 ANSI");
        assert_eq!(ansi(b"\0Name\0").label(), "NSIS 3 ANSI");
    }

    #[test]
    fn variables_folders_and_texts_keep_their_names() {
        let table = b"\0ProgramFilesDir\0CommonFilesDir\0\x02\x81\x20\\p\0\x02\xd1\x20\0\x02\x02\x17\0\x02\x1a\x1a\0\x02\x77\x01\0\x03\x80\x80\0\x03\x8b\x80\0\x03\xa1\x80\0\x01\xa5\x80\0";
        let strings = ansi(table);
        let found: Vec<_> = [32, 38, 42, 46, 50, 54, 58, 62, 66]
            .map(|address| at(&strings, address))
            .into();
        assert_eq!(
            found,
            [
                "$PROGRAMFILES\\p",
                "$COMMONFILES64",
                "$SMPROGRAMS",
                "$QUICKLAUNCH",
                "$(FOLDER_119_1)",
                "$0",
                "$R1",
                "$_1_",
                "$(LSTR_37)",
            ]
        );
        assert_eq!(
            at(&Strings::new(table, true).unwrap(), 38),
            "$COMMONFILES32"
        );
        assert_eq!(at(&strings, (-39_i32).cast_unsigned()), "$(LSTR_38)");
        assert_eq!(at(&strings, i32::MIN.cast_unsigned()), "$(LSTR_2147483647)");
    }

    #[test]
    fn broken_strings_are_errors() {
        let strings = ansi(b"\0abc\x03\x95\0\x04\0\x03\x80");
        for address in [1, 7, 9, 10, 11, 12, i32::MAX as u32] {
            let found = strings.text(address, &mut 0);
            assert!(
                matches!(found, Err(ArchiveError::InvalidArchive(_))),
                "{address}: {found:?}"
            );
        }
        let long = [b"\0".as_slice(), &[b'a'; 70_000], b"\0"].concat();
        assert!(ansi(&long).text(1, &mut 0).is_err());
        let half = Strings::new(&[0, 0, 0x00, 0xd8, b'a', 0, 0, 0], false).unwrap();
        let text = half.text(1, &mut 0).unwrap();
        assert_eq!((text.bytes, text.lossy), ("\u{fffd}a".into(), true));
    }

    #[test]
    fn a_unicode_build_of_nsis_2_is_named() {
        let table: Vec<u8> = [0, 0xe001, 0x8095, 0]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let found = Strings::new(&table, false).map(|_| ());
        assert!(
            matches!(found, Err(ArchiveError::Unsupported(reason)) if reason.contains("NSIS 2"))
        );
    }
}
