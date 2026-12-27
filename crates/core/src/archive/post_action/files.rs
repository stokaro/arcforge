//! The sources as they were when ArcForge read them, and the check right
//! before an action that they still are those files. A path can name another
//! file by then, so nothing is moved because of its name alone.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::plan::shown;
use super::report::KeptReason;
use super::work::Work;
use crate::archive::inputs::InputStamp;
use crate::archive::source::open_regular;
use crate::archive::stamp::FileMark;
use crate::archive::{ArchiveError, ArchiveSnapshot};

const CHUNK: usize = 1024 * 1024;

pub(super) type Sha256Digest = [u8; 32];

/// Why a source stays where it is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Kept {
    pub reason: KeptReason,
    pub detail: String,
    /// A copy that did not get complete and could not be removed.
    pub unfinished_copy: Option<PathBuf>,
}

impl Kept {
    pub fn new(reason: KeptReason, detail: impl Into<String>) -> Self {
        Self {
            reason,
            detail: detail.into(),
            unfinished_copy: None,
        }
    }

    pub fn cancelled() -> Self {
        Self::new(KeptReason::Cancelled, "you stopped it")
    }

    pub fn changed(path: &Path, how: impl std::fmt::Display) -> Self {
        Self::new(KeptReason::Changed, format!("“{}” {how}", shown(path)))
    }
}

/// What is at a path, without following a link there.
#[derive(Clone, Copy, Debug)]
pub(super) enum Seen {
    File(InputStamp),
    Folder(InputStamp),
    /// A link, a device, a pipe or a socket.
    Other,
}

pub(super) fn look(path: &Path) -> io::Result<Seen> {
    let (metadata, stamp) = match InputStamp::read_path(path) {
        Ok(seen) => seen,
        // Windows gives no identity for a link or another reparse point.
        Err(error) if error.kind() == io::ErrorKind::Unsupported => return Ok(Seen::Other),
        Err(error) => return Err(error),
    };
    let kind = metadata.file_type();
    Ok(if kind.is_file() {
        Seen::File(stamp)
    } else if kind.is_dir() {
        Seen::Folder(stamp)
    } else {
        Seen::Other
    })
}

/// Whether nothing at all has this path, not even a link to nothing.
pub(super) fn is_free(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ItemKind {
    Folder,
    /// With the SHA-256 of its content, when ArcForge read all of it.
    File {
        digest: Option<Sha256Digest>,
    },
}

/// One file or folder of a source.
#[derive(Clone, Debug)]
pub(super) struct Item {
    /// Relative to the source itself, for which it is empty.
    pub within: PathBuf,
    pub stamp: InputStamp,
    pub kind: ItemKind,
}

impl Item {
    pub fn at(&self, root: &Path) -> PathBuf {
        if self.within.as_os_str().is_empty() {
            root.to_owned()
        } else {
            root.join(&self.within)
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.kind, ItemKind::Folder)
    }
}

/// A file, or a folder with everything in it, as ArcForge read it.
#[derive(Clone, Debug)]
pub(super) struct Source {
    pub path: PathBuf,
    /// A folder comes before what it holds; the source itself is first.
    pub items: Vec<Item>,
    /// For an archive, whose content has no digest: what finds it again when
    /// the system gave it another identity.
    pub mark: Option<FileMark>,
}

impl Source {
    /// An archive file, by its identity, size and time.
    pub fn archive_file(path: PathBuf) -> Result<Self, String> {
        match look(&path) {
            Ok(Seen::File(stamp)) => Ok(Self {
                items: vec![Item {
                    within: PathBuf::new(),
                    stamp,
                    kind: ItemKind::File { digest: None },
                }],
                // One that cannot be read now is kept if it is needed.
                mark: open_regular(&path)
                    .ok()
                    .and_then(|file| FileMark::of(&file).ok()),
                path,
            }),
            Ok(_) => Err(format!(
                "“{}” is a link or no regular file, so it cannot be moved. Choose the archive file itself",
                shown(&path)
            )),
            Err(error) => Err(format!("“{}” cannot be read: {error}", shown(&path))),
        }
    }

    /// The stamp of the source itself.
    pub fn stamp(&self) -> InputStamp {
        self.items[0].stamp
    }

    /// Check that the source is exactly what was read: the same files and
    /// folders, with the same identity, size and time, and nothing new.
    pub fn check_unchanged(&self, work: &mut Work<'_>) -> Result<(), Kept> {
        self.check_at(&self.path, work)
    }

    /// The same check for the source after ArcForge renamed it to `root`.
    /// What it finds has the old path, where the source goes back to.
    pub fn check_at(&self, root: &Path, work: &mut Work<'_>) -> Result<(), Kept> {
        let mut expected: BTreeMap<&Path, &Item> = self
            .items
            .iter()
            .map(|item| (item.within.as_path(), item))
            .collect();
        let mut waiting = vec![PathBuf::new()];
        while let Some(within) = waiting.pop() {
            work.check()?;
            let at = |root: &Path| match within.as_os_str().is_empty() {
                true => root.to_owned(),
                false => root.join(&within),
            };
            let path = at(root);
            let Some(item) = expected.remove(within.as_path()) else {
                return Err(Kept::changed(
                    &at(&self.path),
                    "was not there when the archive was made",
                ));
            };
            self.check_item(item, &path, work)?;
            if item.is_folder() {
                for name in children(&path).map_err(|error| unreadable(&path, &error))? {
                    waiting.push(within.join(name));
                }
            }
        }
        match expected.keys().next() {
            Some(missing) => Err(Kept::changed(
                &self.path.join(missing),
                "is not there any more",
            )),
            None => Ok(()),
        }
    }

    fn check_item(&self, item: &Item, path: &Path, work: &mut Work<'_>) -> Result<(), Kept> {
        let changed = |how: &str| Err(Kept::changed(&item.at(&self.path), how));
        let stamp = match look(path) {
            Ok(Seen::File(stamp)) if !item.is_folder() => stamp,
            Ok(Seen::Folder(stamp)) if item.is_folder() => stamp,
            Ok(_) => return changed("is another item now"),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return changed("is not there any more");
            }
            Err(error) => return Err(unreadable(path, &error)),
        };
        if !item.stamp.same_touched_file(stamp) {
            return changed("is another item now");
        }
        let ItemKind::File { digest } = item.kind else {
            return Ok(());
        };
        if item.stamp != stamp {
            return changed("has changed");
        }
        if digest.is_none() && !stamp.has_identity_of(item.stamp) {
            let same = |mark: &FileMark| open_regular(path).is_ok_and(|file| mark.is_like(&file));
            if !self.mark.as_ref().is_some_and(same) {
                return changed("has changed");
            }
        }
        // A rename, a new hard link or new permissions also change this
        // time. So does a write that puts the old size and modification
        // time back, and only the content tells them apart. It also decides
        // when the system gave the file another identity.
        let renamed = item.within.as_os_str().is_empty() && path != self.path;
        if let Some(digest) = digest
            && (!stamp.has_identity_of(item.stamp)
                || !renamed && item.stamp.change_time != stamp.change_time)
            && digest_of(path, stamp, work)? != digest
        {
            return changed("has changed");
        }
        Ok(())
    }
}

