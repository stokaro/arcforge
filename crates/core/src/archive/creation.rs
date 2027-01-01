//! Create new archives from a confirmed disk-input plan.

mod batch;
mod controls;
mod cut;
mod left_out;
mod opening;
pub(in crate::archive) mod parts;
pub(in crate::archive) mod volumes;

pub use batch::*;
pub use controls::{CompressionPlan, WriterControl};
pub(super) use left_out::time_note;
pub use left_out::{ItemNote, LeftOut, NoteKind};
pub use opening::{NotOpened, create_and_open_archive};
pub use volumes::{
    MAX_SPLIT_ZIP_VOLUME_SIZE, MIN_VOLUME_SIZE, VOLUME_SIZES, VolumeEstimate, VolumeKind,
    VolumeOptions, earlier_volumes, volume_size_label,
};

use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::path::Path;

use serde::Serialize;

use super::extraction::portable_collision_key;
use super::rar::RarWriteOptions;
use super::sevenz::SevenZipWriteOptions;
use super::stream::{StreamFormat, StreamWriteOptions};
use super::tar::TarWriteOptions;
use super::wim::WimWriteOptions;
use super::{
    ArchiveError, ArchivePassword, ArchiveSnapshot, CancellationToken, DownloadMark,
    FormatCapabilities, NewArchiveInputs, PlannedInput, StreamLimits,
};

type PublicationCheck<'a> = dyn FnMut(u64) -> Result<(), ArchiveError> + 'a;

/// Additional checks when a new archive is written from a verified archive
/// source. Writers call the check with their measured verification reads
/// after validating the stage and before giving it the destination's name.
#[derive(Default)]
pub(super) struct CreationGuard<'a> {
    pub mark: Option<&'a DownloadMark>,
    pub check: Option<&'a mut PublicationCheck<'a>>,
}

impl CreationGuard<'_> {
    pub(super) fn set_mark(
        &self,
        stage: &super::provider::StagingZip<'_>,
        file: &cap_std::fs::File,
    ) -> Result<(), ArchiveError> {
        if let Some(mark) = self.mark {
            stage.mark_export_file(file, mark)?;
        }
        Ok(())
    }

    pub(super) fn check(&mut self, verification_reads: u64) -> Result<(), ArchiveError> {
        match &mut self.check {
            Some(check) => check(verification_reads),
            None => Ok(()),
        }
    }
}

/// The levels accepted by the configured ZIP Deflate backend.
pub const ZIP_DEFLATE_LEVELS: RangeInclusive<u8> = 1..=9;
/// The levels of bzip2 in a ZIP: blocks of 100 kB each.
pub const ZIP_BZIP2_LEVELS: RangeInclusive<u8> = 1..=9;
/// The levels of LZMA in a ZIP, which are its presets.
pub const ZIP_LZMA_LEVELS: RangeInclusive<u8> = 1..=9;
/// Zstandard in a ZIP uses the streaming encoder's Fast, Better and Best.
pub const ZIP_ZSTD_LEVELS: RangeInclusive<u8> = 1..=3;

/// How the files of a new ZIP are compressed. Every program reads Deflate.
/// bzip2 and LZMA are smaller, and few programs besides 7-Zip, Info-ZIP
/// (bzip2 only) and Python read them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CreateCompression {
    Stored,
    Deflate { level: u8 },
    Bzip2 { level: u8 },
    Lzma { level: u8 },
    Zstd { level: u8 },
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

/// The names a format can store, of those a disk here can hold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StoredNames {
    #[default]
    Any,
    /// The format reads a backslash as the separator.
    WithoutBackslash,
    /// Only names that Windows allows.
    Windows,
    /// The names that a JSON list of files can hold and the programs that
    /// read it find again.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    Listed,
}

impl StoredNames {
    /// The names that can be added to an archive in the format `id`.
    pub(super) fn of_archive(id: &str) -> Self {
        match id {
            "rar" | "cab" => Self::WithoutBackslash,
            "wim" => Self::Windows,
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            "asar" => Self::Listed,
            _ => Self::Any,
        }
    }

