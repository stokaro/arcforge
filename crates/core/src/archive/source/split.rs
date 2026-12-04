//! Numbered byte splits (#84): `name.zip.001`, `name.7z.001`, `name.001`.
//!
//! A file splitter, or 7-Zip's volumes, cuts one file into parts of one
//! size with nothing of its own added, so the parts joined in order are the
//! original file. Opening any part finds part 1 and the parts after it by
//! name through the sidecar resolver, so the same rules as for a volume set
//! decide which files may be read, and opens the joined bytes as whatever
//! archive they hold. A split records neither its part count nor its
//! parts' lengths, so the set ends at the first missing number, every part
//! but the last must be as long as the first, and the last no longer. A
//! part missing in the middle is named when a later one exists. Joined
//! bytes are only read: a split that is damaged is never "repaired", and a
//! native multi-volume format (RAR, split ZIP) is not one of these.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::super::ArchiveError;
use super::{
    FileKey, JoinedSource, Parts, SidecarKind, SidecarPolicy, SidecarReference, SidecarResolver,
    TraversalBudget,
};

/// The digits a split part's number has: `.001` as splitters and 7-Zip
/// write it, or `.0001`. A longer run of digits, such as a date, is not a
/// part number.
const MIN_DIGITS: usize = 3;
const MAX_DIGITS: usize = 4;

/// What a part's file name says: the joined file's name and the number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitName {
    /// The joined file's name, such as `name.zip`, as raw bytes.
    joined: Vec<u8>,
    /// The digit count of the number, which every part shares.
    width: usize,
    /// The part's number, from 1.
    pub index: u64,
}

impl SplitName {
    /// `name.zip.003` is part 3 of `name.zip`. The number has three or four
    /// digits, as splitters write it, and is at least 1.
    pub fn parse(path: &Path) -> Option<Self> {
        let name = path.file_name()?.as_encoded_bytes();
        let dot = name.iter().rposition(|&byte| byte == b'.')?;
        let (joined, digits) = (&name[..dot], &name[dot + 1..]);
        if joined.is_empty()
            || !(MIN_DIGITS..=MAX_DIGITS).contains(&digits.len())
            || !digits.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        let index = std::str::from_utf8(digits).ok()?.parse::<u64>().ok()?;
        (index >= 1).then(|| Self {
            joined: joined.to_vec(),
            width: digits.len(),
            index,
        })
    }

    /// The file name of part `index` of the same split.
    pub fn part(&self, index: u64) -> OsString {
        let mut name = self.joined.clone();
        name.extend_from_slice(format!(".{index:0width$}", width = self.width).as_bytes());
        // The bytes came from an OS string and gain only ASCII.
        os_string_from_bytes(name)
    }

    /// The joined file's name, for detection by extension.
    pub fn joined(&self) -> String {
        String::from_utf8_lossy(&self.joined).into_owned()
    }
}

/// An OS string from bytes that are an OS string's encoded bytes followed
/// by ASCII.
fn os_string_from_bytes(bytes: Vec<u8>) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(bytes)
    }
    #[cfg(not(unix))]
    {
        // Windows names are UTF-16; a name that is not valid Unicode keeps
        // its replacement characters, and then no sibling matches it.
        OsString::from(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// The parts of the split `selected` belongs to, joined, found as
/// [`SplitName`] names them beside it or as the user chose them.
pub(in crate::archive) fn open_split(
    selected: &Path,
    name: &SplitName,
    sidecars: Option<&SidecarPolicy>,
    budget: &TraversalBudget,
) -> Result<JoinedSource, ArchiveError> {
    let policy = sidecars
        .cloned()
        .unwrap_or_else(|| SidecarPolicy::siblings_of(selected));
    let parts = Parts::new(
        Arc::new(SidecarResolver::new(policy)),
        Arc::new(AtomicU64::new(0)),
    );
    let file = std::fs::File::open(selected)?;
    let key = FileKey::of(&file)?;
    let mut chain = vec![key];
    let resolve = |index: u64, chain: &[FileKey]| {
        parts.resolve(
            SidecarKind::Volume { index: index - 1 },
            SidecarReference::Derived(name.part(index)),
            chain,
            budget,
        )
    };
    for index in 1..name.index {
        let part = resolve(index, &chain)?;
        chain.push(part.key());
    }
    parts.push_selected(selected, file)?;
    let mut index = name.index;
    loop {
        budget.check()?;
        index += 1;
        match resolve(index, &chain) {
            Ok(part) => chain.push(part.key()),
            Err(missing @ ArchiveError::MissingSidecar { .. }) => {
                // The end, unless a later part shows a gap.
                if resolve(index + 1, &chain).is_ok() {
                    return Err(missing);
                }
                break;
            }
            Err(error) => return Err(error),
        }
    }
    check_lengths(&parts, name)?;
    JoinedSource::new(parts)
}

/// Every part but the last as long as the first, and the last no longer
/// and not empty, as a splitter cuts them.
fn check_lengths(parts: &Parts, name: &SplitName) -> Result<(), ArchiveError> {
    let files = parts.files();
    let Some(size) = files.first().map(|file| file.len()) else {
        return Err(ArchiveError::InvalidArchive(
            "a split file with no parts".into(),
        ));
    };
    let last = files.len() - 1;
    for (position, file) in files.iter().enumerate() {
        let length = file.len();
        let fits = if position == last {
            length != 0 && length <= size
        } else {
            length == size
        };
        if !fits {
            return Err(ArchiveError::InvalidArchive(format!(
                "part {} (“{}”) is {length} bytes, but part 1 is {size}; a split's parts are all one size but the last, which is no longer. A part is cut short, replaced or not of this split",
                position + 1,
                PathBuf::from(name.part(position as u64 + 1)).display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::SplitName;
    use std::path::Path;

    #[test]
    fn split_names_need_three_digits_and_a_name() {
        let part = SplitName::parse(Path::new("/x/Backup.zip.002")).unwrap();
        assert_eq!(part.index, 2);
        assert_eq!(part.joined(), "Backup.zip");
        assert_eq!(part.part(1), "Backup.zip.001");
        assert_eq!(part.part(12), "Backup.zip.012");
        assert_eq!(
            SplitName::parse(Path::new("disk.0001")).unwrap().part(2),
            "disk.0002"
        );
        for name in [
            "a.zip",
            "a.01",
            "a.000",
            ".001",
            "a.0x1",
            "a.r00",
            "a.20241201",
        ] {
            assert_eq!(SplitName::parse(Path::new(name)), None, "{name}");
        }
    }
}
