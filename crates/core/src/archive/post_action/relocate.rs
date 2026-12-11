//! Move checked sources to the Trash or into a folder.
//!
//! On one volume each source is renamed. Across volumes it is copied, the
//! copy is compared with what ArcForge read, and only then is the source
//! removed. Nothing in the folder is ever replaced. Sources that belong
//! together, such as the volumes of a set, all move or all stay: no source
//! is removed before every one of them is in place.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::attributes;
use super::exclusive::{self, Refusal};
use super::files::{Item, ItemKind, Kept, Seen, Source, digest_of, full_path, look};
use super::host::{PostActionHost, Trashed};
use super::plan::shown;
use super::report::{KeptReason, SourceOutcome};
use super::work::{PostActionWork, Work};
use crate::archive::inputs::InputStamp;
use crate::archive::relocation::{sync_copy, sync_folder};

/// The folder a plan moves the sources into, as it was before the work.
#[derive(Clone, Debug)]
pub(super) struct Folder {
    path: PathBuf,
    stamp: InputStamp,
}

impl Folder {
    /// The folder must exist. A link to a folder stands for that folder.
    pub fn open(path: &Path) -> Result<Self, String> {
        let real = fs::canonicalize(path).map_err(|error| {
            format!(
                "the folder “{}” for the sources cannot be used: {error}",
                shown(path)
            )
        })?;
        match look(&real) {
            Ok(Seen::Folder(stamp)) => Ok(Self {
                path: full_path(path).unwrap_or_else(|_| path.to_owned()),
                stamp,
            }),
            Ok(_) => Err(format!("“{}” is not a folder", shown(path))),
            Err(error) => Err(format!("“{}” cannot be read: {error}", shown(path))),
        }
    }

    /// A volume that was disconnected leaves an ordinary folder at its
    /// mount point, so the folder is checked again before it is used.
    fn check(&self) -> Result<(), Kept> {
        let refused = |how: String| {
            Kept::new(
                KeptReason::Refused,
                format!("the folder “{}” {how}", shown(&self.path)),
            )
        };
        let real = fs::canonicalize(&self.path)
            .map_err(|error| refused(format!("cannot be used: {error}")))?;
        match look(&real) {
            Ok(Seen::Folder(stamp)) if stamp.same_file(self.stamp) => Ok(()),
            Ok(_) => Err(refused("is another folder now".into())),
            Err(error) => Err(refused(format!("cannot be used: {error}"))),
        }
    }
}

/// How a source got to its new place.
enum Placed {
    Renamed(PathBuf),
    /// The compared copy; its source is still there.
    Copied(PathBuf, Source),
}

/// Move `sources`, which belong together, into `folder`. The outcome of each
/// is at its place. `sources` were just compared with what ArcForge read.
pub(super) fn move_together(
    sources: &[Source],
    folder: &Folder,
    work: &mut Work<'_>,
) -> Vec<SourceOutcome> {
    move_by(sources, folder, work, exclusive::rename)
}

type Rename = fn(&Path, &Path, InputStamp) -> Result<(), Refusal>;

/// [`move_together`] with the rename as a parameter, so that a test can take
/// the way between volumes on one volume.
pub(super) fn move_by(
    sources: &[Source],
    folder: &Folder,
    work: &mut Work<'_>,
    rename: Rename,
) -> Vec<SourceOutcome> {
    let mut placed = Vec::new();
    match place_all(sources, folder, work, rename, &mut placed) {
        Ok(()) => sources
            .iter()
            .zip(placed)
            .map(|(source, placed)| finish(source, placed, work))
            .collect(),
        Err(kept) => undo(sources, placed, &kept),
    }
}

