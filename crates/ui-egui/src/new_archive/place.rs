//! The place of a new archive before anything is written: whether its folder
//! is there, and whether a name is taken.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, CancellationToken, CreateBatchPlan, CreateOptions, earlier_volumes,
};

use super::aside::check;
use crate::{SharedPostActionHost, native_path};

/// What a file name can have, on every system that ArcForge runs on.
const LONGEST_NAME: usize = 255;
/// What the longest name of a part has more than the name of the archive,
/// such as ".part00001".
const PART_NUMBER: usize = 12;

fn longest_name(parts: bool) -> usize {
    LONGEST_NAME - if parts { PART_NUMBER } else { 0 }
}

/// Why `name` cannot be the name of a new file, which can be in `parts`.
pub(super) fn check_name(name: &str, parts: bool) -> Result<(), &'static str> {
    let separators: &[char] = if cfg!(windows) {
        &['/', '\\', ':', '*', '?', '"', '<', '>', '|']
    } else {
        &['/']
    };
    // Linux counts bytes. The others count as UTF-16 does.
    let length = if cfg!(target_os = "linux") {
        name.len()
    } else {
        name.encode_utf16().count()
    };
    if name.is_empty() || name.starts_with('.') && name.matches('.').count() == 1 {
        Err("Give the archive a name.")
    } else if name.contains(separators) || name.contains(char::is_control) {
        Err(if cfg!(windows) {
            "The name must not have \\ / : * ? \" < > or |."
        } else {
            "The name must not have a slash."
        })
    } else if length > longest_name(parts) {
        Err("This name is too long. Choose a shorter one.")
    } else {
        Ok(())
    }
}

/// What the worker looks at.
pub(crate) struct PlaceCheck {
    pub(super) destination: PathBuf,
    /// Keep numbering from the draft if a proposed split ZIP name is
    /// taken while the Mac confirmation sheet is open.
    #[cfg(target_os = "macos")]
    pub(super) original_name: Option<String>,
    /// The suffix of one new file, without its dot. `None` for a folder that
    /// takes several.
    pub(super) suffix: Option<String>,
    /// The archives that go into the folder.
    pub(super) several: Option<Arc<CreateBatchPlan>>,
    pub(super) options: CreateOptions,
    /// Files in the way that the user wants in the Trash first.
    pub(super) trash: Option<(SharedPostActionHost, Vec<PathBuf>)>,
}

/// What it found there.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PlaceFindings {
    /// The file with the wanted name, or the parts of an earlier archive
    /// that would be read as parts of the new one. One for each archive of
    /// several whose name is taken.
    pub(super) taken: Vec<PathBuf>,
    /// The next free name when something is in the way. The first one of
    /// several.
    pub(super) free: Option<PathBuf>,
    /// The free names of several archives, by their places in the plan.
    pub(super) names: BTreeMap<usize, String>,
}

impl PlaceCheck {
    /// The files that keep the archive from being named `path`.
    fn in_the_way(&self, path: &Path) -> Result<Vec<PathBuf>, ArchiveError> {
        if self.options.volumes().is_some() {
            earlier_volumes(path, &self.options)
        } else if path.symlink_metadata().is_ok() {
            Ok(vec![path.to_path_buf()])
        } else {
            Ok(Vec::new())
        }
    }

