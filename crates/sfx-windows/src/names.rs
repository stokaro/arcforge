//! The names this program writes. An entry's name becomes a path inside
//! the new folder only when Windows would create exactly that file there:
//! a relative path without a drive, stream or device, and without the
//! trailing dots and spaces Windows drops.

use std::fmt;

/// The most UTF-16 units of one name component, as NTFS allows.
pub const MAX_COMPONENT: usize = 255;
/// The most UTF-16 units of a whole name. With the folder it goes into, a
/// path must stay below the 32,767 units of a Windows path.
pub const MAX_NAME: usize = 30_000;

/// Why a name is refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NameError {
    Empty,
    /// The name starts at a root.
    Absolute,
    /// A component is empty, as in `a//b`.
    EmptyComponent,
    /// The name holds `:`, which names a drive or an alternate data stream.
    Colon,
    /// A component is `.` or `..`.
    Dots,
    /// A component names a device, such as `CON` or `com1.txt`.
    Device(String),
    /// A component ends with a dot or a space, which Windows drops.
    TrailingDotOrSpace,
    /// A control character.
    Control,
    /// A character Windows does not allow in a name: `< > " | ? *`.
    Character(char),
    TooLong,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the name is empty"),
            Self::Absolute => f.write_str("the name starts at a root"),
            Self::EmptyComponent => f.write_str("the name has an empty part"),
            Self::Colon => f.write_str("the name holds a drive or stream separator ':'"),
            Self::Dots => f.write_str("the name holds a '.' or '..' part"),
            Self::Device(part) => write!(f, "'{part}' is the name of a Windows device"),
            Self::TrailingDotOrSpace => f.write_str("a part ends with a dot or a space"),
            Self::Control => f.write_str("the name holds a control character"),
            Self::Character(character) => {
                write!(
                    f,
                    "the name holds '{character}', which Windows does not allow"
                )
            }
            Self::TooLong => f.write_str("the name is too long for Windows"),
        }
    }
}

impl std::error::Error for NameError {}

const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Whether `part` names a device: `CON`, `COM1`, `LPT²` and the like, with
/// or without an extension, in any case.
fn device(part: &str) -> bool {
    let base = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
    let upper = base.to_ascii_uppercase();
    if DEVICES.contains(&upper.as_str()) {
        return true;
    }
    let Some(number) = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
    else {
        return false;
    };
    matches!(
        number,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"
    )
}

/// The parts of `name`, an entry's name in the archive, as a relative path
/// that stays inside the folder it is written to. `/` and `\` both separate
/// parts.
pub fn components(name: &str) -> Result<Vec<&str>, NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.encode_utf16().count() > MAX_NAME {
        return Err(NameError::TooLong);
    }
    if name.starts_with(['/', '\\']) {
        return Err(NameError::Absolute);
    }
    let mut parts = Vec::new();
    for part in name.split(['/', '\\']) {
        if part.is_empty() {
            return Err(NameError::EmptyComponent);
        }
        if part == "." || part == ".." {
            return Err(NameError::Dots);
        }
        for character in part.chars() {
            match character {
                ':' => return Err(NameError::Colon),
                '\0'..='\u{1f}' | '\u{7f}' => return Err(NameError::Control),
                '<' | '>' | '"' | '|' | '?' | '*' => return Err(NameError::Character(character)),
                _ => {}
            }
        }
        if part.ends_with(['.', ' ']) {
            return Err(NameError::TrailingDotOrSpace);
        }
        if device(part) {
            return Err(NameError::Device(part.to_owned()));
        }
        if part.encode_utf16().count() > MAX_COMPONENT {
            return Err(NameError::TooLong);
        }
        parts.push(part);
    }
    Ok(parts)
}