fn place_all(
    sources: &[Source],
    folder: &Folder,
    work: &mut Work<'_>,
    rename: Rename,
    placed: &mut Vec<Placed>,
) -> Result<(), Kept> {
    folder.check()?;
    let mut names = BTreeSet::new();
    let mut destinations = Vec::with_capacity(sources.len());
    for source in sources {
        let name = source.path.file_name().ok_or_else(|| {
            Kept::new(
                KeptReason::Refused,
                format!("“{}” has no name to move it under", shown(&source.path)),
            )
        })?;
        let destination = folder.path.join(name);
        if !names.insert(name) {
            return Err(refusal(Refusal::Taken, &source.path, &destination));
        }
        exclusive::require_free(&destination)
            .map_err(|error| refusal(error, &source.path, &destination))?;
        destinations.push(destination);
    }
    for (source, destination) in sources.iter().zip(destinations) {
        work.check()?;
        work.report(PostActionWork::Moving {
            path: source.path.clone(),
        });
        source.check_unchanged(work)?;
        match rename(&source.path, &destination, source.stamp()) {
            Ok(()) => placed.push(Placed::Renamed(destination)),
            Err(Refusal::OtherVolume) => {
                let copy = copy(source, &destination, work)?;
                placed.push(Placed::Copied(destination, copy));
            }
            Err(error) => return Err(refusal(error, &source.path, &destination)),
        }
    }
    Ok(())
}

fn refusal(error: Refusal, source: &Path, destination: &Path) -> Kept {
    match error {
        Refusal::Taken => Kept::new(
            KeptReason::Refused,
            format!("“{}” exists already", shown(destination)),
        ),
        Refusal::AnotherItem => Kept::changed(source, "is another item now"),
        Refusal::OtherVolume => Kept::new(
            KeptReason::Refused,
            format!("“{}” is on another volume", shown(destination)),
        ),
        Refusal::Failed(error) => Kept::new(
            KeptReason::Refused,
            format!("“{}” could not be moved: {error}", shown(source)),
        ),
    }
}

/// Put back what was placed before a source of the same set was refused.
fn undo(sources: &[Source], placed: Vec<Placed>, kept: &Kept) -> Vec<SourceOutcome> {
    let mut outcomes: Vec<_> = placed
        .into_iter()
        .zip(sources)
        .map(|(placed, source)| match placed {
            Placed::Renamed(destination) => {
                match exclusive::rename(&destination, &source.path, source.stamp()) {
                    Ok(()) => keep(kept),
                    // It stays where it went, and the report says so.
                    Err(_) => SourceOutcome::Moved {
                        destination,
                        copied: false,
                    },
                }
            }
            Placed::Copied(destination, copy) => {
                let left = remove_copy(&copy, &destination).err().map(|_| destination);
                SourceOutcome::Kept {
                    reason: kept.reason,
                    detail: kept.detail.clone(),
                    copy: left,
                }
            }
        })
        .collect();
    outcomes.resize_with(sources.len(), || keep(kept));
    outcomes
}

pub(super) fn keep(kept: &Kept) -> SourceOutcome {
    SourceOutcome::Kept {
        reason: kept.reason,
        detail: kept.detail.clone(),
        copy: None,
    }
}

/// Every source is in place now. A copied one is still at its old path too,
/// and goes from there.
fn finish(source: &Source, placed: Placed, work: &mut Work<'_>) -> SourceOutcome {
    let destination = match placed {
        Placed::Renamed(destination) => {
            return SourceOutcome::Moved {
                destination,
                copied: false,
            };
        }
        Placed::Copied(destination, _) => destination,
    };
    match remove_source(source, work) {
        Ok(()) => SourceOutcome::Moved {
            destination,
            copied: true,
        },
        Err(kept) => SourceOutcome::Kept {
            reason: kept.reason,
            detail: format!("{}. The copy is complete", kept.detail),
            copy: Some(destination),
        },
    }
}

/// Remove a source whose copy is complete.
///
/// It first gets a name of ArcForge's own beside the old one. Whatever takes
/// the old path from then on is not what is removed, and the check that the
/// source is still what was copied is of exactly the items that go.
pub(super) fn remove_source(source: &Source, work: &mut Work<'_>) -> Result<(), Kept> {
    source.check_unchanged(work)?;
    let aside = hidden_beside(&source.path, "removing");
    let moved = exclusive::rename(&source.path, &aside, source.stamp());
    let from = match moved {
        Ok(()) => aside,
        Err(Refusal::AnotherItem) => {
            return Err(Kept::changed(&source.path, "is another item now"));
        }
        Err(error) => {
            return Err(not_removed(&source.path, &error));
        }
    };
    // From here on it ends one way or the other, also after a cancel.
    let checked = work.uninterrupted(|work| source.check_at(&from, work));
    let removed = checked.and_then(|()| {
        remove_all(source, &from).map_err(|(some, error)| {
            let mut kept = not_removed(&source.path, &error);
            if some {
                kept.detail.push_str(". Some of what it holds is gone");
            }
            kept
        })
    });
    removed.map_err(
        |kept| match exclusive::rename(&from, &source.path, source.stamp()) {
            Ok(()) => kept,
            Err(_) => Kept::new(
                kept.reason,
                format!("{}; it is at “{}” now", kept.detail, shown(&from)),
            ),
        },
    )
}

