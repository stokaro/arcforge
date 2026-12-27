//! When a file counts as changed.
//!
//! Every operation on an open archive checks that the file still is the one
//! that was opened. A program may rewrite a file and put its old modification
//! time back, as `cp -p` and `rsync -t` do, so the length and that time are
//! not enough. The change time moves then too, but it also moves when only
//! the permissions, an extended attribute, a tag or a hard link change, which
//! macOS does on its own to a file the user opens (#1054).
//!
//! On macOS the volume counts the writes of data ([`WriteCount`]), and that
//! count decides. Where there is none, a file whose change time alone moved
//! is compared by its contents: a ZIP by its directory, any other archive by
//! its first and last bytes ([`Evidence`]).

use std::fs::{File, Metadata};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::ArchiveError;
use super::source::FileKey;

/// How many times data was written to one file, as its volume counts it.
/// Only counts of the same file can be compared.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) struct WriteCount {
    volume: u64,
    file: u64,
    count: std::num::NonZeroU32,
}

/// This system keeps no count, so there is never one.
#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) enum WriteCount {}

#[cfg(target_os = "macos")]
impl WriteCount {
    /// The count of the open `file`, or `None` where the volume keeps none.
    pub(in crate::archive) fn of(file: &File) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let count = arcforge_platform_fs::data_write_count(file).ok()??;
        let metadata = file.metadata().ok()?;
        Some(Self {
            volume: metadata.dev(),
            file: metadata.ino(),
            count,
        })
    }

    pub(in crate::archive) fn count(self) -> std::num::NonZeroU32 {
        self.count
    }

    /// Whether the data was left alone between two counts, or `None` when
    /// they do not tell: one is missing, or they are of two files.
    pub(in crate::archive) fn unwritten(before: Option<Self>, after: Option<Self>) -> Option<bool> {
        let (before, after) = (before?, after?);
        (before.volume == after.volume && before.file == after.file)
            .then_some(before.count == after.count)
    }
}

#[cfg(not(target_os = "macos"))]
impl WriteCount {
    pub(in crate::archive) fn of(_: &File) -> Option<Self> {
        None
    }

    pub(in crate::archive) fn unwritten(_: Option<Self>, _: Option<Self>) -> Option<bool> {
        None
    }
}

/// A file's length and times, and the count of its writes where the volume
/// keeps one. On Unix the change time is the inode's ctime; on Windows it is
/// ChangeTime, read from an open handle. No application can set it.
///
/// Two stamps are compared with [`Self::same_data`]. It says nothing about
/// which file they are of, so the caller checks the identity.
#[derive(Clone, Debug)]
pub(in crate::archive) struct SourceStamp {
    pub(in crate::archive) len: u64,
    pub(in crate::archive) modified: Option<SystemTime>,
    changed: Option<i128>,
    written: Option<WriteCount>,
}

impl SourceStamp {
    /// The stamp of bytes a preview host lent: their length alone. The
    /// lent source compares the host's own stamps on every check.
    pub(in crate::archive) fn lent(len: u64) -> Self {
        Self {
            len,
            modified: None,
            changed: None,
            written: None,
        }
    }

    /// The stamp of the open regular `file`.
    pub(in crate::archive) fn of(file: &File) -> Result<Self, ArchiveError> {
        // The count comes first: a write between the two moves the time.
        let written = WriteCount::of(file);
        let metadata = file.metadata()?;
        regular(&metadata)?;
        #[cfg(not(windows))]
        let changed = change_time(&metadata);
        #[cfg(windows)]
        let changed = Some(i128::from(arcforge_platform_fs::file_change_time(file)?));
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            changed,
            written,
        })
    }

    /// The stamp of the file at `path`, read from a handle opened for it.
    pub(in crate::archive) fn of_path(path: &Path) -> Result<Self, ArchiveError> {
        Self::of(&super::source::open_regular(path)?)
    }

    pub(in crate::archive) fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Whether the file has the same data in both stamps, as far as they
    /// tell: by the count of writes, or else by the length and both times.
    pub(in crate::archive) fn same_data(&self, other: &Self) -> bool {
        self.len == other.len
            && WriteCount::unwritten(self.written, other.written)
                .unwrap_or(self.modified == other.modified && self.changed == other.changed)
    }

    /// Whether only the change time tells the stamps apart, and no count of
    /// writes says why it moved: the permissions, an attribute or a link may
    /// have changed, or a writer put the old modification time back.
    pub(in crate::archive) fn may_differ_in_status_only(&self, other: &Self) -> bool {
        self.len == other.len
            && self.modified == other.modified
            && self.changed != other.changed
            && WriteCount::unwritten(self.written, other.written).is_none()
    }

    #[cfg(test)]
    pub(in crate::archive) fn has_write_count(&self) -> bool {
        self.written.is_some()
    }
}

