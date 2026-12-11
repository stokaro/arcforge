//! What a build that leaves out 7z has of it: the choices of a new archive,
//! which the shared creation options name, and nothing that reads or writes
//! one.

use std::path::Path;

use super::destination::DestinationParent;
use super::{
    ArchiveError, CancellationToken, CreateProgress, CreatedArchive, NewArchiveInputs, StreamLimits,
};

mod options;

pub use options::{
    SEVENZ_CREATE_POLICY, SEVENZ_DEFAULT_LEVEL, SEVENZ_LEVELS, SevenZipWriteOptions,
};

fn absent<T>() -> Result<T, ArchiveError> {
    Err(super::capabilities::not_in_this_build("7z"))
}

pub(super) fn new_destination(_destination: &Path) -> Result<DestinationParent, ArchiveError> {
    absent()
}

pub(super) fn check_creation(
    _inputs: &NewArchiveInputs,
    _options: &SevenZipWriteOptions,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    absent()
}

pub(super) fn create_archive(
    _inputs: &NewArchiveInputs,
    _destination: &Path,
    _options: &SevenZipWriteOptions,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    absent()
}