fn not_removed(path: &Path, error: &Refusal) -> Kept {
    let why = match error {
        Refusal::Failed(error) => error.to_string(),
        Refusal::Taken => "its name is taken".into(),
        Refusal::OtherVolume => "its folder has several volumes".into(),
        Refusal::AnotherItem => "another item took its place".into(),
    };
    Kept::new(
        KeptReason::Refused,
        format!("“{}” could not be removed: {why}", shown(path)),
    )
}

/// Remove exactly the items of `source`, now at `root`. A folder goes last,
/// and only when it is empty, so an item that is not of the source is never
/// removed with it.
///
/// An error comes with whether something was removed before it.
fn remove_all(source: &Source, root: &Path) -> Result<(), (bool, Refusal)> {
    for (index, item) in source.items.iter().rev().enumerate() {
        exclusive::remove(&item.at(root), item.stamp).map_err(|error| (index > 0, error))?;
    }
    Ok(())
}

/// Remove a copy ArcForge made, also from folders that took the source's
/// read-only permissions.
fn remove_copy(copy: &Source, root: &Path) -> Result<(), Refusal> {
    #[cfg(unix)]
    for item in copy.items.iter().filter(|item| item.is_folder()) {
        use std::os::unix::fs::PermissionsExt;
        let path = item.at(root);
        if matches!(look(&path), Ok(Seen::Folder(stamp)) if stamp.same_file(item.stamp)) {
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o700));
        }
    }
    remove_all(copy, root).map_err(|(_, error)| error)
}

/// Refuse a source that could be copied but not removed, before anything is
/// copied: every folder that loses an item must allow it.
fn check_removable(source: &Source) -> Result<(), Kept> {
    #[cfg(unix)]
    {
        use rustix::fs::{Access, AtFlags, CWD, accessat};
        let parent = source.path.parent().map(Path::to_owned);
        let folders = source
            .items
            .iter()
            .filter(|item| item.is_folder())
            .map(|item| item.at(&source.path));
        for folder in parent.into_iter().chain(folders) {
            accessat(
                CWD,
                &folder,
                Access::WRITE_OK | Access::EXEC_OK,
                AtFlags::empty(),
            )
            .map_err(|error| {
                Kept::new(
                    KeptReason::Refused,
                    format!(
                        "nothing can be moved out of “{}”: {}",
                        shown(&folder),
                        io::Error::from(error)
                    ),
                )
            })?;
        }
    }
    let _ = source;
    Ok(())
}