/// Refuse anything but a regular file.
pub(in crate::archive) fn regular(metadata: &Metadata) -> Result<(), ArchiveError> {
    if metadata.is_file() {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(
        "source is not a regular file".into(),
    ))
}

#[cfg(unix)]
fn change_time(metadata: &Metadata) -> Option<i128> {
    use std::os::unix::fs::MetadataExt;
    Some(i128::from(metadata.ctime()) * 1_000_000_000 + i128::from(metadata.ctime_nsec()))
}

#[cfg(not(any(unix, windows)))]
fn change_time(_: &Metadata) -> Option<i128> {
    None
}

/// How much of each end of a file [`Evidence`] compares. An archive's list or
/// header is at one of them.
const END: u64 = 32 * 1024;

/// The digest of the first and last bytes of `file`, `None` when they cannot
/// be read.
fn ends(file: &File, len: u64) -> Option<[u8; 32]> {
    // A positional read moves the cursor on Windows, and the caller may go on
    // to read the file from where it is.
    #[cfg(windows)]
    let cursor = std::io::Seek::stream_position(&mut &*file).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; usize::try_from(END.min(len)).ok()?];
    for start in [0, len.saturating_sub(END)] {
        let mut read = 0;
        while read < buffer.len() {
            let at = start.checked_add(read as u64)?;
            match super::source::read_file_at(file, len, at, &mut buffer[read..]).ok()? {
                0 => return None,
                count => read += count,
            }
        }
        hasher.update(&buffer);
    }
    #[cfg(windows)]
    std::io::Seek::seek(&mut &*file, std::io::SeekFrom::Start(cursor)).ok()?;
    Some(hasher.finalize().into())
}

/// What tells later whether a file still has the data it had: its stamp, and
/// for a volume that does not count writes, a digest of the file's ends.
#[derive(Clone, Debug)]
pub(in crate::archive) struct Evidence {
    stamp: SourceStamp,
    ends: Option<[u8; 32]>,
}

impl Evidence {
    /// The evidence of the open `file`, which has the stamp `stamp`.
    pub(in crate::archive) fn of(file: &File, stamp: SourceStamp) -> Self {
        let ends = match stamp.written {
            Some(_) => None,
            None => ends(file, stamp.len),
        };
        Self { stamp, ends }
    }

    /// The evidence of the same file, open again with the stamp `stamp`: its
    /// ends are read again only if the stamp tells of a change.
    pub(in crate::archive) fn again(&self, file: &File, stamp: SourceStamp) -> Self {
        if self.stamp.same_data(&stamp) {
            Self {
                stamp,
                ends: self.ends,
            }
        } else {
            Self::of(file, stamp)
        }
    }

    pub(in crate::archive) fn stamp(&self) -> &SourceStamp {
        &self.stamp
    }

    /// Whether the open `file`, now with the stamp `current`, is the same one
    /// although it has another identity, which its volume may give it when it
    /// is opened again.
    pub(in crate::archive) fn recognizes(&self, file: &File, current: &SourceStamp) -> bool {
        !keeps_identity(file)
            && self.stamp.len == current.len
            && match (self.stamp.modified, current.modified) {
                (Some(known), Some(found)) => near(known, found),
                (known, found) => known == found,
            }
            && self.ends.is_some()
            && ends(file, current.len) == self.ends
    }

    /// Whether the open `file`, now with the stamp `current`, still has the
    /// data it had. The caller checks the file's identity.
    pub(in crate::archive) fn admits(&self, file: &File, current: &SourceStamp) -> bool {
        self.stamp.same_data(current)
            || (self.stamp.may_differ_in_status_only(current)
                && self.ends.is_some()
                && ends(file, current.len) == self.ends)
    }
}

/// Whether two times of one file can be the same: FAT keeps a time to two
/// seconds, and the system knows it better until it forgets the file.
fn near(one: SystemTime, other: SystemTime) -> bool {
    one.duration_since(other)
        .unwrap_or_else(|earlier| earlier.duration())
        <= std::time::Duration::from_secs(2)
}

