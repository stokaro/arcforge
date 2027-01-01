//! A disk input for a creation that has no UI review or undo history.
//! Only the scanner for a fresh archive produces these records. Preserve
//! the original native spelling (which may not be Unicode), identity,
//! change time and permissions until the writer rechecks the input.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::naming::Twins;
use super::sorted::{Row, Sorted};
use super::tape::page_size;
use super::{
    ArchiveError, CancellationToken, InputIdentity, InputStamp, LINK_MODE, LinkTarget, LinkWarning,
    OsString, PlannedInput, PlannedLink, StagedInput, TimeZone, ZipInputPermissions,
};

#[derive(Serialize, Deserialize)]
enum Source {
    Text(String),
    Native(OsString),
}

#[derive(Serialize, Deserialize)]
pub(in crate::archive) struct Record {
    pub name: String,
    raw_path: Option<Vec<u8>>,
    source: Source,
    directory: bool,
    link: Option<String>,
    permissions: ZipInputPermissions,
    len: u64,
    modified: Option<(bool, Duration)>,
    identity: InputIdentity,
    created: Option<super::super::stamp::Created>,
    change_time: Option<(i64, i64)>,
}

impl Record {
    pub(in crate::archive) fn from_disk(item: PlannedInput) -> Result<Self, ArchiveError> {
        let input = item
            .staged
            .ok_or_else(|| ArchiveError::Io("missing disk input".into()))?;
        debug_assert!(
            input.private_folder.is_none()
                && input.saved_child_parent.is_none()
                && input.recovery_save.is_none()
        );
        let stamp = input.stamp;
        let modified = stamp
            .modified
            .map(|at| match at.duration_since(SystemTime::UNIX_EPOCH) {
                Ok(after) => (false, after),
                Err(before) => (true, before.duration()),
            });
        let source = match input.source.into_os_string().into_string() {
            Ok(path) => Source::Text(path),
            Err(path) => Source::Native(path),
        };
        Ok(Self {
            name: item.path,
            raw_path: input.raw_path.map(|raw| raw.to_vec()),
            source,
            directory: input.directory,
            link: input.link,
            permissions: input.permissions,
            len: stamp.len,
            modified,
            identity: stamp.identity,
            created: stamp.created,
            change_time: stamp.change_time,
        })
    }

    pub(in crate::archive) fn heap(&self) -> usize {
        self.name.capacity()
            + self.raw_path.as_ref().map_or(0, Vec::capacity)
            + self.link.as_ref().map_or(0, String::capacity)
            + match &self.source {
                Source::Text(path) => path.capacity(),
                Source::Native(path) => path.capacity(),
            }
    }

    pub(in crate::archive) fn into_input(
        self,
        zone: &TimeZone,
    ) -> Result<(String, StagedInput), ArchiveError> {
        let modified = self
            .modified
            .map(|(before, duration)| {
                if before {
                    SystemTime::UNIX_EPOCH.checked_sub(duration)
                } else {
                    SystemTime::UNIX_EPOCH.checked_add(duration)
                }
                .ok_or_else(|| ArchiveError::Io("invalid disk input time".into()))
            })
            .transpose()?;
        let source = match self.source {
            Source::Text(path) => path.into(),
            Source::Native(path) => path.into(),
        };
        let mode = if self.link.is_some() {
            LINK_MODE
        } else {
            self.permissions.stored_mode(self.directory)
        };
        let size = if self.directory || self.link.is_some() {
            0
        } else {
            self.len
        };
        Ok((
            self.name,
            StagedInput {
                source,
                directory: self.directory,
                link: self.link,
                size,
                modified,
                mode,
                permissions: self.permissions,
                zone: zone.clone(),
                stamp: InputStamp {
                    len: self.len,
                    modified,
                    identity: self.identity,
                    folder: self.directory,
                    created: self.created,
                    change_time: self.change_time,
                    written: None,
                },
                private_folder: None,
                recovery_save: None,
                saved_child_parent: None,
                #[cfg(target_os = "macos")]
                pasted_sha256: None,
                live: None,
                raw_path: self.raw_path.map(Into::into),
                hard_link: None,
                converted_link: false,
            },
        ))
    }
}

