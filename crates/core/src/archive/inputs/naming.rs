//! The names of a new archive's entries for the names on disk (#1155, #1156).
//!
//! Names keep their bytes. macOS alone takes the composed and the decomposed
//! form of an accent for one name, so there every name is stored composed.
//! Outside macOS and Windows a name can have bytes that are not UTF-8. A plan
//! has a readable form of it, and formats that can hold the bytes get them.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ffi::OsStr;

use unicode_normalization::UnicodeNormalization;

use super::{InputPlan, PlannedInput, portable_collision_key};

/// What is special about the name of a planned item.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) struct Naming {
    /// An earlier item of the same folder. macOS and Windows take the two
    /// names for one.
    pub(super) same_as: Option<String>,
    /// The name on disk has another Unicode form.
    pub(super) composed: bool,
    /// The path in the archive as bytes, where the name of the item or of a
    /// folder above it is not UTF-8.
    pub(super) raw: Option<Vec<u8>>,
}

impl Naming {
    pub(super) const PLAIN: Self = Self {
        same_as: None,
        composed: false,
        raw: None,
    };
}

/// `text` of a disk name or a link's target as an archive stores it.
pub(super) fn stored_text(text: &str) -> Cow<'_, str> {
    if !cfg!(target_os = "macos") || text.is_ascii() {
        return text.into();
    }
    let composed: String = text.nfc().collect();
    if composed == text {
        text.into()
    } else {
        composed.into()
    }
}

/// The bytes of a name that is not UTF-8, where the system has such names.
pub(super) fn raw_name(name: &OsStr) -> Option<&[u8]> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Some(name.as_bytes())
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = name;
        None
    }
}

/// A name to show and to store where only text can be stored: the bytes in
/// Windows-1252, the most common encoding of such names. `taken` has the names
/// beside it.
pub(super) fn readable(raw: &[u8], taken: &BTreeSet<String>) -> String {
    let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(raw);
    let mut name: String = text
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    while taken.contains(&portable_collision_key(&name)) {
        name.push('_');
    }
    name
}

impl PlannedInput {
    /// Whether the archive gets another name than the disk has, because the
    /// disk's is not UTF-8.
    pub(in crate::archive) fn has_raw_name(&self) -> bool {
        self.naming.raw.is_some()
    }
}

/// The names of a new archive of which a folder on macOS or Windows can hold
/// only one, for one sentence about all of them.
#[derive(Clone, Debug, Default)]
pub(in crate::archive) struct Twins {
    first: Option<(String, String)>,
    others: usize,
}

impl Twins {
    pub(in crate::archive) fn consider(&mut self, item: &PlannedInput) {
        let Some(other) = item
            .naming
            .same_as
            .as_ref()
            .filter(|_| item.staged.is_some())
        else {
            return;
        };
        if self.first.is_some() {
            self.others += 1;
        } else {
            let path = item.path.trim_end_matches('/').to_owned();
            self.first = Some((other.clone(), path));
        }
    }

    pub(in crate::archive) fn warning(&self) -> Option<String> {
        let (one, other) = self.first.as_ref()?;
        let how = if one.nfc().eq(other.nfc()) {
            "the Unicode form of their accents"
        } else {
            "upper and lower case"
        };
        let more = match self.others {
            0 => String::new(),
            1 => " 1 more file or folder has such a name.".to_owned(),
            count => format!(" {count} more files and folders have such names."),
        };
        Some(format!(
            "{one:?} and {other:?} differ only in {how}. On macOS and Windows only one of them can exist in a folder.{more}"
        ))
    }
}

impl InputPlan {
    /// How many items get a name in another Unicode form than on disk, and one
    /// of them. macOS takes both forms for the same name.
    pub fn composed_names(&self) -> Option<(usize, &str)> {
        let mut composed =
            (self.items.iter()).filter(|item| item.naming.composed && item.staged.is_some());
        let first = composed.next()?;
        Some((1 + composed.count(), first.path.trim_end_matches('/')))
    }
}
