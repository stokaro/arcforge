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
//! part missing in the middle is named when any later part of the split is
//! in the folder or was chosen. Joined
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

/// The fewest digits a split part's number has: `.001`, as splitters and
/// 7-Zip write it. 7-Zip goes on past `.999` with `.1000`, and some
/// splitters start at `.0001`, so a number may have any count from three.
const MIN_DIGITS: usize = 3;

/// What a part's file name says: the joined file's name and the number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitName {
    /// The joined file's name, such as `name.zip`, as raw bytes.
    joined: Vec<u8>,
    /// The digit count part 1's number has, which numbers below 10 to that
    /// power keep with leading zeros.
    width: usize,
    /// The digit count of this part's number, as it is named.
    digits: usize,
    /// The part's number, from 1.
    pub index: u64,
}

impl SplitName {
    /// `name.zip.003` is part 3 of `name.zip`. The number has three digits
    /// or more and is at least 1.
    pub fn parse(path: &Path) -> Option<Self> {
        let name = path.file_name()?.as_encoded_bytes();
        let dot = name.iter().rposition(|&byte| byte == b'.')?;
        let (joined, digits) = (&name[..dot], &name[dot + 1..]);
        if joined.is_empty() || digits.len() < MIN_DIGITS || !digits.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        let index = std::str::from_utf8(digits).ok()?.parse::<u64>().ok()?;
        (index >= 1).then(|| Self {
            joined: joined.to_vec(),
            width: if digits[0] == b'0' {
                digits.len()
            } else {
                MIN_DIGITS
            },
            digits: digits.len(),
            index,
        })
    }

    /// The digit counts part 1's number may have, narrowest first. A number
    /// with a leading zero has the split's; one without may have outgrown
    /// a narrower part 1, as 7-Zip's `.1000` follows `.999`.
    fn widths(&self) -> std::ops::RangeInclusive<usize> {
        if self.width == self.digits {
            self.width..=self.width
        } else {
            MIN_DIGITS..=self.digits
        }
    }

    /// The same part, in a split whose part 1 has `width` digits.
    fn with_width(&self, width: usize) -> Self {
        Self {
            width,
            ..self.clone()
        }
    }

    /// The file name of part `index` of the same split.
    pub fn part(&self, index: u64) -> OsString {
        let mut name = self.joined.clone();
        name.extend_from_slice(format!(".{index:0width$}", width = self.width).as_bytes());
        // The bytes came from an OS string and gain only ASCII.
        os_string_from_bytes(name)
    }

    /// The joined file's name as raw bytes.
    pub(in crate::archive) fn joined_bytes(&self) -> &[u8] {
        &self.joined
    }

    /// The joined file's name, for detection by extension.
    pub fn joined(&self) -> String {
        String::from_utf8_lossy(&self.joined).into_owned()
    }
}

/// The name of the file that the parts of `path` join into, or `path`.
pub(in crate::archive) fn joined_name(path: &Path) -> std::path::PathBuf {
    SplitName::parse(path).map_or_else(|| path.to_owned(), |name| name.joined().into())
}