    /// Why `path` cannot be stored.
    pub(super) fn problem(self, path: &str) -> Option<String> {
        match self {
            Self::Any => None,
            Self::WithoutBackslash => path
                .contains('\\')
                .then(|| "the format reads a backslash as a folder separator".into()),
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            Self::Listed => super::asar::name_problem(path),
            Self::Windows => {
                let path = path.strip_suffix('/').unwrap_or(path);
                let limits = super::ExtractionLimits::default();
                match super::extraction::validate_portable_path(0, path, &limits) {
                    Ok(()) => None,
                    Err(ArchiveError::UnsafeEntryPath { reason, .. }) => Some(format!(
                        "the format holds only names that Windows allows ({reason})"
                    )),
                    Err(other) => Some(other.to_string()),
                }
            }
        }
    }
}

/// What a format can hold of the items on a disk, apart from their names.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ItemLimits {
    #[default]
    None,
    /// USTAR has fields of a fixed length for paths, link targets and sizes.
    Ustar,
    /// A cabinet has no records of folders, and paths of 255 bytes.
    Cabinet,
    /// The program of a self-extracting archive unpacks on Windows and
    /// refuses names that differ only in case.
    SelfExtracting,
}

impl ItemLimits {
    /// The items that a new archive cannot hold, by their places in `items`,
    /// and why.
    pub(super) fn problems(self, items: &[PlannedInput]) -> Vec<(usize, String)> {
        let written = || (items.iter().enumerate()).filter(|(_, item)| item.staged().is_some());
        match self {
            Self::None => Vec::new(),
            Self::Ustar => written()
                .filter_map(|(at, item)| Some((at, super::tar::ustar_problem(item)?)))
                .collect(),
            Self::Cabinet => {
                let mut problems: Vec<_> = written()
                    .filter(|(_, item)| !item.directory)
                    .filter_map(|(at, item)| Some((at, super::cab::name_problem(&item.path)?)))
                    .collect();
                let long: BTreeSet<_> = problems.iter().map(|&(at, _)| at).collect();
                // The folders that a path of a file implies.
                let mut implied = BTreeSet::new();
                for (_, item) in
                    written().filter(|(at, item)| !item.directory && !long.contains(at))
                {
                    let mut rest = item.path.as_str();
                    while let Some(end) = rest.rfind('/') {
                        rest = &rest[..end];
                        if !implied.insert(rest) {
                            break;
                        }
                    }
                }
                problems.extend(
                    written()
                        .filter(|(_, item)| {
                            item.directory && !implied.contains(item.path.trim_end_matches('/'))
                        })
                        .map(|(at, _)| (at, super::cab::EMPTY_FOLDER.to_owned())),
                );
                problems
            }
            Self::SelfExtracting => {
                let mut taken = BTreeSet::new();
                let mut left_out: Option<&str> = None;
                written()
                    .filter(|(_, item)| {
                        let above = left_out.is_some_and(|folder| item.path.starts_with(folder));
                        let path = item.path.trim_end_matches('/');
                        if !above && taken.insert(portable_collision_key(path)) {
                            return false;
                        }
                        if !above && item.directory {
                            left_out = Some(&item.path);
                        }
                        true
                    })
                    .map(|(at, _)| (at, ONE_PER_CASE.to_owned()))
                    .collect()
            }
        }
    }
}

const ONE_PER_CASE: &str = "it, or a folder above it, differs from another name only in upper and lower case, and the program that unpacks the archive on Windows refuses that";

/// What a format can hold of a plan. Formats with the same rules share a plan.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StoredItems {
    /// Whether it stores symbolic links as links.
    pub links: bool,
    pub names: StoredNames,
    pub limits: ItemLimits,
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
    /// One standalone cabinet with stored files (#86).
    Cab,
    /// A Windows image file with one image (#87).
    Wim(WimWriteOptions),
    /// A standalone 7z archive (#78).
    SevenZip(SevenZipWriteOptions),
    /// A TAR, raw or inside a compressed stream (#79).
    Tar(TarWriteOptions),
}

