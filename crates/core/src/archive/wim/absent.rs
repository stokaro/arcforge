//! The shared WIM command interface for builds that omit WIM.

use std::path::Path;

use super::destination::DestinationParent;
use super::{
    ArchiveError, CancellationToken, CreateProgress, CreatedArchive, NewArchiveInputs, StreamLimits,
};

pub const WIM_PROVIDER: &str = "wim-rs";

// The create command names the options and the policy in every build, as 7z's.
mod options;
mod write_policy;

pub use options::{WimCompression, WimWriteOptions};
pub use write_policy::{WIM_CREATE_POLICY, WIM_REWRITE_POLICY, WIM_UPDATE_POLICY};

fn absent<T>() -> Result<T, ArchiveError> {
    Err(super::capabilities::not_in_this_build("WIM images"))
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

#[expect(
    clippy::too_many_arguments,
    reason = "the signature of the build with WIM"
)]
pub(in crate::archive) fn create_image(
    _inputs: &NewArchiveInputs,
    _destination: &Path,
    _options: &WimWriteOptions,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    absent()
}
