use std::fmt;
use std::path::{Path, PathBuf};

use arcforge_core::archive::sevenz::{SEVENZ_DEFAULT_LEVEL, SevenZipWriteOptions};
use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::{
    ArchivePassword, CreateCompression, CreateFormat, CreateOptions as CoreOptions, CreatePhase,
    CreateProgress, NewArchiveEncryption, create_archive_files, plan_filtered_archive_inputs,
};

use crate::error::{Error, Result};
use crate::job::{Job, Phase, Progress};

/// The format of a new archive.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Format {
    /// ZIP with Deflate, or Stored at level 0.
    #[default]
    Zip,
    /// 7z with LZMA2, or stored at level 0.
    SevenZip,
    /// A POSIX (PAX) TAR without compression.
    Tar,
    /// A PAX TAR in a gzip stream.
    TarGz,
    /// A PAX TAR in an XZ stream.
    TarXz,
}

impl Format {
    /// The suffix a file in this format usually has, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarXz => "tar.xz",
        }
    }
}

/// How to create an archive.
#[non_exhaustive]
#[derive(Clone, Default)]
pub struct CreateOptions {
    pub format: Format,
    /// The compression level, from 0 (store) to 9; the format's default
    /// when `None`.
    pub level: Option<u8>,
    /// Encrypt every file with AES-256 under this password. ZIP and 7z
    /// only.
    pub password: Option<String>,
}

impl CreateOptions {
    pub fn with_format(mut self, format: Format) -> Self {
        self.format = format;
        self
    }

    pub fn with_level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }

    pub fn with_password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }
}

impl fmt::Debug for CreateOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CreateOptions")
            .field("format", &self.format)
            .field("level", &self.level)
            .field("password", &self.password.as_ref().map(|_| "…"))
            .finish()
    }
}

/// The result of [`create`].
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateSummary {
    /// Where the archive was written, for display.
    pub destination: String,
    /// Regular files; symbolic links are counted in `links`.
    pub files: u64,
    /// Symbolic links stored as links. ZIP and TAR store them; 7z leaves
    /// them out.
    pub links: u64,
    pub folders: u64,
    pub bytes_written: u64,
    /// What the caller should know about a created archive: each
    /// symbolic link stored with a target that is absolute or leads out of
    /// the archive, which ArcForge's extraction does not create, then each
    /// item that is not in the archive, such as a link in a 7z or a pipe, or
    /// that is there in another way than on disk, and problems after the
    /// archive was published. The archive is in place.
    pub warnings: Vec<String>,
}

fn stream(format: StreamFormat, level: Option<u8>) -> Result<StreamWriteOptions> {
    let level = match level {
        Some(level) => u32::from(level),
        None => format
            .default_level()
            .ok_or_else(|| Error::invalid("this build does not write that stream"))?,
    };
    Ok(StreamWriteOptions { format, level })
}

fn core_format(options: &CreateOptions) -> Result<CoreOptions> {
    if options.level.is_some_and(|level| level > 9) {
        return Err(Error::invalid("the compression level is from 0 to 9"));
    }
    let mut core = CoreOptions::default();
    match options.format {
        Format::Zip => {
            core.compression = match options.level {
                Some(0) => CreateCompression::Stored,
                Some(level) => CreateCompression::Deflate { level },
                None => CreateCompression::Deflate { level: 6 },
            };
        }
        Format::SevenZip => {
            core.format = CreateFormat::SevenZip(SevenZipWriteOptions::level(
                options.level.unwrap_or(SEVENZ_DEFAULT_LEVEL),
            ));
        }
        Format::Tar | Format::TarGz | Format::TarXz => {
            let compression = match options.format {
                Format::TarGz => Some(stream(StreamFormat::Gzip, options.level)?),
                Format::TarXz => Some(stream(StreamFormat::Xz, options.level)?),
                _ => None,
            };
            core.format = CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression,
            });
        }
    }
    Ok(core)
}

/// Create an archive at `destination`, which must not exist, from the
/// files and folders in `inputs`, each at the top of the archive under its
/// own name. The archive is written beside the destination, read back and
/// checked, and only then put in place: a failed or canceled creation
/// leaves nothing at `destination`.
pub fn create(
    inputs: &[impl AsRef<Path>],
    destination: impl AsRef<Path>,
    options: &CreateOptions,
    job: &Job,
) -> Result<CreateSummary> {
    if inputs.is_empty() {
        return Err(Error::invalid("choose at least one file or folder"));
    }
    let core = core_format(options)?;
    let encryption = options
        .password
        .as_ref()
        .map(|text| {
            ArchivePassword::new(text.clone())
                .map(|password| NewArchiveEncryption {
                    password,
                    encrypt_names: false,
                })
                .ok_or_else(|| Error::invalid("the password is empty"))
        })
        .transpose()?;
    let sources: Vec<PathBuf> = inputs
        .iter()
        .map(|input| input.as_ref().to_owned())
        .collect();
    let limits = job.limits();
    let plan = plan_filtered_archive_inputs(&sources, None, &limits.inputs(), job.token())?;
    // Links ZIP and TAR store with a target out of the archive; a format
    // that leaves links out has none.
    let mut warnings = plan.for_format(&core.format).preview().warnings();
    let reporter = job.reporter();
    let created = create_archive_files(
        &plan,
        destination.as_ref(),
        &core,
        encryption.as_ref(),
        &limits.streaming(),
        job.token(),
        &mut |progress: CreateProgress| {
            let phase = match progress.phase {
                CreatePhase::Writing | CreatePhase::RecoveryVolumes | CreatePhase::Splitting => {
                    Phase::Writing
                }
                CreatePhase::Verifying | CreatePhase::Opening => Phase::Verifying,
                CreatePhase::Publishing => Phase::Publishing,
            };
            reporter.report(Progress::new(
                phase,
                (progress.entries_done, progress.entries_total),
                (progress.bytes_done, progress.bytes_total),
            ));
        },
    )?;
    let report = created.report;
    let missing = report.left_out.iter();
    warnings.extend(missing.map(|item| {
        let (path, reason) = (&item.path, &item.reason);
        format!("{path:?} is not in the archive: it {reason}")
    }));
    let changed = report.notes.iter();
    warnings.extend(changed.map(|item| format!("{:?} is changed: {}", item.path, item.note)));
    warnings.extend(report.post_commit_warnings);
    Ok(CreateSummary {
        destination: report.destination,
        files: report.files as u64,
        links: report.links as u64,
        folders: report.folders as u64,
        bytes_written: report.bytes_written,
        warnings,
    })
}
