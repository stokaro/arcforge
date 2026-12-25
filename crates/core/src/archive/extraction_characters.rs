//! The characters that APFS takes in a name (#1059). It refuses one that has
//! no meaning in the version of Unicode that the system knows, with EILSEQ,
//! so a later system takes more of them. Only a file with the character in
//! its name gives the answer, and a dry run writes nothing in the
//! destination: an empty folder in the temporary folder asks for it.

/// Characters that every system ArcForge runs on knows. They are nearly all
/// characters in names, so hardly any name needs a question.
const KNOWN: [(char, char); 15] = [
    ('\0', '\u{377}'),
    ('\u{400}', '\u{52f}'),
    ('\u{1e00}', '\u{1f15}'),
    ('\u{2000}', '\u{2064}'),
    ('\u{2190}', '\u{2426}'),
    ('\u{3041}', '\u{3096}'),
    ('\u{3099}', '\u{30ff}'),
    ('\u{3400}', '\u{4db5}'),
    ('\u{4e00}', '\u{9fa5}'),
    ('\u{ac00}', '\u{d7a3}'),
    // Private use and compatibility ideographs.
    ('\u{e000}', '\u{fa2d}'),
    ('\u{1f300}', '\u{1f6d5}'),
    ('\u{20000}', '\u{2a6d6}'),
    ('\u{f0000}', '\u{ffffd}'),
    ('\u{100000}', '\u{10fffd}'),
];

/// Whether APFS takes `c` in a name.
pub(super) fn apfs_takes(c: char) -> bool {
    KNOWN.iter().any(|&(first, last)| first <= c && c <= last) || answer(c)
}

/// The answer of the tables that ArcForge has, for a system that is not
/// asked. They can be older or newer than those of the system.
fn assigned(c: char) -> bool {
    unicode_normalization::char::is_public_assigned(c)
}

#[cfg(not(target_os = "macos"))]
fn answer(c: char) -> bool {
    assigned(c)
}

#[cfg(target_os = "macos")]
fn answer(c: char) -> bool {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex, PoisonError};

    /// An archive can have every character there is. After so many the
    /// tables answer.
    const MOST: usize = 10_000;
    static ANSWERS: LazyLock<Mutex<HashMap<char, bool>>> = LazyLock::new(Mutex::default);

    let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&answer) = answers.get(&c) {
        return answer;
    }
    if answers.len() >= MOST {
        return assigned(c);
    }
    let answer = ask(c).unwrap_or_else(|| assigned(c));
    answers.insert(c, answer);
    answer
}

/// What the volume of the temporary folder says to a name with `c`, when it
/// is an APFS volume.
#[cfg(target_os = "macos")]
fn ask(c: char) -> Option<bool> {
    use cap_std::ambient_authority;
    use cap_std::fs::Dir;

    let folder = Dir::open_ambient_dir(std::env::temp_dir(), ambient_authority()).ok()?;
    let kind = rustix::fs::fstatfs(&folder).ok()?.f_fstypename;
    if !kind.map(|ch| ch as u8).starts_with(b"apfs\0") {
        return None;
    }
    let name = super::random_stage_name(".arcforge-name-", &c.to_string()).ok()?;
    match folder.create_dir(&name) {
        Ok(()) => {
            let _ = folder.remove_dir(&name);
            Some(true)
        }
        Err(error) if error.raw_os_error() == Some(rustix::io::Errno::ILSEQ.raw_os_error()) => {
            Some(false)
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apfs_refuses_only_characters_without_a_meaning() {
        for c in "aé中かЖ한🙂\u{e000}\u{f0000}\u{200b}\u{2fff}".chars() {
            assert!(apfs_takes(c), "U+{:04X}", u32::from(c));
        }
        for c in ['\u{378}', '\u{fffe}', '\u{ffff}', '\u{2fe0}', '\u{10ffff}'] {
            assert!(!apfs_takes(c), "U+{:04X}", u32::from(c));
        }
    }

    /// The first and the last character of each range, and one in the middle.
    #[cfg(target_os = "macos")]
    #[test]
    fn this_system_takes_the_characters_that_are_not_asked_for() {
        for (first, last) in KNOWN.into_iter().skip(1) {
            let middle = u32::midpoint(first.into(), last.into());
            for c in [first, char::from_u32(middle).unwrap(), last] {
                assert_ne!(ask(c), Some(false), "U+{:04X}", u32::from(c));
            }
        }
    }
}
