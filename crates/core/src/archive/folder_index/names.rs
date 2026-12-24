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
            let check = if self == Self::Windows {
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
            || raw.starts_with('\\')
            || raw.contains('\0')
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
            let name = windows_name(part, true);
            if name.len() > 255 {
                mapped.push_str(&with_suffix(&name, "~1"));
            } else {
                mapped.push_str(&name);
            }
        }
        if valid(&mapped) {
            Ok((raw, Cow::Owned(mapped)))
        } else {
            Err(Omission::UnsafePath)
        }
    }
}

/// `part` with visible characters in place of those that Windows does not
/// allow in a name, and with `_` after the name of a device when `devices`.
pub(in crate::archive) fn windows_name(part: &str, devices: bool) -> String {
    let end = part.trim_end_matches(['.', ' ']).len();
    let mut name = String::new();
    for (index, ch) in part.char_indices() {
        let visible = match ch {
            '.' if index >= end => '．',
            ' ' if index >= end => '␠',
            '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => {
                char::from_u32(0xfee0 + ch as u32).unwrap()
            }
            '\u{1}'..='\u{1f}' => char::from_u32(0x2400 + ch as u32).unwrap(),
            '\u{7f}' => '␡',
            _ if ch.is_control() => char::REPLACEMENT_CHARACTER,
            _ => ch,
        };
        name.push(visible);
    }
    if devices && reserved_device_name(&name) {
        name.insert(name.find('.').unwrap_or(name.len()), '_');
    }
    name
}

/// Fit the counter even when the name already uses the component limit.
/// Preserve a normal extension, including on the Windows projection.
pub(super) fn with_suffix(name: &str, suffix: &str) -> String {
    shortened(name, suffix, |name| name.len() <= 255)
}

/// `name` with `suffix` before its extension, cut in front of the suffix
/// until it `fits`.
pub(in crate::archive) fn shortened(
    name: &str,
    suffix: &str,
    fits: impl Fn(&str) -> bool,
) -> String {
    let at = name
        .rfind('.')
        .filter(|&at| at > 0 && fits(&format!("_{suffix}{}", &name[at..])));
    let (stem, extension) = name.split_at(at.unwrap_or(name.len()));
    let mut stem = stem.to_owned();
    loop {
        let candidate = format!("{stem}{suffix}{extension}");
        if fits(&candidate) || stem.pop().is_none() {
            return candidate;
        }
    }
}