fn unreadable(path: &Path, error: &io::Error) -> Kept {
    Kept::changed(path, format_args!("cannot be read now: {error}"))
}

/// The names in a folder, sorted, so a report names the same item each time.
pub(super) fn children(folder: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    let mut names = fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

/// The SHA-256 of the file at `path`, which must be the one `stamp` is of,
/// before and after it is read.
pub(super) fn digest_of(
    path: &Path,
    stamp: InputStamp,
    work: &mut Work<'_>,
) -> Result<Sha256Digest, Kept> {
    let read = |error: io::Error| unreadable(path, &error);
    let mut file = open_regular(path).map_err(read)?;
    let same = |file: &fs::File| -> io::Result<bool> {
        let metadata = cap_std::fs::Metadata::from_just_metadata(file.metadata()?);
        Ok(InputStamp::from_file(file, &metadata)? == stamp)
    };
    if !same(&file).map_err(read)? {
        return Err(Kept::changed(path, "has changed"));
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    let mut done = 0;
    loop {
        work.check()?;
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                hasher.update(&buffer[..count]);
                done += count as u64;
                work.comparing(path, done, stamp.size());
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(read(error)),
        }
    }
    if !same(&file).map_err(read)? {
        return Err(Kept::changed(path, "has changed"));
    }
    Ok(hasher.finalize().into())
}

/// `path` as a full path, the same way for the selected sources and for the
/// items of an input plan, so that one can be found in the other.
pub(super) fn full_path(path: &Path) -> io::Result<PathBuf> {
    std::path::absolute(crate::archive::inputs::input_source_path(path))
}

impl ArchiveSnapshot {
    /// Every file this archive was opened from, in the order of its set:
    /// the volumes of a split archive, or the one file. Empty for an
    /// archive inside another, and for one read from a stream, which have
    /// no file of their own.
    pub fn source_files(&self) -> Vec<PathBuf> {
        if self.is_lent()
            || self
                .location
                .as_ref()
                .is_some_and(crate::archive::source::SourceLocation::is_nested)
        {
            return Vec::new();
        }
        let mut files = self.session.volume_files();
        if files.is_empty()
            && let Some(origin) = &self.origin
        {
            files = origin.source.set_files();
        }
        if files.is_empty() {
            files.push(self.path().to_owned());
        }
        files
            .into_iter()
            .map(|file| full_path(&file).unwrap_or(file))
            .collect()
    }
}

/// A sentence for an error that kept a source.
pub(super) fn kept_by(error: ArchiveError, reason: KeptReason, path: &Path) -> Kept {
    match error {
        ArchiveError::Cancelled => Kept::cancelled(),
        ArchiveError::InputUnavailable { reason, .. } => Kept::changed(path, reason),
        error => Kept::new(reason, format!("“{}”: {error}", shown(path))),
    }
}
