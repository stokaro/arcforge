//! What a build that leaves out RAR has of it: the choices of a new archive
//! and the reports of a repair, which the shared creation options and the
//! window name, and nothing that reads or writes one.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::destination::DestinationParent;
use super::{
    ArchiveError, ArchivePassword, CancellationToken, CreateProgress, CreatedFiles,
    NewArchiveEncryption, NewArchiveInputs, StreamLimits, WorkProgressSink,
};

mod options;
mod reports;

#[cfg(target_os = "macos")]
pub use reports::{ReviewedRebuild, VolumeReview};

#[cfg(target_os = "macos")]
pub fn review_rar_volume_set(
    _path: &Path,
    _cancel: &CancellationToken,
    _progress: &WorkProgressSink,
) -> Result<VolumeReview, ArchiveError> {
    absent()
}

#[cfg(target_os = "macos")]
pub fn rebuild_reviewed_set(
    _review: &VolumeReview,
    _folder: &Path,
    _cancel: &CancellationToken,
    _progress: &WorkProgressSink,
) -> Result<ReviewedRebuild, ArchiveError> {
    absent()
}

#[cfg(target_os = "macos")]
pub fn repair_open_rar(
    _snapshot: &super::ArchiveSnapshot,
    _destination: &Path,
    _cancel: &CancellationToken,
    _progress: &WorkProgressSink,
) -> Result<RepairReport, ArchiveError> {
    absent()
}

pub use options::{
    RAR_CREATE_POLICY, RAR_DEFAULT_LEVEL, RAR_LEVELS, RAR_RECOVERY_RECORDS, RAR_RECOVERY_VOLUMES,
    RAR_RECOVERY_VOLUMES_NEED_SET, RAR_SMALLEST_CHOICE, RAR_SMALLEST_LEVEL, RAR_VOLUME_SIZES,
    RAR4_ENCRYPTED_VOLUMES, RAR4_RECOVERY_RECORD_VOLUMES, RarRecoveryVolumes, RarVersion,
    RarWriteOptions, SOLID_RAR4_WARNING, volume_size_label,
};
pub use reports::{
    CheckedRecoveryVolume, CheckedVolume, RebuildReport, RepairReport, VolumeCondition,
    VolumeSetCheck,
};

fn absent<T>() -> Result<T, ArchiveError> {
    Err(super::capabilities::not_in_this_build("RAR"))
}

pub(super) fn new_rar_destination(
    _destination: &Path,
    _options: &RarWriteOptions,
) -> Result<DestinationParent, ArchiveError> {
    absent()
}

pub(super) fn volume_names_taken(
    _target: &DestinationParent,
    _options: &RarWriteOptions,
) -> Result<Vec<OsString>, ArchiveError> {
    absent()
}

pub fn volume_file_name(
    _destination: &Path,
    _version: RarVersion,
    _index: u64,
    _total: u64,
) -> Option<PathBuf> {
    None
}

pub fn check_rar_creation(
    _inputs: &NewArchiveInputs,
    _options: &RarWriteOptions,
    _encrypted: bool,
    _skip_problems: bool,
    _cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    absent()
}

#[expect(clippy::too_many_arguments, reason = "the signature of the RAR writer")]
pub fn create_rar(
    _inputs: &NewArchiveInputs,
    _destination: &Path,
    _options: &RarWriteOptions,
    _encryption: Option<&NewArchiveEncryption>,
    _skip_problems: bool,
    _limits: &StreamLimits,
    _cancel: &CancellationToken,
    _progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedFiles, ArchiveError> {
    absent()
}

pub fn check_rar_volume_set(
    _path: &Path,
    _cancel: &CancellationToken,
    _progress: &WorkProgressSink,
) -> Result<VolumeSetCheck, ArchiveError> {
    absent()
}

pub fn rebuild_rar_volume_set(
    _path: &Path,
    _folder: &Path,
    _cancel: &CancellationToken,
    _progress: &WorkProgressSink,
) -> Result<RebuildReport, ArchiveError> {
    absent()
}

pub fn repair_rar(
    _source: &Path,
    _destination: &Path,
    _password: Option<&ArchivePassword>,
    _cancel: &CancellationToken,
    _progress: &WorkProgressSink,
) -> Result<RepairReport, ArchiveError> {
    absent()
}

pub fn recovery_volumes_beside(_path: &Path) -> bool {
    false
}

pub fn first_volume_of(_name: &OsStr) -> Vec<OsString> {
    Vec::new()
}