/// What recognizes a file that is not held open and may have no lasting
/// identity: FAT and exFAT have none, and Linux gives a file there another
/// inode number once the first one was forgotten.
#[derive(Clone, Debug)]
pub(in crate::archive) struct Likeness {
    len: u64,
    modified: Option<SystemTime>,
    ends: [u8; 32],
}

impl Likeness {
    /// `None` when the open `file` cannot be read.
    pub(in crate::archive) fn of(file: &File) -> Option<Self> {
        let metadata = file.metadata().ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            ends: ends(file, metadata.len())?,
        })
    }

    /// Whether the open `file` is the one this was taken of: it has the same
    /// length, begins and ends with the same data, all of it in a file of up
    /// to 64 KiB, and was written at the same time. FAT keeps that time to
    /// two seconds.
    pub(in crate::archive) fn is(&self, file: &File) -> bool {
        Self::of(file).is_some_and(|found| {
            found.len == self.len
                && found.ends == self.ends
                && match (found.modified, self.modified) {
                    (Some(found), Some(known)) => near(found, known),
                    (found, known) => found == known,
                }
        })
    }
}

/// What finds a file again that was closed meanwhile: its identity, or on a
/// volume that does not keep one, what the file holds.
#[derive(Clone, Debug)]
pub(in crate::archive) struct FileMark {
    key: FileKey,
    likeness: Option<Likeness>,
}

impl FileMark {
    /// Take it from the handle that wrote the file, once it is complete.
    pub(in crate::archive) fn of(file: &File) -> Result<Self, ArchiveError> {
        let likeness = if keeps_identity(file) {
            None
        } else {
            Likeness::of(file)
        };
        Ok(Self {
            key: FileKey::of(file)?,
            likeness,
        })
    }

    /// Whether the open `file` is the one this was taken of.
    pub(in crate::archive) fn is(&self, file: &File) -> Result<bool, ArchiveError> {
        Ok(FileKey::of(file)? == self.key
            || self
                .likeness
                .as_ref()
                .is_some_and(|likeness| likeness.is(file)))
    }
}

/// Whether a file on the volume of `file` has the same identity each time it
/// is opened. Linux makes up the inode numbers of FAT and exFAT, and of some
/// files of FUSE and SMB, and forgets them when it needs the memory of files
/// that are closed. The next open gives the file another number.
pub(in crate::archive) fn keeps_identity(file: &File) -> bool {
    #[cfg(test)]
    if super::source::FORGOTTEN.get().is_some() {
        return false;
    }
    #[cfg(target_os = "linux")]
    return super::network_flush::keeps_inode_numbers(file);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = file;
        true
    }
}

/// The evidence a reader keeps of its file for as long as it reads it. A
/// stamp that differs only in the file's status becomes the kept one, so the
/// contents are compared once for each such change.
#[derive(Debug)]
pub(in crate::archive) struct KeptStamp(Mutex<Evidence>);

impl KeptStamp {
    pub(in crate::archive) fn new(evidence: Evidence) -> Self {
        Self(Mutex::new(evidence))
    }

    /// For a reader that compares the contents itself, as a ZIP session does
    /// with the directory.
    pub(in crate::archive) fn bare(stamp: SourceStamp) -> Self {
        Self::new(Evidence { stamp, ends: None })
    }

    /// A stamp of its own for another reader of the same file.
    pub(in crate::archive) fn duplicate(&self) -> Self {
        Self::new(self.lock().clone())
    }

    pub(in crate::archive) fn get(&self) -> SourceStamp {
        self.lock().stamp.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Evidence> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the open `file`, now with the stamp `current`, still has the
    /// data it had ([`Evidence::admits`]).
    pub(in crate::archive) fn admits(&self, file: &File, current: &SourceStamp) -> bool {
        let mut kept = self.lock();
        let admitted = kept.admits(file, current);
        if admitted {
            kept.stamp = current.clone();
        }
        admitted
    }

    /// [`Evidence::recognizes`].
    pub(in crate::archive) fn recognizes(&self, file: &File, current: &SourceStamp) -> bool {
        self.lock().recognizes(file, current)
    }

    pub(in crate::archive) fn refresh(&self, current: SourceStamp) {
        self.lock().stamp = current;
    }
}