/// An archived name sorts before all requests for that name. Each request
/// carries the link's input order so the final messages keep that order.
#[derive(Serialize, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct Lookup {
    target: String,
    from: Option<(usize, String, String)>,
}

impl Row for Lookup {
    fn heap(&self) -> usize {
        self.target.len()
            + self
                .from
                .as_ref()
                .map_or(0, |(_, name, link)| name.len() + link.len())
    }
}

impl Lookup {
    fn warn(self, messages: &mut Vec<(usize, String)>) {
        if let Some((index, path, target)) = self.from
            && let Some(message) = (PlannedLink {
                target,
                warning: Some(LinkWarning::NotInArchive),
            })
            .message(&path)
        {
            messages.push((index, message));
        }
    }
}

/// Most archives have few links. Hold only their requests, then cross off
/// targets while writing. For many links use a sorted join with the names
/// actually written, retaining only the messages returned to the caller.
#[derive(Default)]
pub(in crate::archive) struct LinkNotes {
    queries: Vec<Lookup>,
    missing: BTreeSet<String>,
    sorted: Option<Sorted<Lookup>>,
    bytes: usize,
    index: usize,
    messages: Vec<(usize, String)>,
    twins: Twins,
}

impl LinkNotes {
    pub(in crate::archive) fn consider(
        &mut self,
        item: &PlannedInput,
        can_spill: bool,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.twins.consider(item);
        let Some(link) = &item.link else {
            return Ok(());
        };
        let name = &item.path;
        let index = self.index;
        self.index += 1;
        if let Some(message) = link.message(name) {
            self.messages.push((index, message));
            return Ok(());
        }
        let parent = name.rsplit_once('/').map_or("", |(parent, _)| parent);
        let max = super::ExtractionLimits::default().max_path_bytes;
        let Some(target) = LinkTarget::check(&link.target, name.matches('/').count(), max)
            .ok()
            .map(|target| target.resolve(parent))
            .filter(|path| !path.is_empty())
        else {
            return Ok(());
        };
        let query = Lookup {
            target,
            from: Some((index, name.clone(), link.target.clone())),
        };
        if let Some(sorted) = &mut self.sorted {
            return sorted.push(query, cancel);
        }
        self.bytes = self
            .bytes
            .saturating_add(size_of::<Lookup>() + query.heap() + query.target.len());
        self.missing.insert(query.target.clone());
        self.queries.push(query);
        if can_spill && self.bytes >= page_size() {
            self.missing.clear();
            let mut sorted = Sorted::new();
            for row in std::mem::take(&mut self.queries) {
                sorted.push(row, cancel)?;
            }
            self.sorted = Some(sorted);
        }
        Ok(())
    }

    pub(in crate::archive) fn written(
        &mut self,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let name = name.trim_end_matches('/');
        if let Some(sorted) = &mut self.sorted {
            sorted.push(
                Lookup {
                    target: name.to_owned(),
                    from: None,
                },
                cancel,
            )?;
        } else {
            self.missing.remove(name);
        }
        Ok(())
    }

    /// Finish all scratch I/O before publishing the archive.
    pub(in crate::archive) fn finish(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if let Some(sorted) = self.sorted.take() {
            let mut present = None;
            for row in sorted.finish(cancel)?.rows()? {
                cancel.check()?;
                let row = row?;
                if row.from.is_none() {
                    present = Some(row.target);
                } else if present.as_ref() != Some(&row.target) {
                    row.warn(&mut self.messages);
                }
            }
        } else {
            for query in self.queries.drain(..) {
                if self.missing.contains(&query.target) {
                    query.warn(&mut self.messages);
                }
            }
        }
        self.messages.sort_unstable_by_key(|&(index, _)| index);
        Ok(())
    }

    pub(in crate::archive) fn warnings(self) -> Vec<String> {
        let messages = self.messages.into_iter().map(|(_, text)| text);
        messages.chain(self.twins.warning()).collect()
    }
}
