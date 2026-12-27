//! No program is searched for an old archive in builds that omit the formats.

use std::fs::File;

use super::registry::{ProgramArchive, ProgramSearch};
use super::source::{ReadSource, TraversalBudget};
use super::{ArchiveError, ArchiveLimits, CancellationToken};

pub(super) fn old_program(_name: &str, _prefix: &[u8]) -> Option<&'static str> {
    None
}

pub(super) fn dos_or_os2(
    _prefix: &[u8],
    _source: &dyn ReadSource,
) -> Result<Option<&'static str>, ArchiveError> {
    Ok(None)
}

pub(super) fn archive_start(
    _prefix: &[u8],
    _source: &dyn ReadSource,
    _budget: &TraversalBudget,
) -> Result<Option<u64>, ArchiveError> {
    Ok(None)
}

pub(super) fn can_follow(_prefix: &[u8]) -> bool {
    false
}

pub(super) fn locate(
    _file: &File,
    _limits: &ArchiveLimits,
    _cancel: &CancellationToken,
) -> Result<ProgramSearch, ArchiveError> {
    Ok(ProgramSearch {
        bytes_read: 0,
        archive: ProgramArchive::None,
    })
}