/// An OS string from bytes that are an OS string's encoded bytes followed
/// by ASCII.
pub(in crate::archive) fn os_string_from_bytes(bytes: Vec<u8>) -> OsString {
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
        budget,
    );
    let file = super::open_for_reading(selected, true)?;
    if !file.metadata()?.is_file() {
        return Err(ArchiveError::Unsupported(
            "source is not a regular file".into(),
        ));
    }
    let key = FileKey::of(&file)?;
    let mut chain = vec![key];
    let resolve = |name: &SplitName, index: u64, chain: &[FileKey]| {
        parts.resolve(
            SidecarKind::Volume { index: index - 1 },
            SidecarReference::Derived(name.part(index)),
            chain,
            budget,
        )
    };
    // Part 1 says how many digits the split's numbers have, when the
    // selected part's number does not.
    let mut name = name.clone();
    if name.index > 1 {
        let mut missing = None;
        let mut found = None;
        for width in name.widths() {
            let candidate = name.with_width(width);
            match resolve(&candidate, 1, &chain) {
                Ok(part) => {
                    chain.push(part.key());
                    found = Some(candidate);
                    break;
                }
                Err(error @ ArchiveError::MissingSidecar { .. }) => {
                    missing.get_or_insert(error);
                }
                Err(error) => return Err(error),
            }
        }
        name = match (found, missing) {
            (Some(found), _) => found,
            (None, Some(missing)) => return Err(missing),
            (None, None) => unreachable!("a split has at least one width"),
        };
    }
    for index in 2..name.index {
        budget.check()?;
        let part = resolve(&name, index, &chain)?;
        chain.push(part.key());
    }
    parts.push_selected(selected, file)?;
    let mut index = name.index;
    loop {
        budget.check()?;
        index += 1;
        match resolve(&name, index, &chain) {
            Ok(part) => chain.push(part.key()),
            Err(missing @ ArchiveError::MissingSidecar { .. }) => {
                // The end, unless a later part shows a gap.
                if later_part(&parts, &name, index, budget)? {
                    return Err(missing);
                }
                check_lengths(&parts, &name)?;
                return JoinedSource::new(parts).map(|joined| joined.followed_by(missing));
            }
            Err(error) => return Err(error),
        }
    }
}

/// Whether a part of the split `name` after the missing part `missing` is
/// in the folders looked in, or was chosen.
fn later_part(
    parts: &Parts,
    name: &SplitName,
    missing: u64,
    budget: &TraversalBudget,
) -> Result<bool, ArchiveError> {
    Ok(parts.resolver().names(budget)?.iter().any(|found| {
        SplitName::parse(Path::new(found)).is_some_and(|other| {
            other.joined == name.joined && other.index > missing && name.part(other.index) == *found
        })
    }))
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
            let problem = format!(
                "part {} (“{}”) is {length} bytes, but part 1 is {size}; a split's parts are all one size but the last, which is no longer. A part is cut short, replaced or not of this split",
                position + 1,
                PathBuf::from(name.part(position as u64 + 1)).display()
            );
            // A file the user chose is the one in doubt: the choice is
            // refused so the user can choose again. Part 1 sets the size,
            // so a chosen part 1 is in doubt too.
            let refused = file
                .refused_choice(&format!("does not fit this split: {problem}"))
                .or_else(|| {
                    files[0].refused_choice(&format!("does not fit this split: {problem}"))
                });
            return Err(refused.unwrap_or(ArchiveError::InvalidArchive(problem)));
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
        for name in ["a.zip", "a.01", "a.000", ".001", "a.0x1", "a.r00"] {
            assert_eq!(SplitName::parse(Path::new(name)), None, "{name}");
        }
    }

    /// 7-Zip numbers parts `.001` to `.999`, then `.1000` on; other
    /// splitters start at `.0001`. A number without a leading zero may be
    /// either.
    #[test]
    fn part_numbers_widen_past_their_width() {
        let wide = SplitName::parse(Path::new("Backup.zip.1000")).unwrap();
        assert_eq!(wide.index, 1000);
        assert_eq!(wide.widths(), 3..=4);
        let seven = wide.with_width(3);
        assert_eq!(seven.part(1), "Backup.zip.001");
        assert_eq!(seven.part(999), "Backup.zip.999");
        assert_eq!(seven.part(1001), "Backup.zip.1001");
        assert_eq!(seven.part(123_456), "Backup.zip.123456");
        assert_eq!(wide.with_width(4).part(1), "Backup.zip.0001");
        let padded = SplitName::parse(Path::new("disk.00042")).unwrap();
        assert_eq!(padded.widths(), 5..=5);
        assert_eq!(padded.part(1), "disk.00001");
        assert_eq!(
            SplitName::parse(Path::new("a.002")).unwrap().widths(),
            3..=3
        );
    }
}