    pub(crate) fn run(&self, cancel: &CancellationToken) -> Result<PlaceFindings, ArchiveError> {
        if let Some((host, paths)) = &self.trash {
            for path in paths {
                host.trash(path).map_err(|reason| {
                    ArchiveError::InvalidDestination(format!(
                        "{} could not be moved to the Trash: {reason}",
                        native_path::display(path)
                    ))
                })?;
            }
        }
        let folder = match self.suffix {
            Some(_) => self.destination.parent().unwrap_or(&self.destination),
            None => &self.destination,
        };
        if !folder.is_dir() {
            return Err(ArchiveError::InvalidDestination(format!(
                "the folder {} is not there",
                native_path::display(folder)
            )));
        }
        if let Some(batch) = &self.several {
            return self.look_at_all(folder, batch, cancel);
        }
        let Some(suffix) = &self.suffix else {
            return Ok(PlaceFindings::default());
        };
        let taken = self.in_the_way(&self.destination)?;
        if taken.is_empty() {
            return Ok(PlaceFindings::default());
        }
        let name = self
            .destination
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        #[cfg(target_os = "macos")]
        let name = self.original_name.clone().unwrap_or(name);
        let free = self.free_name(folder, &name, suffix, |_| true, cancel)?;
        Ok(PlaceFindings {
            taken,
            free: Some(folder.join(free)),
            names: BTreeMap::new(),
        })
    }

    /// All names, so that there is one question for all of them, before the
    /// first archive is written.
    fn look_at_all(
        &self,
        folder: &Path,
        batch: &CreateBatchPlan,
        cancel: &CancellationToken,
    ) -> Result<PlaceFindings, ArchiveError> {
        let names = batch
            .archives()
            .iter()
            .enumerate()
            .filter_map(|(at, archive)| Some((at, archive.filename.as_deref()?)));
        let mut used: HashSet<_> = names.clone().map(|(_, name)| name.to_lowercase()).collect();
        let mut found = PlaceFindings::default();
        for (at, name) in names {
            check(cancel)?;
            let path = folder.join(name);
            if self.in_the_way(&path)?.is_empty() {
                continue;
            }
            let new = |free: &str| !used.contains(&free.to_lowercase());
            let free = self.free_name(folder, name, batch.output().extension(), new, cancel)?;
            used.insert(free.to_lowercase());
            found.free.get_or_insert_with(|| folder.join(&free));
            found.names.insert(at, free);
            found.taken.push(path);
        }
        Ok(found)
    }

    fn free_name(
        &self,
        folder: &Path,
        name: &str,
        suffix: &str,
        allowed: impl Fn(&str) -> bool,
        cancel: &CancellationToken,
    ) -> Result<String, ArchiveError> {
        let parts = self.options.volumes().is_some();
        for number in 1..10_000 {
            check(cancel)?;
            let free = numbered(name, suffix, number, parts);
            if allowed(&free) && self.in_the_way(&folder.join(&free))?.is_empty() {
                return Ok(free);
            }
        }
        Err(ArchiveError::DestinationExists(
            folder.join(name).display().to_string(),
        ))
    }
}

/// `name` with a number before its suffix.
fn numbered(name: &str, suffix: &str, number: usize, parts: bool) -> String {
    let (stem, suffix) = split_suffix(name, suffix);
    fitted(stem, &format!(" ({number}){suffix}"), parts)
}

/// `stem` and `end`, with as much of the stem as a file name can have.
fn fitted(stem: &str, end: &str, parts: bool) -> String {
    let room = longest_name(parts).saturating_sub(end.len());
    let stem = &stem[..stem.floor_char_boundary(room)];
    format!("{}{end}", stem.trim_end())
}

/// A name that nobody typed, short enough for a file.
pub(super) fn shortened(name: &str, suffix: &str, parts: bool) -> String {
    let (stem, end) = split_suffix(name, suffix);
    if name.len() <= longest_name(parts) {
        name.to_owned()
    } else {
        fitted(stem, end, parts)
    }
}

/// `name` before and from the dot of `suffix`. The number of a free name
/// goes between them, before both parts of `.tar.gz`.
pub(super) fn split_suffix<'a>(name: &'a str, suffix: &str) -> (&'a str, &'a str) {
    let at = name.len().saturating_sub(suffix.len() + 1);
    let ends = at > 0
        && name.is_char_boundary(at)
        && name[at..].starts_with('.')
        && name[at + 1..].eq_ignore_ascii_case(suffix);
    if ends { name.split_at(at) } else { (name, "") }
}