/// A hidden name in the folder of `path` that no other run uses.
fn hidden_beside(path: &Path, purpose: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    path.with_file_name(format!(
        ".arcforge-{purpose}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Copy `source` to `destination` on another volume, under a hidden name
/// until the copy was flushed and compared. Returns the copy's items.
fn copy(source: &Source, destination: &Path, work: &mut Work<'_>) -> Result<Source, Kept> {
    check_removable(source)?;
    let partial = hidden_beside(destination, "copying");
    let mut copy = Source {
        path: destination.to_owned(),
        items: Vec::with_capacity(source.items.len()),
    };
    let done = copy_items(source, &partial, &mut copy.items, work).and_then(|()| {
        // The copy must be what was copied, and the source must still be
        // what ArcForge read, before anything gets its final name.
        source.check_unchanged(work)?;
        exclusive::rename(&partial, destination, copy.stamp())
            .map_err(|error| refusal(error, &source.path, destination))?;
        // A power loss after the source is gone must not leave the copy
        // under its hidden name only.
        sync_folder(destination).map_err(|error| {
            Kept::new(
                KeptReason::Refused,
                format!("the copy's folder could not be flushed to its volume: {error}"),
            )
        })
    });
    match done {
        Ok(()) => Ok(copy),
        Err(kept) => {
            for root in [&partial, destination] {
                if !copy.items.is_empty() {
                    let _ = remove_copy(&copy, root);
                }
            }
            Err(kept)
        }
    }
}

fn copy_items(
    source: &Source,
    partial: &Path,
    copied: &mut Vec<Item>,
    work: &mut Work<'_>,
) -> Result<(), Kept> {
    let failed = copy_failed;
    for item in &source.items {
        work.check()?;
        let from = item.at(&source.path);
        let to = item.at(partial);
        let kind = match item.kind {
            ItemKind::Folder => {
                create_private_folder(&to).map_err(|error| failed(&from, &error))?;
                ItemKind::Folder
            }
            ItemKind::File { digest } => {
                let expected = match digest {
                    Some(digest) => digest,
                    None => digest_of(&from, item.stamp, work)?,
                };
                copy_file(&from, &to, item.stamp.size(), work)?;
                ItemKind::File {
                    digest: Some(expected),
                }
            }
        };
        let seen = look(&to).map_err(|error| failed(&from, &error))?;
        let (Seen::File(stamp) | Seen::Folder(stamp)) = seen else {
            return Err(failed(&from, &"the copy is no file or folder"));
        };
        copied.push(Item {
            within: item.within.clone(),
            stamp,
            kind,
        });
    }
    // Folders last: writing into one changes its time, and a read-only one
    // takes no files. Then each item's final stamp, and the files' content.
    for (item, copy) in source.items.iter().zip(copied.iter_mut()).rev() {
        work.check()?;
        let from = item.at(&source.path);
        let to = item.at(partial);
        attributes::carry(&from, &to, item.is_folder()).map_err(|error| failed(&from, &error))?;
        if item.is_folder() {
            sync_folder(&to.join("item")).map_err(|error| failed(&from, &error))?;
        } else {
            sync_copy(&to).map_err(|error| failed(&from, &error))?;
        }
        let (Seen::File(stamp) | Seen::Folder(stamp)) =
            look(&to).map_err(|error| failed(&from, &error))?
        else {
            return Err(failed(&from, &"the copy is no file or folder"));
        };
        if !stamp.same_file(copy.stamp) {
            return Err(failed(&from, &"the copy was replaced"));
        }
        copy.stamp = stamp;
        if let ItemKind::File {
            digest: Some(expected),
        } = copy.kind
            && digest_of(&to, stamp, work)? != expected
        {
            return Err(failed(&from, &"the copy differs"));
        }
    }
    Ok(())
}

fn copying(work: &mut Work<'_>, path: &Path, bytes: u64, total: u64) {
    work.report(PostActionWork::Copying {
        path: path.to_owned(),
        bytes,
        total,
    });
}

/// Copy a file into one that does not exist yet, and remove it again when
/// the copy fails. macOS and Windows copy its permissions, attributes and
/// streams with it, in one call that a cancel cannot interrupt.
#[cfg(not(target_os = "linux"))]
fn copy_file(from: &Path, to: &Path, size: u64, work: &mut Work<'_>) -> Result<(), Kept> {
    let failed = |error: io::Error| copy_failed(from, &error);
    copying(work, from, 0, size);
    if !super::files::is_free(to).map_err(failed)? {
        return Err(failed(io::ErrorKind::AlreadyExists.into()));
    }
    let copied = fs::copy(from, to).map_err(failed).and_then(|_| {
        copying(work, from, size, size);
        work.check()
    });
    if copied.is_err() {
        let _ = fs::remove_file(to);
    }
    copied
}

/// Copy a file into one that does not exist yet, and remove it again when
/// the copy fails. Its permissions and attributes follow in
/// [`attributes::carry`].
#[cfg(target_os = "linux")]
fn copy_file(from: &Path, to: &Path, size: u64, work: &mut Work<'_>) -> Result<(), Kept> {
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    let failed = |error: io::Error| copy_failed(from, &error);
    let mut source = crate::archive::source::open_regular(from).map_err(failed)?;
    let mut copy = fs::File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)
        .map_err(failed)?;
    let mut transfer = || {
        let mut buffer = vec![0; 1024 * 1024];
        let mut done = 0;
        loop {
            work.check()?;
            copying(work, from, done, size);
            let count = match source.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(failed(error)),
            };
            copy.write_all(&buffer[..count]).map_err(failed)?;
            done += count as u64;
        }
    };
    let copied = transfer();
    if copied.is_err() {
        let _ = fs::remove_file(to);
    }
    copied
}

fn copy_failed(path: &Path, error: &dyn std::fmt::Display) -> Kept {
    Kept::new(
        KeptReason::Refused,
        format!("“{}” could not be copied: {error}", shown(path)),
    )
}

fn create_private_folder(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

/// A source whose complete copy is at `copy`, but which could not be removed
/// then: compare the two again and remove the source.
pub(super) fn finish_copy(source: &Source, copy: PathBuf, work: &mut Work<'_>) -> SourceOutcome {
    let compared = compare_copy(source, &copy, work);
    match compared.and_then(|()| remove_source(source, work)) {
        Ok(()) => SourceOutcome::Moved {
            destination: copy,
            copied: true,
        },
        Err(kept) => SourceOutcome::Kept {
            reason: kept.reason,
            detail: kept.detail,
            copy: Some(copy),
        },
    }
}

fn compare_copy(source: &Source, copy: &Path, work: &mut Work<'_>) -> Result<(), Kept> {
    source.check_unchanged(work)?;
    let differs = |path: &Path| {
        Kept::new(
            KeptReason::Refused,
            format!("“{}” is not the copy any more", shown(path)),
        )
    };
    for item in &source.items {
        work.check()?;
        let path = item.at(copy);
        match (item.kind, look(&path)) {
            (ItemKind::Folder, Ok(Seen::Folder(_))) => {}
            (ItemKind::File { digest }, Ok(Seen::File(stamp))) => {
                let expected = match digest {
                    Some(digest) => digest,
                    None => digest_of(&item.at(&source.path), item.stamp, work)?,
                };
                if digest_of(&path, stamp, work)? != expected {
                    return Err(differs(&path));
                }
            }
            _ => return Err(differs(&path)),
        }
    }
    Ok(())
}

/// Move `sources`, which belong together, to the Trash. When one of them is
/// refused, the ones before it are put back if the system said where they
/// are.
pub(super) fn trash_together(
    sources: &[Source],
    host: &dyn PostActionHost,
    work: &mut Work<'_>,
) -> Vec<SourceOutcome> {
    let mut trashed: Vec<Trashed> = Vec::new();
    let result = (|| -> Result<(), Kept> {
        if sources.len() > 1 {
            for source in sources {
                source.check_unchanged(work)?;
            }
        }
        for source in sources {
            work.check()?;
            work.report(PostActionWork::Moving {
                path: source.path.clone(),
            });
            source.check_unchanged(work)?;
            trashed.push(trash(source, host)?);
        }
        Ok(())
    })();
    let Err(kept) = result else {
        return trashed
            .into_iter()
            .map(|item| SourceOutcome::Trashed {
                location: item.location,
            })
            .collect();
    };
    let mut outcomes: Vec<_> = trashed
        .into_iter()
        .zip(sources)
        .map(|(item, source)| match &item.location {
            Some(location) if exclusive::rename(location, &source.path, source.stamp()).is_ok() => {
                keep(&kept)
            }
            _ => SourceOutcome::Trashed {
                location: item.location,
            },
        })
        .collect();
    outcomes.resize_with(sources.len(), || keep(&kept));
    outcomes
}

fn trash(source: &Source, host: &dyn PostActionHost) -> Result<Trashed, Kept> {
    let refused = |detail: String| Kept::new(KeptReason::Refused, detail);
    let still_there = || match look(&source.path) {
        Ok(Seen::File(stamp) | Seen::Folder(stamp)) => stamp.same_file(source.stamp()),
        _ => false,
    };
    let trashed = host.trash(&source.path).map_err(|error| {
        if still_there() {
            refused(error)
        } else {
            refused(format!(
                "{error}. “{}” is not at its place any more; look for it in {}",
                shown(&source.path),
                super::describe::TRASH
            ))
        }
    })?;
    if still_there() {
        return Err(refused(format!(
            "the system said “{}” is in {}, but it is still at its place",
            shown(&source.path),
            super::describe::TRASH
        )));
    }
    // Where the system says what it moved, make sure that it was the source
    // and no item that took its path in the last moment.
    if let Some(location) = &trashed.location
        && let Ok(Seen::File(stamp) | Seen::Folder(stamp)) = look(location)
        && !stamp.same_file(source.stamp())
    {
        let _ = exclusive::rename(location, &source.path, stamp);
        return Err(Kept::changed(&source.path, "was replaced by another item"));
    }
    Ok(trashed)
}
