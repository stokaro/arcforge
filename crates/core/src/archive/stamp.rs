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
//!
//! How a file is known again after it was closed is here too: see [`Facts`].

use std::collections::HashSet;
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
    /// The evidence of the open `file`, which has the stamp `stamp`. A count
    /// of writes is enough only while the identity says that it is the same
    /// file, see [`Self::recognizes`].
    pub(in crate::archive) fn of(file: &File, stamp: SourceStamp) -> Self {
        let lasts = || FileKey::of(file).is_ok_and(|key| !key.can_change());
        let ends = match stamp.written {
            Some(_) if lasts() => None,
            _ => ends(file, stamp.len),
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
        FileKey::of(file).is_ok_and(|key| match key.identities() {
            Identities::Last => false,
            Identities::MadeUp => true,
            Identities::Unsure => self.stamp.changed == current.changed,
        }) && self.stamp.len == current.len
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

/// Whether two times of one file can be the same.
fn near(one: SystemTime, other: SystemTime) -> bool {
    one.duration_since(other)
        .unwrap_or_else(|earlier| earlier.duration())
        <= std::time::Duration::from_secs(NEAR)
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

/// Whether the identity of a file on a volume stays when the file is closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
pub(in crate::archive) enum Identities {
    /// It does, so nothing else counts.
    Last,
    /// The system makes them up for FAT and exFAT, and forgets them. It
    /// makes up the change time as well: it is that of the last write again
    /// after the system forgot the file.
    MadeUp,
    /// They may be made up, and the volume keeps the change time.
    Unsure,
}

/// What `stat` says of a file or folder besides its identity, to know it
/// again after it was closed.
///
/// This is the rule for every file and folder that ArcForge closes and then
/// looks for again. It is the same one when the identity is the same. On most
/// volumes nothing else counts ([`identities`]). On the others a file can
/// have another one after it was closed: it is the same one when its length
/// and times are, too. A file with other contents but the same length and
/// times is not told from it by this. Where the contents were read before,
/// [`FileMark`] and [`Evidence`] compare them as well.
///
/// While a file is open, its identity stays. So the identities of two open
/// files can be compared, and of a name and an open file.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct Facts {
    volume: u64,
    len: u64,
    modified: Option<SystemTime>,
    created: Option<Created>,
    changed: Option<ChangeTime>,
    folder: bool,
}

/// The seconds and nanoseconds of a change time. No program can set it, so a
/// file that takes the place of another one has a time of its own, also when
/// `cp -p` gave it the other times.
type ChangeTime = (i64, i64);

impl Facts {
    pub(in crate::archive) fn new(
        volume: u64,
        folder: bool,
        len: u64,
        modified: Option<SystemTime>,
    ) -> Self {
        Self {
            volume,
            len,
            modified,
            created: None,
            changed: None,
            folder,
        }
    }

    pub(in crate::archive) fn with_times(
        self,
        created: Option<Created>,
        changed: Option<ChangeTime>,
    ) -> Self {
        Self {
            created,
            changed,
            ..self
        }
    }

    pub(in crate::archive) fn of(metadata: &cap_std::fs::Metadata) -> Self {
        #[cfg(unix)]
        let changed = {
            use cap_std::fs::MetadataExt as _;
            Some((metadata.ctime(), metadata.ctime_nsec()))
        };
        #[cfg(not(unix))]
        let changed = None;
        Self::new(
            volume(metadata),
            metadata.is_dir(),
            metadata.len(),
            metadata.modified().ok().map(|time| time.into_std()),
        )
        .with_times(Created::of(metadata), changed)
    }

    #[cfg(unix)]
    pub(in crate::archive) fn volume(&self) -> u64 {
        self.volume
    }

    /// Whether these can be of the same file or folder as `other`, although
    /// it has another identity now, and nobody touched it since. Where the
    /// volume keeps the change time, that has to be the same. Of a folder it
    /// changes with what is put into it, so it counts only where the volume
    /// does not say when the folder was made.
    pub(in crate::archive) fn may_be(&self, other: &Self) -> bool {
        self.may_be_touched(other)
            && (identities(self.volume) == Identities::MadeUp
                || self.changed == other.changed
                || self.folder && both(self.created, other.created).is_some())
    }

    /// The same for one that ArcForge itself renamed, linked or filled since,
    /// which moves its change time. What is put into a folder changes its
    /// length and time, so only the time it was made tells it from another
    /// one. Whoever opens a folder again does so through the open folder that
    /// holds it and without following a link.
    pub(in crate::archive) fn may_be_touched(&self, other: &Self) -> bool {
        self.may_be_changed(other)
            && (self.folder
                || self.len == other.len
                    && !both(self.modified, other.modified).is_some_and(|(a, b)| !near(a, b)))
    }

    /// The same for a file that may have other contents by now.
    pub(in crate::archive) fn may_be_changed(&self, other: &Self) -> bool {
        self.volume == other.volume
            && self.folder == other.folder
            && makes_up_identities(self.volume)
            && !both(self.created, other.created).is_some_and(|(a, b)| a != b)
    }
}

fn both<T>(one: Option<T>, other: Option<T>) -> Option<(T, T)> {
    Some((one?, other?))
}

/// When a file or folder was made, in hundredths of a second since 1970, as
/// FAT and exFAT keep it. Nothing changes this time later.
#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize, serde::Serialize,
)]
pub(in crate::archive) struct Created(i64);