impl CreateFormat {
    /// A stream in `format` at its default level, where this build writes it.
    pub fn stream(format: StreamFormat) -> Option<Self> {
        Some(Self::Stream(StreamWriteOptions {
            format,
            level: format.default_level()?,
        }))
    }

    /// What the provider that writes this format says about it.
    fn capabilities(self) -> Option<&'static FormatCapabilities> {
        written_format(match self {
            // A self-extracting archive is a 7z after a program.
            Self::SevenZip(_) => "7z",
            other => other.extension(),
        })
    }

    /// Whether a new archive in this format can have a password. A
    /// self-extracting 7z cannot: its program does not decrypt.
    pub fn encrypts(self) -> bool {
        !self.self_extracting()
            && self
                .capabilities()
                .is_some_and(|format| !format.write_encryption.is_empty())
    }

    /// Whether a new archive in this format holds symbolic links as links.
    /// ZIP and TAR do; the other formats leave links out.
    pub const fn stores_links(self) -> bool {
        matches!(self, Self::Zip | Self::Tar(_))
    }

    /// The names a new archive in this format holds. The program of a
    /// self-extracting 7z refuses an archive with any other name.
    pub const fn stored_names(self) -> StoredNames {
        match self {
            Self::Rar(_) | Self::Cab => StoredNames::WithoutBackslash,
            Self::Wim(_) => StoredNames::Windows,
            Self::SevenZip(options) if options.self_extracting => StoredNames::Windows,
            Self::Zip | Self::Stream(_) | Self::SevenZip(_) | Self::Tar(_) => StoredNames::Any,
        }
    }

    /// What a new archive in this format holds of a plan.
    pub const fn stored_items(self) -> StoredItems {
        StoredItems {
            links: self.stores_links(),
            names: self.stored_names(),
            limits: match self {
                Self::Tar(options) if matches!(options.variant, super::tar::TarVariant::Ustar) => {
                    ItemLimits::Ustar
                }
                Self::Cab => ItemLimits::Cabinet,
                _ if self.self_extracting() => ItemLimits::SelfExtracting,
                _ => ItemLimits::None,
            },
        }
    }

    /// Whether this is a self-extracting 7z for Windows (#120).
    pub const fn self_extracting(self) -> bool {
        matches!(self, Self::SevenZip(options) if options.self_extracting)
    }

    /// Why a new archive in this format cannot have a password, or, with
    /// `names`, one that hides the names of its entries too.
    pub fn encryption_problem(self, names: bool) -> Option<String> {
        if self.self_extracting() {
            Some(
                "a self-extracting archive cannot have a password: the program that unpacks it does not decrypt"
                    .into(),
            )
        } else if !self.encrypts() {
            Some(format!(
                "ArcForge writes passwords only into {} archives, not into .{}",
                password_formats(),
                self.extension()
            ))
        } else if names && !self.encrypts_names() {
            Some(format!(
                "a .{} archive cannot hide the names of its entries: its password encrypts only their data",
                self.extension()
            ))
        } else {
            None
        }
    }

    /// Whether the password can also hide the names of the entries.
    pub fn encrypts_names(self) -> bool {
        self.encrypts()
            && self
                .capabilities()
                .is_some_and(|format| format.encrypted_headers)
    }

    /// The suffix a new file in this format gets, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Cab => "cab",
            Self::Wim(_) => "wim",
            Self::Stream(options) => options.format.extension(),
            Self::Rar(_) => "rar",
            Self::SevenZip(options) if options.self_extracting => "exe",
            Self::SevenZip(_) => "7z",
            Self::Tar(options) => options.extension(),
        }
    }
}

/// What the provider that writes new archives with this suffix says about
/// them.
pub(super) fn written_format(extension: &str) -> Option<&'static FormatCapabilities> {
    super::builtin_registry()
        .descriptors()
        .flat_map(|provider| &provider.variants)
        .find(|format| format.write && format.extension == extension)
}

