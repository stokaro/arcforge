//! What a build that leaves out 7z has of it: the choices of a new archive,
//! which the shared creation options name, and nothing that reads or writes
//! one.

use std::path::Path;

use super::creation::CreationGuard;
use super::destination::DestinationParent;
use super::{
    ArchiveError, CancellationToken, CreateProgress, CreatedArchive, NewArchiveEncryption,
    NewArchiveInputs, StreamLimits,
};

mod options;

pub use options::{
    SEVENZ_CREATE_POLICY, SEVENZ_DEFAULT_LEVEL, SEVENZ_DICTIONARIES, SEVENZ_LEVELS, SEVENZ_THREADS,
    SOLID_BLOCK_BYTES, SevenZipWriteOptions,
};

fn absent<T>() -> Result<T, ArchiveError> {
    Err(super::capabilities::not_in_this_build("7z"))
}

pub(super) fn new_destination(_destination: &Path) -> Result<DestinationParent, ArchiveError> {
    absent()
}

pub(super) fn check_self_extracting_destination(_destination: &Path) -> Result<(), ArchiveError> {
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

#[allow(clippy::too_many_arguments)] // The same call as the full provider.
pub(super) fn create_archive(
    _inputs: &NewArchiveInputs,
    _destination: &Path,
    _options: &SevenZipWriteOptions,
    _encryption: Option<&NewArchiveEncryption>,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    absent()
}

#[allow(clippy::too_many_arguments)] // The same call as the full provider.
pub(super) fn create_guarded(
    _inputs: &NewArchiveInputs,
    _target: &DestinationParent,
    _options: &SevenZipWriteOptions,
    _encryption: Option<&NewArchiveEncryption>,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
    _guard: &mut CreationGuard<'_>,
) -> Result<CreatedArchive, ArchiveError> {
    absent()
}

#[allow(clippy::too_many_arguments)] // The same call as the full provider.
pub(super) fn create_parts(
    _inputs: &NewArchiveInputs,
    _place: &super::creation::parts::PartsTarget,
    _options: &SevenZipWriteOptions,
    _encryption: Option<&NewArchiveEncryption>,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<super::CreateReport, ArchiveError> {
    absent()
}
