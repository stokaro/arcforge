//! Create new archives from a confirmed disk-input plan.

mod batch;

pub use batch::*;

use std::ops::RangeInclusive;
use std::path::Path;

use serde::Serialize;

use super::{ArchiveError, ArchiveSnapshot, CancellationToken, NewArchiveInputs, StreamLimits};

/// The levels accepted by the configured ZIP Deflate backend.
pub const ZIP_DEFLATE_LEVELS: RangeInclusive<u8> = 1..=9;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CreateCompression {
    Stored,
    Deflate { level: u8 },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ZipSizeMode {
    /// Reject an archive that would require ZIP64.
    Classic,
    /// Allow ZIP64 when an entry or the archive does not fit classic fields.
    #[default]
    AllowZip64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CreateOptions {
    pub compression: CreateCompression,
    pub size_mode: ZipSizeMode,
    /// Publish the remaining inputs when the confirmed preview lists problems.
    pub skip_problems: bool,
}

impl Default for CreateOptions {
    fn default() -> Self {
        Self {
            compression: CreateCompression::Deflate { level: 6 },
            size_mode: ZipSizeMode::default(),
            skip_problems: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatePhase {
    Writing,
    Verifying,
    Publishing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct CreateProgress {
    pub phase: CreatePhase,
    pub entries_done: u64,
    pub entries_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CreateReport {
    /// Display path only. The returned snapshot has the native path.
    pub destination: String,
    pub format: String,
    pub files: usize,
    pub folders: usize,
    pub skipped: usize,
    pub bytes_written: u64,
    pub post_commit_warnings: Vec<String>,
}

#[derive(Debug)]
pub struct CreatedArchive {
    pub report: CreateReport,
    pub metadata_policy: super::MetadataPolicy,
    pub snapshot: ArchiveSnapshot,
}

/// Check a confirmed input plan and its options before choosing an output.
pub fn check_creation_options(
    inputs: &NewArchiveInputs,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::provider::check_zip_creation(inputs, options, limits, cancel)
}

/// Check the plan, options, budgets, and the currently selected filename.
/// The writer repeats these checks and revalidates each disk input.
pub fn check_creation(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    check_creation_options(inputs, options, limits, cancel)?;
    super::provider::new_zip_destination(destination)?;
    Ok(())
}

/// Create a ZIP at an unused destination, rechecking each selected file
/// against the input plan and verifying the archive before publication.
/// Progress bytes are uncompressed and are counted separately in each phase.
pub fn create_archive(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    super::provider::create_zip(inputs, destination, options, limits, cancel, progress)
}
