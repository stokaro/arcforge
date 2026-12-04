//! Create new archives from a confirmed disk-input plan.

mod batch;

pub use batch::*;

use std::ops::RangeInclusive;
use std::path::Path;

use serde::Serialize;

use super::rar::RarWriteOptions;
use super::sevenz::SevenZipWriteOptions;
use super::stream::{StreamFormat, StreamWriteOptions};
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

/// The container a creation writes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum CreateFormat {
    /// A ZIP with `compression` and `size_mode`.
    #[default]
    Zip,
    /// One file as a single-file compressed stream (#80).
    Stream(StreamWriteOptions),
    /// A RAR archive (#83).
    Rar(RarWriteOptions),
    /// A standalone 7z archive (#78).
    SevenZip(SevenZipWriteOptions),
}

impl CreateFormat {
    /// A stream in `format` at its default level, where this build writes it.
    pub fn stream(format: StreamFormat) -> Option<Self> {
        Some(Self::Stream(StreamWriteOptions {
            format,
            level: format.default_level()?,
        }))
    }

    /// The suffix a new file in this format gets, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Stream(options) => options.format.extension(),
            Self::Rar(_) => "rar",
            Self::SevenZip(_) => "7z",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CreateOptions {
    pub format: CreateFormat,
    /// ZIP entry compression; a stream ignores it.
    pub compression: CreateCompression,
    pub size_mode: ZipSizeMode,
    /// Publish the remaining inputs when the confirmed preview lists problems.
    pub skip_problems: bool,
}

impl Default for CreateOptions {
    fn default() -> Self {
        Self {
            format: CreateFormat::Zip,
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
    match &options.format {
        CreateFormat::Zip => super::provider::check_zip_creation(inputs, options, limits, cancel),
        CreateFormat::SevenZip(sevenz) => {
            super::sevenz::check_creation(inputs, sevenz, options.skip_problems, limits, cancel)
        }
        // The ZIP write limits do not apply to a single-file stream.
        CreateFormat::Stream(stream) => {
            super::stream::check_stream_creation(inputs, stream, options.skip_problems, cancel)
        }
        // Nor to a RAR archive: it has no time or size limit, reports
        // progress and stops when cancelled.
        CreateFormat::Rar(rar) => {
            super::rar::check_rar_creation(inputs, rar, options.skip_problems, cancel)
        }
    }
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
    match options.format {
        CreateFormat::Zip => super::provider::new_zip_destination(destination).map(|_| ()),
        CreateFormat::Stream(_) => super::stream::new_stream_destination(destination).map(|_| ()),
        CreateFormat::Rar(_) => super::rar::new_rar_destination(destination).map(|_| ()),
        CreateFormat::SevenZip(_) => super::sevenz::new_destination(destination).map(|_| ()),
    }
}

/// Create an archive or compressed stream at an unused destination, rechecking each
/// selected file against the input plan and verifying the output before
/// publication. Progress bytes are uncompressed and are counted separately
/// in each phase.
pub fn create_archive(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    match &options.format {
        CreateFormat::Zip => {
            super::provider::create_zip(inputs, destination, options, limits, cancel, progress)
        }
        CreateFormat::Stream(stream) => super::stream::create_stream(
            inputs,
            destination,
            stream,
            options.skip_problems,
            cancel,
            progress,
        ),
        CreateFormat::SevenZip(sevenz) => super::sevenz::create_archive(
            inputs,
            destination,
            sevenz,
            options.skip_problems,
            limits,
            cancel,
            progress,
        ),
        CreateFormat::Rar(rar) => super::rar::create_rar(
            inputs,
            destination,
            rar,
            options.skip_problems,
            cancel,
            progress,
        ),
    }
}