impl Created {
    /// `None` where the volume does not say it.
    pub(in crate::archive) fn of(metadata: &cap_std::fs::Metadata) -> Option<Self> {
        let time = metadata.created().ok()?.into_std();
        let hundredths = match time.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_millis() / 10).ok()?,
            Err(before) => -i64::try_from(before.duration().as_millis().div_ceil(10)).ok()?,
        };
        Some(Self(hundredths))
    }
}

/// How many seconds two times of one file can be apart: FAT keeps the time
/// of the last change to two seconds, and the system knows it better until it
/// forgets the file.
const NEAR: u64 = 2;

/// The number of the volume that a file is on.
fn volume(metadata: &cap_std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    return cap_std::fs::MetadataExt::dev(metadata);
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0
    }
}

/// Whether a file or folder on this volume can have another identity after
/// it was closed.
pub(in crate::archive) fn makes_up_identities(volume: u64) -> bool {
    identities(volume) != Identities::Last
}

/// Whether the identities of the files on this volume last.
pub(in crate::archive) fn identities(volume: u64) -> Identities {
    #[cfg(test)]
    if let Some(forgotten) = FORGOTTEN.get() {
        return forgotten.identities;
    }
    #[cfg(target_os = "linux")]
    return super::network_flush::inode_numbers(volume);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = volume;
        Identities::Last
    }
}

/// What a test says of its volumes.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct Forgotten {
    identities: Identities,
    /// How often the system forgot the inode numbers of the closed files.
    times: u64,
}

#[cfg(test)]
thread_local! {
    /// For this thread. `None` for the volume as it is.
    pub(in crate::archive) static FORGOTTEN: std::cell::Cell<Option<Forgotten>> =
        const { std::cell::Cell::new(None) };
}

/// The volumes of a test make identities up, until this is dropped.
#[cfg(test)]
pub(in crate::archive) struct Forgetting(());

#[cfg(test)]
impl Forgetting {
    /// As on FAT.
    pub(in crate::archive) fn start() -> Self {
        Self::on(Identities::MadeUp)
    }

    pub(in crate::archive) fn on(identities: Identities) -> Self {
        FORGOTTEN.set(Some(Forgotten {
            identities,
            times: 1,
        }));
        Self(())
    }

    /// Forget the files that are closed now. No file may be open whose
    /// identity is compared later.
    pub(in crate::archive) fn forget() {
        FORGOTTEN.set(FORGOTTEN.get().map(|forgotten| Forgotten {
            times: forgotten.times + 1,
            ..forgotten
        }));
    }
}

