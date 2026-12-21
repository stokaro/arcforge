//! A cache can share the document's listing, or discard editing metadata
//! when the mount owns the only listing. Keep entry ordinals, even for
//! unreadable items. Display names can be empty or repeated.

use std::sync::Arc;
use std::time::Instant;

use super::check;
use crate::archive::preview_spool::CopyOrigin;
use crate::archive::{ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId};

pub(super) enum Listing {
    Shared(Arc<ArchiveSnapshot>),
    Folder(Folder),
}

pub(super) struct Folder {
    snapshot: String,
    revision: String,
    provider: String,
    format: String,
    names: String,
    rows: Vec<Row>,
}

struct Row {
    end: usize,
    kind: Member,
}

#[derive(Clone, Copy)]
pub(super) enum Member {
    Link,
    Unavailable,
    UnknownSize,
    File(u64),
}

impl Member {
    fn of(entry: &ArchiveEntry) -> Self {
        if entry.link.is_some() {
            Self::Link
        } else if !entry.spool_file() {
            Self::Unavailable
        } else {
            entry.recorded_size().map_or(Self::UnknownSize, Self::File)
        }
    }
}

impl Listing {
    pub(super) fn matches_folder(&self, index: &crate::archive::folder_index::FolderIndex) -> bool {
        matches!(self, Self::Folder(folder)
            if folder.snapshot == index.snapshot_id() && folder.revision == index.revision())
    }

    pub(super) fn compact(
        snapshot: ArchiveSnapshot,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Self, ArchiveError> {
        let mut rows = Vec::new();
        let mut names = String::new();
        let too_large = |_| ArchiveError::LimitExceeded("folder cache listing".into());
        rows.try_reserve_exact(snapshot.entries.len())
            .map_err(too_large)?;
        for entry in snapshot.entries {
            check(cancel, deadline)?;
            if entry.id != rows.len() as u64 {
                return Err(ArchiveError::EntryNotFound(rows.len() as u64));
            }
            let kind = Member::of(&entry);
            if matches!(kind, Member::File(_)) {
                names
                    .try_reserve(entry.name.display.len())
                    .map_err(too_large)?;
                names.push_str(&entry.name.display);
            }
            rows.push(Row {
                end: names.len(),
                kind,
            });
        }
        Ok(Self::Folder(Folder {
            snapshot: snapshot.id,
            revision: snapshot.metadata_revision,
            provider: snapshot.capabilities.provider,
            format: snapshot.capabilities.format.id,
            rows,
            names,
        }))
    }

    pub(super) fn member(&self, id: EntryId) -> Result<Member, ArchiveError> {
        match self {
            Self::Shared(snapshot) => snapshot.entry(id).map(Member::of),
            Self::Folder(folder) => usize::try_from(id)
                .ok()
                .and_then(|n| folder.rows.get(n))
                .map(|row| row.kind),
        }
        .ok_or(ArchiveError::EntryNotFound(id))
    }

    pub(super) fn origin(&self, id: EntryId) -> Result<CopyOrigin<'_>, ArchiveError> {
        let missing = || ArchiveError::EntryNotFound(id);
        match self {
            Self::Shared(snapshot) => Ok(CopyOrigin::new(
                snapshot,
                snapshot.entry(id).ok_or_else(missing)?,
            )),
            Self::Folder(folder) => {
                let n = usize::try_from(id).map_err(|_| missing())?;
                let row = folder.rows.get(n).ok_or_else(missing)?;
                let start = if n == 0 { 0 } else { folder.rows[n - 1].end };
                Ok(CopyOrigin {
                    snapshot: &folder.snapshot,
                    revision: &folder.revision,
                    provider: &folder.provider,
                    format: &folder.format,
                    entry: id,
                    name: &folder.names[start..row.end],
                })
            }
        }
    }
}
