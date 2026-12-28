//! Names that are not text (#1156).
//!
//! Linux and the other systems of its family, but not macOS, have files whose
//! names are any bytes. An extraction plans with text. There a byte that is
//! not UTF-8 stands as a character from U+EF80 to U+EFFF, as 7-Zip writes it
//! into a 7z, and becomes the byte again where a file is named to the system.
//! A name of the archive that has such a character itself is planned as the
//! bytes of that character, so it comes back as it is.
//!
//! On macOS and Windows a name is text, and nothing here changes it.

use std::borrow::Cow;
use std::path::Path;

use super::{ArchiveEntry, NameState};

/// Whether the names of files are bytes on this system.
const BYTES: bool = cfg!(all(unix, not(target_os = "macos")));

/// The character for the byte 0x80 is this one and 0x80.
const AREA: u32 = 0xef00;

fn is_byte(c: char) -> bool {
    ('\u{ef80}'..='\u{efff}').contains(&c)
}

/// `bytes` as a plan has them.
fn planned(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    let escape = |text: &mut String, bytes: &[u8]| {
        let bytes = bytes.iter().map(|&byte| AREA + u32::from(byte));
        text.extend(bytes.filter_map(char::from_u32));
    };
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if is_byte(c) {
                escape(&mut text, c.encode_utf8(&mut [0; 4]).as_bytes());
            } else {
                text.push(c);
            }
        }
        escape(&mut text, chunk.invalid());
    }
    text
}

/// The bytes of `text`, which a plan has.
#[cfg_attr(not(unix), allow(dead_code))]
fn bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        if is_byte(c) {
            bytes.push((u32::from(c) - AREA) as u8);
        } else {
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    bytes
}

/// The path of the system for the planned `path`.
pub(super) fn native(path: &str) -> Cow<'_, Path> {
    if !BYTES || path.is_ascii() || !path.contains(is_byte) {
        return Cow::Borrowed(Path::new(path));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        Cow::Owned(std::ffi::OsString::from_vec(bytes(path)).into())
    }
    #[cfg(not(unix))]
    Cow::Borrowed(Path::new(path))
}

/// The length of the planned `name` on the disk, in bytes.
pub(super) fn native_length(name: &str) -> usize {
    if BYTES && !name.is_ascii() {
        name.len() - 2 * name.chars().filter(|&c| is_byte(c)).count()
    } else {
        name.len()
    }
}

/// Where RAR puts its mark: the characters after it from U+E080 to U+E0FF stand
/// for bytes that it could not read as text.
#[cfg(any(test, not(arcforge_variant = "unpacker-free")))]
const RAR_MARK: char = '\u{fffe}';

#[cfg(any(test, not(arcforge_variant = "unpacker-free")))]
fn rar_bytes(name: &str) -> Vec<u8> {
    let mut found = Vec::with_capacity(name.len());
    for c in name.chars() {
        match u32::from(c) {
            _ if c == RAR_MARK => {}
            byte @ 0xe080..=0xe0ff => found.push(byte as u8),
            _ => found.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    found
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    let digit = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    (pairs.iter())
        .map(|&[high, low]| digit(high) << 4 | digit(low))
        .collect()
}

/// The name to plan for `entry` of an archive that `provider` reads, when it is
/// not the one that is shown.
pub(super) fn planned_name(entry: &ArchiveEntry, provider: &str) -> Option<String> {
    if !BYTES {
        return None;
    }
    let shown = &*entry.name.display;
    // Of two names the one that is shown counts, which other programs take.
    let unknown = !matches!(entry.name.state, NameState::Resolved | NameState::Conflict);
    // These programs give back the bytes of the disk that they packed.
    let from_unix = provider == super::tar::TAR_PROVIDER
        || provider == "zip-rs" && entry.posix_permissions.is_some();
    if unknown && from_unix && !entry.raw_name_hex.is_empty() {
        let raw = hex_bytes(&entry.raw_name_hex);
        return (!raw.contains(&0)).then(|| planned(&raw));
    }
    if shown.is_ascii() {
        return None;
    }
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    {
        if provider == super::rar::RAR_PROVIDER && shown.contains(RAR_MARK) {
            return Some(planned(&rar_bytes(shown)));
        }
        // 7-Zip already uses the plan's characters for bytes in a 7z or WIM.
        if [super::sevenz::PROVIDER, super::wim::WIM_PROVIDER].contains(&provider) {
            return None;
        }
    }
    shown.contains(is_byte).then(|| planned(shown.as_bytes()))
}

/// What a hard link of a TAR names, `raw`, as [`planned_name`] gives the name of
/// the member. `None` when that is the one that is `shown`.
pub(super) fn planned_link(raw: &[u8], shown: &super::NameResolution) -> Option<String> {
    let differs = shown.state != NameState::Resolved || shown.display.contains(is_byte);
    (BYTES && differs && !raw.contains(&0)).then(|| planned(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_go_through_a_plan_and_come_back() {
        for name in [
            &b"plain"[..],
            "caf\u{e9}".as_bytes(),
            b"caf\xe9.txt",
            b"\xff\xfe\x80",
            b"half \xe2\x82 of a character",
            "a file with \u{efe9} in it".as_bytes(),
            "\u{ef80}\u{efff}".as_bytes(),
        ] {
            let plan = planned(name);
            assert_eq!(bytes(&plan), name, "{plan:?}");
            if BYTES {
                assert_eq!(native_length(&plan), name.len(), "{plan:?}");
            }
        }
        assert_eq!(planned(b"caf\xe9"), "caf\u{efe9}");
        assert_eq!(rar_bytes("\u{fffe}caf\u{e0e9}.txt"), b"caf\xe9.txt");
        assert_eq!(hex_bytes("636166e9"), b"caf\xe9");
    }
}