/// The formats a new archive can have a password in, for a sentence that
/// says so, such as "ZIP and RAR".
pub fn password_formats() -> String {
    let mut seen = Vec::new();
    let mut names = Vec::new();
    for format in super::builtin_registry()
        .descriptors()
        .flat_map(|provider| &provider.variants)
        .filter(|format| format.write && !format.write_encryption.is_empty())
    {
        if !seen.contains(&&format.extension) {
            seen.push(&format.extension);
            names.push(format.label.as_str());
        }
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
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
    /// Write the archive in several parts instead of one file. The volumes
    /// of a RAR are in its own options: [`Self::volumes`] has either.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volumes: Option<VolumeOptions>,
}

impl Default for CreateOptions {
    fn default() -> Self {
        Self {
            format: CreateFormat::Zip,
            compression: CreateCompression::Deflate { level: 6 },
            size_mode: ZipSizeMode::default(),
            skip_problems: false,
            volumes: None,
        }
    }
}

/// The password a new archive is encrypted with. It is passed to the
/// creation on its own, never inside [`CreateOptions`], so it cannot be
/// saved with a preset or written into a report.
#[derive(Debug)]
pub struct NewArchiveEncryption {
    /// The password the user typed and confirmed.
    pub password: ArchivePassword,
    /// Encrypt the headers too, so the names of the entries cannot be read
    /// without the password.
    pub encrypt_names: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatePhase {
    Writing,
    Verifying,
    /// Writing the recovery volumes of a new RAR volume set; the bytes
    /// count the set's volumes as they are read.
    RecoveryVolumes,
    /// Cutting an archive that was written and checked as one file into its
    /// parts; the bytes count what is copied. A format that writes its
    /// parts directly has no such phase.
    Splitting,
    Publishing,
    /// Opening an archive in several files, which have their names. The
    /// bytes or the entries count what this reads; the counts start again
    /// with each step of it. Cancel ends only the opening: the archive stays.
    Opening,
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
    /// Regular files; symbolic links are counted in `links`.
    pub files: usize,
    /// Symbolic links stored as links, which only ZIP and TAR store.
    pub links: usize,
    pub folders: usize,
    /// Everything of the plan that is not in the archive, also what a filter
    /// leaves out.
    pub skipped: usize,
    /// What was asked for and is not in the archive, with the reasons.
    pub left_out: Vec<LeftOut>,
    /// The items that are in the archive in another way than on disk.
    pub notes: Vec<ItemNote>,
    pub bytes_written: u64,
    pub post_commit_warnings: Vec<String>,
    /// Every file of an archive in several, in order; empty for one file.
    /// `destination` is the one that opens it: the first, or the last of a
    /// split ZIP. JSON gives each as a display path and its native
    /// bytes, as the inventory's `source` does.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "super::inventory::native_paths"
    )]
    pub volumes: Vec<std::path::PathBuf>,
    /// The recovery volumes (`.rev` files) written beside a new RAR volume
    /// set, in order; written to JSON as `volumes` is.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "super::inventory::native_paths"
    )]
    pub recovery_volumes: Vec<std::path::PathBuf>,
    /// The program a self-extracting archive starts with, and where its
    /// archive starts (#120).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_extracting: Option<Box<SelfExtractingReport>>,
}

impl CreateReport {
    /// The file that a program opens: `planned`, the path the archive was
    /// asked for with, or the file of a set that `destination` names.
    pub fn file_to_open<'a>(&'a self, planned: &'a Path) -> &'a Path {
        self.volumes
            .iter()
            .find(|volume| volume.to_string_lossy() == self.destination.as_str())
            .map_or(planned, |volume| volume)
    }
}

/// Whether this build writes self-extracting 7z archives: only ArcForge
/// for Windows carries the program they start with (#120). Elsewhere New
/// Archive does not offer them and the CLI refuses with the reason.
pub const WRITES_SELF_EXTRACTING: bool =
    cfg!(all(windows, not(arcforge_variant = "unpacker-free")));

/// The program a new self-extracting archive starts with.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SelfExtractingReport {
    /// The program's file name in the package, `arcforge-sfx.exe`.
    pub program: String,
    /// The processor it runs on, as a Rust target names it: `x86_64` or
    /// `aarch64`.
    pub architecture: String,
    pub program_bytes: u64,
    /// The SHA-256 of the program's bytes, in lowercase hex.
    pub program_sha256: String,
    /// Where the 7z archive starts in the new file: the program's length.
    pub archive_offset: u64,
}