#[cfg(test)]
impl Drop for Forgetting {
    fn drop(&mut self) {
        FORGOTTEN.set(None);
    }
}

/// The inode number of a file as it is compared: another one in a test after
/// the system forgot it.
#[cfg(unix)]
pub(in crate::archive) fn inode(number: u64) -> u64 {
    #[cfg(test)]
    let number = number.wrapping_add(FORGOTTEN.get().map_or(0, |forgotten| forgotten.times) << 40);
    number
}

/// What finds a file again that ArcForge wrote and closed: its identity, or
/// on a volume that makes them up, what it holds.
#[derive(Clone, Debug)]
pub(in crate::archive) struct FileMark {
    key: FileKey,
    likeness: Option<Likeness>,
}

impl FileMark {
    /// Take it from the handle that wrote the file, once it is complete.
    pub(in crate::archive) fn of(file: &File) -> Result<Self, ArchiveError> {
        let key = FileKey::of(file)?;
        let likeness = if key.can_change() {
            Likeness::of(file)
        } else {
            None
        };
        Ok(Self { key, likeness })
    }

    /// Whether the open `file` is the one this was taken of.
    pub(in crate::archive) fn is(&self, file: &File) -> Result<bool, ArchiveError> {
        Ok(FileKey::of(file)? == self.key || self.is_like(file))
    }

    /// Whether the open `file` holds what this was taken of, on a volume that
    /// may have given it another identity.
    pub(in crate::archive) fn is_like(&self, file: &File) -> bool {
        self.likeness
            .as_ref()
            .is_some_and(|likeness| likeness.is(file))
    }
}

/// Files that were closed, to find out whether a file is one of them.
#[derive(Debug, Default)]
pub(in crate::archive) struct KnownFiles {
    keys: HashSet<FileKey>,
    /// Those on volumes that make identities up.
    facts: Vec<Facts>,
}

impl KnownFiles {
    /// `facts` are `None` for a file whose identity lasts.
    pub(in crate::archive) fn insert(&mut self, key: FileKey, facts: Option<Facts>) {
        self.keys.insert(key);
        self.facts.extend(facts);
    }

    /// Add the open `file`.
    pub(in crate::archive) fn add(&mut self, file: &File) -> Result<(), ArchiveError> {
        let key = FileKey::of(file)?;
        let metadata = file.metadata()?;
        self.insert(key, key.facts(metadata.len(), metadata.modified().ok()));
        Ok(())
    }

