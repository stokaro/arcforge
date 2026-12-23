use std::borrow::Cow;
use std::ffi::OsStr;

use unicode_normalization::UnicodeNormalization;

use super::{FolderPlatform, Omission};
use crate::archive::{
    ArchiveEntry, EntryKind, ExtractionLimits, NameState,
    extraction::{
        portable_collision_key, reserved_device_name, reserved_stage_name, validate_portable_path,
        validate_unix_path,
    },
};

impl FolderPlatform {
    pub(super) fn key(self, name: &str) -> Cow<'_, str> {
        match self {
            Self::Linux => Cow::Borrowed(name),
            Self::MacOs if name.is_ascii() => Cow::Borrowed(name),
            Self::MacOs => Cow::Owned(name.nfd().collect()),
            Self::Windows => Cow::Owned(portable_collision_key(name)),
        }
    }

    /// Check the entire name before making any implied directories. In
    /// particular, never turn a traversal, drive or absolute path into an
    /// ordinary entry by mapping one of its characters.
    pub(super) fn path<'a>(
        self,
        entry: &'a ArchiveEntry,
        backslash_may_separate: bool,
        limits: &ExtractionLimits,
    ) -> Result<(&'a str, Cow<'a, str>), Omission> {
        if entry.name.state != NameState::Resolved {
            return Err(Omission::UnresolvedName);
        }
        let name = entry.name.display.as_str();
        let raw = if entry.kind == EntryKind::Directory {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };
        let valid = |path: &str| {
            let strict = self == Self::Windows || (backslash_may_separate && path.contains('\\'));
            let check = if strict {
                validate_portable_path
            } else {
                validate_unix_path
            };
            check(entry.id, path, limits).is_ok()
                && !path
                    .split('/')
                    .any(|part| reserved_stage_name(OsStr::new(part)))
        };
        if valid(raw) {
            return Ok((raw, Cow::Borrowed(raw)));
        }
        if self != Self::Windows
            || raw.len() > limits.max_path_bytes
            || raw.contains(['\\', '\0'])
            || matches!(raw.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..])
        {
            return Err(Omission::UnsafePath);
        }
        let mut mapped = String::new();
        for (depth, part) in raw.split('/').enumerate() {
            if depth >= limits.max_path_depth || matches!(part, "" | "." | "..") {
                return Err(Omission::UnsafePath);
            }
            if depth > 0 {
                mapped.push('/');
            }
            mapped.push_str(&windows_name(part));
        }
        if valid(&mapped) {
            Ok((raw, Cow::Owned(mapped)))
        } else {
            Err(Omission::UnsafePath)
        }
    }
}

fn windows_name(part: &str) -> String {
    let end = part.trim_end_matches(['.', ' ']).len();
    let mut name = String::new();
    for (index, ch) in part.char_indices() {
        let visible = match ch {
            '.' if index >= end => '．',
            ' ' if index >= end => '␠',
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => char::from_u32(0xfee0 + ch as u32).unwrap(),
            '\u{1}'..='\u{1f}' => char::from_u32(0x2400 + ch as u32).unwrap(),
            '\u{7f}' => '␡',
            _ => ch,
        };
        name.push(visible);
    }
    if reserved_device_name(&name) {
        name.insert(name.find('.').unwrap_or(name.len()), '_');
    }
    if name.len() > 255 {
        return with_suffix(&name, "~1");
    }
    name
}

/// Fit the counter even when the name already uses the component limit.
/// Preserve a normal extension, including on the Windows projection.
pub(super) fn with_suffix(name: &str, suffix: &str) -> String {
    let at = name
        .rfind('.')
        .filter(|&i| i > 0 && name.len() - i + suffix.len() < 255);
    let (stem, extension) = name.split_at(at.unwrap_or(name.len()));
    let end = stem.floor_char_boundary((255 - suffix.len() - extension.len()).min(stem.len()));
    format!("{}{suffix}{extension}", &stem[..end])
}