#[derive(Debug)]
pub struct CreatedArchive {
    pub report: CreateReport,
    pub metadata_policy: super::MetadataPolicy,
    pub snapshot: ArchiveSnapshot,
}

/// Check a confirmed input plan and its options before choosing an output;
/// `encrypted` says whether a password will be given.
pub fn check_creation_options(
    inputs: &NewArchiveInputs,
    options: &CreateOptions,
    encrypted: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::capabilities::require_creating()?;
    if encrypted && let Some(problem) = options.format.encryption_problem(false) {
        return Err(ArchiveError::Unsupported(problem));
    }
    check_volumes(inputs, options)?;
    let inputs = &*inputs.for_format(&options.format);
    match &options.format {
        CreateFormat::Zip => {
            super::provider::check_zip_creation(inputs, options, encrypted, limits, cancel)
        }
        CreateFormat::Cab => {
            super::cab::check_creation(inputs, options.skip_problems, limits, cancel)
        }
        CreateFormat::Wim(_) => {
            super::wim::check_creation(inputs, options.skip_problems, limits, cancel)
        }
        CreateFormat::SevenZip(sevenz) => {
            super::sevenz::check_creation(inputs, sevenz, options.skip_problems, limits, cancel)
        }
        // The ZIP write limits do not apply to a single-file stream.
        CreateFormat::Stream(stream) => {
            super::stream::check_stream_creation(inputs, stream, options.skip_problems, cancel)
        }
        // Nor to a RAR archive or a TAR: each has no limit unless the caller
        // sets one, reports progress and stops when canceled.
        CreateFormat::Rar(rar) => {
            super::rar::check_rar_creation(inputs, rar, encrypted, options.skip_problems, cancel)?;
            check_created_entries(inputs, limits, "RAR creation")
        }
        CreateFormat::Tar(tar) => {
            super::tar::check_tar_creation(inputs, tar, options.skip_problems, cancel)?;
            check_created_entries(inputs, limits, "TAR creation")
        }
    }
}

/// Check the entries a RAR or TAR create adds against the limits the
/// caller set, if any.
fn check_created_entries(
    inputs: &NewArchiveInputs,
    limits: &StreamLimits,
    what: &str,
) -> Result<(), ArchiveError> {
    super::write_budget::check_entries(limits, what, inputs.staged().map(|(_, input)| input.size))
}