    /// Whether this is one of them, or cannot be told from one.
    pub(in crate::archive) fn contains(&self, file: &File) -> Result<bool, ArchiveError> {
        if self.keys.is_empty() {
            return Ok(false);
        }
        if self.keys.contains(&FileKey::of(file)?) {
            return Ok(true);
        }
        if self.facts.is_empty() {
            return Ok(false);
        }
        let facts = Facts::of(&cap_std::fs::Metadata::from_just_metadata(file.metadata()?));
        // To take one too many for a known one is the safe way here.
        Ok(self.facts.iter().any(|known| known.may_be_touched(&facts)))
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

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "arcforge-stamp-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, bytes: &[u8], time: SystemTime) -> File {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            let file = File::options().read(true).write(true).open(path).unwrap();
            file.set_modified(time).unwrap();
            file
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What is known of a file finds it again after the system forgot it, and
    /// no other one. On a volume that keeps identities a new file with the
    /// same contents and times is another one.
    #[test]
    fn a_closed_file_is_known_by_what_it_is() {
        let folder = Folder::new();
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let file = folder.file("a", b"contents", time);
        for identities in [Identities::MadeUp, Identities::Unsure, Identities::Last] {
            let forgetting = identities != Identities::Last;
            let _volume = forgetting.then(|| Forgetting::on(identities));
            let mark = FileMark::of(&file).unwrap();
            let mut known = KnownFiles::default();
            known.add(&file).unwrap();
            Forgetting::forget();
            assert!(mark.is(&file).unwrap());
            assert!(known.contains(&file).unwrap());
            let twin = folder.file("twin", b"contents", time);
            assert_eq!(mark.is(&twin).unwrap(), forgetting);
            assert_eq!(known.contains(&twin).unwrap(), forgetting);
            // FAT keeps a time to two seconds.
            let rounded = folder.file("rounded", b"contents", time - Duration::from_secs(1));
            assert_eq!(mark.is(&rounded).unwrap(), forgetting);
            let other = folder.file("other", b"Contents", time);
            assert!(!mark.is(&other).unwrap());
            let longer = folder.file("longer", b"contents.", time);
            let later = folder.file("later", b"contents", time + Duration::from_secs(9));
            for file in [longer, later] {
                assert!(!mark.is(&file).unwrap());
                assert!(!known.contains(&file).unwrap());
            }
        }
    }

    /// A set that is open is compared by its ends. Where the volume keeps the
    /// change time, a new file that differs only between them is found, too.
    #[test]
    fn a_volume_with_change_times_tells_a_copy_from_the_file() {
        let folder = Folder::new();
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut bytes = vec![7; 100_000];
        let file = folder.file("a", &bytes, time);
        bytes[50_000] = 8;
        std::thread::sleep(Duration::from_millis(50));
        let other = folder.file("b", &bytes, time);
        for (identities, taken) in [
            (Identities::MadeUp, true),
            (Identities::Unsure, false),
            (Identities::Last, false),
        ] {
            let _volume = Forgetting::on(identities);
            let evidence = Evidence::of(&file, SourceStamp::of(&file).unwrap());
            Forgetting::forget();
            let known = |file: &File| evidence.recognizes(file, &SourceStamp::of(file).unwrap());
            assert_eq!(known(&file), identities != Identities::Last);
            assert_eq!(known(&other), taken, "{identities:?}");
        }
    }

    #[test]
    fn the_times_tell_items_apart() {
        let made = |folder, len, modified, created: Option<i64>, changed| {
            let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(modified);
            Facts::new(7, folder, len, Some(modified))
                .with_times(created.map(Created), Some((changed, 0)))
        };
        let file = made(false, 5, 100, Some(9_000), 100);
        for (other, same, touched, changed) in [
            (made(false, 5, 100, Some(9_000), 100), true, true, true),
            (made(false, 5, 102, Some(9_000), 100), true, true, true),
            (made(false, 5, 100, None, 100), true, true, true),
            // A copy with the times of the file, or a file that was renamed.
            (made(false, 5, 100, None, 101), false, true, true),
            (made(false, 6, 100, Some(9_000), 100), false, false, true),
            (made(false, 5, 103, Some(9_000), 100), false, false, true),
            (made(false, 5, 100, Some(9_001), 100), false, false, false),
            (made(true, 5, 100, Some(9_000), 100), false, false, false),
        ] {
            let _volume = Forgetting::on(Identities::Unsure);
            assert_eq!(file.may_be(&other), same, "{other:?}");
            assert_eq!(file.may_be_touched(&other), touched, "{other:?}");
            assert_eq!(file.may_be_changed(&other), changed, "{other:?}");
            // FAT has no change time that could tell.
            let _volume = Forgetting::on(Identities::MadeUp);
            assert_eq!(file.may_be(&other), touched, "{other:?}");
        }
        let _volume = Forgetting::on(Identities::Unsure);
        // Files that were put into a folder change its length and times.
        let folder = made(true, 0, 100, None, 100);
        let filled = made(true, 64, 900, None, 900);
        assert!(!folder.may_be(&filled) && folder.may_be_touched(&filled));
        let folder = made(true, 0, 100, Some(9_000), 100);
        assert!(folder.may_be(&made(true, 64, 900, Some(9_000), 900)));
        assert!(!folder.may_be_touched(&made(true, 0, 100, Some(9_001), 100)));
        let mut elsewhere = file;
        elsewhere.volume = 8;
        assert!(!file.may_be_touched(&elsewhere));
        // Where identities last, no other one is the same file.
        drop(_volume);
        let _volume = Forgetting::on(Identities::Last);
        assert!(!file.may_be_changed(&file));
    }
}
