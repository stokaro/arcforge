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
                mapped.push_str(&with_suffix(&name, "~1", false));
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

/// `part` with `_` in place of each character that Windows does not allow in
/// a name, each dot or space at its end among them, and with `_` after the
/// name of a device when `devices`.
pub(in crate::archive) fn windows_name(part: &str, devices: bool) -> String {
    let end = part.trim_end_matches(['.', ' ']).len();
    let mut name: String = part
        .char_indices()
        .map(|(index, ch)| match ch {
            _ if index >= end || ch.is_control() => '_',
            '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            _ => ch,
        })
        .collect();
    if devices && reserved_device_name(&name) {
        name.insert(name.find('.').unwrap_or(name.len()), '_');
    }
    name
}

/// `name` with `suffix` before its extension, or at its end for a folder,
/// within the 255 bytes of a name in an archive folder.
pub(super) fn with_suffix(name: &str, suffix: &str, directory: bool) -> String {
    let fits = |name: &str| name.len() <= 255;
    let extension = extension(name, directory, |extension| {
        fits(&format!("_{suffix}{extension}"))
    });
    cut_before(name, suffix, extension, fits)
}

/// `name` with `suffix` before its extension, cut in front of the suffix
/// until it `fits`.
pub(in crate::archive) fn shortened(
    name: &str,
    suffix: &str,
    fits: impl Fn(&str) -> bool,
) -> String {
    let extension = extension(name, false, |extension| {
        fits(&format!("_{suffix}{extension}"))
    });
    cut_before(name, suffix, extension, fits)
}

/// The length of the extension of `name` with its dot, or 0 when it has none
/// that `has_room` accepts.
fn extension(name: &str, directory: bool, has_room: impl Fn(&str) -> bool) -> usize {
    name.rfind('.')
        .filter(|&at| at > 0 && !directory && has_room(&name[at..]))
        .map_or(0, |at| name.len() - at)
}

/// `name` with `suffix` before its last `extension` bytes. As much of what is
/// in front of the suffix is kept as `fits`: a shorter name fits where a
/// longer one does, so the place to cut is found by halves. A name can have
/// thousands of bytes, and an archive thousands of such names.
pub(in crate::archive) fn cut_before(
    name: &str,
    suffix: &str,
    extension: usize,
    fits: impl Fn(&str) -> bool,
) -> String {
    let (stem, extension) = name.split_at(name.len() - extension);
    let cut = |end: usize| format!("{}{suffix}{extension}", &stem[..end]);
    let whole = cut(stem.len());
    if fits(&whole) {
        return whole;
    }
    let ends: Vec<usize> = stem.char_indices().map(|(at, _)| at).collect();
    let kept = ends.partition_point(|&end| fits(&cut(end)));
    cut(ends.get(kept.saturating_sub(1)).copied().unwrap_or(0))
}