/// The key two names share when Windows takes them for the same file:
/// their parts, compared without case.
///
/// NTFS compares names through its upcase table, one UTF-16 unit to one:
/// characters outside the Basic Multilingual Plane stay as they are, and
/// every other one maps to a single character. This comes close with what
/// std offers: a BMP character goes to its single lowercase and then its
/// single uppercase, and keeps itself where either is longer. So `ς` and
/// `σ` are both `Σ`, `ᾀ` and `ᾈ` are one key, and `ß` stays itself.
/// `str::to_lowercase` would tell `ς` from `σ`.
pub fn folded(parts: &[&str]) -> String {
    fn single(mut mapped: impl Iterator<Item = char>, otherwise: char) -> char {
        match (mapped.next(), mapped.next()) {
            (Some(one), None) if u32::from(one) <= 0xFFFF => one,
            _ => otherwise,
        }
    }
    parts
        .iter()
        .map(|part| {
            part.chars()
                .map(|character| {
                    if u32::from(character) > 0xFFFF {
                        return character;
                    }
                    let lower = single(character.to_lowercase(), character);
                    single(lower.to_uppercase(), lower)
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_names_become_their_parts() {
        assert_eq!(components("readme.txt").unwrap(), ["readme.txt"]);
        assert_eq!(
            components("docs/guide\\intro.md").unwrap(),
            ["docs", "guide", "intro.md"]
        );
        assert_eq!(components(" leading space").unwrap(), [" leading space"]);
        assert_eq!(components("Ünïcode ✓/файл").unwrap(), ["Ünïcode ✓", "файл"]);
        assert_eq!(components("console.log").unwrap(), ["console.log"]);
        assert_eq!(components("COM10").unwrap(), ["COM10"]);
        assert_eq!(components("..hidden").unwrap(), ["..hidden"]);
    }

    #[test]
    fn names_that_leave_the_folder_or_that_windows_changes_are_refused() {
        for (name, error) in [
            ("", NameError::Empty),
            ("/etc/passwd", NameError::Absolute),
            ("\\Windows\\System32", NameError::Absolute),
            ("C:\\Windows", NameError::Colon),
            ("C:relative", NameError::Colon),
            ("file.txt:stream", NameError::Colon),
            ("a//b", NameError::EmptyComponent),
            ("folder/", NameError::EmptyComponent),
            ("../outside", NameError::Dots),
            ("a/../../b", NameError::Dots),
            ("./a", NameError::Dots),
            ("CON", NameError::Device("CON".into())),
            ("docs/nul.txt", NameError::Device("nul.txt".into())),
            ("Com1", NameError::Device("Com1".into())),
            ("LPT\u{b9}.log", NameError::Device("LPT\u{b9}.log".into())),
            ("aux .txt", NameError::Device("aux .txt".into())),
            ("CONOUT$", NameError::Device("CONOUT$".into())),
            ("trailing.", NameError::TrailingDotOrSpace),
            ("trailing ", NameError::TrailingDotOrSpace),
            ("bell\u{7}", NameError::Control),
            ("new\nline", NameError::Control),
            ("what?", NameError::Character('?')),
            ("a*b", NameError::Character('*')),
            ("a|b", NameError::Character('|')),
            ("<a>", NameError::Character('<')),
            ("\"quoted\"", NameError::Character('"')),
        ] {
            assert_eq!(components(name), Err(error), "{name:?}");
        }
        assert_eq!(
            components(&"x".repeat(MAX_COMPONENT + 1)),
            Err(NameError::TooLong)
        );
        assert!(components(&"x".repeat(MAX_COMPONENT)).is_ok());
        let deep = vec!["d"; MAX_NAME / 2 + 1].join("/");
        assert_eq!(components(&deep), Err(NameError::TooLong));
    }

    #[test]
    fn names_that_differ_only_in_case_fold_to_one_key() {
        assert_eq!(
            folded(&components("Docs/README.txt").unwrap()),
            folded(&components("docs\\readme.TXT").unwrap())
        );
        // NTFS takes final and medial sigma for one letter, and keeps ß.
        assert_eq!(
            folded(&components("aς").unwrap()),
            folded(&components("aσ").unwrap())
        );
        assert_ne!(
            folded(&components("straße").unwrap()),
            folded(&components("strasse").unwrap())
        );
        assert_eq!(
            folded(&components("\u{1f80}").unwrap()),
            folded(&components("\u{1f88}").unwrap())
        );
        // Outside the BMP, NTFS's table keeps case: Deseret.
        assert_ne!(
            folded(&components("\u{10400}").unwrap()),
            folded(&components("\u{10428}").unwrap())
        );
    }
}