/// Check the plan, options, budgets, and the currently selected filename.
/// The writer repeats these checks and revalidates each disk input.
pub fn check_creation(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encrypted: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    super::capabilities::require_creating()?;
    check_creation_options(inputs, options, encrypted, limits, cancel)?;
    if options.volumes.is_some() {
        let place = parts::PartsTarget::new(destination, options)?;
        return match options.format {
            CreateFormat::Wim(_) => {
                cut::check_one_file(&place, &inputs.for_format(&options.format), options)
            }
            _ => Ok(()),
        };
    }
    match options.format {
        CreateFormat::Zip => super::provider::new_zip_destination(destination).map(|_| ()),
        CreateFormat::Cab => super::cab::new_destination(destination).map(|_| ()),
        CreateFormat::Wim(_) => super::wim::new_destination(destination).map(|_| ()),
        CreateFormat::Stream(_) => super::stream::new_stream_destination(destination).map(|_| ()),
        CreateFormat::Rar(rar) => super::rar::new_rar_destination(destination, &rar).map(|_| ()),
        CreateFormat::SevenZip(sevenz) => {
            super::sevenz::new_destination(destination)?;
            if sevenz.self_extracting {
                super::sevenz::check_self_extracting_destination(destination)?;
            }
            Ok(())
        }
        CreateFormat::Tar(_) => super::tar::new_tar_destination(destination).map(|_| ()),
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
    create_archive_encrypted(inputs, destination, options, None, limits, cancel, progress)
}

fn check_volumes(inputs: &NewArchiveInputs, options: &CreateOptions) -> Result<(), ArchiveError> {
    match options
        .volumes_problem()
        .or_else(|| options.volume_count_problem(inputs))
    {
        Some(problem) => Err(ArchiveError::Unsupported(problem)),
        None => Ok(()),
    }
}

fn check_encryption(
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
) -> Result<(), ArchiveError> {
    match encryption
        .and_then(|encryption| options.format.encryption_problem(encryption.encrypt_names))
    {
        Some(problem) => Err(ArchiveError::Unsupported(problem)),
        None => Ok(()),
    }
}

/// A new archive that has its name.
#[derive(Debug)]
pub struct CreatedFiles {
    pub report: CreateReport,
    pub metadata_policy: super::MetadataPolicy,
    /// The new archive, open, or why it is not. The archive is there in
    /// either case.
    pub snapshot: Result<ArchiveSnapshot, NotOpened>,
}

/// [`create_archive`], encrypting the new archive with `encryption` when it
/// is given. The formats that take one are those whose provider writes
/// encrypted entries ([`CreateFormat::encrypts`]). The new archive's snapshot
/// keeps the password for the session, so it opens without asking again.
///
/// An archive in several files that cannot be opened again is an error here,
/// which says that the files are there. [`create_and_open_archive`] returns
/// the report instead.
pub fn create_archive_encrypted(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let mut created = create_archive_files(
        inputs,
        destination,
        options,
        encryption,
        limits,
        cancel,
        progress,
    )?;
    // This caller cannot be told of an archive that is there without a
    // snapshot, so Cancel comes too late now.
    opening::open(
        &mut created,
        destination,
        encryption,
        &CancellationToken::new(),
        progress,
    );
    let CreatedFiles {
        report,
        metadata_policy,
        snapshot,
    } = created;
    match snapshot {
        Ok(snapshot) => Ok(CreatedArchive {
            report,
            metadata_policy,
            snapshot,
        }),
        Err(reason) => Err(ArchiveError::Io(format!(
            "the archive was created as “{}” in {} files, but it was not opened: {reason}",
            report.destination,
            report.volumes.len(),
        ))),
    }
}

/// [`create_archive_encrypted`] for a caller that needs the files and not the
/// document. An archive in several files is read back and checked before it
/// gets its names, as any new archive is, and is not opened again under them:
/// its snapshot is [`NotOpened::NotAsked`].
pub fn create_archive_files(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedFiles, ArchiveError> {
    super::capabilities::require_creating()?;
    check_encryption(options, encryption)?;
    check_volumes(inputs, options)?;
    // A format that cannot hold an item leaves it out: links, names, and what
    // else its records have no room for.
    let inputs = inputs.for_format(&options.format).into_owned().for_write();
    let create = if options.volumes.is_some() {
        create_in_parts
    } else {
        create_one_file
    };
    // The files that were there are packed, also when others are gone.
    let again = CreateOptions {
        skip_problems: true,
        ..options.clone()
    };
    let (mut created, written, changes) = inputs.write_with(
        options.format.stored_items(),
        options.skip_problems,
        cancel,
        &mut |inputs, is_again| {
            create(
                inputs,
                destination,
                if is_again { &again } else { options },
                encryption,
                limits,
                cancel,
                &mut |sample| progress(within_plan(sample)),
            )
        },
    )?;
    (created.report).describe(written.preview(), &options.format, changes);
    Ok(created)
}

/// A file that grew gives more bytes than were planned.
fn within_plan(mut sample: CreateProgress) -> CreateProgress {
    if matches!(sample.phase, CreatePhase::Writing | CreatePhase::Verifying) {
        sample.bytes_done = sample.bytes_done.min(sample.bytes_total);
    }
    sample
}

impl From<CreatedArchive> for CreatedFiles {
    fn from(created: CreatedArchive) -> Self {
        Self {
            report: created.report,
            metadata_policy: created.metadata_policy,
            snapshot: Ok(created.snapshot),
        }
    }
}

/// Create an archive in parts. Every format is written into its parts but
/// WIM, whose writer goes back to what it wrote: it is one file first and is
/// then cut.
fn create_in_parts(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedFiles, ArchiveError> {
    let started = std::time::Instant::now();
    let place = parts::PartsTarget::new(destination, options)?;
    let files = |report, metadata_policy| CreatedFiles {
        report,
        metadata_policy,
        snapshot: Err(NotOpened::NotAsked),
    };
    match &options.format {
        CreateFormat::Zip => {
            super::provider::check_zip_creation(
                inputs,
                options,
                encryption.is_some(),
                limits,
                cancel,
            )?;
            let policy = super::zip_metadata::policy::CREATE_POLICY;
            let (report, snapshot, _) = super::provider::create_zip_parts(
                inputs, &place, options, encryption, limits, started, cancel, progress,
            )?;
            Ok(CreatedFiles {
                snapshot: snapshot.ok_or(NotOpened::NotAsked),
                ..files(report, policy)
            })
        }
        CreateFormat::SevenZip(sevenz) => super::sevenz::create_parts(
            inputs,
            &place,
            sevenz,
            encryption,
            options.skip_problems,
            limits,
            cancel,
            progress,
        )
        .map(|report| files(report, super::sevenz::SEVENZ_CREATE_POLICY)),
        CreateFormat::Stream(stream) => super::stream::create_stream_parts(
            inputs,
            &place,
            stream,
            options.skip_problems,
            cancel,
            progress,
        )
        .map(|report| files(report, super::stream::STREAM_CREATE_POLICY)),
        CreateFormat::Tar(tar) => {
            check_created_entries(inputs, limits, "TAR creation")?;
            super::tar::create_parts(
                inputs,
                &place,
                tar,
                options.skip_problems,
                limits,
                cancel,
                progress,
            )
            .map(|report| files(report, tar.variant.create_policy()))
        }
        CreateFormat::Cab => super::cab::create_parts(
            inputs,
            &place,
            options.skip_problems,
            limits,
            cancel,
            progress,
        )
        .map(|report| files(report, super::cab::CAB_CREATE_POLICY)),
        // The volumes of a RAR are in its own options.
        CreateFormat::Wim(_) | CreateFormat::Rar(_) => {
            cut::check_one_file(&place, inputs, options)?;
            let one_file = CreateOptions {
                volumes: None,
                ..options.clone()
            };
            cut::create_and_cut(&place, cancel, progress, |path, progress| {
                create_one_file(
                    inputs, path, &one_file, encryption, limits, cancel, progress,
                )
            })
            .map(|(report, policy)| files(report, policy))
        }
    }
}

fn create_one_file(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedFiles, ArchiveError> {
    let created = match &options.format {
        CreateFormat::Rar(rar) => {
            check_created_entries(inputs, limits, "RAR creation")?;
            return super::rar::create_rar(
                inputs,
                destination,
                rar,
                encryption,
                options.skip_problems,
                limits,
                cancel,
                progress,
            );
        }
        CreateFormat::Zip => super::provider::create_zip(
            inputs,
            destination,
            options,
            encryption,
            limits,
            cancel,
            progress,
        ),
        CreateFormat::Stream(stream) => super::stream::create_stream(
            inputs,
            destination,
            stream,
            options.skip_problems,
            cancel,
            progress,
        ),
        CreateFormat::Cab => super::cab::create_cabinet(
            inputs,
            destination,
            options.skip_problems,
            limits,
            cancel,
            progress,
        ),
        CreateFormat::Wim(wim) => super::wim::create_image(
            inputs,
            destination,
            wim,
            options.skip_problems,
            limits,
            cancel,
            progress,
        ),
        CreateFormat::SevenZip(sevenz) => super::sevenz::create_archive(
            inputs,
            destination,
            sevenz,
            encryption,
            options.skip_problems,
            limits,
            cancel,
            progress,
        ),
        CreateFormat::Tar(tar) => {
            check_created_entries(inputs, limits, "TAR creation")?;
            super::tar::create_tar(
                inputs,
                destination,
                tar,
                options.skip_problems,
                limits,
                cancel,
                progress,
            )
        }
    }?;
    Ok(created.into())
}
