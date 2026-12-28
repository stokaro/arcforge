//! The shared CAB command interface for builds that omit CAB.

use std::path::Path;

use super::destination::DestinationParent;
use super::{
    ArchiveError, CancellationToken, CreateProgress, CreatedArchive, NewArchiveInputs, StreamLimits,
};

pub const CAB_PROVIDER: &str = "cab-rs";

// The create command names the policy in every build, as 7z's.
mod policy;

pub use policy::CAB_CREATE_POLICY;
pub(super) use policy::{EMPTY_FOLDER, name_problem};

fn absent<T>() -> Result<T, ArchiveError> {
    Err(super::capabilities::not_in_this_build("CAB archives"))
}

pub(in crate::archive) fn check_creation(
    _inputs: &NewArchiveInputs,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    absent()
}

pub(in crate::archive) fn new_destination(
    _destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    absent()
}

pub(in crate::archive) fn create_cabinet(
    _inputs: &NewArchiveInputs,
    _destination: &Path,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    absent()
}

#[allow(clippy::too_many_arguments)] // The same call as the full provider.
pub(in crate::archive) fn create_parts(
    _inputs: &NewArchiveInputs,
    _place: &super::creation::parts::PartsTarget,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<super::CreateReport, ArchiveError> {
    absent()
}
