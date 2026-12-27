//! Native selection, review, and publication of a new ZIP, RAR or TAR
//! document, or of one file compressed on its own as a single-file stream.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

#[cfg(not(arcforge_variant = "unpacker-free"))]
use arcforge_core::archive::cab::CAB_CREATE_POLICY;
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, Destination, PasswordPolicy, PresetFormat, PresetSetting,
    ResolvedCreate,
};
use arcforge_core::archive::rar::{
    RAR_CREATE_POLICY, RAR_DEFAULT_LEVEL, RAR_RECOVERY_RECORDS, RAR_RECOVERY_VOLUMES,
    RAR_SMALLEST_CHOICE, RAR_SMALLEST_LEVEL, RAR4_RECOVERY_RECORD_VOLUMES, RarRecoveryVolumes,
    RarVersion, RarWriteOptions,
};
use arcforge_core::archive::sevenz::{
    SEVENZ_CREATE_POLICY, SEVENZ_DEFAULT_LEVEL, SevenZipWriteOptions,
};
use arcforge_core::archive::stream::{STREAM_CREATE_POLICY, StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::wim::{WIM_CREATE_POLICY, WimWriteOptions};
use arcforge_core::archive::{
    ArchiveError, BatchOutput, CreateBatchPlan, CreateCompression, CreateFormat, CreateOptions,
    CreatePhase, CreateProgress, CreateReport, CreatedArchiveBatch, InputAction, InputPlan,
    InputSkip, MetadataPolicy, NewArchiveEncryption, NewArchiveInputs, NotOpened, PlanSummary,
    PlannedInput, StoredNames, VolumeKind, VolumeOptions, ZipSizeMode, escape_display,
    password_formats, volume_size_label,
};
use arcforge_core::settings::{Settings, ZipWriteProfile};
use arcforge_core::{BuildVariant, EditionFeature};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::file_access::Need;
use super::file_picker::{SaveFormat, SaveFormats};
use super::jobs::{PreparedDocument, Task, ViewMode, ViewRow};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::password_prompt::{
    ACCEPT, CANCEL, CONFIRM, Entered, FIELD, PasswordFuture, PasswordRequest, RememberChoice,
    Retry, new_password_aids,
};
use super::preferences::{
    ZIP_WRITE_LIMITS, write_limit_error, write_limits_alert, write_profile_summary,
};
use super::preset_use::{CreationCheck, CreationFindings, FollowUp, Used, filter_sentence, words};
use super::{
    Appearance, ArchiveWorkspace, NativePickerPurpose, PickerRepaint, PresetChoice, native_path,
};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Step {
    #[default]
    Sources,
    PickingSources,
    WriteLimits,
    Planning,
    Checking,
    Review,
    /// The reviewed type's settings behind the review's Options…, a page
    /// from this offset (see [`level_page`]).
    Options(u32),
    /// What each output of Separate Outputs is, a ZIP or a single-file
    /// format, a page from this offset (#379).
    SeparateFormat(u32),
    /// ZIP's Store or Deflate.
    Compression,
    /// Deflate's levels, a page from this offset (see [`level_page`]).
    Level(u32),
    Size(CreateCompression),
    /// A stream format's levels, a page from this offset.
    StreamLevel(StreamFormat, u32),
    /// RAR 5 or RAR 4.
    RarFormat,
    /// LZMA2 or Store, for a self-extracting 7z or not.
    SevenZipCompression(bool),
    /// On Arm64, choose the program after choosing the compression.
    SevenZipTarget(SevenZipWriteOptions),
    /// A RAR format's levels, a page from this offset.
    RarLevel(RarVersion, u8),
    /// Whether a compressed RAR archive is solid.
    RarSolid(RarVersion, u8),
    /// Whether the archive takes a password, and for its names too where
    /// the type can hide them.
    PasswordChoice,
    /// PAX, GNU or USTAR, for a TAR in this compression, which the save
    /// panel's type chose.
    TarFormat(Option<StreamFormat>),
    /// The levels of a TAR's compression, a page from this offset.
    TarLevel(TarVariant, StreamFormat, u32),
    /// One file, or a volume set of a preset size, three sizes at a time
    /// from this index, a page at a time (#84).
    Volumes(usize),
    /// No recovery record, or one of a preset size, a page from this
    /// offset (#83).
    RarRecoveryRecord(u32),
    /// No recovery volumes beside a RAR 5 volume set, or a preset share,
    /// a page from this offset.
    RarRecoveryVolumes(u32),
    /// The platform's password prompt for the new archive, with a second
    /// field to confirm it; `names` encrypts the list of entries as well.
    Password {
        names: bool,
        retry: Option<super::password_prompt::Retry>,
    },
    Destination,
    Writing,
    BatchResult,
}

#[derive(Clone)]
pub(super) enum CreationPlan {
    Combined(Arc<NewArchiveInputs>),
    Separate(Arc<CreateBatchPlan>),
}

impl CreationPlan {
    fn metadata_policy(&self) -> Option<MetadataPolicy> {
        match self {
            Self::Combined(plan) => plan.preview().metadata_policy,
            Self::Separate(plan) => Some(plan.metadata_policy),
        }
    }

    fn separate(&self) -> bool {
        matches!(self, Self::Separate(_))
    }

    /// Each archive's inputs.
    pub(super) fn for_each<'a>(&'a self, visit: &mut dyn FnMut(&'a InputPlan)) {
        match self {
            Self::Combined(plan) => visit(plan.preview()),
            Self::Separate(batch) => {
                for planned in batch.archives() {
                    visit(planned.inputs.preview());
                }
            }
        }
    }

    /// The warnings about the links the archives store, one sentence each.
    fn link_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        self.for_each(&mut |plan| warnings.extend(plan.warnings()));
        warnings
    }

    /// What a plan of Separate Outputs was made for.
    fn batch_output(&self) -> Option<BatchOutput> {
        match self {
            Self::Combined(_) => None,
            Self::Separate(batch) => Some(batch.output()),
        }
    }

    /// Whether a selected folder is skipped because each output is a
    /// single-file stream.
    fn skips_folders(&self) -> bool {
        let Self::Separate(batch) = self else {
            return false;
        };
        batch.archives().iter().any(|planned| {
            planned.inputs.preview().items.iter().any(|item| {
                item.action
                    == InputAction::Skip {
                        reason: InputSkip::FolderInStream,
                    }
            })
        })
    }

    /// The selected file the `index`th output (from 1) of Separate
    /// Outputs is written from, where each output holds one file.
    fn batch_file(&self, index: usize) -> Option<&Path> {
        let Self::Separate(batch) = self else {
            return None;
        };
        batch
            .archives()
            .iter()
            .filter(|planned| planned.filename.is_some())
            .nth(index.checked_sub(1)?)?
            .inputs
            .single_file()
    }

    fn rows(&self, summary: &PlanSummary) -> usize {
        let groups = match self {
            Self::Combined(_) => 0,
            Self::Separate(batch) => batch.archives().len(),
        };
        groups + summary.added + summary.skipped
    }

    /// The review's rows. `zip_metadata` adds what each input's time and
    /// permissions become in a ZIP record; a stream stores neither.
    fn review_page(&self, start: usize, count: usize, scroll: bool, zip_metadata: bool) -> String {
        let item_text = |item: &PlannedInput, scroll: bool| -> String {
            let mut path = if item.path.is_empty() {
                item.source
                    .as_deref()
                    .map_or_else(String::new, native_path::bounded)
            } else if scroll {
                escape_display(&item.path)
            } else {
                super::bounded_display(&item.path)
            };
            if let InputAction::Skip { reason } = &item.action {
                let _ = write!(path, " · Skip · {reason}");
            }
            if let Some(link) = &item.link {
                let target = if scroll {
                    escape_display(&link.target)
                } else {
                    super::bounded_display(&link.target)
                };
                let _ = write!(path, " · Link to {target}");
                if let Some(warning) = link.warning {
                    let _ = write!(path, " · {}", warning.label());
                }
            }
            if zip_metadata && let Some(metadata) = item.metadata() {
                let _ = write!(path, " · {metadata}");
            }
            path
        };

        match self {
            Self::Combined(plan) => plan
                .preview()
                .items
                .iter()
                .skip(start)
                .take(count)
                .map(|item| item_text(item, scroll))
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Separate(batch) => {
                let mut rows = Vec::with_capacity(count);
                let mut skip = start;
                for archive in batch.archives() {
                    let items = &archive.inputs.preview().items;
                    if skip > items.len() {
                        skip -= items.len() + 1;
                        continue;
                    }
                    if skip == 0 {
                        rows.push(
                            archive
                                .filename
                                .as_deref()
                                .map_or_else(|| "Skipped input".into(), escape_display),
                        );
                    }
                    rows.extend(
                        items
                            .iter()
                            .skip(skip.saturating_sub(1))
                            .take(count - rows.len())
                            .map(|item| format!("    {}", item_text(item, scroll))),
                    );
                    skip = 0;
                    if rows.len() == count {
                        break;
                    }
                }
                rows.join("\n")
            }
        }
    }
}

struct BatchResult {
    /// The alert's title, which names what was written.
    title: &'static str,
    paths: Vec<String>,
    message: String,
    warning: bool,
}

#[derive(Default)]
pub(super) struct NewArchive {
    /// What the edition can write decides which types are offered: the
    /// compiled one, outside a test.
    #[cfg(test)]
    edition: BuildVariant,
    /// The save panel offers a self-extracting 7z (#120): ArcForge for
    /// Windows, outside a test.
    #[cfg(test)]
    self_extracting_host: bool,
    #[cfg(test)]
    arm64_host: bool,
    write_profile: ZipWriteProfile,
    step: Step,
    sources: Vec<PathBuf>,
    inputs: Option<CreationPlan>,
    separate: bool,
    summary: PlanSummary,
    problem: Option<String>,
    options: CreateOptions,
    page: usize,
    alert: Option<(NativeAlertFuture, Waker, Vec<Choice>)>,
    batch_result: Option<BatchResult>,
    pub cancel_requested: bool,
    /// The queued job that writes it (#46).
    job: Option<arcforge_core::jobs::JobId>,
    /// The plan was made without the ZIP write limits, for a different
    /// container or a single-file stream.
    planned_unlimited: bool,
    /// The plan stores symbolic links as links, for a ZIP or TAR.
    planned_links: bool,
    /// The names the format of the plan can store.
    planned_names: StoredNames,
    /// The password of the new archive, kept until the archive is written,
    /// No Password is chosen or New Archive closes. A type without
    /// passwords in between leaves it here and is not written. It is never
    /// shown or written anywhere else.
    encryption: Option<Arc<NewArchiveEncryption>>,
    password_prompt: Option<(PasswordFuture, Waker)>,
    /// The user chose to remember the password in the system's store once
    /// the archive is written.
    remember_password: bool,
    /// The name and folder last chosen in the save panel when its type
    /// differed from the reviewed one. The panel opens with them again
    /// after the new type's settings and review.
    panel_destination: Option<PathBuf>,
    /// The last plan was refused for the ZIP write limits, so the first
    /// alert offers ZIP Write Limits… in place of Review Contents….
    limits_refused: bool,
    /// The saved preset this archive started with (#48).
    pub(super) preset: Option<Used<CreatePreset>>,
    /// Where the password of this archive comes from: the preset says it,
    /// or the user typed one. Only No Password takes it away.
    wanted_password: PasswordPolicy,
    /// The preset's folder cannot take the archive, so the panel asks.
    asks_destination: bool,
    /// Create Archive was chosen: write here once the settings are checked.
    writes_to: Option<PathBuf>,
    /// The user turned off what the preset does afterward.
    nothing_after: bool,
    /// What follows the archive that is being written (#64).
    after: Option<FollowUp>,
    /// The archive is made of what Collect Mode gathered (#103): writing
    /// it ends the mode.
    pub(super) from_collection: bool,
}

/// The formats one file can be compressed as on its own, the most widely
/// read first.
const STREAM_FORMATS: [StreamFormat; 7] = [
    StreamFormat::Gzip,
    StreamFormat::Xz,
    StreamFormat::Zstd,
    StreamFormat::Bzip2,
    StreamFormat::Lzip,
    StreamFormat::Brotli,
    StreamFormat::Zlib,
];

/// What Separate Outputs writes for each selected item: a ZIP, which also
/// holds a folder, then the single-file formats in the save panel's order.
const SEPARATE_FORMATS: [BatchOutput; 8] = [
    BatchOutput::Zip,
    BatchOutput::Stream(STREAM_FORMATS[0]),
    BatchOutput::Stream(STREAM_FORMATS[1]),
    BatchOutput::Stream(STREAM_FORMATS[2]),
    BatchOutput::Stream(STREAM_FORMATS[3]),
    BatchOutput::Stream(STREAM_FORMATS[4]),
    BatchOutput::Stream(STREAM_FORMATS[5]),
    BatchOutput::Stream(STREAM_FORMATS[6]),
];

/// The button that chooses `output` for each item of Separate Outputs, and
/// its access key, unique on its page of [`SEPARATE_FORMATS`].
fn separate_format_action(output: BatchOutput) -> (&'static str, char) {
    match output {
        BatchOutput::Zip => ("ZIP Archives", 'Z'),
        BatchOutput::Stream(StreamFormat::Gzip) => ("gzip Files", 'g'),
        BatchOutput::Stream(StreamFormat::Xz) => ("XZ Files", 'X'),
        BatchOutput::Stream(StreamFormat::Zstd) => ("Zstandard Files", 'Z'),
        BatchOutput::Stream(StreamFormat::Bzip2) => ("bzip2 Files", 'b'),
        BatchOutput::Stream(StreamFormat::Lzip) => ("lzip Files", 'l'),
        BatchOutput::Stream(StreamFormat::Brotli) => ("Brotli Files", 'B'),
        BatchOutput::Stream(StreamFormat::Zlib) => ("zlib Files", 'z'),
        BatchOutput::Stream(_) => ("Compressed Files", 'C'),
    }
}

/// The compression around a new TAR. `None` leaves it uncompressed; then
/// the most widely read first.
const TAR_COMPRESSION: [Option<StreamFormat>; 8] = [
    None,
    Some(StreamFormat::Gzip),
    Some(StreamFormat::Xz),
    Some(StreamFormat::Zstd),
    Some(StreamFormat::Bzip2),
    Some(StreamFormat::Lzip),
    Some(StreamFormat::Brotli),
    Some(StreamFormat::Zlib),
];

/// A type the save panel of New Archive offers (#502). The panel chooses
/// the type; the method and level of a newly chosen type follow in short
/// questions, and Compression… in the review's Options… changes them for
/// the reviewed type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PanelFormat {
    Zip,
    Cab,
    /// A WIM with one image, compressed with LZX (#87).
    Wim,
    SevenZip,
    /// A 7z after ArcForge's program for Windows, in a .exe (#120).
    SevenZipSfx,
    Rar,
    Tar(Option<StreamFormat>),
    /// One file compressed on its own, without an archive.
    Stream(StreamFormat),
}

impl PanelFormat {
    fn of(format: CreateFormat) -> Self {
        match format {
            CreateFormat::Zip => Self::Zip,
            CreateFormat::Cab => Self::Cab,
            CreateFormat::Wim(_) => Self::Wim,
            CreateFormat::SevenZip(sevenz) if sevenz.self_extracting => Self::SevenZipSfx,
            CreateFormat::SevenZip(_) => Self::SevenZip,
            CreateFormat::Rar(_) => Self::Rar,
            CreateFormat::Tar(tar) => Self::Tar(tar.compression.map(|options| options.format)),
            CreateFormat::Stream(stream) => Self::Stream(stream.format),
        }
    }

    /// The name in the panel's type list. Each is a noun phrase in
    /// sentence case, as Archive Utility and the Windows type lists name
    /// types, so every platform shows the same.
    pub(super) fn name(self) -> String {
        match self {
            Self::Zip => "ZIP archive".into(),
            Self::Cab => "CAB archive".into(),
            Self::Wim => "WIM image".into(),
            Self::SevenZip => "7z archive".into(),
            Self::SevenZipSfx => "Self-extracting 7z archive".into(),
            Self::Rar => "RAR archive".into(),
            Self::Tar(None) => "TAR archive".into(),
            Self::Tar(Some(format)) => format!("TAR archive with {}", format.name()),
            Self::Stream(format) => format!("{} file", format.name()),
        }
    }

    /// The part of the type list it is in: the archives with an index, the
    /// TARs, or one file on its own.
    const fn group(self) -> u8 {
        match self {
            Self::Zip | Self::SevenZip | Self::SevenZipSfx | Self::Rar | Self::Cab | Self::Wim => 0,
            Self::Tar(_) => 1,
            Self::Stream(_) => 2,
        }
    }

    /// The suffix without its dot.
    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Cab => "cab",
            Self::Wim => "wim",
            Self::SevenZip => "7z",
            Self::SevenZipSfx => "exe",
            Self::Rar => "rar",
            Self::Tar(compression) => TarWriteOptions {
                variant: TarVariant::Pax,
                compression: compression.map(|format| StreamWriteOptions { format, level: 0 }),
            }
            .extension(),
            Self::Stream(format) => format.extension(),
        }
    }

    /// The format with its settings at their defaults: Deflate at level 6
    /// and ZIP64 when needed, RAR's own defaults, LZMA2 at 7z's default
    /// level, LZX in a WIM, a PAX TAR, and each stream's default level.
    fn default_format(self) -> CreateFormat {
        match self {
            Self::Zip => CreateFormat::Zip,
            Self::Cab => CreateFormat::Cab,
            Self::Wim => CreateFormat::Wim(WimWriteOptions::default()),
            Self::SevenZip => {
                CreateFormat::SevenZip(SevenZipWriteOptions::level(SEVENZ_DEFAULT_LEVEL))
            }
            Self::SevenZipSfx => CreateFormat::SevenZip(SevenZipWriteOptions {
                self_extracting: true,
                ..SevenZipWriteOptions::level(SEVENZ_DEFAULT_LEVEL)
            }),
            Self::Rar => CreateFormat::Rar(RarWriteOptions::default()),
            Self::Tar(compression) => CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression: compression.map(|format| StreamWriteOptions {
                    format,
                    level: format.default_level().unwrap_or(0),
                }),
            }),
            Self::Stream(format) => CreateFormat::stream(format).unwrap_or_default(),
        }
    }
}

/// The first offset of a level page and the number of levels: the page
/// that starts at the default, so Return chooses it.
fn default_offset(levels: &std::ops::RangeInclusive<u32>, default: u32) -> u32 {
    default.clamp(*levels.start(), *levels.end()) - levels.start()
}

/// The rows on one page of the review: all of them where the platform
/// scrolls the review, five where it does not.
fn review_page_size(scroll: bool) -> usize {
    if scroll { 256 } else { 5 }
}

/// The levels one page of a level question offers, as offsets from the
/// first level, and the offset Other Levels… opens. Up to three levels fit
/// on one page; more go two to a page beside Other Levels…, so no page has
/// more than three buttons besides Cancel (#502).
fn level_page(count: u32, offset: u32) -> (std::ops::Range<u32>, Option<u32>) {
    if count <= 3 {
        return (0..count, None);
    }
    let offset = offset.min(count - 1);
    let end = count.min(offset + 2);
    (offset..end, Some(if end >= count { 0 } else { end }))
}

/// `text` in Windows sentence case: every word after the first that is
/// capitalized as in a title, and not a name, starts in lower case. Names
/// in capitals (ZIP, RAR, XZ, PAX) and with digits (7z, LZMA2) keep their
/// case. New Archive's titles and buttons, and those of ZIP Write Limits,
/// are in macOS and GNOME title case, which Windows writes this way (#502).
pub(super) fn windows_case(text: &str) -> String {
    const NAMES: [&str; 3] = ["Zstandard", "Brotli", "Unix"];
    let mut words = text.split(' ');
    let mut sentence = words.next().unwrap_or_default().to_owned();
    for word in words {
        sentence.push(' ');
        let mut letters = word.chars();
        let titled = letters
            .next()
            .is_some_and(|first| first.is_ascii_uppercase())
            && letters.all(|letter| !letter.is_uppercase() && !letter.is_ascii_digit());
        if titled && !NAMES.contains(&word.trim_end_matches(['…', ',', '.'])) {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                sentence.extend(first.to_lowercase());
                sentence.push_str(chars.as_str());
            }
        } else {
            sentence.push_str(word);
        }
    }
    sentence
}

/// Where the native capture finds New Archive between two scenes.
#[cfg(feature = "native-capture")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureStep {
    /// The review of a ZIP with Deflate, before Options…, Compression….
    DeflateReview,
    /// ZIP Compatibility, after Store or a Deflate level.
    Compatibility,
}

/// A menu title, or a New Archive or ZIP Write Limits label, in the
/// platform's capitalization. Write the title case; Windows lowers it.
pub(super) fn platform_case(text: &str) -> String {
    if cfg!(target_os = "windows") {
        windows_case(text)
    } else {
        text.to_owned()
    }
}

const STREAM_LEVELS: [&str; 12] = [
    "Level 0", "Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7",
    "Level 8", "Level 9", "Level 10", "Level 11",
];

fn stream_level_detail(format: StreamFormat) -> String {
    let (Some(levels), Some(default)) = (format.levels(), format.default_level()) else {
        return String::new();
    };
    let mut detail = if default == *levels.end() {
        format!(
            "Level {} is fastest. Level {default}, the default, gives the smallest files.",
            levels.start()
        )
    } else if default == *levels.start() {
        format!(
            "Level {default}, the default, is fastest. Level {} gives the smallest files.",
            levels.end()
        )
    } else {
        format!(
            "Level {} is fastest. Level {default} is the default. Level {} gives the smallest files.",
            levels.start(),
            levels.end()
        )
    };
    if matches!(format, StreamFormat::Xz | StreamFormat::Lzip) {
        detail.push_str(
            " Levels 7 to 9 are not offered because they need up to 674 MiB of memory to compress.",
        );
    }
    detail
}

impl NewArchive {
    #[inline(always)]
    fn edition(&self) -> BuildVariant {
        #[cfg(test)]
        return self.edition;
        #[cfg(not(test))]
        BuildVariant::CURRENT
    }

    /// Whether this build writes self-extracting 7z archives, so the save
    /// panel offers them.
    #[inline(always)]
    fn writes_self_extracting(&self) -> bool {
        #[cfg(test)]
        return self.self_extracting_host;
        #[cfg(not(test))]
        arcforge_core::archive::WRITES_SELF_EXTRACTING
    }

    fn offers_x64(&self) -> bool {
        #[cfg(test)]
        return self.arm64_host;
        #[cfg(not(test))]
        cfg!(all(windows, target_arch = "aarch64"))
    }

    pub(super) fn write_profile(&self) -> ZipWriteProfile {
        self.write_profile
    }

    /// The format uses its own limits and does not inherit ZIP write limits.
    fn unlimited(&self) -> bool {
        self.options.format != CreateFormat::Zip
    }

    /// The plan was made for other limits than the chosen output has, or
    /// for Separate Outputs of another type: the outputs' names, and which
    /// inputs a single-file format skips, depend on it.
    fn needs_new_plan(&self) -> bool {
        self.inputs.as_ref().is_some_and(|plan| {
            self.planned_unlimited != self.unlimited()
                // A format that stores no links lists them as skipped.
                // One that cannot store a name lists it as a problem.
                || (!plan.separate()
                    && (self.planned_links != self.options.format.stores_links()
                        || self.planned_names != self.options.format.stored_names()))
                || plan.batch_output().is_some_and(|planned| {
                    BatchOutput::of(&self.options.format).ok() != Some(planned)
                })
        })
    }

    /// What Separate Outputs writes for each item, or None for one output.
    fn batch_output(&self) -> Option<BatchOutput> {
        if !self.separate {
            return None;
        }
        BatchOutput::of(&self.options.format).ok()
    }

    /// The title of the folder panel that chooses where Separate Outputs
    /// saves its files.
    pub(super) fn folder_panel_title(&self) -> String {
        platform_case(match self.batch_output() {
            Some(BatchOutput::Stream(_)) => "Choose Folder for New Compressed Files",
            _ => "Choose Folder for New ZIP Archives",
        })
    }

    /// The reviewed plan holds exactly one file, so it can become a stream.
    fn single_file(&self) -> Option<&Path> {
        match &self.inputs {
            Some(CreationPlan::Combined(plan)) => plan.single_file(),
            _ => None,
        }
    }

    fn stream(&self) -> Option<StreamWriteOptions> {
        match self.options.format {
            CreateFormat::Stream(stream) => Some(stream),
            _ => None,
        }
    }

    fn rar(&self) -> Option<RarWriteOptions> {
        match self.options.format {
            CreateFormat::Rar(rar) => Some(rar),
            _ => None,
        }
    }

    /// Drop the recovery data the RAR options no longer carry after a
    /// change of format or volume size, and say why for the review.
    fn drop_unwritable_recovery(&mut self) -> Option<String> {
        match &mut self.options.format {
            CreateFormat::Rar(rar) => rar.drop_unwritable_recovery().map(str::to_owned),
            _ => None,
        }
    }

    fn sevenz(&self) -> Option<SevenZipWriteOptions> {
        match self.options.format {
            CreateFormat::SevenZip(sevenz) => Some(sevenz),
            _ => None,
        }
    }

    fn tar(&self) -> Option<TarWriteOptions> {
        match self.options.format {
            CreateFormat::Tar(tar) => Some(tar),
            _ => None,
        }
    }

    /// The first question of the reviewed type's method and level, which
    /// Compression… in the review's options opens, or None when the type
    /// has none.
    fn options_step(&self) -> Option<Step> {
        first_step(PanelFormat::of(self.options.format))
    }

    /// Whether the plan has something to write, so the review offers a
    /// destination.
    fn can_choose_destination(&self) -> bool {
        self.inputs.as_ref().is_some_and(|plan| {
            self.summary.added != 0 || (!plan.separate() && self.summary.skipped == 0)
        })
    }

    /// The number of pages the review's rows take at `page_size` rows each.
    fn review_pages(&self, page_size: usize) -> usize {
        self.inputs.as_ref().map_or(1, |plan| {
            plan.rows(&self.summary).div_ceil(page_size).max(1)
        })
    }

    /// What the preset gives this archive, with the format and the outputs
    /// as they are chosen now.
    fn preset_plan(&self) -> Option<ResolvedCreate> {
        let explicit = CreatePreset {
            format: Some(PresetFormat::of(&self.options.format)),
            outputs: Some(if self.separate {
                CreateOutputs::Each
            } else {
                CreateOutputs::One
            }),
            ..CreatePreset::default()
        };
        // Only the write limits come from the settings, and this archive
        // has its own.
        Some(
            self.preset
                .as_ref()?
                .resolve(explicit, &self.sources, &Settings::default()),
        )
    }

    /// Where the preset writes the archive without asking: the new file, or
    /// the folder of Separate Outputs.
    fn preset_destination(&self) -> Option<PathBuf> {
        match self.preset_plan()?.destination {
            Destination::Path(path) if !self.asks_destination => {
                // A format switch returns to review. Respect the name and
                // directory the user already chose in the Save panel.
                if !self.separate
                    && let Some(chosen) = &self.panel_destination
                {
                    let (_, name, _, _) = self.destination_request();
                    Some(chosen.with_file_name(name))
                } else {
                    Some(path)
                }
            }
            _ => None,
        }
    }

    /// The preset wants a password, and the archive has none yet.
    fn lacks_password(&self) -> bool {
        self.options.format.encrypts()
            && self.encryption.is_none()
            && self.wanted_password != PasswordPolicy::None
    }

    /// The archive is to hide the names of its files too.
    fn wants_hidden_names(&self) -> bool {
        self.wanted_password != PasswordPolicy::None
            && match &self.encryption {
                Some(encryption) => encryption.encrypt_names,
                None => self
                    .preset
                    .as_ref()
                    .is_some_and(|preset| preset.values.encrypt_names == Some(true)),
            }
    }

    /// Why this archive is not written as it is: it is to have a password,
    /// and its type has none, or cannot hide the names it is to hide.
    /// Without this the files or their names would be readable for everyone
    /// who gets the archive, and the user thinks they are not.
    fn password_problem(&self) -> Option<String> {
        if self.wanted_password == PasswordPolicy::None {
            return None;
        }
        let format = self.options.format;
        let destination = platform_case("Choose Destination…");
        if format.self_extracting() {
            let no_password = platform_case("No Password");
            Some(format!(
                "A self-extracting archive cannot have a password: the program that unpacks it does not decrypt. Choose 7z archive in {destination}, or {no_password} in Options…."
            ))
        } else if !format.encrypts() {
            let no_password = platform_case("No Password");
            let formats = password_formats();
            Some(if self.separate {
                format!(
                    "ArcForge writes a password in {formats} archives only. Choose {} in Options…, Format…, or {no_password} in Options… to create these files without one.",
                    platform_case(separate_format_action(BatchOutput::Zip).0)
                )
            } else {
                format!(
                    "ArcForge writes a password in {formats} archives only. Choose one of these types in {destination}, or {no_password} in Options…."
                )
            })
        } else if self.wants_hidden_names() && !format.encrypts_names() {
            let files_only = platform_case("Encrypt Files…");
            Some(if self.separate {
                format!(
                    "A ZIP archive cannot hide the names of its files. Choose {files_only} in Options…, Password… to leave them readable."
                )
            } else {
                format!(
                    "A ZIP archive cannot hide the names of its files. Choose RAR or 7z as the type in {destination}, or {files_only} in Options…, Password… to leave them readable."
                )
            })
        } else {
            None
        }
    }

    fn password_step(&self) -> Step {
        Step::Password {
            names: self.wants_hidden_names(),
            retry: None,
        }
    }

    /// The preset leaves out some of the selected files.
    fn filters(&self) -> bool {
        self.preset.as_ref().is_some_and(|preset| {
            preset.values.filter.is_some() || preset.values.gitignore == Some(true)
        })
    }

    /// What the review says about the preset.
    fn preset_lines(&self) -> Option<String> {
        let preset = self.preset.as_ref()?;
        let plan = self.preset_plan()?;
        let mut lines = vec![preset.title()];
        lines.extend(filter_sentence(
            &plan.values,
            plan.filter.as_ref(),
            plan.gitignore,
        ));
        if self.separate
            && let Some(pattern) = &plan.name_pattern
        {
            lines.push(format!("Name pattern: “{}”.", pattern.as_str()));
        }
        if let Some(path) = self.preset_destination() {
            let folder = |path: &Path| native_path::bounded(path);
            lines.push(if self.separate {
                format!("Saved in “{}”.", folder(&path))
            } else {
                format!(
                    "Saved as “{}” in “{}”.",
                    path.file_name()
                        .map_or_else(String::new, |name| native_path::bounded(Path::new(name))),
                    path.parent().map_or_else(String::new, folder)
                )
            });
        } else if self.panel_destination.is_none()
            && let Some(name) = &plan.suggested_name
        {
            lines.push(format!(
                "Suggested name: “{}”.",
                native_path::bounded(Path::new(name))
            ));
        }
        if self.lacks_password() {
            lines.push("The preset asks for a password before anything is written.".into());
        }
        if !plan.after.is_empty() {
            lines.push(if self.nothing_after {
                "Nothing is done afterward.".into()
            } else {
                format!("Afterward: {}", words(&plan.values, PresetSetting::After))
            });
        }
        Some(lines.join("\n"))
    }

    /// The reviewed type's method and level, and what the archive will be,
    /// as the review and its options state them.
    fn settings(&self) -> (String, &'static str) {
        match self.options.format {
            CreateFormat::Stream(stream) => (
                format!("{} level {}", stream.format.name(), stream.level),
                if self.separate {
                    "Each file on its own, without a ZIP"
                } else {
                    "One file, without a ZIP"
                },
            ),
            CreateFormat::Rar(rar) => (
                rar.summary(),
                if rar.volume_size.is_some() {
                    "RAR volume set"
                } else {
                    "RAR archive"
                },
            ),
            CreateFormat::SevenZip(sevenz) => (
                sevenz.summary(),
                if sevenz.self_extracting {
                    "self-extracting archive"
                } else {
                    "7z archive"
                },
            ),
            CreateFormat::Cab => ("Store".into(), "CAB archive"),
            CreateFormat::Wim(wim) => (wim.compression.label().into(), "WIM with one image"),
            CreateFormat::Tar(tar) => (
                tar.compression.map_or_else(
                    || "Not compressed".to_owned(),
                    |compression| {
                        format!("{} level {}", compression.format.name(), compression.level)
                    },
                ),
                tar.variant.label(),
            ),
            CreateFormat::Zip => {
                let compression = match self.options.compression {
                    CreateCompression::Stored => "Store".to_owned(),
                    CreateCompression::Deflate { level } => format!("Deflate level {level}"),
                    // The window has no choice of these.
                    CreateCompression::Bzip2 { level } => format!("bzip2 level {level}"),
                    CreateCompression::Lzma { level } => format!("LZMA level {level}"),
                };
                let size = match self.options.size_mode {
                    ZipSizeMode::Classic => "Classic ZIP",
                    ZipSizeMode::AllowZip64 => "ZIP64 when needed",
                };
                (compression, size)
            }
        }
    }

    /// How the archive is cut into volumes: as chosen, or the default of
    /// its format.
    fn volume_kind(&self) -> VolumeKind {
        self.options
            .volumes()
            .map(|volumes| volumes.kind)
            .or_else(|| self.options.format.volume_kinds().first().copied())
            .unwrap_or(VolumeKind::Numbered)
    }

    /// "Volumes of at most 100 MB.", for an archive in several files other
    /// than a RAR, whose settings say it.
    fn volumes_line(&self) -> Option<String> {
        let volumes = self.options.volumes?;
        Some(format!(
            "Volumes of at most {}.",
            volume_size_label(volumes.size)
        ))
    }

    /// Whether the archive is written with a password, in editions that offer it.
    fn encryption_line(&self) -> Option<&'static str> {
        if !self.edition().has(EditionFeature::ProtectedArchives) {
            return None;
        }
        Some(match (self.options.format.encrypts(), &self.encryption) {
            (false, _) => "Encryption is unavailable.",
            (true, None) => "No password.",
            (true, Some(encryption))
                if encryption.encrypt_names && self.options.format.encrypts_names() =>
            {
                "Password protected; file names are encrypted too."
            }
            (true, Some(_)) => "Password protected; file names stay visible.",
        })
    }

    /// The labels of the settings behind the review's Options…, as the
    /// platform writes them; none away from the review.
    #[cfg(feature = "native-capture")]
    pub(super) fn review_options(&self, scroll: bool) -> Vec<String> {
        if self.step != Step::Review {
            return Vec::new();
        }
        self.option_items(self.review_pages(review_page_size(scroll)) > 1)
            .into_iter()
            .map(|(label, ..)| platform_case(label))
            .collect()
    }

    /// The settings of the reviewed type behind the review's Options…, in
    /// order: for Separate Outputs the type of each output, then the
    /// method and level, then the password, then a RAR archive's volumes
    /// and recovery, or a ZIP's layout and write limits. Where the review's
    /// rows are `paged`, Next Page takes the place of Add More Inputs…,
    /// which comes first here instead. The review keeps three actions at
    /// most, and so does each page of these (#502).
    fn option_items(&self, paged: bool) -> Vec<(&'static str, char, Choice)> {
        let Some(plan) = &self.inputs else {
            return Vec::new();
        };
        let can_choose_destination = self.can_choose_destination();
        let rar = self.rar().is_some();
        let mut items = Vec::new();
        if paged {
            items.push(("Add More Inputs…", 'A', Choice::More));
        }
        // Create Archive writes to the folder of the preset.
        if can_choose_destination && self.preset_destination().is_some() {
            items.push(("Choose Destination…", 'D', Choice::Destination));
        }
        // The folder panel of Separate Outputs has no type list, so the
        // type of each output is chosen here (#379).
        if plan.separate() {
            items.push(("Format…", 'F', Choice::SeparateFormats(0)));
        }
        if (can_choose_destination || !rar) && self.options_step().is_some() {
            items.push(("Compression…", 'C', Choice::Compression));
        }
        if can_choose_destination && self.options.format.encrypts() {
            items.push(("Password…", 'P', Choice::Passwords));
        }
        if can_choose_destination && rar {
            items.push(("Volumes…", 'V', Choice::VolumeSizes(0)));
            items.push(("Recovery…", 'R', Choice::RarRecovery));
        } else if can_choose_destination
            && self.edition().has(EditionFeature::ProtectedArchives)
            && !self.options.format.volume_kinds().is_empty()
        {
            items.push(("Volumes…", 'V', Choice::VolumeSizes(0)));
        }
        if !self.options.format.encrypts() && self.password_problem().is_some() {
            items.push(("No Password", 'P', Choice::Password(None)));
        }
        // One ZIP per Input starts with ZIPs, and Format… then chooses
        // another type; combining always writes one ZIP. The write limits
        // apply to ZIPs only.
        let zip = self.options.format == CreateFormat::Zip;
        if !self.sources.is_empty() && (zip || plan.separate()) {
            items.push(if plan.separate() {
                ("Combine in One ZIP…", 'b', Choice::Layout)
            } else {
                ("One ZIP per Input…", 'I', Choice::Layout)
            });
        }
        if zip {
            items.push((ZIP_WRITE_LIMITS, 'L', Choice::Limits));
        }
        if self
            .preset_plan()
            .is_some_and(|plan| !plan.after.is_empty())
        {
            items.push(if self.nothing_after {
                ("Run Actions Afterward", 'S', Choice::After(true))
            } else {
                ("Skip Actions Afterward", 'S', Choice::After(false))
            });
        }
        items
    }
}

/// The first question of a type's method and level, or None when the type
/// has nothing to choose: Store or Deflate for a ZIP, LZMA2 or Store for a
/// 7z, RAR 5 or RAR 4, a TAR's header format, and a stream's levels.
fn first_step(format: PanelFormat) -> Option<Step> {
    match format {
        PanelFormat::Zip => Some(Step::Compression),
        PanelFormat::Cab | PanelFormat::Wim => None,
        PanelFormat::SevenZip => Some(Step::SevenZipCompression(false)),
        PanelFormat::SevenZipSfx => Some(Step::SevenZipCompression(true)),
        PanelFormat::Rar => Some(Step::RarFormat),
        PanelFormat::Tar(compression) => Some(Step::TarFormat(compression)),
        PanelFormat::Stream(format) => {
            let levels = format.levels()?;
            (levels.start() != levels.end()).then(|| {
                Step::StreamLevel(
                    format,
                    default_offset(&levels, format.default_level().unwrap_or(0)),
                )
            })
        }
    }
}

/// The types of New Archive's save panel: ZIP, 7z, with `self_extracting`
/// a self-extracting 7z, RAR, CAB and WIM, the TARs, and for one file the
/// single-file formats.
fn panel_formats(single_file: bool, self_extracting: bool) -> Vec<PanelFormat> {
    let mut formats = vec![PanelFormat::Zip, PanelFormat::SevenZip];
    if self_extracting {
        formats.push(PanelFormat::SevenZipSfx);
    }
    formats.extend([PanelFormat::Rar, PanelFormat::Cab, PanelFormat::Wim]);
    formats.extend(TAR_COMPRESSION.into_iter().map(PanelFormat::Tar));
    if single_file {
        formats.extend(STREAM_FORMATS.into_iter().map(PanelFormat::Stream));
    }
    formats
}

/// `formats` as the panel lists them, with `current` selected, or the
/// first when the panel does not offer it. `input` is the name of the one
/// file a single-file type compresses.
fn save_formats(
    formats: &[PanelFormat],
    current: PanelFormat,
    input: Option<String>,
) -> SaveFormats {
    SaveFormats {
        label: "Format:".into(),
        formats: formats
            .iter()
            .enumerate()
            .map(|(index, format)| SaveFormat {
                name: format.name(),
                extension: format.extension().into(),
                separated: index > 0 && formats[index - 1].group() != format.group(),
            })
            .collect(),
        selected: formats
            .iter()
            .position(|format| *format == current)
            .unwrap_or(0),
        input,
    }
}

impl NewArchive {
    /// The name of the one file the plan is made of, which the save panel
    /// keeps before a single-file type's suffix: Notes.tar.gz for a gzip
    /// file of Notes.tar.
    fn input_name(&self) -> Option<String> {
        self.single_file()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
    }

    /// The types the save panel offers for the reviewed plan: ZIP, 7z, RAR
    /// and the TARs, and for one file the single-file formats as well.
    pub(super) fn panel_formats(&self) -> Vec<PanelFormat> {
        let mut formats =
            panel_formats(self.single_file().is_some(), self.writes_self_extracting());
        formats.retain(|format| self.edition().creates(format.default_format()));
        formats
    }

    /// The save panel's title, suggested name, folder and types. One file
    /// is named after itself, as Finder's Compress names it, so its name
    /// survives in a stream, which stores none; more inputs are Untitled.
    /// After the panel changed the type, it opens with the name and folder
    /// chosen there.
    pub(super) fn destination_request(&self) -> (String, String, Option<PathBuf>, SaveFormats) {
        let current = PanelFormat::of(self.options.format);
        let offered = self.panel_formats();
        let suggestion = self.preset_plan().and_then(|plan| plan.suggested_name);
        // Keep the entire patterned stem, even if it ends in a suffix
        // recognizable by the chooser, such as the .tar of Weekly-Notes.tar.
        let input = suggestion
            .as_deref()
            .and_then(|name| name.strip_suffix(current.extension()))
            .and_then(|stem| stem.strip_suffix('.'))
            .map(str::to_owned)
            .or_else(|| self.input_name());
        let formats = save_formats(&offered, current, input.clone());
        let (name, directory) = match &self.panel_destination {
            // The suffix of any type is replaced, also of a single-file
            // format the panel no longer offers once more inputs are added.
            Some(path) => {
                let every = panel_formats(true, self.writes_self_extracting());
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (
                    save_formats(&every, current, input).name_with_suffix(
                        &name,
                        every
                            .iter()
                            .position(|format| *format == current)
                            .unwrap_or(0),
                    ),
                    path.parent().map(Path::to_path_buf),
                )
            }
            // The suffix is added, so Notes.tar keeps its .tar in
            // Notes.tar.gz.
            None => (
                suggestion.unwrap_or_else(|| {
                    format!(
                        "{}.{}",
                        self.single_file()
                            .and_then(Path::file_name)
                            .map_or_else(|| "Untitled".into(), |name| name.to_string_lossy()),
                        current.extension()
                    )
                }),
                None,
            ),
        };
        (platform_case("Create Archive"), name, directory, formats)
    }

    /// What the progress line calls the output.
    pub(super) fn output_name(&self) -> &'static str {
        match self.options.format {
            CreateFormat::Zip => "ZIP",
            CreateFormat::Cab => "CAB archive",
            CreateFormat::Wim(_) => "WIM image",
            CreateFormat::Stream(stream) => stream.format.name(),
            CreateFormat::Rar(_) => "RAR archive",
            CreateFormat::SevenZip(sevenz) if sevenz.self_extracting => "self-extracting archive",
            CreateFormat::SevenZip(_) => "7z archive",
            CreateFormat::Tar(_) => "TAR archive",
        }
    }

    pub(super) fn planning(&self) -> bool {
        self.step == Step::Planning
    }

    pub(super) fn checking(&self) -> bool {
        self.step == Step::Checking
    }

    pub(super) fn writing(&self) -> bool {
        self.step == Step::Writing
    }

    /// The queued job that writes it.
    pub(super) fn job(&self) -> Option<arcforge_core::jobs::JobId> {
        self.job.filter(|_| self.writing())
    }

    pub(super) fn alert_open(&self) -> bool {
        self.alert.is_some()
    }

    pub(super) fn password_prompt_open(&self) -> bool {
        self.password_prompt.is_some()
    }

    fn offer(&self, appearance: Appearance, scroll: bool) -> Option<(NativeAlert, Vec<Choice>)> {
        if self.step == Step::WriteLimits {
            let (alert, alternatives) = write_limits_alert(self.write_profile, appearance);
            return Some((alert, alternatives.map(Choice::UseLimits).into()));
        }
        let mut details = None;
        let mut warning = false;
        let mut dismiss = Dismiss::Cancel;
        let page_size = review_page_size(scroll);
        let levels = [
            "Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7", "Level 8",
            "Level 9",
        ];
        let (question, detail, actions) = match self.step {
            Step::Sources => {
                let settings = match (&self.preset, self.sevenz()) {
                    (Some(preset), _) => {
                        let (method, kind) = self.settings();
                        format!("{} · {method} · {kind}", preset.title())
                    }
                    (None, Some(options)) => format!("7z · {}", options.summary()),
                    (None, None) => format!("ZIP write limits · {}", write_profile_summary(self.write_profile)),
                };
                let mut detail = format!(
                    "{} selected. Add files or folders, then review the archive contents.\n{settings}",
                    super::counted(self.sources.len() as u64, "item", "items"),
                );
                if let Some(problem) = &self.problem {
                    warning = true;
                    let _ = write!(detail, "\n\n{problem}");
                }
                // Three actions at most (#502). A plan the ZIP write limits
                // refused needs other limits before it is reviewed again;
                // otherwise the limits are in the ZIP review's Options… and
                // in the Archive menu.
                let add_files = ("Add Files…", 'F', Choice::Pick(false));
                let add_folders = ("Add Folders…", 'o', Choice::Pick(true));
                let actions = if self.limits_refused {
                    vec![(ZIP_WRITE_LIMITS, 'L', Choice::Limits), add_files, add_folders]
                } else {
                    vec![add_files, add_folders, ("Review Contents…", 'R', Choice::Plan)]
                };
                ("New Archive", detail, actions)
            }
            Step::Review => {
                let plan = self.inputs.as_ref()?;
                let summary = self.summary;
                warning = summary.skipped > 0 || self.problem.is_some();
                let stream = self.stream();
                let rar = self.rar();
                let sevenz = self.sevenz();
                let tar = self.tar();
                let (compression, size) = self.settings();
                let encryption = self
                    .encryption_line()
                    .map_or_else(String::new, |line| format!("{line}\n"));
                let volumes = self
                    .volumes_line()
                    .map_or_else(String::new, |line| format!("{line}\n"));
                let mut detail = format!(
                    "{} · {} · {compression} · {size}\n{volumes}{encryption}{}",
                    super::counted(summary.added as u64, "entry", "entries"),
                    super::format_bytes(summary.bytes),
                    if summary.skipped == 0 { String::new() } else {
                        format!("{} will be skipped.", super::counted(summary.skipped as u64, "item", "items"))
                    },
                );
                detail.truncate(detail.trim_end().len());
                if let Some(options) = self.sevenz()
                    && (options.dictionary_size.is_some() || options.threads.is_some() || options.solid_block_size.is_some())
                    && let Some(plan) = self.options.compression_plan()
                {
                    let _ = write!(detail, "\n{}", plan.description());
                }
                if let Some(preset) = self.preset_lines() {
                    let _ = write!(detail, "\n\n{preset}");
                }
                // The ZIP write limits do not apply to one compressed file: it
                // has no time or size limit, shows progress and stops when
                // cancelled.
                if stream.is_some() {
                    let _ = write!(detail, "\n\n{}", STREAM_CREATE_POLICY.summary);
                } else if let Some(rar) = rar {
                    // Nor to a RAR archive, for the same reasons.
                    let _ = write!(detail, "\nNo time or size limit · progress is shown and Stop cancels\n\n{}", RAR_CREATE_POLICY.summary);
                    if let Some(text) = rar.warning() {
                        warning = true;
                        let _ = write!(detail, "\n\n{text}");
                    }
                    // A refused check says the same as its problem below.
                    if let Some(text) = rar.encryption_problem(self.encryption.is_some())
                        && self.problem.is_none()
                    {
                        warning = true;
                        let _ = write!(detail, "\n\n{text}");
                    }
                } else if sevenz.is_some() {
                    // Nor to a 7z archive.
                    let _ = write!(detail, "\nNo time or size limit · progress is shown and Stop cancels\n\n{}", SEVENZ_CREATE_POLICY.summary);
                } else if self.options.format == CreateFormat::Cab {
                    #[cfg(not(arcforge_variant = "unpacker-free"))]
                    let _ = write!(detail, "\n\n{}", CAB_CREATE_POLICY.summary);
                } else if matches!(self.options.format, CreateFormat::Wim(_)) {
                    // Nor to a WIM.
                    let _ = write!(detail, "\nNo time or size limit · progress is shown and Stop cancels\n\n{}", WIM_CREATE_POLICY.summary);
                } else if let Some(tar) = tar {
                    // Nor to a TAR; each variant says what it holds.
                    let _ = write!(detail, "\nNo time or size limit · progress is shown and Stop cancels\n\n{}", tar.variant.create_policy().summary);
                } else {
                    let _ = write!(detail, "\nZIP write limits · {}", write_profile_summary(self.write_profile));
                    if let Some(policy) = plan.metadata_policy() {
                        let _ = write!(detail, "\n\n{}", policy.summary);
                    }
                }
                match (plan.separate(), stream) {
                    (false, _) => {}
                    (true, None) => detail.push_str("\n\nEach ZIP is verified and saved separately. If the operation stops, the ZIPs already saved stay in the destination folder."),
                    (true, Some(stream)) => {
                        let name = stream.format.name();
                        let _ = write!(detail, "\n\nEach {name} file is verified and saved separately. If the operation stops, the files already saved stay in the destination folder.");
                        // The rows show each folder as skipped; say why
                        // and how to keep it (#379).
                        if plan.skips_folders() {
                            // The button's own words, cased as it is.
                            let zip = platform_case(separate_format_action(BatchOutput::Zip).0);
                            let _ = write!(detail, "\n\nA selected folder is skipped: each {name} file holds one file. Choose {zip} in Options…, Format… to include folders.");
                        }
                    }
                }
                // Links stored as tar stores them, which ArcForge's own
                // extraction refuses or which point to nothing here.
                let links = plan.link_warnings();
                if !links.is_empty() && (plan.separate() || self.options.format.stores_links()) {
                    warning = true;
                    let _ = write!(detail, "\n\n{}", link_warning_text(&links));
                }
                if let Some(problem) = self.password_problem() {
                    warning = true;
                    detail.push_str("\n\n");
                    detail.push_str(&problem);
                }
                if let Some(problem) = &self.problem {
                    let _ = write!(detail, "\n\n{problem}");
                }
                let pages = plan.rows(&summary).div_ceil(page_size).max(1);
                if pages > 1 {
                    let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
                }
                let zip = self.options.format == CreateFormat::Zip;
                let rows = plan.review_page(self.page * page_size, page_size, scroll, zip);
                if scroll {
                    details = (!rows.is_empty()).then_some(rows);
                } else if !rows.is_empty() {
                    let _ = write!(detail, "\n\n{rows}");
                }
                // The review asks one question (#502): its destination, Add
                // More Inputs… (or the next page of rows, where they are
                // paged), and the type's settings behind Options….
                let mut actions = Vec::new();
                if self.can_choose_destination() && self.preset_destination().is_some() {
                    actions.push((
                        match (summary.problems == 0, plan.separate()) {
                            (false, _) => "Create with Eligible Items",
                            (true, false) => "Create Archive",
                            (true, true) => "Create Archives",
                        },
                        'C',
                        Choice::Create,
                    ));
                } else if self.can_choose_destination() {
                    actions.push((
                        match (summary.problems == 0, plan.separate()) {
                            (false, _) => "Use Eligible Items…",
                            (true, false) => "Choose Destination…",
                            (true, true) => "Choose Destination Folder…",
                        },
                        if summary.problems == 0 { 'D' } else { 'E' },
                        Choice::Destination,
                    ));
                }
                if pages > 1 {
                    let (label, key) = if self.page + 1 == pages { ("First Page", 'F') } else { ("Next Page", 'N') };
                    actions.push((label, key, Choice::Page((self.page + 1) % pages)));
                } else {
                    actions.push(("Add More Inputs…", 'M', Choice::More));
                }
                // One setting opens at once; more open their own page.
                let settings = self.option_items(pages > 1);
                match settings.as_slice() {
                    [] => {}
                    [(_, _, choice)] => actions.push(("Options…", 'O', *choice)),
                    _ => actions.push(("Options…", 'O', Choice::OptionsPage(0))),
                }
                let title = if plan.separate() {
                    if stream.is_some() {
                        "Review New Compressed Files"
                    } else {
                        "Review New ZIP Archives"
                    }
                } else {
                    match self.options.format {
                        CreateFormat::Zip => "Review New ZIP Archive",
                        CreateFormat::Cab => "Review New CAB Archive",
                        CreateFormat::Wim(_) => "Review New WIM Image",
                        CreateFormat::Stream(_) => "Review New Compressed File",
                        CreateFormat::Rar(_) => "Review New RAR Archive",
                        CreateFormat::SevenZip(sevenz) if sevenz.self_extracting => {
                            "Review New Self-Extracting Archive"
                        }
                        CreateFormat::SevenZip(_) => "Review New 7z Archive",
                        CreateFormat::Tar(_) => "Review New TAR Archive",
                    }
                };
                (title, detail, actions)
            }
            Step::Options(offset) => {
                let items = self.option_items(self.review_pages(page_size) > 1);
                let (page, next) = level_page(items.len() as u32, offset);
                let mut actions: Vec<_> =
                    page.filter_map(|index| items.get(index as usize).copied()).collect();
                if let Some(next) = next {
                    actions.push(("More Options…", 'M', Choice::OptionsPage(next)));
                }
                let (compression, size) = self.settings();
                let mut detail = format!("{compression} · {size}");
                if let Some(volumes) = self.volumes_line() {
                    let _ = write!(detail, "\n{volumes}");
                }
                if let Some(encryption) = self.encryption_line() {
                    let _ = write!(detail, "\n{encryption}");
                }
                if self.options.format == CreateFormat::Zip {
                    let _ = write!(detail, "\nZIP write limits · {}", write_profile_summary(self.write_profile));
                }
                detail.push_str("\n\nThe review shows the new settings before anything is written.");
                let title = match self.options.format {
                    CreateFormat::Zip => "ZIP Options",
                    CreateFormat::Cab => "CAB Options",
                    CreateFormat::Wim(_) => "WIM Options",
                    CreateFormat::Stream(_) => "Compression Options",
                    CreateFormat::Rar(_) => "RAR Options",
                    CreateFormat::SevenZip(sevenz) if sevenz.self_extracting => {
                        "Self-Extracting Archive Options"
                    }
                    CreateFormat::SevenZip(_) => "7z Options",
                    CreateFormat::Tar(_) => "TAR Options",
                };
                (title, detail, actions)
            }
            Step::BatchResult => {
                let result = self.batch_result.as_ref()?;
                let pages = result.paths.len().div_ceil(page_size).max(1);
                let rows = result.paths.iter().skip(self.page * page_size).take(page_size)
                    .map(|path| if scroll { escape_display(path) } else { native_path::bounded(Path::new(path)) })
                    .collect::<Vec<_>>().join("\n");
                let mut detail = result.message.clone();
                warning = result.warning;
                if scroll {
                    details = Some(rows);
                } else {
                    let _ = write!(detail, "\n\n{rows}");
                }
                let actions = if pages > 1 {
                    let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
                    let (label, key) = if self.page + 1 == pages { ("First Page", 'F') } else { ("Next Page", 'N') };
                    vec![(label, key, Choice::Page((self.page + 1) % pages))]
                } else { Vec::new() };
                dismiss = Dismiss::Ok;
                (result.title, detail, actions)
            }
            // Two types to a page beside Other Formats…, as the levels are
            // paged, so the alert keeps three buttons at most (#502).
            Step::SeparateFormat(offset) => {
                let (page, next) = level_page(SEPARATE_FORMATS.len() as u32, offset);
                let mut actions: Vec<_> = page
                    .map(|index| {
                        let output = SEPARATE_FORMATS[index as usize];
                        let (label, key) = separate_format_action(output);
                        (label, key, Choice::SeparateFormat(output))
                    })
                    .collect();
                if let Some(next) = next {
                    actions.push(("Other Formats…", 'O', Choice::SeparateFormats(next)));
                }
                (
                    "Output Format",
                    "Each selected item becomes a file of its own. A ZIP archive holds a file or a folder. gzip, XZ, Zstandard, bzip2, lzip, Brotli and zlib compress one file each, so a selected folder is skipped.".into(),
                    actions,
                )
            }
            Step::Compression => (
                "Compression Method",
                "Store copies files at their original size. Deflate compresses files using ZIP's standard method.".into(),
                vec![("Deflate…", 'D', Choice::Levels(default_offset(&(1..=9), 6))), ("Store", 'S', Choice::Store)],
            ),
            Step::StreamLevel(format, offset) => {
                let levels = format.levels()?;
                let count = levels.end() - levels.start() + 1;
                let (page, next) = level_page(count, offset);
                let mut actions: Vec<_> = page
                    .map(|index| {
                        let level = levels.start() + index;
                        (
                            STREAM_LEVELS[level as usize],
                            char::from_digit(level % 10, 10).unwrap_or('0'),
                            Choice::StreamLevel(format, level),
                        )
                    })
                    .collect();
                if let Some(next) = next {
                    actions.push(("Other Levels…", 'O', Choice::StreamLevels(format, next)));
                }
                let question = match format {
                    StreamFormat::Gzip => "gzip Level",
                    StreamFormat::Xz => "XZ Level",
                    StreamFormat::Bzip2 => "bzip2 Level",
                    StreamFormat::Lzip => "lzip Level",
                    StreamFormat::Brotli => "Brotli Level",
                    StreamFormat::Zlib => "zlib Level",
                    StreamFormat::Zstd => "Zstandard Level",
                    _ => "Compression Level",
                };
                (question, stream_level_detail(format), actions)
            }
            Step::SevenZipTarget(options) => (
                "Which processor will run the archive?",
                "Choose Arm64 for Windows on Arm, including Windows 10. Choose x64 for PCs with Intel or AMD processors. Windows 11 on Arm can also run the x64 version using emulation.".into(),
                vec![
                    ("Arm64",'A', Choice::SevenZipTarget(SevenZipWriteOptions { sfx_x64:false, ..options })),
                    ("x64",'X', Choice::SevenZipTarget(SevenZipWriteOptions {sfx_x64:true,..options})),
                ],
            ),
            Step::SevenZipCompression(self_extracting) => {
                let mut detail = "LZMA2 compresses the files. Store keeps their original sizes. Set the dictionary, threads and solid blocks in a creation preset. ArcForge writes a single 7z volume.".to_owned();
                if self_extracting {
                    detail.push_str(" The archive is a program for Windows: run, it extracts its files into a new folder beside itself, and it has no password.");
                }
                (
                    "7z Compression",
                    detail,
                    vec![
                        ("LZMA2", 'L', Choice::SevenZipLevel(SEVENZ_DEFAULT_LEVEL, self_extracting)),
                        ("Store", 'S', Choice::SevenZipLevel(0, self_extracting)),
                    ],
                )
            }
            Step::RarFormat => (
                "RAR Format",
                "RAR 5 compresses better and checks files with a stronger checksum. RAR 5 and later, 7-Zip and current archive managers read it. Choose RAR 4 for older readers.".into(),
                RarVersion::ALL
                    .iter()
                    .map(|&version| {
                        let (label, key) = match version {
                            RarVersion::Rar5 => ("RAR 5…", '5'),
                            RarVersion::Rar4 => ("RAR 4…", '4'),
                        };
                        (label, key, Choice::RarVersion(version))
                    })
                    .collect(),
            ),
            Step::RarLevel(version, offset) => {
                // RAR's levels, then Smallest for RAR 5, two to a page.
                let levels = RarWriteOptions::levels(version);
                let count = levels.end() - levels.start() + 1;
                let (page, next) = level_page(u32::from(count), u32::from(offset));
                let mut actions: Vec<_> = page
                    .map(|index| {
                        let level = levels.start() + index as u8;
                        let (label, key) = match level {
                            RAR_SMALLEST_LEVEL => (RAR_SMALLEST_CHOICE, 'S'),
                            _ => (
                                RarWriteOptions::level_name(level).unwrap_or("Level"),
                                match level {
                                    0 => 'S',
                                    1 => 'F',
                                    2 => 'a',
                                    3 => 'N',
                                    4 => 'G',
                                    _ => 'B',
                                },
                            ),
                        };
                        (label, key, Choice::RarLevel(version, level))
                    })
                    .collect();
                if let Some(next) = next {
                    actions.push(("Other Levels…", 'O', Choice::RarLevels(version, next as u8)));
                }
                let mut detail = format!(
                    "Store copies files at their original size. Fastest to Best trade speed for smaller archives; {}, RAR's default, suits most files.",
                    RarWriteOptions::level_name(RAR_DEFAULT_LEVEL).unwrap_or("Normal")
                );
                if levels.contains(&RAR_SMALLEST_LEVEL) {
                    detail.push_str(" Smallest packs a little smaller than Best and takes several times as long.");
                }
                (
                    match version {
                        RarVersion::Rar5 => "RAR 5 Level",
                        RarVersion::Rar4 => "RAR 4 Level",
                    },
                    detail,
                    actions,
                )
            }
            Step::RarSolid(version, level) => {
                let mut detail = "A solid archive compresses the files together, so similar files take less space. Opening or extracting one file then decodes the files before it.".to_owned();
                if let Some(text) = (RarWriteOptions {
                    version,
                    level,
                    solid: true,
                    ..RarWriteOptions::default()
                })
                .warning() {
                    warning = true;
                    let _ = write!(detail, "\n\n{text}");
                }
                (
                    "Solid Compression",
                    detail,
                    vec![
                        ("Not Solid", 'N', Choice::RarSolid(version, level, false)),
                        ("Solid", 'S', Choice::RarSolid(version, level, true)),
                    ],
                )
            }
            Step::Volumes(first) => {
                // One file, then each size, two to a page.
                let sizes = std::iter::once((None, "One File"))
                    .chain(
                        self.options
                            .format
                            .suggested_volume_sizes(self.volume_kind())
                            .map(|(size, label)| (Some(size), label)),
                    )
                    .collect::<Vec<_>>();
                let (page, next) = level_page(sizes.len() as u32, first as u32);
                let mut actions: Vec<_> = page
                    .map(|index| {
                        let (size, label) = sizes[index as usize];
                        let key = match size {
                            None => 'O',
                            Some(100_000_000) => '1',
                            Some(700_000_000) => '7',
                            Some(1_000_000_000) => 'G',
                            Some(4_700_000_000) => 'D',
                            Some(25_000_000_000) => 'B',
                            Some(_) => '4',
                        };
                        (label, key, Choice::VolumeSize(size))
                    })
                    .collect();
                if let Some(next) = next {
                    actions.push(("Other Sizes…", 'S', Choice::VolumeSizes(next as usize)));
                }
                let names = match (self.options.format, self.volume_kind()) {
                    (CreateFormat::Rar(rar), _) if rar.version == RarVersion::Rar4 => {
                        "Archive.rar, Archive.r00, Archive.r01 and on".to_owned()
                    }
                    (CreateFormat::Rar(_), _) => {
                        "Archive.part01.rar, Archive.part02.rar and on".to_owned()
                    }
                    (_, VolumeKind::Native) => {
                        "Archive.z01, Archive.z02 and on, and Archive.zip for the last one".to_owned()
                    }
                    (format, VolumeKind::Numbered) => {
                        let suffix = format.extension();
                        format!("Archive.{suffix}.001, Archive.{suffix}.002 and on")
                    }
                };
                (
                    "Volumes",
                    format!(
                        "A volume set splits the archive into files of at most the chosen size, named {names}. Extracting needs every volume. ArcForge writes and checks the whole set before any volume appears in the folder; if that fails or you cancel, no volume is left, and a file that is already there is not replaced."
                    ),
                    actions,
                )
            }
            Step::RarRecoveryRecord(first) => {
                let rar4_set = self
                    .rar()
                    .is_some_and(|rar| rar.version == RarVersion::Rar4 && rar.volume_size.is_some());
                let mut choices = vec![("No Recovery Record", 'N', Choice::RarRecoveryRecord(None))];
                let detail = if rar4_set {
                    RAR4_RECOVERY_RECORD_VOLUMES.to_owned()
                } else {
                    choices.extend(RAR_RECOVERY_RECORDS.iter().map(|&percent| {
                        let (label, key) = match percent {
                            3 => ("3%", '3'),
                            5 => ("5%", '5'),
                            _ => ("10%", '1'),
                        };
                        (label, key, Choice::RarRecoveryRecord(Some(percent)))
                    }));
                    format!(
                        "A recovery record repairs damage of up to about its size with {}, as RAR repairs it. 3%, RAR's default, suits most archives; more protects against more damage and makes the archive that much larger. Each volume of a set gets its own.",
                        super::recovery::repair_menu_path()
                    )
                };
                let (page, next) = level_page(choices.len() as u32, first);
                let mut actions: Vec<_> = page.map(|index| choices[index as usize]).collect();
                if let Some(next) = next {
                    actions.push(("Other Percentages…", 'O', Choice::RarRecoveryRecords(next)));
                }
                ("Recovery Record", detail, actions)
            }
            Step::RarRecoveryVolumes(first) => {
                let mut choices = vec![("No Recovery Volumes", 'N', Choice::RarRecoveryVolumes(None))];
                choices.extend(RAR_RECOVERY_VOLUMES.iter().map(|&percent| {
                    let (label, key) = match percent {
                        10 => ("10% of the Volumes", '1'),
                        30 => ("30% of the Volumes", '3'),
                        _ => ("50% of the Volumes", '5'),
                    };
                    (label, key, Choice::RarRecoveryVolumes(Some(percent)))
                }));
                let (page, next) = level_page(choices.len() as u32, first);
                let mut actions: Vec<_> = page.map(|index| choices[index as usize]).collect();
                if let Some(next) = next {
                    actions.push(("Other Percentages…", 'O', Choice::RarRecoveryVolumeShares(next)));
                }
                (
                    "Recovery Volumes",
                    format!(
                        "Recovery volumes are files named Archive.part01.rev and on, written beside the set. Each one rebuilds one missing or damaged volume with {}, as RAR rebuilds them, so 10% of 20 volumes rebuilds any 2.",
                        super::recovery::rebuild_menu_path()
                    ),
                    actions,
                )
            }
            Step::PasswordChoice => {
                let mut actions = vec![
                    ("No Password", 'N', Choice::Password(None)),
                    ("Encrypt Files…", 'F', Choice::Password(Some(false))),
                ];
                let names = if self.options.format.encrypts_names() {
                    actions.push(("Encrypt Files and Names…", 'a', Choice::Password(Some(true))));
                    "Encrypting the names as well hides the list of files, so the archive opens only with the password."
                } else {
                    "Their names, sizes and dates stay readable, because a ZIP archive cannot hide them."
                };
                (
                    "Password Protection",
                    format!(
                        "A password encrypts the files' contents. {names} ArcForge does not keep the password, and a forgotten one cannot be recovered."
                    ),
                    actions,
                )
            }
            Step::TarFormat(compression) => {
                // A compressed TAR asks for its level next.
                let more = compression
                    .and_then(StreamFormat::levels)
                    .is_some_and(|levels| levels.start() != levels.end());
                (
                    "TAR Format",
                    "PAX keeps long names, large files and extended attributes; GNU tar, bsdtar and 7-Zip read it. GNU suits older GNU tar. USTAR is the oldest common format: names up to 255 bytes and files up to 8 GiB.".into(),
                    [TarVariant::Pax, TarVariant::Gnu, TarVariant::Ustar]
                        .into_iter()
                        .map(|variant| {
                            let (label, key) = match (variant, more) {
                                (TarVariant::Pax, true) => ("PAX…", 'P'),
                                (TarVariant::Pax, false) => ("PAX", 'P'),
                                (TarVariant::Gnu, true) => ("GNU…", 'G'),
                                (TarVariant::Gnu, false) => ("GNU", 'G'),
                                (TarVariant::Ustar, true) => ("USTAR…", 'U'),
                                (TarVariant::Ustar, false) => ("USTAR", 'U'),
                            };
                            (label, key, Choice::TarVariant(variant, compression))
                        })
                        .collect(),
                )
            }
            Step::TarLevel(variant, format, offset) => {
                let levels = format.levels()?;
                let count = levels.end() - levels.start() + 1;
                let (page, next) = level_page(count, offset);
                let mut actions: Vec<_> = page
                    .map(|index| {
                        let level = levels.start() + index;
                        (
                            STREAM_LEVELS[level as usize],
                            char::from_digit(level % 10, 10).unwrap_or('0'),
                            Choice::TarLevel(variant, format, level),
                        )
                    })
                    .collect();
                if let Some(next) = next {
                    actions.push(("Other Levels…", 'O', Choice::TarLevels(variant, format, next)));
                }
                ("Compression Level", stream_level_detail(format), actions)
            }
            Step::Level(offset) => {
                let (page, next) = level_page(9, offset);
                let mut actions: Vec<_> = page
                    .map(|index| {
                        let level = index as u8 + 1;
                        (levels[usize::from(level) - 1], char::from(b'0' + level), Choice::Level(level))
                    })
                    .collect();
                if let Some(next) = next {
                    actions.push(("Other Levels…", 'O', Choice::Levels(next)));
                }
                ("Deflate Level", "Level 1 is fastest. Level 6 is the default. Level 9 favors smaller archives.".into(), actions)
            }
            Step::Size(compression) => (
                "ZIP Compatibility",
                "Use ZIP64 when classic ZIP fields are too small, or require classic ZIP for older tools.".into(),
                vec![("Automatic", 'A', Choice::Size(compression, ZipSizeMode::AllowZip64)),
                    ("Classic ZIP", 'C', Choice::Size(compression, ZipSizeMode::Classic))],
            ),
            _ => return None,
        };
        let alert = NativeAlert {
            question: platform_case(question),
            detail,
            details,
            actions: actions
                .iter()
                .map(|(label, access_key, _)| AlertAction {
                    label: platform_case(label).into(),
                    access_key: *access_key,
                })
                .collect(),
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: if warning {
                AlertKind::Warning
            } else {
                AlertKind::Question
            },
            dismiss,
            appearance,
        };
        #[cfg(test)]
        super::alert_inventory::record_offered(&alert, scroll);
        Some((
            alert,
            actions.into_iter().map(|(_, _, choice)| choice).collect(),
        ))
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Limits,
    UseLimits(ZipWriteProfile),
    Pick(bool),
    Plan,
    Layout,
    More,
    Page(usize),
    /// The page of the reviewed type's settings from this offset.
    OptionsPage(u32),
    /// The reviewed type's method and level.
    Compression,
    Store,
    Levels(u32),
    Level(u8),
    Size(CreateCompression, ZipSizeMode),
    StreamLevels(StreamFormat, u32),
    StreamLevel(StreamFormat, u32),
    /// LZMA2 at this level, or Store at 0, for a self-extracting archive
    /// or not.
    SevenZipLevel(u8, bool),
    SevenZipTarget(SevenZipWriteOptions),
    RarVersion(RarVersion),
    RarLevels(RarVersion, u8),
    RarLevel(RarVersion, u8),
    RarSolid(RarVersion, u8, bool),
    /// Password Protection, from the review of a type that has passwords.
    Passwords,
    /// No password, or one for the files and, when `true`, their names.
    Password(Option<bool>),
    TarVariant(TarVariant, Option<StreamFormat>),
    TarLevels(TarVariant, StreamFormat, u32),
    TarLevel(TarVariant, StreamFormat, u32),
    /// Volumes, from the review: the sizes from this index.
    VolumeSizes(usize),
    /// One file, or volumes of at most this many bytes.
    VolumeSize(Option<u64>),
    /// Recovery, from the review of a RAR archive.
    RarRecovery,
    /// No recovery record, or one of this percent.
    RarRecoveryRecord(Option<u8>),
    /// No recovery volumes, or this percent of the volumes.
    RarRecoveryVolumes(Option<u8>),
    /// The next page of recovery record sizes, from this offset.
    RarRecoveryRecords(u32),
    /// The next page of recovery volume shares, from this offset.
    RarRecoveryVolumeShares(u32),
    /// The page of Separate Outputs' types from this offset.
    SeparateFormats(u32),
    /// Write each item of Separate Outputs as this.
    SeparateFormat(BatchOutput),
    Destination,
    /// Write to the folder of the preset without asking.
    Create,
    /// Whether the preset's actions run afterward.
    After(bool),
}

impl ArchiveWorkspace {
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_creation_alert(&self) -> Option<NativeAlert> {
        self.new_archive
            .as_ref()
            .filter(|creation| creation.alert_open())?
            .offer(self.appearance, self.native_input_review.is_some())
            .map(|(alert, _)| alert)
    }

    /// The settings behind the review's Options… for the readiness record.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_creation_options(&self) -> Vec<String> {
        self.new_archive
            .as_ref()
            .filter(|creation| creation.alert_open())
            .map_or_else(Vec::new, |creation| {
                creation.review_options(self.native_input_review.is_some())
            })
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_plan_creation(&mut self, input: PathBuf, context: &egui::Context) {
        self.capture_plan_inputs(vec![input], context);
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_plan_inputs(&mut self, inputs: Vec<PathBuf>, context: &egui::Context) {
        self.creation_sources_picked(Some(inputs));
        self.start_creation_plan(false, context);
    }

    /// Answer the planned ZIP review's save panel with `name` in `folder`
    /// as the type `chosen`, through the ordinary panel handler, before the
    /// review is presented; scene 56 shows the real panel. Returns whether
    /// the wizard moved on; a type the panel does not offer ends it with an
    /// error.
    #[cfg(feature = "native-capture")]
    fn capture_choose_type(
        &mut self,
        chosen: PanelFormat,
        destination: PathBuf,
        context: &egui::Context,
    ) -> bool {
        let Some(creation) = &self.new_archive else {
            return false;
        };
        if creation.step != Step::Review
            || creation.alert_open()
            || PanelFormat::of(creation.options.format) != PanelFormat::Zip
        {
            return false;
        }
        let Some(index) = creation
            .panel_formats()
            .iter()
            .position(|format| *format == chosen)
        else {
            self.cancel_new_archive();
            self.error = Some(format!(
                "The save panel did not offer the {}",
                chosen.name()
            ));
            return true;
        };
        self.creation_destination_picked(Some(destination), Some(index), context);
        true
    }

    /// Scenes 66 and 67: the one-file review's save panel chooses an XZ
    /// file named `destination`, so the XZ levels follow. Returns whether
    /// the wizard moved on.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_open_stream_levels(
        &mut self,
        destination: PathBuf,
        context: &egui::Context,
    ) -> bool {
        if self
            .new_archive
            .as_ref()
            .is_none_or(|creation| creation.single_file().is_none())
        {
            return false;
        }
        self.capture_choose_type(PanelFormat::Stream(StreamFormat::Xz), destination, context)
    }

    /// Scene 94 (#379), before either review is presented: the planned ZIP
    /// review chooses One ZIP per Input… behind its Options…; once that is
    /// planned, Format…, gzip Files and Level 6. Each answer is the action
    /// with that label in the step's own offer, so a step that no longer
    /// offers it ends the wizard with an error. Returns whether the wizard
    /// moved on.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_open_separate_streams(&mut self, context: &egui::Context) -> bool {
        let Some(creation) = &self.new_archive else {
            return false;
        };
        if creation.step != Step::Review || creation.alert_open() || self.current.is_some() {
            return false;
        }
        match (creation.separate, creation.stream()) {
            (false, _) => self.capture_walk(&["Options…", "One ZIP per Input…"], context),
            (true, None) => {
                self.capture_walk(&["Options…", "Format…", "gzip Files", "Level 6"], context)
            }
            (true, Some(_)) => return false,
        }
        true
    }

    /// Scene 72: the save panel chooses a RAR archive, then RAR 4 and
    /// Normal, before any of those alerts is presented. Each answer is the
    /// action with that label in the step's own offer, given to the
    /// ordinary choice handler, so a step that no longer offers the label
    /// ends the wizard with an error instead of taking another path.
    /// Returns whether the wizard moved on.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_open_rar_solid(
        &mut self,
        destination: PathBuf,
        context: &egui::Context,
    ) -> bool {
        if !self.capture_choose_type(PanelFormat::Rar, destination, context) {
            return false;
        }
        self.capture_walk(&["RAR 4…", "Normal"], context);
        true
    }

    /// Scene 93: the RAR review scene 72's Solid leads to opens its
    /// Options… before it is presented; the observer cancels them, and
    /// scene 73 shows the review. Returns whether the wizard moved on.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_open_rar_options(&mut self, context: &egui::Context) -> bool {
        if !self.capture_holds_rar_review() {
            return false;
        }
        self.capture_walk(&["Options…"], context);
        true
    }

    /// Scenes 89 to 91 (#83), before the review is presented again: from
    /// the planned ZIP review, a RAR archive in the save panel, then RAR 5,
    /// Normal and Not Solid; once the RAR review is planned, 100 MB volumes
    /// and Recovery…, both behind the review's Options…; after the
    /// observer cancels the Recovery Record step, Recovery… and 3%; after
    /// it cancels the Recovery Volumes step, end New Archive. The state
    /// decides, so an answer that arrives before or after the next scene
    /// starts takes the same path. Returns whether the wizard moved on.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_open_rar_recovery(
        &mut self,
        destination: PathBuf,
        context: &egui::Context,
    ) -> bool {
        let Some(creation) = &self.new_archive else {
            return false;
        };
        if creation.step != Step::Review || creation.alert_open() {
            return false;
        }
        match creation.rar() {
            None if creation.stream().is_none() => {
                if self.capture_choose_type(PanelFormat::Rar, destination, context) {
                    self.capture_walk(&["RAR 5…", "Normal", "Not Solid"], context);
                }
            }
            Some(rar) if rar.recovery_record.is_none() && rar.volume_size.is_none() => {
                self.capture_walk(
                    &["Options…", "Volumes…", "100 MB", "Options…", "Recovery…"],
                    context,
                );
            }
            Some(rar) if rar.recovery_record.is_none() => {
                self.capture_walk(&["Options…", "Recovery…", "3%"], context);
            }
            Some(rar) if rar.recovery_record.is_some() => self.cancel_new_archive(),
            _ => return false,
        }
        true
    }

    /// Whether the review the observer returned to by canceling scene 89's
    /// or 90's step waits for the next scene's walk. The observer can
    /// answer before that scene starts; presented in between, the review
    /// would be a real alert that the walk does not answer.
    /// Where scenes 56 to 58 find New Archive between two of them, with no
    /// alert, panel or job open.
    #[cfg(feature = "native-capture")]
    pub(crate) fn capture_creation_step(&self) -> Option<CaptureStep> {
        let creation = self.new_archive.as_ref()?;
        if creation.alert_open()
            || self.native_picker.is_some()
            || self.native_picker_request.is_some()
            || self.current.is_some()
        {
            return None;
        }
        match creation.step {
            Step::Review
                if creation.options.format == CreateFormat::Zip
                    && matches!(
                        creation.options.compression,
                        CreateCompression::Deflate { .. }
                    ) =>
            {
                Some(CaptureStep::DeflateReview)
            }
            Step::Size(_) => Some(CaptureStep::Compatibility),
            _ => None,
        }
    }

    /// Answer the save panel as Save does with the type it opened with.
    #[cfg(feature = "native-capture")]
    pub(crate) fn capture_answer_panel(&mut self, destination: PathBuf, context: &egui::Context) {
        let Some(creation) = &self.new_archive else {
            return;
        };
        let selected = creation.destination_request().3.selected;
        self.creation_destination_picked(Some(destination), Some(selected), context);
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_holds_rar_review(&self) -> bool {
        self.new_archive.as_ref().is_some_and(|creation| {
            creation.step == Step::Review && !creation.alert_open() && creation.rar().is_some()
        })
    }

    /// Answer each step with the action labeled `labels[n]` in the step's
    /// own offer, through the ordinary choice handler, so a step that no
    /// longer offers the label ends the wizard with an error instead of
    /// taking another path.
    #[cfg(feature = "native-capture")]
    pub(crate) fn capture_walk(&mut self, labels: &[&str], context: &egui::Context) {
        let scroll = self.native_input_review.is_some();
        for &label in labels {
            // A setting behind Options… can be on a later page of them.
            for _ in 0..4 {
                let offered = self
                    .new_archive
                    .as_ref()
                    .and_then(|creation| creation.offer(self.appearance, scroll));
                let find = |text: &str| {
                    let (alert, choices) = offered.as_ref()?;
                    let index = alert
                        .actions
                        .iter()
                        .position(|action| action.label == platform_case(text))?;
                    Some((index, *choices.get(index)?))
                };
                let (found, answer) = match find(label) {
                    Some(answer) => (true, answer),
                    None => match find("More Options…") {
                        Some(answer) => (false, answer),
                        None => {
                            self.cancel_new_archive();
                            self.error = Some(format!("New Archive did not offer {label}"));
                            return;
                        }
                    },
                };
                let (index, choice) = answer;
                self.answer_creation_alert(NativeAlertAnswer::Action(index), Some(choice), context);
                if found {
                    break;
                }
            }
        }
    }

    /// New Archive with the preset of `choice`, or with the default one. A
    /// preset that cannot be used opens in its window instead.
    pub(super) fn request_new_archive(
        &mut self,
        choice: Option<PresetChoice>,
        context: &egui::Context,
    ) {
        if !self.has(arcforge_core::EditionFeature::Creating) {
            return;
        }
        self.preset_left_out = None;
        let Ok(preset) = self.creation_preset(choice) else {
            return;
        };
        self.next_preset = preset;
        self.request_transition(super::lifecycle::Transition::NewArchive, context);
    }

    /// Start the ordinary creation review with a file manager's selection.
    /// The desktop gives this request an empty, idle archive workspace.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub fn new_archive_from_files(&mut self, paths: Vec<PathBuf>, context: &egui::Context) {
        if !paths.is_empty() && self.document.is_none() && self.workspace_idle() {
            self.request_new_archive(None, context);
            self.creation_sources_picked(Some(paths));
        }
    }

    pub(super) fn begin_new_archive(&mut self) {
        if !self.has(arcforge_core::EditionFeature::Creating) {
            return;
        }
        self.cancel_worker();
        let mut creation = NewArchive {
            #[cfg(test)]
            edition: self.edition(),
            write_profile: self.zip_write_profile,
            problem: self.preset_left_out.take(),
            ..NewArchive::default()
        };
        if let Some(preset) = self.next_preset.take() {
            let plan = preset.resolve(CreatePreset::default(), &[], &self.stored);
            creation.options = plan.options;
            creation.separate = plan.outputs == CreateOutputs::Each;
            creation.wanted_password = plan.password;
            creation.preset = Some(preset);
        }
        self.new_archive = Some(creation);
    }

    /// The actions to run after the archive that was just written.
    pub(super) fn creation_actions(
        &self,
    ) -> Option<arcforge_core::archive::post_action::PostActions> {
        self.new_archive.as_ref()?.after.as_ref()?.take()
    }

    pub(super) fn service_creation_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if self
            .new_archive
            .as_ref()
            .is_some_and(|creation| matches!(creation.step, Step::Password { .. }))
        {
            self.service_creation_password(parent, context);
            return;
        }
        if let Some(creation) = &mut self.new_archive
            && creation.step == Step::Destination
            && let Some(path) = creation.writes_to.take()
        {
            self.creation_destination_picked(Some(path), None, context);
            return;
        }
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let scroll = self.native_input_review.is_some();
        if creation.alert.is_none() {
            let Some((alert, choices)) = creation.offer(self.appearance, scroll) else {
                return;
            };
            let presenter = if scroll {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let Some(future) = present_alert(presenter, alert, parent) else {
                self.answer_creation_alert(
                    NativeAlertAnswer::Unavailable(
                        "The native New Archive dialog is unavailable.".into(),
                    ),
                    None,
                    context,
                );
                return;
            };
            creation.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
                choices,
            ));
        }
        let (future, waker, choices) = creation.alert.as_mut().expect("alert was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            let choice = match answer {
                NativeAlertAnswer::Action(index) => choices.get(index).copied(),
                _ => None,
            };
            self.answer_creation_alert(answer, choice, context);
            context.request_repaint();
        }
    }

    /// Ask for the new archive's password twice, in the platform's prompt,
    /// and keep it for the archive when both fields agree.
    fn service_creation_password<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let Step::Password { names, retry } = creation.step else {
            return;
        };
        if creation.password_prompt.is_none() {
            let Some(present) = &mut self.native_passwords else {
                creation.step = Step::Review;
                creation.problem = Some(
                    "ArcForge cannot show a password prompt on this desktop. Use afc create with --ask-password."
                        .into(),
                );
                return;
            };
            let detail = if names {
                "The password encrypts the files and their names. Without it, nobody can list or open them, and a forgotten password cannot be recovered."
            } else {
                "The password encrypts the files' contents; their names stay visible. A forgotten password cannot be recovered."
            };
            let detail = match (retry, &creation.problem) {
                (Some(retry), _) => retry.text().into(),
                // Such as a password of the preset that is gone (#48).
                (None, Some(problem)) => format!("{problem} {detail}"),
                (None, None) => detail.into(),
            };
            let request = PasswordRequest {
                heading: "Enter a password for the new archive.".into(),
                detail,
                retry: retry.is_some(),
                field: FIELD,
                confirm: Some(CONFIRM),
                accept: ACCEPT,
                cancel: CANCEL,
                appearance: self.appearance,
                close_requested: None,
                // A remembered password belongs to one archive.
                remember: self
                    .credentials
                    .as_ref()
                    .filter(|_| !creation.separate)
                    .map(|store| RememberChoice {
                        label: store.kind().remember_label(),
                        checked: retry.is_some() && creation.remember_password,
                    }),
                aids: Some(new_password_aids()),
            };
            creation.password_prompt = Some((
                present(request, super::lifecycle::AlertParent::of(parent)),
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut creation.password_prompt else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        creation.password_prompt = None;
        creation.remember_password = answer.remember() && self.credentials.is_some();
        if let super::password_prompt::PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            creation.step = Step::Review;
            creation.problem = Some(
                "ArcForge could not show a password prompt. Use afc create with --ask-password."
                    .into(),
            );
            context.request_repaint();
            return;
        }
        creation.step = match answer.entered(true) {
            Some(Entered::Password(password)) => {
                if creation.wanted_password == PasswordPolicy::None {
                    creation.wanted_password = PasswordPolicy::Ask;
                }
                creation.encryption = Some(Arc::new(NewArchiveEncryption {
                    password,
                    encrypt_names: names,
                }));
                creation.problem = None;
                Step::Review
            }
            Some(Entered::Empty) => Step::Password {
                names,
                retry: Some(Retry::Empty),
            },
            Some(Entered::Mismatch) => Step::Password {
                names,
                retry: Some(Retry::Mismatch),
            },
            None => Step::PasswordChoice,
        };
        context.request_repaint();
    }

    fn answer_creation_alert(
        &mut self,
        answer: NativeAlertAnswer,
        choice: Option<Choice>,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.alert = None;
        let Some(choice) = choice else {
            if creation.step == Step::BatchResult {
                if let NativeAlertAnswer::Unavailable(reason) = answer
                    && let Some(result) = &creation.batch_result
                {
                    eprintln!(
                        "arcforge: could not show the New Archive result: {}",
                        escape_display(&reason)
                    );
                    eprintln!("arcforge: {}", result.message);
                    for path in &result.paths {
                        eprintln!("arcforge: {}", escape_display(path));
                    }
                    let first = result.paths.first().map_or_else(String::new, |path| {
                        format!(
                            " First saved file: {}.",
                            native_path::bounded(Path::new(path))
                        )
                    });
                    self.error = Some(format!(
                        "The New Archive result was written to the log.{first}"
                    ));
                }
                self.new_archive = None;
                return;
            }
            let to_review = matches!(
                creation.step,
                Step::Compression
                    | Step::Level(_)
                    | Step::Size(_)
                    | Step::StreamLevel(..)
                    | Step::SevenZipCompression(_)
                    | Step::SevenZipTarget(_)
                    | Step::RarFormat
                    | Step::RarLevel(..)
                    | Step::RarSolid(..)
                    | Step::PasswordChoice
                    | Step::TarFormat(_)
                    | Step::TarLevel(..)
                    | Step::Volumes(_)
                    | Step::RarRecoveryRecord(_)
                    | Step::RarRecoveryVolumes(_)
                    | Step::Options(_)
                    | Step::SeparateFormat(_)
            );
            if creation.step == Step::WriteLimits {
                // Back to the first alert that offered the limits after
                // they refused the plan, or to the review whose options
                // opened them.
                creation.step = if creation.inputs.is_some() && !creation.limits_refused {
                    Step::Review
                } else {
                    Step::Sources
                };
                if let NativeAlertAnswer::Unavailable(reason) = answer {
                    self.error = Some(escape_display(&format!(
                        "Could not show ZIP Write Limits: {reason}"
                    )));
                }
            } else if to_review && answer == NativeAlertAnswer::Cancel {
                creation.step = if creation.inputs.is_some() {
                    Step::Review
                } else {
                    Step::Sources
                };
            } else {
                self.cancel_new_archive();
                if let NativeAlertAnswer::Unavailable(reason) = answer {
                    self.error = Some(escape_display(&format!(
                        "Could not show New Archive: {reason}"
                    )));
                }
            }
            return;
        };
        match choice {
            Choice::Limits => creation.step = Step::WriteLimits,
            Choice::UseLimits(profile) => {
                creation.write_profile = profile;
                creation.problem = None;
                // A reviewed plan, or one the old limits refused, is made
                // again within the new ones.
                let plan_again = creation.inputs.is_some() || creation.limits_refused;
                creation.limits_refused = false;
                creation.step = Step::Sources;
                self.set_zip_write_profile(profile, context);
                if plan_again {
                    self.start_creation_plan(false, context);
                }
            }
            Choice::Pick(folders) => {
                creation.step = Step::PickingSources;
                self.native_picker_request = Some(NativePickerPurpose::CreateSources { folders });
            }
            Choice::Plan | Choice::Layout => {
                self.start_creation_plan(matches!(choice, Choice::Layout), context)
            }
            Choice::More => creation.step = Step::Sources,
            Choice::Page(page) => creation.page = page,
            Choice::OptionsPage(offset) => creation.step = Step::Options(offset),
            Choice::SeparateFormats(offset) => creation.step = Step::SeparateFormat(offset),
            // The same type keeps its settings. Another asks for its
            // method or level first, the default first, as a type chosen in
            // the save panel does; the review that follows is planned for
            // it.
            Choice::SeparateFormat(output) => {
                creation.problem = None;
                let current = BatchOutput::of(&creation.options.format).ok();
                let chosen = match output {
                    BatchOutput::Zip => PanelFormat::Zip,
                    BatchOutput::Stream(format) => PanelFormat::Stream(format),
                };
                creation.step = Step::Review;
                if current != Some(output) {
                    match first_step(chosen) {
                        Some(step) => creation.step = step,
                        None => {
                            creation.options.format = chosen.default_format();
                            creation.options.refit_volumes();
                        }
                    }
                }
            }
            Choice::Compression => {
                if let Some(step) = creation.options_step() {
                    creation.step = step;
                }
            }
            Choice::Levels(first) => creation.step = Step::Level(first),
            Choice::Store => creation.step = Step::Size(CreateCompression::Stored),
            Choice::Level(level) => {
                creation.step = Step::Size(CreateCompression::Deflate { level })
            }
            Choice::Size(compression, mode) => {
                creation.options.format = CreateFormat::Zip;
                creation.options.refit_volumes();
                creation.options.compression = compression;
                creation.options.size_mode = mode;
                creation.problem = None;
                creation.step = Step::Review;
            }
            Choice::StreamLevels(format, offset) => {
                creation.step = Step::StreamLevel(format, offset);
            }
            Choice::StreamLevel(format, level) => {
                creation.options.format =
                    CreateFormat::Stream(StreamWriteOptions { format, level });
                creation.problem = None;
                creation.step = Step::Review;
            }
            Choice::SevenZipLevel(level, self_extracting) => {
                // The grouping of whole files is independent of the codec.
                let mut options = creation.sevenz().unwrap_or_default();
                options.level = level;
                options.self_extracting = self_extracting;
                options.sfx_x64 = false;
                if level == 0 {
                    options.dictionary_size = None;
                    options.threads = None;
                }
                if self_extracting && creation.offers_x64() {
                    creation.step = Step::SevenZipTarget(options);
                    return;
                }
                creation.options.format = CreateFormat::SevenZip(options);
                creation.options.refit_volumes();
                creation.problem = None;
                creation.step = Step::Review;
            }
            Choice::SevenZipTarget(options) => {
                creation.options.format = CreateFormat::SevenZip(options);
                creation.options.refit_volumes();
                creation.problem = None;
                creation.step = Step::Review;
            }
            // Normal comes first, as RAR's default.
            Choice::RarVersion(version) => {
                creation.step = Step::RarLevel(version, RAR_DEFAULT_LEVEL);
            }
            Choice::RarLevels(version, offset) => creation.step = Step::RarLevel(version, offset),
            Choice::RarLevel(version, 0) => {
                creation.options.format = CreateFormat::Rar(RarWriteOptions {
                    version,
                    level: 0,
                    solid: false,
                    volume_size: creation.rar().and_then(|rar| rar.volume_size),
                    recovery_record: creation.rar().and_then(|rar| rar.recovery_record),
                    recovery_volumes: creation.rar().and_then(|rar| rar.recovery_volumes),
                });
                creation.options.refit_volumes();
                creation.problem = creation.drop_unwritable_recovery();
                creation.step = Step::Review;
            }
            Choice::RarLevel(version, level) => creation.step = Step::RarSolid(version, level),
            Choice::RarSolid(version, level, solid) => {
                creation.options.format = CreateFormat::Rar(RarWriteOptions {
                    version,
                    level,
                    solid,
                    volume_size: creation.rar().and_then(|rar| rar.volume_size),
                    recovery_record: creation.rar().and_then(|rar| rar.recovery_record),
                    recovery_volumes: creation.rar().and_then(|rar| rar.recovery_volumes),
                });
                creation.options.refit_volumes();
                creation.problem = creation.drop_unwritable_recovery();
                creation.step = Step::Review;
            }
            Choice::Passwords => creation.step = Step::PasswordChoice,
            Choice::VolumeSizes(first) => creation.step = Step::Volumes(first),
            Choice::VolumeSize(size) => {
                let kind = creation.volume_kind();
                creation
                    .options
                    .set_volumes(size.map(|size| VolumeOptions { size, kind }));
                creation.problem = creation.drop_unwritable_recovery();
                creation.step = Step::Review;
            }
            Choice::RarRecovery => creation.step = Step::RarRecoveryRecord(0),
            Choice::RarRecoveryRecords(first) => creation.step = Step::RarRecoveryRecord(first),
            Choice::RarRecoveryVolumeShares(first) => {
                creation.step = Step::RarRecoveryVolumes(first);
            }
            Choice::RarRecoveryRecord(percent) => {
                let set = creation.rar().is_some_and(|rar| {
                    rar.version == RarVersion::Rar5 && rar.volume_size.is_some()
                });
                if let CreateFormat::Rar(rar) = &mut creation.options.format {
                    rar.recovery_record = percent;
                }
                creation.problem = None;
                creation.step = if set {
                    Step::RarRecoveryVolumes(0)
                } else {
                    Step::Review
                };
            }
            Choice::RarRecoveryVolumes(percent) => {
                if let CreateFormat::Rar(rar) = &mut creation.options.format {
                    rar.recovery_volumes = percent.map(RarRecoveryVolumes::Percent);
                }
                creation.problem = None;
                creation.step = Step::Review;
            }
            Choice::Password(None) => {
                creation.encryption = None;
                creation.wanted_password = PasswordPolicy::None;
                creation.remember_password = false;
                creation.step = Step::Review;
            }
            Choice::Password(Some(names)) => {
                creation.step = Step::Password { names, retry: None };
            }
            Choice::TarVariant(variant, format) => {
                let levels = format.and_then(StreamFormat::levels);
                match (format, levels) {
                    (Some(format), Some(levels)) if levels.start() != levels.end() => {
                        // The default level comes first, as in the RAR levels.
                        let default = format.default_level().unwrap_or(*levels.start());
                        creation.step = Step::TarLevel(variant, format, default - levels.start());
                    }
                    _ => {
                        creation.options.format = CreateFormat::Tar(TarWriteOptions {
                            variant,
                            compression: format.map(|format| StreamWriteOptions {
                                format,
                                level: format.default_level().unwrap_or(0),
                            }),
                        });
                        creation.options.refit_volumes();
                        creation.problem = None;
                        creation.step = Step::Review;
                    }
                }
            }
            Choice::TarLevels(variant, format, offset) => {
                creation.step = Step::TarLevel(variant, format, offset);
            }
            Choice::TarLevel(variant, format, level) => {
                creation.options.format = CreateFormat::Tar(TarWriteOptions {
                    variant,
                    compression: Some(StreamWriteOptions { format, level }),
                });
                creation.options.refit_volumes();
                creation.problem = None;
                creation.step = Step::Review;
            }
            // A plan made for the ZIP write limits can leave out files a RAR
            // archive takes, and the other way round.
            Choice::Destination | Choice::Create if creation.needs_new_plan() => {
                self.start_creation_plan(false, context);
            }
            Choice::Destination | Choice::Create
                if creation.lacks_password() && creation.password_problem().is_none() =>
            {
                creation.step = creation.password_step();
            }
            // The save panel has the types, so it may still solve this. The
            // folder of a preset and the folder panel do not.
            Choice::Create if creation.password_problem().is_some() => {
                self.refuse_without_password();
            }
            Choice::Destination if creation.separate && creation.password_problem().is_some() => {
                self.refuse_without_password();
            }
            Choice::After(run) => {
                creation.nothing_after = !run;
                creation.step = Step::Review;
            }
            Choice::Destination | Choice::Create => {
                creation.writes_to = matches!(choice, Choice::Create)
                    .then(|| creation.preset_destination())
                    .flatten();
                let Some(inputs) = &creation.inputs else {
                    return;
                };
                creation.options.skip_problems = creation.summary.problems != 0;
                let task = Task::CheckCreation {
                    inputs: inputs.clone(),
                    options: creation.options.clone(),
                    encrypted: creation.options.format.encrypts() && creation.encryption.is_some(),
                };
                creation.step = Step::Checking;
                let previous = self.current;
                let message = match creation.options.format {
                    CreateFormat::SevenZip(_) => "Checking 7z settings…",
                    CreateFormat::Rar(_) => "Checking RAR settings…",
                    CreateFormat::Tar(_) => "Checking TAR settings…",
                    CreateFormat::Stream(_) => "Checking compression settings…",
                    CreateFormat::Zip => "Checking ZIP settings…",
                    CreateFormat::Cab => "Checking CAB inputs…",
                    CreateFormat::Wim(_) => "Checking WIM inputs…",
                };
                self.submit(task, true, message, context);
                if self.current.is_none() || self.current == previous {
                    self.cancel_new_archive();
                }
            }
        }
        self.settle_new_type(context);
    }

    /// Back to the review when the archive is to have a password and its
    /// type has none, or cannot hide the names. The review says what to
    /// choose.
    fn refuse_without_password(&mut self) {
        if let Some(creation) = &mut self.new_archive {
            creation.step = Step::Review;
            self.error = creation.password_problem();
            self.status = "The new archive was not created.".into();
        }
    }

    /// After a change of type: choosing a RAR archive or a stream after a
    /// plan made for a ZIP, or a ZIP after one of those, plans again, so
    /// the review counts what the chosen output will hold. A password stays,
    /// also where the type has none: the review then asks what to do.
    fn settle_new_type(&mut self, context: &egui::Context) {
        if self
            .new_archive
            .as_ref()
            .is_some_and(|creation| creation.step == Step::Review && creation.needs_new_plan())
        {
            self.start_creation_plan(false, context);
        }
    }

    fn start_creation_plan(&mut self, toggle_layout: bool, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        // One ZIP per Input starts with ZIPs, and combining the outputs
        // again writes one ZIP; Format… chooses another type for each
        // output (#379).
        if toggle_layout {
            creation.separate = !creation.separate;
            creation.options.format = CreateFormat::Zip;
            creation.options.refit_volumes();
        }
        creation.step = Step::Planning;
        creation.problem = None;
        creation.limits_refused = false;
        creation.planned_unlimited = creation.unlimited();
        creation.planned_links = creation.options.format.stores_links();
        creation.planned_names = creation.options.format.stored_names();
        let task = Task::PlanCreation {
            sources: creation.sources.clone(),
            separate: creation
                .batch_output()
                .or(creation.separate.then_some(BatchOutput::Zip)),
            unlimited: creation.planned_unlimited,
            links: creation.planned_links,
            names: creation.planned_names,
            filter: creation
                .preset
                .as_ref()
                .and_then(|preset| preset.values.filter.clone()),
            gitignore: creation
                .preset
                .as_ref()
                .is_some_and(|preset| preset.values.gitignore == Some(true)),
            preset: creation.preset_plan().map(|resolved| {
                Box::new(CreationCheck {
                    resolved,
                    password: match &creation.wanted_password {
                        PasswordPolicy::Stored(id) if creation.lacks_password() => {
                            self.credentials.clone().map(|store| (store, id.clone()))
                        }
                        _ => None,
                    },
                })
            }),
        };
        let previous = self.current;
        self.submit(task, true, "Checking archive inputs…", context);
        if self.current.is_none() || self.current == previous {
            self.cancel_new_archive();
        }
    }

    pub(super) fn creation_sources_picked(&mut self, paths: Option<Vec<PathBuf>>) {
        if let Some(creation) = &mut self.new_archive {
            if let Some(paths) = paths {
                // The inputs changed, so the limits may no longer refuse
                // them: Review Contents… is offered again.
                creation.limits_refused = false;
                creation.sources.extend(paths);
                creation.sources.sort();
                creation.sources.dedup();
            }
            creation.step = Step::Sources;
        }
    }

    pub(super) fn creation_plan_ready(
        &mut self,
        inputs: CreationPlan,
        summary: PlanSummary,
        found: CreationFindings,
    ) {
        if let Some(creation) = &mut self.new_archive {
            creation.inputs = Some(inputs);
            creation.summary = summary;
            creation.page = 0;
            creation.asks_destination |= found.folder.is_some();
            if let Some(password) = found.password {
                let names = matches!(creation.password_step(), Step::Password { names: true, .. });
                creation.encryption = Some(Arc::new(NewArchiveEncryption {
                    password,
                    encrypt_names: names,
                }));
            }
            let problems: Vec<_> = found
                .folder
                .map(|problem| format!("{problem}."))
                .into_iter()
                .chain(found.no_password)
                .chain(
                    (summary.added == 0 && creation.filters())
                        .then(|| "The filter of the preset takes none of these files.".into()),
                )
                .collect();
            creation.problem = (!problems.is_empty()).then(|| problems.join(" "));
            // Separate Outputs writes a stream for each file instead.
            if let Some(stream) = creation.stream()
                && !creation.separate
                && creation.single_file().is_none()
            {
                creation.options.format = CreateFormat::Zip;
                creation.options.refit_volumes();
                creation.problem = Some(format!(
                    "{} compresses one file, so the new archive is a ZIP again.",
                    stream.format.name()
                ));
            }
            creation.step = if creation.lacks_password() && creation.password_problem().is_none() {
                creation.password_step()
            } else {
                Step::Review
            };
            self.status = "Review the contents of the new archive.".into();
        }
    }

    pub(super) fn creation_checked(&mut self) {
        if let Some(creation) = &mut self.new_archive {
            creation.step = Step::Destination;
            creation.problem = None;
            if creation.writes_to.is_none() {
                self.native_picker_request = Some(NativePickerPurpose::CreateDestination {
                    separate: creation.separate,
                });
            }
        }
    }

    pub(super) fn creation_planning_failed(&mut self, error: &ArchiveError) {
        if matches!(error, ArchiveError::LimitExceeded(_))
            && let Some(creation) = &mut self.new_archive
        {
            // The ZIP write limits are not what holds back a 7z or TAR.
            let zip_limits = creation.sevenz().is_none() && creation.tar().is_none();
            let problem = if zip_limits {
                write_limit_error(error)
            } else {
                native_path::archive_error(error)
            };
            // Other ZIP write limits can let the plan through, unless it was
            // made without them.
            creation.limits_refused = zip_limits && !creation.planned_unlimited;
            creation.step = Step::Sources;
            creation.problem = Some(problem.clone());
            self.error = Some(problem);
        } else {
            self.cancel_new_archive();
            self.error =
                (error != &ArchiveError::Cancelled).then(|| native_path::archive_error(error));
        }
        self.status = "The archive inputs could not be checked.".into();
    }

    pub(super) fn review_creation_problem(&mut self, error: &ArchiveError) {
        if let Some(creation) = &mut self.new_archive {
            let problem = if matches!(
                creation.options.format,
                CreateFormat::Cab
                    | CreateFormat::Wim(_)
                    | CreateFormat::SevenZip(_)
                    | CreateFormat::Tar(_)
            ) {
                native_path::archive_error(error)
            } else {
                write_limit_error(error)
            };
            creation.step = Step::Review;
            creation.problem = Some(problem.clone());
            // A name that is taken needs another one, which the panel asks.
            if matches!(
                error,
                ArchiveError::DestinationExists(_)
                    | ArchiveError::EarlierVolumes { .. }
                    | ArchiveError::InvalidDestination(_)
                    | ArchiveError::DestinationNotWritable { .. }
                    | ArchiveError::DestinationChanged
            ) {
                creation.asks_destination = true;
            }
            self.error = Some(problem);
            self.status = "Review the new archive settings or choose another destination.".into();
        }
    }

    /// The save panel's answer: a path and the index of the type chosen in
    /// it, from [`NewArchive::destination_request`]. The reviewed type is
    /// written there. Another type is not written yet: its method and level
    /// follow in short questions with its defaults first, then its review,
    /// whose Choose Destination opens the panel again with the same name
    /// and folder. A panel without types (One ZIP per Input chooses a
    /// folder) keeps the reviewed type.
    pub(super) fn creation_destination_picked(
        &mut self,
        destination: Option<PathBuf>,
        format: Option<usize>,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let Some(mut destination) = destination else {
            creation.step = Step::Review;
            return;
        };
        if !creation.separate
            && let Some(index) = format
        {
            let (_, suggested, _, formats) = creation.destination_request();
            let offered = creation.panel_formats();
            if index >= offered.len() {
                creation.step = Step::Review;
                creation.problem =
                    Some("The save panel chose a type New Archive does not offer.".into());
                return;
            }
            // A suffix typed for another type chooses that type, as the
            // panel's own list does; a name without one, or the name the
            // panel opened with, gets the suffix of the type it showed.
            let mut chosen = offered[index];
            if let Some(name) = destination.file_name() {
                let (name, typed) = formats.answer(&name.to_string_lossy(), &suggested, index);
                destination.set_file_name(name);
                chosen = offered.get(typed).copied().unwrap_or(chosen);
            }
            if chosen != PanelFormat::of(creation.options.format) {
                creation.panel_destination = Some(destination);
                creation.problem = None;
                match first_step(chosen) {
                    Some(step) => {
                        creation.step = step;
                        self.status = format!("Choose the settings of the {}.", chosen.name());
                    }
                    None => {
                        creation.options.format = chosen.default_format();
                        creation.options.refit_volumes();
                        creation.step = Step::Review;
                        self.settle_new_type(context);
                        self.status = format!("Review the {}.", chosen.name());
                    }
                }
                return;
            }
        }
        if creation.password_problem().is_some() {
            // The panel opens here again.
            creation.panel_destination = (!creation.separate).then_some(destination);
            self.refuse_without_password();
            return;
        }
        let Some(inputs) = creation.inputs.clone() else {
            self.cancel_new_archive();
            return;
        };
        let after = creation
            .preset
            .as_ref()
            .filter(|_| !creation.nothing_after)
            .and_then(|preset| preset.values.after.clone())
            .unwrap_or_default();
        let sources = creation.sources.clone();
        let after = match self.follow_up(&after, &sources) {
            Ok(after) => after,
            Err(reason) => {
                if let Some(creation) = &mut self.new_archive {
                    creation.step = Step::Review;
                    creation.problem = Some(reason);
                }
                return;
            }
        };
        let Some(creation) = &self.new_archive else {
            return;
        };
        // A set's other files lie beside the one the panel named.
        let several = creation.options.volumes().is_some()
            || creation
                .rar()
                .is_some_and(|rar| rar.recovery_volumes.is_some());
        let mut needs = vec![if creation.separate {
            Need::change_folder(&destination, "save the new archives there")
        } else if several {
            let folder = destination.parent().unwrap_or(&destination);
            Need::change_folder(folder, "save the volumes there")
        } else {
            Need::save(&destination)
        }];
        if let Some(folder) = after.as_ref().and_then(FollowUp::folder) {
            needs.push(Need::change_folder(folder, "move the files there"));
        }
        self.with_access(needs, context, move |workspace, allowed, context| {
            if allowed {
                workspace.create_at(&sources, inputs, destination, after, context);
            } else if let Some(creation) = &mut workspace.new_archive {
                creation.asks_destination = true;
                creation.step = Step::Review;
            }
        });
    }

    fn create_at(
        &mut self,
        sources: &[PathBuf],
        inputs: CreationPlan,
        destination: PathBuf,
        after: Option<FollowUp>,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.after.clone_from(&after);
        // A refused destination opens the panel again at the same name.
        if !creation.separate {
            creation.panel_destination = Some(destination.clone());
        }
        let options = creation.options.clone();
        let encryption = creation
            .encryption
            .clone()
            .filter(|_| options.format.encrypts());
        let message = match creation.options.format {
            CreateFormat::Stream(_) => "Compressing file…",
            CreateFormat::Rar(_) => "Creating RAR archive…",
            CreateFormat::SevenZip(_) => "Creating 7z archive…",
            CreateFormat::Tar(_) => "Creating TAR archive…",
            CreateFormat::Zip => "Creating ZIP archive…",
            CreateFormat::Cab => "Creating CAB archive…",
            CreateFormat::Wim(_) => "Creating WIM image…",
        };
        // It reads its inputs and writes the destination: another job
        // that writes either waits for it, and the window's worker stays
        // free (#46).
        let mut claims = arcforge_core::jobs::Claims::default().write(&destination);
        for source in sources {
            claims = claims.read(source);
        }
        let label = super::archive_label(&destination);
        let operation = super::operations::Operation::Create {
            label: label.clone(),
            task: Some(Box::new(Task::Create {
                inputs,
                destination,
                options,
                encryption,
                mode: self.preferred_view,
                after,
            })),
        };
        match self.submit_operation(operation, &format!("Create “{label}”"), claims, context) {
            Ok((id, _)) => {
                self.error = None;
                self.status =
                    if self.operations.state(id) == Some(arcforge_core::jobs::JobState::Queued) {
                        format!("“{label}” waits for the operations before it.")
                    } else {
                        message.into()
                    };
                if let Some(creation) = &mut self.new_archive {
                    creation.step = Step::Writing;
                    creation.job = Some(id);
                }
            }
            Err(reason) => {
                self.cancel_new_archive();
                self.error = Some(reason);
            }
        }
    }

    /// Whether New Archive shows the progress of job `id`.
    pub(super) fn presents_creation(&self, id: arcforge_core::jobs::JobId) -> bool {
        self.new_archive
            .as_ref()
            .is_some_and(|creation| creation.writing() && creation.job == Some(id))
    }

    /// Stop the creation New Archive shows. `false` without one.
    pub(super) fn cancel_creation_job(&mut self) -> bool {
        let Some(creation) = &mut self.new_archive else {
            return false;
        };
        let Some(id) = creation.job.filter(|_| creation.writing()) else {
            return false;
        };
        creation.cancel_requested = true;
        self.status = "Cancellation requested; waiting for the creation result…".into();
        self.cancel_operation(id);
        true
    }

    /// The creation job `id` ended. New Archive shows its result while it
    /// still presents it; otherwise the status line says how it ended.
    /// Returns how it ended and whether it is over.
    pub(super) fn finish_creation_job(
        &mut self,
        id: arcforge_core::jobs::JobId,
        label: &str,
        canceled: bool,
        result: Result<super::jobs::Completed, ArchiveError>,
    ) -> (arcforge_core::jobs::JobOutcome, bool) {
        use super::jobs::Completed;
        use arcforge_core::jobs::JobOutcome;
        let from_collection = self
            .new_archive
            .as_ref()
            .is_some_and(|creation| creation.from_collection);
        let outcome = match &result {
            Ok(_) => JobOutcome::Completed,
            Err(ArchiveError::Cancelled) => JobOutcome::Canceled,
            Err(_) if canceled => JobOutcome::Canceled,
            Err(_) => JobOutcome::Failed,
        };
        if !self.presents_creation(id) {
            self.status = match outcome {
                JobOutcome::Completed => format!("Created “{label}”."),
                JobOutcome::Canceled => format!("The creation of “{label}” was canceled."),
                JobOutcome::Failed => format!("“{label}” was not created."),
            };
            if let Err(error) = &result
                && outcome == JobOutcome::Failed
            {
                self.error = Some(native_path::archive_error(error));
            }
            return (outcome, true);
        }
        match result {
            Ok(Completed::CreatedBatch(batch)) => {
                self.hold_creation_actions();
                self.creation_batch_finished(batch);
                if from_collection {
                    self.collection_written();
                }
            }
            Ok(Completed::Created {
                report,
                path,
                mode,
                view,
            }) => {
                self.hold_creation_actions();
                self.creation_finished(report, &path, mode, view);
                if from_collection {
                    self.collection_written();
                }
            }
            Ok(_) => {}
            Err(ArchiveError::Cancelled) => self.cancel_new_archive(),
            Err(ArchiveError::CreateBatchIncomplete {
                published,
                destination_verified,
                cause,
            }) => self.creation_batch_stopped(published, destination_verified, &cause),
            Err(error) => {
                if let Some(creation) = &mut self.new_archive {
                    creation.job = None;
                }
                self.review_creation_problem(&error);
            }
        }
        (outcome, true)
    }

    pub(super) fn cancel_new_archive(&mut self) {
        self.new_archive = None;
        self.status = "New Archive canceled.".into();
    }

    pub(super) fn show_creation_progress(
        &mut self,
        sample: CreateProgress,
        number: Option<(usize, usize)>,
    ) {
        if self
            .new_archive
            .as_ref()
            .is_none_or(|creation| creation.cancel_requested)
        {
            return;
        }
        if let Some(creation) = &self.new_archive
            && let Some(stream) = creation.stream()
        {
            // Separate Outputs names the file being compressed and counts
            // the files.
            let file = match (number, &creation.inputs) {
                (Some((index, _)), Some(plan)) => plan.batch_file(index),
                _ => creation.single_file(),
            };
            self.status = stream_progress(
                sample,
                stream.format.name(),
                file.and_then(Path::file_name),
                number,
            );
            return;
        }
        let phase = match sample.phase {
            CreatePhase::Writing => "Writing",
            CreatePhase::Verifying => "Verifying",
            CreatePhase::RecoveryVolumes => {
                self.status = format!(
                    "Writing {} · {} of {} read",
                    super::counted(sample.entries_total, "recovery volume", "recovery volumes"),
                    super::format_bytes(sample.bytes_done),
                    super::format_bytes(sample.bytes_total)
                );
                return;
            }
            CreatePhase::Splitting => "Splitting",
            CreatePhase::Publishing => "Saving",
            CreatePhase::Opening => {
                self.status = "Opening the new archive…".into();
                return;
            }
        };
        let output = self
            .new_archive
            .as_ref()
            .map_or("ZIP", NewArchive::output_name);
        let zip = number.map_or_else(
            || output.into(),
            |(index, total)| format!("ZIP {index} of {total}"),
        );
        self.status = format!(
            "{phase} {zip} · {} of {} entries · {} of {}",
            sample.entries_done,
            sample.entries_total,
            super::format_bytes(sample.bytes_done),
            super::format_bytes(sample.bytes_total)
        );
    }

    pub(super) fn creation_batch_finished(&mut self, batch: CreatedArchiveBatch) {
        let title = format!(
            "Created {}.",
            batch_outputs(batch.output, batch.archives.len())
        );
        let mut message = title.clone();
        if batch.skipped != 0 {
            let _ = write!(
                message,
                " Skipped {}.",
                super::counted(batch.skipped as u64, "item", "items")
            );
        }
        let flush_failed = batch
            .archives
            .iter()
            .any(|report| !report.post_commit_warnings.is_empty());
        if flush_failed {
            message.push_str(" Some archive directory entries could not be flushed after saving.");
        }
        if !batch.destination_verified {
            message.push_str(" The destination folder could no longer be verified. These are the paths used when saving.");
        }
        let links = self
            .new_archive
            .as_ref()
            .and_then(|creation| creation.inputs.as_ref())
            .map(CreationPlan::link_warnings)
            .unwrap_or_default();
        if !links.is_empty() {
            message.push(' ');
            message.push_str(&link_warning_text(&links));
        }
        self.status = title;
        self.error = None;
        self.show_creation_batch_result(
            batch.output,
            batch
                .archives
                .into_iter()
                .map(|report| report.destination)
                .collect(),
            message,
            flush_failed || !batch.destination_verified || !links.is_empty(),
        );
    }

    pub(super) fn creation_batch_stopped(
        &mut self,
        published: Vec<CreateReport>,
        destination_verified: bool,
        cause: &ArchiveError,
    ) {
        let output = self
            .new_archive
            .as_ref()
            .and_then(NewArchive::batch_output)
            .unwrap_or_default();
        let status = format!(
            "Saved {} before stopping.",
            batch_outputs(output, published.len())
        );
        let reason = match cause {
            ArchiveError::InputUnavailable { path, reason } => format!(
                "{} {}",
                native_path::display(Path::new(path)),
                escape_display(reason)
            ),
            cause => native_path::archive_error(cause),
        };
        let mut message = format!("{status} These are the paths used when saving.\n\n{reason}");
        if !destination_verified {
            message.push_str("\nThe destination folder could no longer be verified.");
        }
        if published
            .iter()
            .any(|report| !report.post_commit_warnings.is_empty())
        {
            message.push_str("\nSome archive directory entries could not be flushed after saving.");
        }
        self.status = status;
        self.error = Some(reason);
        self.show_creation_batch_result(
            output,
            published
                .into_iter()
                .map(|report| report.destination)
                .collect(),
            message,
            true,
        );
    }

    fn show_creation_batch_result(
        &mut self,
        output: BatchOutput,
        paths: Vec<String>,
        message: String,
        warning: bool,
    ) {
        self.new_archive = Some(NewArchive {
            step: Step::BatchResult,
            batch_result: Some(BatchResult {
                title: match output {
                    BatchOutput::Zip => "New ZIP Archives",
                    BatchOutput::Stream(_) => "New Compressed Files",
                },
                paths,
                message,
                warning,
            }),
            ..NewArchive::default()
        });
    }

    pub(super) fn creation_finished(
        &mut self,
        report: CreateReport,
        path: &std::path::Path,
        mode: ViewMode,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), NotOpened>,
    ) {
        let creation = self.new_archive.take();
        let remember = creation
            .as_ref()
            .is_some_and(|creation| creation.remember_password && creation.encryption.is_some());
        // The links the archive stores with a warning, said again after
        // the save.
        let links = creation
            .as_ref()
            .filter(|creation| creation.options.format.stores_links())
            .and_then(|creation| creation.inputs.as_ref())
            .map(CreationPlan::link_warnings)
            .unwrap_or_default();
        match view {
            Ok((document, rows)) if self.next_generation() => {
                self.reset_document_view();
                self.comment_draft = None;
                self.forget_open_failure();
                self.path_input = path.as_os_str().to_owned();
                if remember {
                    self.remember_password(path, document.snapshot.password_for_reopen());
                }
                self.install_document(document, rows, String::new(), mode);
                let mut warnings = Vec::new();
                if !report.post_commit_warnings.is_empty() {
                    warnings.push(super::sentences(&report.post_commit_warnings));
                }
                if !links.is_empty() {
                    warnings.push(link_warning_text(&links));
                }
                self.error = (!warnings.is_empty()).then(|| warnings.join(" "));
            }
            Err(NotOpened::Failed(error)) => {
                self.error = Some(format!(
                    "The archive was created, but it could not be opened. {}",
                    native_path::archive_error(&error)
                ));
            }
            Err(_) => {
                self.error = Some(
                    "The archive was created. Opening it was canceled, and nothing was done after it."
                        .into(),
                );
            }
            Ok(_) => {}
        }
        let created = if report.volumes.len() > 1 {
            format!(
                "{} and {}",
                super::archive_label(path),
                super::counted(
                    report.volumes.len() as u64 - 1,
                    "more volume",
                    "more volumes"
                )
            )
        } else {
            super::archive_label(path)
        };
        let entries = (report.files + report.links + report.folders) as u64;
        let mut contents = super::counted(entries, "entry", "entries");
        if report.links != 0 {
            let _ = write!(
                contents,
                " · {}",
                super::counted(report.links as u64, "link", "links")
            );
        }
        self.status = format!(
            "Created {created} · {contents} · {}",
            super::format_bytes(report.bytes_written)
        );
        if !report.recovery_volumes.is_empty() {
            let _ = write!(
                self.status,
                " · {}",
                super::counted(
                    report.recovery_volumes.len() as u64,
                    "recovery volume",
                    "recovery volumes"
                )
            );
        }
    }
}

/// The warnings about stored links for a review or a result: the first
/// few in full, then how many more there are. Each row of the review
/// names its link and the reason.
fn link_warning_text(warnings: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut text = super::sentences(&warnings[..warnings.len().min(SHOWN)]);
    if warnings.len() > SHOWN {
        let _ = write!(
            text,
            " {} more {} warnings.",
            warnings.len() - SHOWN,
            if warnings.len() - SHOWN == 1 {
                "link has"
            } else {
                "links have"
            }
        );
    }
    text
}

/// `count` outputs of Separate Outputs, as in "2 ZIP archives" or "1 gzip
/// file".
fn batch_outputs(output: BatchOutput, count: usize) -> String {
    match output {
        BatchOutput::Zip => super::counted(count as u64, "ZIP archive", "ZIP archives"),
        BatchOutput::Stream(format) => format!(
            "{count} {} {}",
            format.name(),
            if count == 1 { "file" } else { "files" }
        ),
    }
}

/// The status line while one file is compressed: the phase, the share of
/// the file done and the bytes, so a long compression shows it is moving.
/// Separate Outputs adds which file of how many it is.
fn stream_progress(
    sample: CreateProgress,
    format: &str,
    file: Option<&std::ffi::OsStr>,
    number: Option<(usize, usize)>,
) -> String {
    let file = file.map_or_else(
        || "the file".into(),
        |name| escape_display(&name.to_string_lossy()),
    );
    let of = number.map_or_else(String::new, |(index, total)| {
        format!(", {index} of {total}")
    });
    let phase = match sample.phase {
        CreatePhase::Writing => format!("Compressing {file} as {format}{of}"),
        CreatePhase::Verifying | CreatePhase::RecoveryVolumes => {
            format!("Verifying the {format} file{of}")
        }
        CreatePhase::Splitting => format!("Splitting the {format} file{of}"),
        CreatePhase::Publishing => return format!("Saving the {format} file{of}…"),
        CreatePhase::Opening => return format!("Opening the {format} file{of}…"),
    };
    let percent = if sample.bytes_total == 0 {
        100
    } else {
        (u128::from(sample.bytes_done.min(sample.bytes_total)) * 100
            / u128::from(sample.bytes_total)) as u64
    };
    format!(
        "{phase} · {percent}% · {} of {}",
        super::format_bytes(sample.bytes_done),
        super::format_bytes(sample.bytes_total)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressing_one_file_reports_its_phase_share_and_bytes() {
        let sample = |phase, done, total| CreateProgress {
            phase,
            entries_done: 0,
            entries_total: 1,
            bytes_done: done,
            bytes_total: total,
        };
        let file = Some(std::ffi::OsStr::new("Agenda.txt"));
        assert_eq!(
            stream_progress(
                sample(CreatePhase::Writing, 3 << 20, 8 << 20),
                "XZ",
                file,
                None
            ),
            "Compressing Agenda.txt as XZ · 37% · 3.0 MiB of 8.0 MiB"
        );
        assert_eq!(
            stream_progress(
                sample(CreatePhase::Verifying, 8 << 20, 8 << 20),
                "XZ",
                file,
                None
            ),
            "Verifying the XZ file · 100% · 8.0 MiB of 8.0 MiB"
        );
        assert_eq!(
            stream_progress(
                sample(CreatePhase::Publishing, 0, 8 << 20),
                "gzip",
                file,
                None
            ),
            "Saving the gzip file…"
        );
        // Separate Outputs counts the files.
        assert_eq!(
            stream_progress(
                sample(CreatePhase::Writing, 1 << 20, 4 << 20),
                "gzip",
                file,
                Some((2, 5))
            ),
            "Compressing Agenda.txt as gzip, 2 of 5 · 25% · 1.0 MiB of 4.0 MiB"
        );
        assert_eq!(
            stream_progress(
                sample(CreatePhase::Publishing, 0, 0),
                "gzip",
                file,
                Some((5, 5))
            ),
            "Saving the gzip file, 5 of 5…"
        );
        // An empty file is done as soon as it starts.
        assert_eq!(
            stream_progress(sample(CreatePhase::Writing, 0, 0), "gzip", None, None),
            "Compressing the file as gzip · 100% · 0 B of 0 B"
        );
    }
    use arcforge_core::archive::rar::SOLID_RAR4_WARNING;
    use arcforge_core::settings::AppleDoublePolicy;

    use crate::{
        MenuCommand, MenuEntry, WorkspaceCommand,
        lifecycle::Decision,
        tests::{NoNativeParent, finish_job, finish_job_with_timeout},
    };

    fn choose(workspace: &mut ArchiveWorkspace, context: &egui::Context, label: &str) {
        let (alert, choices) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        let index = alert
            .actions
            .iter()
            .position(|action| action.label == platform_case(label))
            .unwrap_or_else(|| panic!("missing {label} in {alert:?}"));
        workspace.answer_creation_alert(
            NativeAlertAnswer::Action(index),
            Some(choices[index]),
            context,
        );
    }

    /// Choose `label` on a paged question, turning pages with Other
    /// Levels… or Other Sizes… until it shows.
    fn choose_paged(workspace: &mut ArchiveWorkspace, context: &egui::Context, label: &str) {
        for _ in 0..12 {
            let (alert, _) = workspace
                .new_archive
                .as_ref()
                .unwrap()
                .offer(workspace.appearance, true)
                .unwrap();
            if alert
                .actions
                .iter()
                .any(|action| action.label == platform_case(label))
            {
                return choose(workspace, context, label);
            }
            let next = alert
                .actions
                .iter()
                .find(|action| action.label.starts_with("Other "))
                .unwrap_or_else(|| panic!("no {label} and no other page in {alert:?}"))
                .label
                .clone();
            choose(workspace, context, &next);
        }
        panic!("{label} is on no page");
    }

    /// From the review, choose the setting `label` behind Options…,
    /// turning its pages with More Options… until it shows. A type with
    /// one setting opens it from Options… at once: Compression… then
    /// needs no choice.
    fn choose_setting(workspace: &mut ArchiveWorkspace, context: &egui::Context, label: &str) {
        choose(workspace, context, "Options…");
        for _ in 0..4 {
            let alert = shown(workspace);
            let offered = |text: &str| {
                alert
                    .actions
                    .iter()
                    .any(|action| action.label == platform_case(text))
            };
            if offered(label) {
                return choose(workspace, context, label);
            }
            if !offered("More Options…") {
                assert_eq!(
                    label, "Compression…",
                    "{label} is not a setting in {alert:?}"
                );
                return;
            }
            choose(workspace, context, "More Options…");
        }
        panic!("{label} is on no page of the options");
    }

    fn choose_destination(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        choose(workspace, context, "Choose Destination…");
        finish_job(workspace);
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateDestination { separate: false })
        );
    }

    /// Answer the save panel with `destination` as Save does with the type
    /// it opened with.
    fn save_as_reviewed(
        workspace: &mut ArchiveWorkspace,
        destination: PathBuf,
        context: &egui::Context,
    ) {
        let selected = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .destination_request()
            .3
            .selected;
        workspace.creation_destination_picked(Some(destination), Some(selected), context);
    }

    /// Answer the save panel with `destination` as the type `chosen`.
    fn save_as_type(
        workspace: &mut ArchiveWorkspace,
        destination: PathBuf,
        chosen: PanelFormat,
        context: &egui::Context,
    ) {
        let index = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .panel_formats()
            .iter()
            .position(|format| *format == chosen)
            .unwrap_or_else(|| panic!("the panel does not offer {chosen:?}"));
        workspace.creation_destination_picked(Some(destination), Some(index), context);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn file_manager_compression_reviews_the_selection_before_writing() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("-One.txt");
        let directory = folder.path().join("Two files");
        std::fs::write(&file, b"first").unwrap();
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("Contents.txt"), b"second").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.new_archive_from_files(vec![file.clone(), directory.clone()], &context);
        let creation = workspace.new_archive.as_ref().unwrap();
        let (alert, _) = creation.offer(workspace.appearance, true).unwrap();
        assert!(
            alert.detail.contains("2 items selected"),
            "{}",
            alert.detail
        );
        assert_eq!(creation.sources, [file.clone(), directory.clone()]);
        assert!(creation.inputs.is_none());

        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        let (alert, _) = creation.offer(workspace.appearance, true).unwrap();
        let review = alert.details.as_deref().unwrap();
        assert!(review.contains("-One.txt"), "{review}");
        assert!(review.contains("Two files/Contents.txt"), "{review}");
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert!(workspace.new_archive.is_none());
        assert_eq!(std::fs::read(&file).unwrap(), b"first");
        assert_eq!(
            std::fs::read(directory.join("Contents.txt")).unwrap(),
            b"second"
        );
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    #[test]
    fn native_new_archive_names_the_active_zip_write_limits_before_planning() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        let (alert, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        assert!(alert.detail.contains("ZIP write limits · No Limits"));
        // The limits are in the ZIP review's options and in Settings; the
        // first alert offers three actions (#502).
        assert_eq!(
            alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect::<Vec<_>>(),
            cased(&["Add Files…", "Add Folders…", "Review Contents…"])
        );
    }

    /// The save panel of the free edition has no 7z and RAR, the review
    /// does not name what is missing, and the worker refuses both (#784).
    #[test]
    fn the_free_edition_offers_zip_and_tar_and_no_password_or_volumes() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("notes.txt");
        std::fs::write(&file, b"meeting notes").unwrap();
        let context = egui::Context::default();
        let reviewed = |edition| {
            let mut workspace = ArchiveWorkspace {
                edition,
                ..ArchiveWorkspace::default()
            };
            plan(&mut workspace, &context, vec![file.clone()]);
            workspace
        };
        let full = reviewed(BuildVariant::Full);
        let free = reviewed(BuildVariant::Free);
        let formats =
            |workspace: &ArchiveWorkspace| workspace.new_archive.as_ref().unwrap().panel_formats();
        let mut without = formats(&full);
        without.retain(|format| {
            !matches!(
                format,
                PanelFormat::Rar | PanelFormat::SevenZip | PanelFormat::Cab | PanelFormat::Wim
            )
        });
        assert_eq!(formats(&free), without);
        let creation = free.new_archive.as_ref().unwrap();
        let separated: Vec<_> = creation
            .destination_request()
            .3
            .formats
            .iter()
            .filter(|format| format.separated)
            .map(|format| format.name.clone())
            .collect();
        assert_eq!(separated, ["TAR archive", "gzip file"]);

        assert!(shown(&full).detail.contains("No password."));
        let detail = shown(&free).detail;
        assert!(
            !detail.contains("ncrypt") && !detail.contains("password"),
            "Free displayed a password control"
        );

        let offers = |workspace: &ArchiveWorkspace| {
            let creation = workspace.new_archive.as_ref().unwrap();
            let items = creation.option_items(false);
            items.iter().any(|(label, ..)| *label == "Volumes…")
        };
        assert!(offers(&full) && !offers(&free));

        let checked_in = |format, encrypted, volumes| {
            let task = super::super::jobs::Task::CheckCreation {
                inputs: creation.inputs.clone().unwrap(),
                options: CreateOptions {
                    format,
                    volumes,
                    ..creation.options
                },
                encrypted,
            };
            super::super::edition::check(BuildVariant::Free, &task).is_ok()
        };
        let checked = |format, encrypted| checked_in(format, encrypted, None);
        let volumes = VolumeOptions {
            size: 100_000_000,
            kind: VolumeKind::Native,
        };
        assert!(!checked_in(CreateFormat::Zip, false, Some(volumes)));
        assert!(checked(CreateFormat::Zip, false));
        assert!(checked(PanelFormat::Tar(None).default_format(), false));
        assert!(!checked(CreateFormat::Zip, true));
        assert!(!checked(PanelFormat::Rar.default_format(), false));
        assert!(!checked(PanelFormat::SevenZip.default_format(), false));
        assert!(!checked(PanelFormat::Cab.default_format(), false));
        assert!(!checked(PanelFormat::Wim.default_format(), false));
    }

    /// Answer action `index` of the alert New Archive shows, then let a job
    /// it started finish.
    fn answer_action(
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        scroll: bool,
        index: usize,
    ) {
        let (_, choices) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, scroll)
            .unwrap();
        workspace.answer_creation_alert(
            NativeAlertAnswer::Action(index),
            Some(choices[index]),
            context,
        );
        finish_job(workspace);
    }

    /// New Archive at its first alert of `format` with `sources`: the
    /// review for a ZIP, the type's first question for another type
    /// chosen in the save panel. With `separate`, the review of Separate
    /// Outputs of that type, which Format… chose at its default level.
    fn start_type(
        context: &egui::Context,
        sources: &[PathBuf],
        format: PanelFormat,
        separate: bool,
        destination: &Path,
    ) -> ArchiveWorkspace {
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, context, sources.to_vec());
        if separate {
            choose_setting(&mut workspace, context, "One ZIP per Input…");
            finish_job(&mut workspace);
            if let PanelFormat::Stream(stream) = format {
                choose_setting(&mut workspace, context, "Format…");
                let (label, _) = separate_format_action(BatchOutput::Stream(stream));
                choose_paged(&mut workspace, context, label);
                if let Some(default) = stream
                    .default_level()
                    .filter(|_| first_step(format).is_some())
                {
                    choose_paged(&mut workspace, context, STREAM_LEVELS[default as usize]);
                }
                finish_job(&mut workspace);
            }
        } else if format != PanelFormat::Zip {
            panel_type(&mut workspace, context, destination.to_path_buf(), format);
        }
        workspace
    }

    /// Every alert of New Archive, for each type and with and without the
    /// scrolling review, offers three actions at most besides Cancel
    /// (#502). The walk answers every action of every alert it reaches
    /// from the start of each type, until an action leaves the alerts for
    /// a picker, the save panel or a password prompt.
    #[test]
    fn every_new_archive_alert_has_at_most_three_actions_besides_cancel() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("notes.txt");
        std::fs::write(&file, b"meeting notes").unwrap();
        // Seven files take two pages of rows without the scrolling review.
        let many = folder.path().join("Field Notes");
        std::fs::create_dir(&many).unwrap();
        for index in 0..7 {
            std::fs::write(many.join(format!("reading-{index}.csv")), b"time,depth\n").unwrap();
        }
        let context = egui::Context::default();
        // Separate Outputs of gzip files from a file and a folder, which a
        // gzip file cannot hold, so the review lists it as skipped (#379).
        let mixed = vec![file.clone(), many.clone()];
        let starts = [
            (vec![many.clone()], PanelFormat::Zip, false),
            (vec![many.clone()], PanelFormat::Rar, false),
            (vec![many.clone()], PanelFormat::SevenZip, false),
            (vec![many.clone()], PanelFormat::Tar(None), false),
            (
                vec![many.clone()],
                PanelFormat::Tar(Some(StreamFormat::Xz)),
                false,
            ),
            (
                vec![file.clone()],
                PanelFormat::Stream(StreamFormat::Xz),
                false,
            ),
            (mixed, PanelFormat::Stream(StreamFormat::Gzip), true),
        ];
        for scroll in [true, false] {
            let mut seen = std::collections::HashSet::new();
            let mut questions = std::collections::BTreeSet::new();
            let mut offered = std::collections::BTreeSet::new();
            for (sources, format, separate) in &starts {
                let destination = folder.path().join("New Archive");
                let mut paths = vec![Vec::<usize>::new()];
                while let Some(path) = paths.pop() {
                    let mut workspace =
                        start_type(&context, sources, *format, *separate, &destination);
                    for &index in &path {
                        answer_action(&mut workspace, &context, scroll, index);
                    }
                    let Some(creation) = workspace.new_archive.as_ref() else {
                        continue;
                    };
                    let Some((alert, _)) = creation.offer(workspace.appearance, scroll) else {
                        continue;
                    };
                    let labels: Vec<String> = alert
                        .actions
                        .iter()
                        .map(|action| action.label.to_string())
                        .collect();
                    assert!(
                        labels.len() <= 3,
                        "{format:?} after {path:?} (scroll {scroll}): {} offers {labels:?}",
                        alert.question
                    );
                    // A RAR 5 volume set leads to the Recovery Volumes
                    // question, and the same level under Separate Outputs
                    // to another review.
                    let rar = creation
                        .rar()
                        .map(|rar| (rar.version == RarVersion::Rar5, rar.volume_size.is_some()));
                    let key = (
                        alert.question.clone(),
                        labels.clone(),
                        rar,
                        creation.separate,
                    );
                    if !seen.insert(key) {
                        continue;
                    }
                    questions.insert(alert.question.clone());
                    offered.extend(labels.iter().cloned());
                    paths.extend((0..labels.len()).map(|index| {
                        let mut next = path.clone();
                        next.push(index);
                        next
                    }));
                }
            }
            // The walk reached the alerts of each type, its options and
            // the first alert.
            for question in [
                "New Archive",
                "Review New ZIP Archive",
                "Review New ZIP Archives",
                "ZIP Options",
                "ZIP Write Limits",
                "Compression Method",
                "ZIP Compatibility",
                "Review New RAR Archive",
                "RAR Options",
                "RAR Format",
                "Solid Compression",
                "Password Protection",
                "Recovery Record",
                "Recovery Volumes",
                "Review New 7z Archive",
                "7z Compression",
                "Review New TAR Archive",
                "TAR Format",
                "Review New Compressed File",
                "Review New Compressed Files",
                "Compression Options",
                "Output Format",
                "gzip Level",
            ] {
                assert!(
                    questions.contains(&platform_case(question)),
                    "the walk (scroll {scroll}) missed {question}: {questions:?}"
                );
            }
            // Without the scrolling review its rows are paged, and Add
            // More Inputs… moves into the options.
            let mut actions = vec![
                "Options…",
                "More Options…",
                "Add More Inputs…",
                "Format…",
                "Other Formats…",
                "Use Eligible Items…",
            ];
            if !scroll {
                actions.extend(["Next Page", "First Page"]);
            }
            for action in actions {
                assert!(
                    offered.contains(&platform_case(action)),
                    "the walk (scroll {scroll}) missed {action}: {offered:?}"
                );
            }
        }

        // A plan the ZIP write limits refused offers other limits first.
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        workspace.creation_sources_picked(Some(vec![many.clone()]));
        workspace.creation_planning_failed(&ArchiveError::LimitExceeded(
            "the archive would exceed 4 GiB".into(),
        ));
        assert_eq!(
            names(&workspace),
            cased(&["ZIP Write Limits…", "Add Files…", "Add Folders…"])
        );
        // Cancel in the limits returns to the alert that offered them.
        choose(&mut workspace, &context, "ZIP Write Limits…");
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert_eq!(
            names(&workspace),
            cased(&["ZIP Write Limits…", "Add Files…", "Add Folders…"])
        );
        // New inputs can be reviewed again under the same limits.
        workspace.creation_sources_picked(Some(vec![file.clone()]));
        assert_eq!(
            names(&workspace),
            cased(&["Add Files…", "Add Folders…", "Review Contents…"])
        );

        // Cancel in the options, or in a setting they open, returns to the
        // review unchanged.
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![file.clone()]);
        let review = (shown(&workspace).detail, names(&workspace));
        for path in [
            &["Options…"][..],
            &[
                "Options…",
                "More Options…",
                "More Options…",
                "ZIP Write Limits…",
            ],
        ] {
            for label in path {
                choose(&mut workspace, &context, label);
            }
            workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
            assert_eq!(
                (shown(&workspace).detail, names(&workspace)),
                review,
                "{path:?}"
            );
        }
    }

    #[test]
    #[ignore = "streams and verifies an isolated input above one GiB"]
    fn desktop_create_checks_and_writes_the_same_large_input() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("large.bin");
        let size = (1_u64 << 30) + 17;
        std::fs::File::create(&source)
            .unwrap()
            .set_len(size)
            .unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        choose(&mut workspace, &context, "Add Files…");
        workspace.native_picker_request.take().unwrap();
        workspace.creation_sources_picked(Some(vec![source]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        // Standard, chosen explicitly in the review's options, plans again
        // and skips an input over 1 GiB.
        choose_setting(&mut workspace, &context, "ZIP Write Limits…");
        choose(&mut workspace, &context, "Use Standard");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert_eq!(creation.summary.added, 0);
        assert_eq!(creation.summary.skipped, 1);

        choose_setting(&mut workspace, &context, "ZIP Write Limits…");
        choose(&mut workspace, &context, "Use Large Archives");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert_eq!(creation.summary.added, 1);
        assert_eq!(creation.summary.bytes, size);
        let (alert, _) = creation.offer(workspace.appearance, true).unwrap();
        assert!(alert.detail.contains("Large Archives · 16 GiB per entry"));

        choose_setting(&mut workspace, &context, "Compression…");
        choose(&mut workspace, &context, "Deflate…");
        choose_paged(&mut workspace, &context, "Level 1");
        choose(&mut workspace, &context, "Automatic");
        choose_destination(&mut workspace, &context);
        let destination = fixture.path().join("New Large.zip");
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job_with_timeout(&mut workspace, std::time::Duration::from_secs(180));
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.entries[0].size, size);
    }

    #[test]
    fn native_creation_plans_files_and_folders_before_opening_a_clean_archive() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        let empty = folder.path().join("Empty");
        let destination = folder.path().join("Workshop.zip");
        std::fs::write(&source, b"meeting notes").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000))
            .unwrap();
        std::fs::create_dir(&empty).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        choose(&mut workspace, &context, "Add Files…");
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateSources { folders: false })
        );
        workspace.creation_sources_picked(Some(vec![source.clone()]));
        choose(&mut workspace, &context, "Add Folders…");
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateSources { folders: true })
        );
        workspace.creation_sources_picked(Some(vec![empty.clone()]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        let (review, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        let rows = review
            .details
            .as_deref()
            .unwrap()
            .lines()
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].starts_with("Empty/ · Modification time "));
        assert!(rows[1].starts_with("notes.txt · Modification time 1970-01-01 00:16:40 UTC only"));
        assert!(!destination.exists());
        choose_setting(&mut workspace, &context, "Compression…");
        choose(&mut workspace, &context, "Store");
        choose(&mut workspace, &context, "Classic ZIP");
        choose_destination(&mut workspace, &context);
        workspace.creation_destination_picked(None, None, &context);
        assert!(!destination.exists());
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        assert!(workspace.file_job_active(), "{:?}", workspace.error);
        finish_job(&mut workspace);
        assert!(workspace.new_archive.is_none());
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(!workspace.has_unsaved_changes());
        let snapshot = &workspace.document.unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.capabilities().format.id, "zip");
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(std::fs::read(&source).unwrap(), b"meeting notes");
        assert!(empty.is_dir());
    }

    /// A queued job writes the new archive (#46): the window's worker
    /// stays free, Stop reaches the job, and New Archive shows its end.
    #[test]
    fn a_queued_job_writes_the_new_archive_and_stop_reaches_it() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"meeting notes").unwrap();
        let destination = folder.path().join("Notes.zip");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let held = crate::tests::hold_jobs(&mut workspace);

        plan(&mut workspace, &context, vec![source.clone()]);
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        let request = held.try_recv().expect("the creation started");
        assert!(matches!(request.task, Task::Create { .. }));
        assert!(workspace.current.is_none(), "the worker stays free");
        assert!(workspace.toolbar_state().can_cancel);
        assert_eq!(workspace.operations.rows().len(), 1);
        workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
        assert!(request.cancel.is_cancelled());
        assert_eq!(
            workspace.status,
            "Cancellation requested; waiting for the creation result…"
        );
        assert!(!workspace.toolbar_state().can_cancel);
        held.send(crate::jobs::Reply {
            ticket: request.ticket,
            result: Err(ArchiveError::Cancelled),
        });
        workspace.poll();
        assert!(workspace.new_archive.is_none());
        assert_eq!(workspace.status, "New Archive canceled.");
        assert!(workspace.operations.is_idle());
        assert!(!destination.exists());

        plan(&mut workspace, &context, vec![source.clone()]);
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        let request = held.try_recv().expect("the second creation started");
        held.run(&request, &context);
        workspace.poll();
        assert!(workspace.new_archive.is_none());
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(
            workspace.status.starts_with("Created Notes.zip"),
            "{}",
            workspace.status
        );
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert!(workspace.operations.is_idle());
    }

    /// The labels of the step New Archive offers now.
    fn names(workspace: &ArchiveWorkspace) -> Vec<String> {
        shown(workspace)
            .actions
            .iter()
            .map(|action| action.label.to_string())
            .collect()
    }

    fn shown(workspace: &ArchiveWorkspace) -> NativeAlert {
        workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap()
            .0
    }

    /// The settings behind the review's Options…, as this platform
    /// writes them.
    fn settings(workspace: &ArchiveWorkspace) -> Vec<String> {
        workspace
            .new_archive
            .as_ref()
            .unwrap()
            .option_items(false)
            .iter()
            .map(|(label, ..)| platform_case(label))
            .collect()
    }

    /// `labels` as this platform writes them.
    fn cased(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|label| platform_case(label)).collect()
    }

    fn plan(workspace: &mut ArchiveWorkspace, context: &egui::Context, sources: Vec<PathBuf>) {
        workspace.dispatch_command(WorkspaceCommand::NewArchive, context);
        workspace.creation_sources_picked(Some(sources));
        choose(workspace, context, "Review Contents…");
        finish_job(workspace);
    }

    /// From the review, choose `chosen` in the save panel with `name` in
    /// `folder`; nothing is written, and the type's settings follow.
    fn panel_type(
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        destination: PathBuf,
        chosen: PanelFormat,
    ) {
        choose_destination(workspace, context);
        save_as_type(workspace, destination, chosen, context);
        assert!(!workspace.file_job_active());
    }

    #[test]
    fn zstd_native_level_defaults_to_one_and_cancel_returns_to_review() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Meeting notes.txt");
        let destination = source.with_extension("txt.zst");
        let original = b"Coffee at nine.\n";
        std::fs::write(&source, original).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source.clone()]);
        panel_type(
            &mut workspace,
            &context,
            destination.clone(),
            PanelFormat::Stream(StreamFormat::Zstd),
        );
        let (alert, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, false)
            .unwrap();
        assert_eq!(alert.question, platform_case("Zstandard Level"));
        assert_eq!(alert.default_label(), "Level 1");
        assert_eq!(names(&workspace), cased(&["Level 1", "Level 2", "Level 3"]));
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert!(matches!(
            workspace.new_archive.as_ref().unwrap().step,
            Step::Review
        ));
        assert!(!workspace.file_job_active());
        assert!(!destination.exists());
        assert_eq!(std::fs::read(source).unwrap(), original);
    }

    #[test]
    fn one_file_can_become_a_verified_stream_and_more_inputs_return_to_zip() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        let other = folder.path().join("other.txt");
        std::fs::write(&source, b"meeting notes, meeting notes, meeting notes").unwrap();
        std::fs::write(&other, b"other").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source.clone()]);
        // A ZIP is reviewed first; Compression… offers its methods only.
        choose_setting(&mut workspace, &context, "Compression…");
        assert_eq!(names(&workspace), cased(&["Deflate…", "Store"]));
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);

        // The save panel offers every type, and for one file the single-file
        // formats as well, with the reviewed ZIP selected.
        choose_destination(&mut workspace, &context);
        let creation = workspace.new_archive.as_ref().unwrap();
        let (title, name, directory, formats) = creation.destination_request();
        assert_eq!(title, platform_case("Create Archive"));
        assert_eq!(name, "notes.txt.zip");
        assert_eq!(directory, None);
        assert_eq!(formats.label, "Format:");
        assert_eq!(formats.selected, 0);
        let types = formats
            .formats
            .iter()
            .map(|format| (format.name.as_str(), format.extension.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(types.len(), 20);
        assert_eq!(
            types[..7],
            [
                ("ZIP archive", "zip"),
                ("7z archive", "7z"),
                ("RAR archive", "rar"),
                ("CAB archive", "cab"),
                ("WIM image", "wim"),
                ("TAR archive", "tar"),
                ("TAR archive with gzip", "tar.gz"),
            ]
        );
        assert_eq!(types[13..15], [("gzip file", "gz"), ("XZ file", "xz")]);
        let separated = formats
            .formats
            .iter()
            .enumerate()
            .filter(|(_, format)| format.separated)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        assert_eq!(separated, [5, 13]);

        // The panel chose an XZ file and kept the name it was given; the
        // name gets the type's suffix, and XZ's levels follow, the default
        // first and at most three buttons to a page.
        save_as_type(
            &mut workspace,
            folder.path().join("notes.txt.zip"),
            PanelFormat::Stream(StreamFormat::Xz),
            &context,
        );
        let destination = folder.path().join("notes.txt.xz");
        assert!(!destination.exists());
        assert_eq!(shown(&workspace).question, platform_case("XZ Level"));
        assert_eq!(names(&workspace), cased(&["Level 6", "Other Levels…"]));
        choose(&mut workspace, &context, "Other Levels…");
        assert_eq!(
            names(&workspace),
            cased(&["Level 0", "Level 1", "Other Levels…"])
        );
        choose(&mut workspace, &context, "Level 1");
        // A stream has no write limits, so the inputs are planned again
        // without the ZIP ones.
        assert!(workspace.new_archive.as_ref().unwrap().step == Step::Planning);
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.planned_unlimited);
        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New Compressed File"));
        assert!(
            review
                .detail
                .contains("XZ level 1 · One file, without a ZIP"),
            "{}",
            review.detail
        );
        // A stream stores no time or permissions, so the row shows neither,
        // and a stream has no per-input layout.
        assert_eq!(review.details.as_deref(), Some("notes.txt"));
        assert!(!settings(&workspace).contains(&platform_case("One ZIP per Input…")));
        // Choose Destination opens the panel again where it was, as XZ.
        let (_, name, directory, formats) = creation.destination_request();
        assert_eq!(name, "notes.txt.xz");
        assert_eq!(directory.as_deref(), Some(folder.path()));
        assert_eq!(formats.formats[formats.selected].extension, "xz");

        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.capabilities().format.id, "xz");
        assert_eq!(snapshot.entries.len(), 1);
        assert_eq!(snapshot.entries[0].name.display, "notes.txt");
        assert_eq!(snapshot.entries[0].recorded_size(), Some(43));
        assert_eq!(super::super::method_label(&snapshot.entries[0]), "LZMA2");

        // Zstandard's three levels fit one page, the default first (#380).
        // A second input cannot go into a stream: the plan becomes a ZIP.
        plan(&mut workspace, &context, vec![source.clone()]);
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("notes.txt.zst"),
            PanelFormat::Stream(StreamFormat::Zstd),
        );
        let question = shown(&workspace);
        assert_eq!(question.question, platform_case("Zstandard Level"));
        assert_eq!(
            question.detail,
            "Level 1, the default, is fastest. Level 3 gives the smallest files."
        );
        assert_eq!(names(&workspace), cased(&["Level 1", "Level 2", "Level 3"]));
        choose(&mut workspace, &context, "Level 3");
        finish_job(&mut workspace);
        assert_eq!(
            workspace.new_archive.as_ref().unwrap().stream(),
            Some(StreamWriteOptions {
                format: StreamFormat::Zstd,
                level: 3
            })
        );
        choose(&mut workspace, &context, "Add More Inputs…");
        workspace.creation_sources_picked(Some(vec![other]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert_eq!(creation.options.format, CreateFormat::Zip);
        let review = shown(&workspace);
        assert!(
            review.detail.contains("Zstandard compresses one file"),
            "{}",
            review.detail
        );
        // That plan had no write limits; the ZIP is planned again with them
        // before a destination is chosen.
        assert!(creation.planned_unlimited);
        choose(&mut workspace, &context, "Choose Destination…");
        assert!(workspace.new_archive.as_ref().unwrap().step == Step::Planning);
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(!creation.planned_unlimited);
        assert!(creation.step == Step::Review);
        // Two files offer no single-file format, and the name the panel
        // chose comes back as a ZIP.
        let (_, name, _, formats) = creation.destination_request();
        assert_eq!(formats.formats.len(), 13);
        assert_eq!(name, "notes.txt.zip");
    }

    #[test]
    fn cab_selection_reviews_stored_files_without_a_compression_prompt() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"Field notes.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let destination = folder.path().join("Notes.cab");
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            destination.clone(),
            PanelFormat::Cab,
            &context,
        );
        finish_job(&mut workspace);

        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New CAB Archive"));
        assert!(review.detail.contains("Store · CAB archive"));
        // Volumes… is the only option.
        assert_eq!(
            names(&workspace),
            cased(&["Choose Destination…", "Add More Inputs…", "Options…"])
        );

        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.capabilities().format.id, "cab");
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.entries.len(), 1);
    }

    #[test]
    fn wim_selection_reviews_one_image_without_a_compression_prompt() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"Field notes.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let destination = folder.path().join("Notes.wim");
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            destination.clone(),
            PanelFormat::Wim,
            &context,
        );
        finish_job(&mut workspace);

        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New WIM Image"));
        assert!(review.detail.contains("LZX · WIM with one image"));
        // Volumes… is the only option.
        assert_eq!(
            names(&workspace),
            cased(&["Choose Destination…", "Add More Inputs…", "Options…"])
        );

        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.capabilities().format.id, "wim");
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.entries.len(), 1);
    }

    /// A ZIP stores links: the review shows each target and the warning
    /// about one that leads out, and the window says it again after the
    /// save. A WIM stores none, so its review lists them as left out.
    #[cfg(unix)]
    #[test]
    fn the_review_shows_stored_links_and_warns_about_one_that_leads_out() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("notes.txt"), b"Field notes.\n").unwrap();
        std::os::unix::fs::symlink("notes.txt", source.join("latest")).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", source.join("hosts")).unwrap();
        let warning = "\"Field Notes/hosts\" is a link to the absolute path \"/etc/hosts\". \
                       It is stored as it is, as tar stores it, so the archive shows a path \
                       of this computer. ArcForge's extraction does not create it as a link; \
                       other tools may, and it then points to that path on their system.";
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source.clone()]);
        let review = shown(&workspace);
        assert!(review.detail.contains(warning), "{}", review.detail);
        let rows = review.details.unwrap();
        assert!(
            rows.contains("Field Notes/hosts · Link to /etc/hosts · absolute target"),
            "{rows}"
        );
        assert!(
            rows.contains("Field Notes/latest · Link to notes.txt ·"),
            "{rows}"
        );

        let destination = folder.path().join("Field Notes.zip");
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        let error = workspace.error.clone().unwrap_or_default();
        assert!(error.contains(warning), "{error}");
        // The folder, the file and the two links, which are counted apart.
        assert!(
            workspace.status.contains(" · 4 entries · 2 links · "),
            "{}",
            workspace.status
        );
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        let hosts = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "Field Notes/hosts")
            .unwrap();
        assert_eq!(hosts.kind, arcforge_core::archive::EntryKind::Symlink);
        // A ZIP keeps a renamed link's target, so a link can be renamed.
        workspace.selected_entries = std::collections::BTreeSet::from([hosts.id]);
        assert!(workspace.rename_selection_available());

        plan(&mut workspace, &context, vec![source]);
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            folder.path().join("Field Notes.wim"),
            PanelFormat::Wim,
            &context,
        );
        finish_job(&mut workspace);
        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New WIM Image"));
        assert!(!review.detail.contains(warning), "{}", review.detail);
        let rows = review.details.unwrap();
        assert!(
            rows.contains(
                "Field Notes/hosts · Skip · is a link; ArcForge stores links only when it \
                 creates a ZIP or TAR archive"
            ),
            "{rows}"
        );
        assert!(!rows.contains("Link to"), "{rows}");
    }

    /// Another format may not hold a name that the disk holds.
    #[cfg(unix)]
    #[test]
    fn the_review_names_the_files_that_the_chosen_format_cannot_store() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("notes.txt"), b"Field notes.\n").unwrap();
        std::fs::write(source.join("What's new?.txt"), b"News.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let rows = shown(&workspace).details.unwrap();
        assert!(!rows.contains("cannot be an archive name"), "{rows}");

        let destination = folder.path().join("Field Notes.wim");
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            destination.clone(),
            PanelFormat::Wim,
            &context,
        );
        finish_job(&mut workspace);
        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New WIM Image"));
        let rows = review.details.unwrap();
        assert!(
            rows.contains(
                "Field Notes/What's new?.txt · Skip · cannot be an archive name: the format \
                 holds only names that Windows allows"
            ),
            "{rows}"
        );
        assert!(
            names(&workspace).contains(&platform_case("Create with Eligible Items").to_string())
                || names(&workspace).contains(&platform_case("Use Eligible Items…").to_string()),
            "{:?}",
            names(&workspace)
        );
        assert!(!destination.exists());
    }

    #[test]
    fn new_archive_can_plan_write_and_select_a_standalone_7z() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"Field notes.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let destination = folder.path().join("Field Notes.7z");
        // Cancel in the 7z question keeps the ZIP.
        panel_type(
            &mut workspace,
            &context,
            destination.clone(),
            PanelFormat::SevenZip,
        );
        assert_eq!(shown(&workspace).question, platform_case("7z Compression"));
        assert_eq!(names(&workspace), cased(&["LZMA2", "Store"]));
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.step == Step::Review);
        assert_eq!(creation.options.format, CreateFormat::Zip);
        assert_eq!(creation.destination_request().1, "Field Notes.zip");

        panel_type(
            &mut workspace,
            &context,
            destination.clone(),
            PanelFormat::SevenZip,
        );
        choose(&mut workspace, &context, "LZMA2");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.planned_unlimited);
        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New 7z Archive"));
        assert!(review.detail.contains(SEVENZ_CREATE_POLICY.summary));
        assert_eq!(creation.destination_request().1, "Field Notes.7z");

        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.capabilities().format.id, "7z");
        assert_eq!(snapshot.entries.len(), 1);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_folder_can_become_a_rar_archive_and_solid_rar4_warns_about_libarchive() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("readings.csv"), b"time,depth\n".repeat(300)).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source.clone()]);
        let destination = folder.path().join("Field Notes.rar");
        // Cancel in each RAR question goes back to the review of the ZIP,
        // keeps the plan and opens the panel again at the chosen name.
        for path in [&[][..], &["RAR 5…"], &["RAR 5…", "Normal"]] {
            panel_type(
                &mut workspace,
                &context,
                folder.path().join("Field Notes.rar"),
                PanelFormat::Rar,
            );
            assert!(!destination.exists());
            for label in path {
                choose(&mut workspace, &context, label);
            }
            workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
            let creation = workspace.new_archive.as_ref().expect("still planned");
            assert!(creation.step == Step::Review, "{path:?}");
            assert_eq!(
                shown(&workspace).question,
                platform_case("Review New ZIP Archive"),
                "{path:?}"
            );
            assert_eq!(creation.destination_request().1, "Field Notes.zip");
        }
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("Field Notes.rar"),
            PanelFormat::Rar,
        );
        assert_eq!(shown(&workspace).question, platform_case("RAR Format"));
        assert_eq!(names(&workspace), cased(&["RAR 5…", "RAR 4…"]));
        choose(&mut workspace, &context, "RAR 4…");
        // RAR's default level comes first, two levels to a page.
        assert_eq!(
            names(&workspace),
            cased(&["Normal", "Good", "Other Levels…"])
        );
        choose(&mut workspace, &context, "Other Levels…");
        assert_eq!(names(&workspace), cased(&["Best", "Other Levels…"]));
        choose(&mut workspace, &context, "Other Levels…");
        assert_eq!(
            names(&workspace),
            cased(&["Store", "Fastest", "Other Levels…"])
        );
        choose_paged(&mut workspace, &context, "Fast");
        let solid = shown(&workspace);
        assert_eq!(solid.question, platform_case("Solid Compression"));
        assert!(
            solid.detail.contains(SOLID_RAR4_WARNING),
            "{}",
            solid.detail
        );
        assert!(matches!(solid.kind, AlertKind::Warning));
        choose(&mut workspace, &context, "Solid");
        // A RAR archive has no write limits, so the inputs are planned again
        // without the ZIP ones.
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.planned_unlimited);
        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New RAR Archive"));
        assert!(
            review.detail.contains("RAR 4 · Fast · Solid · RAR archive"),
            "{}",
            review.detail
        );
        assert!(
            review.detail.contains(SOLID_RAR4_WARNING),
            "{}",
            review.detail
        );
        assert!(review.detail.contains(RAR_CREATE_POLICY.summary));
        assert!(matches!(review.kind, AlertKind::Warning));
        assert!(!settings(&workspace).contains(&platform_case("One ZIP per Input…")));
        assert_eq!(creation.destination_request().1, "Field Notes.rar");

        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(
            workspace
                .status
                .starts_with("Created Field Notes.rar · 3 entries"),
            "{}",
            workspace.status
        );
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.capabilities().format.id, "rar");
        assert_eq!(snapshot.entries.len(), 3);

        // Store has no stream to make solid, so it skips that question, and
        // RAR 5 has no libarchive warning.
        plan(&mut workspace, &context, vec![source]);
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("Station Log.rar"),
            PanelFormat::Rar,
        );
        choose(&mut workspace, &context, "RAR 5…");
        // RAR 5 offers Smallest past RAR's Best.
        choose(&mut workspace, &context, "Other Levels…");
        assert_eq!(
            names(&workspace),
            cased(&["Best", RAR_SMALLEST_CHOICE, "Other Levels…"])
        );
        assert!(
            shown(&workspace).detail.contains("Smallest packs"),
            "{}",
            shown(&workspace).detail
        );
        choose_paged(&mut workspace, &context, "Store");
        finish_job(&mut workspace);
        let review = shown(&workspace);
        assert!(
            review
                .detail
                .contains("RAR 5 · Store · RAR archive\nNo password."),
            "{}",
            review.detail
        );
        assert!(!review.detail.contains("libarchive"));
        assert!(matches!(review.kind, AlertKind::Question));
        // Compression… changes the reviewed RAR's settings.
        choose_setting(&mut workspace, &context, "Compression…");
        assert_eq!(names(&workspace), cased(&["RAR 5…", "RAR 4…"]));
    }

    #[test]
    fn a_folder_can_become_a_compressed_tar_through_native_dialogs() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("readings.csv"), b"time,depth\n".repeat(300)).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source.clone()]);
        let destination = folder.path().join("Field Notes.tar.xz");
        let tar_xz = PanelFormat::Tar(Some(StreamFormat::Xz));
        // Cancel in each TAR question goes back to the review.
        for path in [&[][..], &["PAX…"]] {
            panel_type(&mut workspace, &context, destination.clone(), tar_xz);
            for label in path {
                choose(&mut workspace, &context, label);
            }
            workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
            let creation = workspace.new_archive.as_ref().expect("still planned");
            assert!(creation.step == Step::Review, "{path:?}");
            assert_eq!(creation.options.format, CreateFormat::Zip);
        }
        // The panel chose the compression; the header format and the level
        // follow.
        panel_type(&mut workspace, &context, destination.clone(), tar_xz);
        assert_eq!(shown(&workspace).question, platform_case("TAR Format"));
        assert_eq!(names(&workspace), cased(&["PAX…", "GNU…", "USTAR…"]));
        choose(&mut workspace, &context, "PAX…");
        // The default level comes first.
        assert_eq!(names(&workspace), cased(&["Level 6", "Other Levels…"]));
        choose(&mut workspace, &context, "Other Levels…");
        choose(&mut workspace, &context, "Other Levels…");
        assert_eq!(
            names(&workspace),
            cased(&["Level 2", "Level 3", "Other Levels…"])
        );
        choose(&mut workspace, &context, "Level 2");
        // A TAR has no write limits, so the inputs are planned again.
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.planned_unlimited);
        let review = shown(&workspace);
        assert_eq!(review.question, platform_case("Review New TAR Archive"));
        assert!(
            review
                .detail
                .contains("XZ level 2 · TAR (PAX)\nEncryption is unavailable."),
            "{}",
            review.detail
        );
        assert!(
            review
                .detail
                .contains(TarVariant::Pax.create_policy().summary)
        );
        assert!(!settings(&workspace).contains(&platform_case("Password…")));
        assert!(!settings(&workspace).contains(&platform_case("One ZIP per Input…")));
        assert_eq!(creation.destination_request().1, "Field Notes.tar.xz");

        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(
            workspace
                .status
                .starts_with("Created Field Notes.tar.xz · 3 entries"),
            "{}",
            workspace.status
        );
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.capabilities().format.id, "tar-pax");
        assert_eq!(snapshot.entries.len(), 3);

        // A plain TAR has no levels, so the header format is the last
        // question. A name typed without a suffix gets .tar.
        plan(&mut workspace, &context, vec![source]);
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("Field Notes"),
            PanelFormat::Tar(None),
        );
        assert_eq!(names(&workspace), cased(&["PAX", "GNU", "USTAR"]));
        choose(&mut workspace, &context, "USTAR");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_ref().unwrap();
        let review = shown(&workspace);
        assert!(
            review.detail.contains("Not compressed · TAR (USTAR)"),
            "{}",
            review.detail
        );
        assert_eq!(creation.destination_request().1, "Field Notes.tar");
    }

    /// The panel returns the type it showed: the reviewed one writes at
    /// once, and a name typed without an offered suffix gets the type's
    /// suffix, so the file's name matches its contents.
    #[test]
    fn the_reviewed_type_writes_with_its_own_suffix() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, folder.path().join("Notes.txt"), &context);
        assert!(workspace.file_job_active(), "{:?}", workspace.error);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), folder.path().join("Notes.txt.zip"));
        assert_eq!(snapshot.capabilities().format.id, "zip");
    }

    /// The review of `question` follows a switch to another type, with the
    /// folder and the name as typed, and that type selected in the panel.
    fn switched_to(
        workspace: &ArchiveWorkspace,
        question: &str,
        folder: &Path,
        name: &str,
        chosen: PanelFormat,
    ) {
        assert!(!workspace.file_job_active());
        let review = shown(workspace);
        assert_eq!(review.question, platform_case(question));
        let creation = workspace.new_archive.as_ref().unwrap();
        let (_, suggested, directory, formats) = creation.destination_request();
        assert_eq!(suggested, name);
        assert_eq!(directory.as_deref(), Some(folder));
        assert_eq!(
            creation.panel_formats()[formats.selected],
            chosen,
            "{formats:?}"
        );
    }

    /// A name typed with another type's suffix chooses that type, as the
    /// panel's own list does: its questions and its review follow, and the
    /// folder and the name stay (#502). The ZIP shown in the panel is not
    /// written.
    #[test]
    fn a_suffix_typed_for_another_type_chooses_it() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"notes, notes, notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source.clone()]);
        choose_destination(&mut workspace, &context);
        let typed = folder.path().join("Notes.RAR");
        save_as_type(&mut workspace, typed.clone(), PanelFormat::Zip, &context);
        assert_eq!(shown(&workspace).question, platform_case("RAR Format"));
        assert!(!folder.path().join("Notes.zip").exists());
        choose(&mut workspace, &context, "RAR 5…");
        choose_paged(&mut workspace, &context, "Store");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New RAR Archive",
            folder.path(),
            "Notes.RAR",
            PanelFormat::Rar,
        );
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, typed.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), typed);
        assert_eq!(snapshot.capabilities().format.id, "rar");

        // A two-part suffix counts as a whole: TAR with XZ.
        plan(&mut workspace, &context, vec![source.clone()]);
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            folder.path().join("Notes.tar.xz"),
            PanelFormat::Zip,
            &context,
        );
        assert_eq!(shown(&workspace).question, platform_case("TAR Format"));
        choose(&mut workspace, &context, "PAX…");
        choose(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New TAR Archive",
            folder.path(),
            "Notes.tar.xz",
            PanelFormat::Tar(Some(StreamFormat::Xz)),
        );

        // With a gzip file chosen, a compressed TAR's suffix still chooses
        // the TAR, its own twin included: the name stays Report.tar.gz.
        let report = folder.path().join("Report.txt");
        std::fs::write(&report, b"report, report, report").unwrap();
        workspace.cancel_new_archive();
        plan(&mut workspace, &context, vec![report]);
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            folder.path().join("Report.tar.gz"),
            PanelFormat::Stream(StreamFormat::Gzip),
            &context,
        );
        assert_eq!(shown(&workspace).question, platform_case("TAR Format"));
        choose(&mut workspace, &context, "PAX…");
        choose_paged(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New TAR Archive",
            folder.path(),
            "Report.tar.gz",
            PanelFormat::Tar(Some(StreamFormat::Gzip)),
        );
    }

    /// ArcForge for Windows offers a self-extracting 7z after 7z in the
    /// save panel, and a typed `.exe` chooses it (#120). Its compression
    /// question says what the archive is, its review has no Password…, and
    /// a wanted password is refused with the reason and No Password. Other
    /// hosts do not offer it.
    #[test]
    fn windows_offers_a_self_extracting_7z_without_a_password() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"notes, notes, notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let typed = folder.path().join("Notes.exe");
        let creation = workspace.new_archive.as_mut().unwrap();
        assert!(!creation.panel_formats().contains(&PanelFormat::SevenZipSfx));
        creation.self_extracting_host = true;
        assert_eq!(
            creation.panel_formats()[..4],
            [
                PanelFormat::Zip,
                PanelFormat::SevenZip,
                PanelFormat::SevenZipSfx,
                PanelFormat::Rar
            ]
        );
        let offered = &creation.destination_request().3.formats[2];
        assert_eq!(
            (offered.name.as_str(), offered.extension.as_str()),
            ("Self-extracting 7z archive", "exe")
        );

        choose_destination(&mut workspace, &context);
        save_as_type(&mut workspace, typed.clone(), PanelFormat::Zip, &context);
        let question = shown(&workspace);
        assert_eq!(question.question, platform_case("7z Compression"));
        assert!(
            question.detail.contains("a program for Windows"),
            "{}",
            question.detail
        );
        choose(&mut workspace, &context, "LZMA2");
        finish_job(&mut workspace);
        let creation = workspace.new_archive.as_mut().unwrap();
        assert!(creation.options.format.self_extracting());
        assert_eq!(
            PanelFormat::of(creation.options.format),
            PanelFormat::SevenZipSfx
        );
        assert!(
            creation
                .option_items(false)
                .iter()
                .all(|(label, ..)| *label != "Password…")
        );

        creation.wanted_password = PasswordPolicy::Ask;
        let problem = creation.password_problem().unwrap();
        assert!(
            problem.starts_with("A self-extracting archive cannot have a password"),
            "{problem}"
        );
        assert!(
            creation
                .option_items(false)
                .iter()
                .any(|(label, ..)| *label == "No Password")
        );

        // The test runs without the program beside it, as a damaged
        // installation would: the check before the save panel refuses with
        // the reason, and nothing is written.
        creation.wanted_password = PasswordPolicy::None;
        choose(&mut workspace, &context, "Choose Destination…");
        finish_job(&mut workspace);
        assert_eq!(workspace.native_picker_request.take(), None);
        let problem = workspace
            .new_archive
            .as_ref()
            .and_then(|creation| creation.problem.clone())
            .or_else(|| workspace.error.clone())
            .unwrap_or_default();
        assert!(problem.contains("self-extracting archive"), "{problem}");
        assert!(!typed.exists());
    }

    #[test]
    fn windows_arm_can_choose_x64_without_changing_the_compression() {
        for (compression, cpu, expected) in [
            ("Store", "x64", 0),
            ("LZMA2", "Arm64", SEVENZ_DEFAULT_LEVEL),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let source = folder.path().join("notes.txt");
            std::fs::write(&source, b"notes").unwrap();
            let context = egui::Context::default();
            let mut workspace = ArchiveWorkspace::default();
            plan(&mut workspace, &context, vec![source]);
            let creation = workspace.new_archive.as_mut().unwrap();
            creation.self_extracting_host = true;
            creation.arm64_host = true;
            let path = folder.path().join("Notes.exe");
            choose_destination(&mut workspace, &context);
            save_as_type(&mut workspace, path.clone(), PanelFormat::Zip, &context);
            let question = workspace
                .new_archive
                .as_ref()
                .unwrap()
                .offer(workspace.appearance, false)
                .unwrap()
                .0;
            assert_eq!(question.question, platform_case("7z Compression"));
            choose(&mut workspace, &context, compression);
            let question = workspace
                .new_archive
                .as_ref()
                .unwrap()
                .offer(workspace.appearance, false)
                .unwrap()
                .0;
            assert_eq!(question.question, "Which processor will run the archive?");
            assert!(question.detail.contains("Windows 11"), "{question:?}");
            assert!(question.detail.contains("Windows 10"));
            choose(&mut workspace, &context, cpu);
            finish_job(&mut workspace);
            let creation = workspace.new_archive.as_ref().unwrap();
            let opt = creation.sevenz().unwrap();
            assert!(opt.self_extracting);
            assert_eq!(opt.level, expected);
            assert_eq!(opt.sfx_x64, cpu == "x64");
            assert!(!path.exists());
        }
    }

    /// rfd's chooser, the fallback where no platform panel offers the
    /// types, does not report the filter; the name's suffix chooses the
    /// type, with the same questions and review as a platform panel.
    #[test]
    fn without_a_reported_type_the_typed_suffix_chooses_it() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"notes, notes, notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        choose_destination(&mut workspace, &context);
        let typed = folder.path().join("Notes.7z");
        let formats = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .destination_request()
            .3;
        let reported = formats.suffix_of(&typed);
        workspace.creation_destination_picked(Some(typed), Some(reported), &context);
        assert_eq!(shown(&workspace).question, platform_case("7z Compression"));
        choose(&mut workspace, &context, "Store");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New 7z Archive",
            folder.path(),
            "Notes.7z",
            PanelFormat::SevenZip,
        );
        // A name without an offered suffix keeps the type selected when the
        // chooser opened, the reviewed 7z, and gets its suffix.
        choose_destination(&mut workspace, &context);
        let formats = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .destination_request()
            .3;
        let plain = folder.path().join("Notes");
        let reported = formats.suffix_of(&plain);
        assert_eq!(reported, formats.selected);
        workspace.creation_destination_picked(Some(plain), Some(reported), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), folder.path().join("Notes.7z"));
    }

    /// Every question of every type has at most three buttons besides
    /// Cancel, in every page of its levels, sizes and shares (#502).
    #[test]
    fn no_type_or_setting_question_has_more_than_three_buttons() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let mut steps = vec![
            Step::Compression,
            Step::SevenZipCompression(false),
            Step::SevenZipCompression(true),
            Step::SevenZipTarget(SevenZipWriteOptions {
                self_extracting: true,
                ..Default::default()
            }),
            Step::RarFormat,
            Step::RarSolid(RarVersion::Rar4, 3),
            Step::PasswordChoice,
        ];
        steps.extend((0..9).map(Step::Level));
        steps.extend(
            [
                CreateCompression::Stored,
                CreateCompression::Deflate { level: 6 },
            ]
            .map(Step::Size),
        );
        for format in STREAM_FORMATS {
            steps.extend((0..12).map(|offset| Step::StreamLevel(format, offset)));
        }
        for version in RarVersion::ALL {
            steps.extend((0..7).map(|offset| Step::RarLevel(version, offset)));
        }
        for compression in TAR_COMPRESSION {
            steps.push(Step::TarFormat(compression));
            if let Some(format) = compression {
                for variant in [TarVariant::Pax, TarVariant::Gnu, TarVariant::Ustar] {
                    steps.extend((0..12).map(|offset| Step::TarLevel(variant, format, offset)));
                }
            }
        }
        steps.extend((0..8).map(Step::Volumes));
        steps.extend((0..4).map(Step::RarRecoveryRecord));
        steps.extend((0..4).map(Step::RarRecoveryVolumes));
        for volume_size in [None, Some(100_000_000)] {
            for version in RarVersion::ALL {
                let creation = workspace.new_archive.as_mut().unwrap();
                creation.options.format = CreateFormat::Rar(RarWriteOptions {
                    version,
                    volume_size,
                    ..RarWriteOptions::default()
                });
                for (index, step) in steps.iter().enumerate() {
                    workspace.new_archive.as_mut().unwrap().step = *step;
                    let Some((alert, choices)) = workspace
                        .new_archive
                        .as_ref()
                        .unwrap()
                        .offer(workspace.appearance, true)
                    else {
                        continue;
                    };
                    assert!(
                        alert.actions.len() <= 3,
                        "step {index}: {:?}",
                        alert.actions
                    );
                    assert_eq!(alert.actions.len(), choices.len());
                }
            }
        }
    }

    #[test]
    fn windows_labels_are_in_sentence_case() {
        for (title, sentence) in [
            ("Review New ZIP Archive", "Review new ZIP archive"),
            ("Choose Destination…", "Choose destination…"),
            ("Other Levels…", "Other levels…"),
            ("Encrypt Files and Names…", "Encrypt files and names…"),
            ("No Recovery Record", "No recovery record"),
            ("10% of the Volumes", "10% of the volumes"),
            ("Not Solid", "Not solid"),
            ("RAR 5…", "RAR 5…"),
            ("XZ Level", "XZ level"),
            ("7z Compression", "7z compression"),
            ("Brotli Level", "Brotli level"),
            ("Level 6", "Level 6"),
            ("Create Archive", "Create archive"),
            ("TAR Format", "TAR format"),
            ("ZIP Write Limits", "ZIP write limits"),
            ("ZIP Write Limits…", "ZIP write limits…"),
            ("Remove Limits", "Remove limits"),
            ("Use Standard", "Use standard"),
            ("Use Large Archives", "Use large archives"),
            // The menus that Windows writes in sentence case too: names and
            // file formats keep their case.
            ("Open Folder", "Open folder"),
            ("Enclosing Folder", "Enclosing folder"),
            ("Open Preview Window", "Open preview window"),
            ("Open in Default App", "Open in default app"),
            ("Extract Selected…", "Extract selected…"),
            ("Extract All…", "Extract all…"),
            ("Delete Selected", "Delete selected"),
            ("Select All", "Select all"),
            ("New Folder", "New folder"),
            ("New Archive…", "New archive…"),
            ("Portable Cleanup…", "Portable cleanup…"),
            ("Add Files…", "Add files…"),
            ("Update from Disk", "Update from disk"),
            ("Synchronize Folder…", "Synchronize folder…"),
            ("as Flat List", "as flat list"),
            ("Open With", "Open with"),
            ("Looking for Applications…", "Looking for applications…"),
            ("No Applications Found", "No applications found"),
            ("Folders First", "Folders first"),
            ("Auto Size Columns", "Auto size columns"),
            ("Total Size", "Total size"),
            ("CRC-32", "CRC-32"),
            ("Pin Folder to Sidebar", "Pin folder to sidebar"),
            ("Rename Pinned Folder…", "Rename pinned folder…"),
            ("Show Archive Count", "Show archive count"),
            ("Move Location Up", "Move location up"),
            ("Other Folder…", "Other folder…"),
            ("Move Archive To…", "Move archive to…"),
            ("Release Notes", "Release notes"),
            ("About ArcForge", "About ArcForge"),
            ("Convert Filenames to UTF-8…", "Convert filenames to UTF-8…"),
            ("Set Password…", "Set password…"),
            ("Change Password…", "Change password…"),
            ("Remove Password", "Remove password"),
            ("Open As…", "Open as…"),
            ("Sort By", "Sort by"),
            ("Info and Preview", "Info and preview"),
            ("macOS Metadata in Archives", "macOS metadata in archives"),
            ("macOS Metadata in Archives…", "macOS metadata in archives…"),
            ("Apply to Files", "Apply to files"),
            ("Keep as ._ Files", "Keep as ._ files"),
            ("Leave Out", "Leave out"),
        ] {
            assert_eq!(windows_case(title), sentence);
        }

        // macOS Metadata in Archives, in its menu item, title and buttons.
        for &current in AppleDoublePolicy::AVAILABLE {
            let (alert, choices) =
                crate::preferences::mac_metadata_alert(current, Appearance::Light);
            assert_eq!(alert.question, platform_case("macOS Metadata in Archives"));
            assert_eq!(choices[0], current);
            for action in &alert.actions {
                assert!(
                    ["Ask", "Apply to Files", "Keep as ._ Files", "Leave Out"]
                        .into_iter()
                        .any(|label| action.label == platform_case(label)),
                    "{} is not in the platform's case",
                    action.label
                );
            }
        }
        assert_eq!(
            crate::preferences::mac_metadata_command(),
            platform_case("macOS Metadata in Archives…")
        );

        // ZIP Write Limits is cased the same way wherever it opens: from
        // New Archive's options, from the Archive menu and in the messages
        // that name the command.
        for profile in ZipWriteProfile::ALL {
            let (alert, _) = write_limits_alert(profile, Appearance::Light);
            assert_eq!(alert.question, platform_case("ZIP Write Limits"));
            for action in &alert.actions {
                assert!(
                    ["Remove Limits", "Use Standard", "Use Large Archives"]
                        .into_iter()
                        .any(|label| action.label == platform_case(label)),
                    "{} is not in the platform's case",
                    action.label
                );
            }
        }
        let menu_item = |entries: &[MenuEntry]| {
            entries.iter().find_map(|entry| match entry {
                MenuEntry::Item {
                    title,
                    command: MenuCommand::Workspace(WorkspaceCommand::ZipWriteLimits),
                    ..
                } => Some(title.clone()),
                _ => None,
            })
        };
        let menus = ArchiveWorkspace::default().desktop_menus();
        let item = menus
            .iter()
            .find_map(|menu| match menu {
                MenuEntry::Submenu { title, entries, .. } if title == "Archive" => {
                    menu_item(entries)
                }
                _ => None,
            })
            .expect("Archive menu item");
        assert_eq!(item, platform_case(ZIP_WRITE_LIMITS));
        assert_eq!(
            crate::preferences::zip_write_limits_command(),
            platform_case(ZIP_WRITE_LIMITS)
        );
    }

    #[test]
    fn a_name_takes_the_suffix_of_the_chosen_type() {
        let formats = SaveFormats {
            label: "Format:".into(),
            formats: [
                ("ZIP archive", "zip"),
                ("TAR archive", "tar"),
                ("TAR archive with gzip", "tar.gz"),
                ("gzip file", "gz"),
            ]
            .map(|(name, extension)| SaveFormat {
                name: name.into(),
                extension: extension.into(),
                separated: false,
            })
            .into(),
            selected: 0,
            input: None,
        };
        assert_eq!(formats.name_with_suffix("Notes.zip", 2), "Notes.tar.gz");
        assert_eq!(formats.name_with_suffix("Notes.TAR.GZ", 0), "Notes.zip");
        assert_eq!(formats.name_with_suffix("Notes.tar.gz", 1), "Notes.tar");
        assert_eq!(formats.name_with_suffix("notes.txt", 3), "notes.txt.gz");
        assert_eq!(formats.name_with_suffix("Notes.ZIP", 0), "Notes.ZIP");
        // The chosen type decides: a typed suffix of another type is
        // replaced, also the tail of a two-part one (#549).
        assert_eq!(formats.name_with_suffix("Notes.tar", 0), "Notes.zip");
        assert_eq!(
            formats.name_with_suffix("Untitled.gz", 2),
            "Untitled.tar.gz"
        );
        // A gzip file never keeps a compressed TAR's suffix (#549), unless
        // the suffix is part of its input's own name.
        assert_eq!(
            formats.name_with_suffix("notes.txt.tar.gz", 3),
            "notes.txt.gz"
        );
        let notes_tar = SaveFormats {
            input: Some("Notes.tar".into()),
            ..formats
        };
        assert_eq!(
            notes_tar.name_with_suffix("Notes.tar.gz", 3),
            "Notes.tar.gz"
        );
        assert_eq!(notes_tar.name_with_suffix("Other.tar.gz", 3), "Other.gz");
    }

    /// A gzip file is never written under its TAR twin's name: the macOS
    /// Format pop-up once left notes.txt.tar.gz when the type went from TAR
    /// with gzip to a gzip file (#549). That name, answered with the gzip
    /// file chosen, is a TAR with gzip and nothing is written before its
    /// review. Only the one input's name with .gz is the gzip file: the
    /// gzip file of Notes.tar is Notes.tar.gz (#502).
    #[test]
    fn a_gzip_file_never_takes_a_compressed_tars_name() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"meeting notes, meeting notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(&mut workspace, &context, vec![source]);
        let formats = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .destination_request()
            .3;
        assert_eq!(formats.input.as_deref(), Some("notes.txt"));
        choose_destination(&mut workspace, &context);
        save_as_type(
            &mut workspace,
            folder.path().join("notes.txt.gz"),
            PanelFormat::Stream(StreamFormat::Gzip),
            &context,
        );
        choose_paged(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New Compressed File",
            folder.path(),
            "notes.txt.gz",
            PanelFormat::Stream(StreamFormat::Gzip),
        );
        choose_destination(&mut workspace, &context);
        let tar_named = folder.path().join("notes.txt.tar.gz");
        save_as_reviewed(&mut workspace, tar_named.clone(), &context);
        assert_eq!(shown(&workspace).question, platform_case("TAR Format"));
        choose(&mut workspace, &context, "PAX…");
        choose_paged(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New TAR Archive",
            folder.path(),
            "notes.txt.tar.gz",
            PanelFormat::Tar(Some(StreamFormat::Gzip)),
        );
        assert!(!tar_named.exists());
        assert!(!folder.path().join("notes.txt.gz").exists());

        // The gzip file of the one input Notes.tar keeps its name.
        let notes_tar = folder.path().join("Notes.tar");
        std::fs::write(&notes_tar, b"not really a TAR, only its name").unwrap();
        workspace.cancel_new_archive();
        plan(&mut workspace, &context, vec![notes_tar]);
        choose_destination(&mut workspace, &context);
        let gzip_named = folder.path().join("Notes.tar.gz");
        save_as_type(
            &mut workspace,
            gzip_named.clone(),
            PanelFormat::Stream(StreamFormat::Gzip),
            &context,
        );
        choose_paged(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        switched_to(
            &workspace,
            "Review New Compressed File",
            folder.path(),
            "Notes.tar.gz",
            PanelFormat::Stream(StreamFormat::Gzip),
        );
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, gzip_named.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), gzip_named);
        assert_eq!(snapshot.capabilities().format.id, "gzip");
    }

    #[test]
    fn a_level_page_holds_at_most_two_levels_beside_other_levels() {
        assert_eq!(level_page(2, 0), (0..2, None));
        assert_eq!(level_page(3, 1), (0..3, None));
        assert_eq!(level_page(9, 5), (5..7, Some(7)));
        assert_eq!(level_page(9, 7), (7..9, Some(0)));
        assert_eq!(level_page(7, 6), (6..7, Some(0)));
        assert_eq!(default_offset(&(1..=9), 6), 5);
        assert_eq!(default_offset(&(0..=6), 6), 6);
    }

    #[test]
    fn a_rar_archive_can_be_written_as_a_volume_set_from_the_review() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let offer = |workspace: &ArchiveWorkspace| {
            workspace
                .new_archive
                .as_ref()
                .unwrap()
                .offer(workspace.appearance, true)
                .unwrap()
                .0
        };
        rar_review(&mut workspace, &context, &source, "RAR 5…");
        choose_setting(&mut workspace, &context, "Volumes…");
        let volumes = offer(&workspace);
        assert_eq!(volumes.question, platform_case("Volumes"));
        assert!(
            volumes.detail.contains("Archive.part01.rar"),
            "{}",
            volumes.detail
        );
        // One file first, then the sizes two to a page.
        assert_eq!(
            names(&workspace),
            cased(&["One File", "100 MB", "Other Sizes…"])
        );
        // Cancel goes back to the review and keeps one file.
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert!(workspace.new_archive.as_ref().unwrap().step == Step::Review);
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "Other Sizes…");
        assert_eq!(
            names(&workspace),
            cased(&["700 MB (CD)", "1 GB", "Other Sizes…"])
        );
        choose(&mut workspace, &context, "Other Sizes…");
        assert_eq!(
            names(&workspace),
            cased(&["4 GB (FAT32)", "4.7 GB (DVD)", "Other Sizes…"])
        );
        choose(&mut workspace, &context, "Other Sizes…");
        assert_eq!(
            names(&workspace),
            cased(&["25 GB (Blu-ray)", "Other Sizes…"])
        );
        choose_paged(&mut workspace, &context, "4 GB (FAT32)");
        let review = offer(&workspace);
        assert!(
            review
                .detail
                .contains("RAR 5 · Normal · Volumes of 4 GB (FAT32) · RAR volume set"),
            "{}",
            review.detail
        );
        // A set this small has one volume, named as the first of a set.
        choose_destination(&mut workspace, &context);
        let destination = folder.path().join("Field Notes.rar");
        save_as_reviewed(&mut workspace, destination, &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let first = folder.path().join("Field Notes.part01.rar");
        assert!(first.is_file());
        assert!(!folder.path().join("Field Notes.rar").exists());
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.path(), first);
        assert!(
            workspace
                .status
                .starts_with("Created Field Notes.part01.rar · "),
            "{}",
            workspace.status
        );
    }

    /// The RAR review of `source` as RAR 5 or RAR 4, Normal, not solid.
    fn rar_review(
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        source: &std::path::Path,
        version: &str,
    ) {
        plan(workspace, context, vec![source.to_owned()]);
        panel_type(
            workspace,
            context,
            source.with_extension("rar"),
            PanelFormat::Rar,
        );
        choose(workspace, context, version);
        choose(workspace, context, "Normal");
        choose(workspace, context, "Not Solid");
        finish_job(workspace);
    }

    fn offered(workspace: &ArchiveWorkspace) -> (NativeAlert, Vec<String>) {
        let (alert, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        let labels = alert
            .actions
            .iter()
            .map(|action| action.label.to_string())
            .collect();
        (alert, labels)
    }

    /// Recovery… on the review of a RAR 5 volume set asks for a recovery
    /// record and then for recovery volumes, and the review lists both;
    /// One File drops the recovery volumes and says why (#83).
    #[test]
    fn a_rar5_volume_set_takes_a_recovery_record_and_recovery_volumes() {
        use arcforge_core::archive::rar::RAR_RECOVERY_VOLUMES_NEED_SET;
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        rar_review(&mut workspace, &context, &source, "RAR 5…");
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "100 MB");
        choose_setting(&mut workspace, &context, "Recovery…");
        let (record, labels) = offered(&workspace);
        assert_eq!(record.question, platform_case("Recovery Record"));
        assert_eq!(
            labels,
            cased(&["No Recovery Record", "3%", "Other Percentages…"])
        );
        assert!(
            record.detail.contains(&crate::recovery::repair_menu_path()),
            "{}",
            record.detail
        );
        choose(&mut workspace, &context, "Other Percentages…");
        assert_eq!(
            offered(&workspace).1,
            cased(&["5%", "10%", "Other Percentages…"])
        );
        choose(&mut workspace, &context, "5%");
        let (volumes, labels) = offered(&workspace);
        assert_eq!(volumes.question, platform_case("Recovery Volumes"));
        assert_eq!(
            labels,
            cased(&[
                "No Recovery Volumes",
                "10% of the Volumes",
                "Other Percentages…"
            ])
        );
        assert!(
            volumes
                .detail
                .contains(&crate::recovery::rebuild_menu_path()),
            "{}",
            volumes.detail
        );
        choose_paged(&mut workspace, &context, "30% of the Volumes");
        let (review, _) = offered(&workspace);
        assert!(
            review.detail.contains(
                "RAR 5 · Normal · Volumes of 100 MB · Recovery record 5% · Recovery volumes 30% · RAR volume set"
            ),
            "{}",
            review.detail
        );

        // One file has no volumes to rebuild: the recovery volumes go, the
        // record stays, and the review says why.
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "One File");
        let (review, _) = offered(&workspace);
        assert!(
            review
                .detail
                .contains("RAR 5 · Normal · Recovery record 5% · RAR archive"),
            "{}",
            review.detail
        );
        assert!(
            review.detail.contains(RAR_RECOVERY_VOLUMES_NEED_SET),
            "{}",
            review.detail
        );
        let rar = workspace.new_archive.as_ref().unwrap().rar().unwrap();
        assert_eq!(rar.recovery_volumes, None);
        assert_eq!(rar.recovery_record, Some(5));

        // Cancel in a recovery step goes back to the review and keeps
        // the earlier choices, as Cancel in Volumes does.
        choose_setting(&mut workspace, &context, "Recovery…");
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        let creation = workspace.new_archive.as_ref().expect("still open");
        assert!(creation.step == Step::Review);
        assert_eq!(creation.rar().unwrap().recovery_record, Some(5));

        // A single file is asked only for a record.
        choose_setting(&mut workspace, &context, "Recovery…");
        choose(&mut workspace, &context, "No Recovery Record");
        assert!(workspace.new_archive.as_ref().unwrap().step == Step::Review);
        let rar = workspace.new_archive.as_ref().unwrap().rar().unwrap();
        assert_eq!(rar.recovery_record, None);
    }

    /// A RAR 4 set gets no recovery record, so Recovery… offers only No
    /// Recovery Record and says why; one RAR 4 file gets a record and is
    /// not asked for recovery volumes (#83).
    #[test]
    fn a_rar4_volume_set_is_offered_no_recovery_record() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        rar_review(&mut workspace, &context, &source, "RAR 4…");
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "100 MB");
        choose_setting(&mut workspace, &context, "Recovery…");
        let (record, labels) = offered(&workspace);
        assert_eq!(record.question, platform_case("Recovery Record"));
        assert_eq!(labels, cased(&["No Recovery Record"]));
        assert_eq!(record.detail, RAR4_RECOVERY_RECORD_VOLUMES);
        choose(&mut workspace, &context, "No Recovery Record");
        assert!(workspace.new_archive.as_ref().unwrap().step == Step::Review);

        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "One File");
        choose_setting(&mut workspace, &context, "Recovery…");
        let (_, labels) = offered(&workspace);
        assert_eq!(
            labels,
            cased(&["No Recovery Record", "3%", "Other Percentages…"])
        );
        choose(&mut workspace, &context, "3%");
        assert!(workspace.new_archive.as_ref().unwrap().step == Step::Review);
        let (review, _) = offered(&workspace);
        assert!(
            review
                .detail
                .contains("RAR 4 · Normal · Recovery record 3% · RAR archive"),
            "{}",
            review.detail
        );

        // Volumes again: a RAR 4 set cannot keep the record.
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "100 MB");
        let (review, _) = offered(&workspace);
        assert!(
            review.detail.contains(RAR4_RECOVERY_RECORD_VOLUMES),
            "{}",
            review.detail
        );
        assert_eq!(
            workspace
                .new_archive
                .as_ref()
                .unwrap()
                .rar()
                .unwrap()
                .recovery_record,
            None
        );
    }

    /// A RAR 5 set created with recovery volumes has its .rev files beside
    /// it, the status says so, and Rebuild Volumes finds the set intact
    /// against them (#83).
    #[test]
    fn a_created_rar5_set_has_its_recovery_volumes() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n".repeat(400)).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        rar_review(&mut workspace, &context, &source, "RAR 5…");
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "100 MB");
        choose_setting(&mut workspace, &context, "Recovery…");
        choose(&mut workspace, &context, "3%");
        choose(&mut workspace, &context, "10% of the Volumes");
        choose_destination(&mut workspace, &context);
        save_as_reviewed(
            &mut workspace,
            folder.path().join("Field Notes.rar"),
            &context,
        );
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let first = folder.path().join("Field Notes.part01.rar");
        let recovery = folder.path().join("Field Notes.part01.rev");
        assert!(first.is_file());
        assert!(recovery.is_file(), "the recovery volume is written");
        assert!(
            workspace.status.ends_with(" · 1 recovery volume"),
            "{}",
            workspace.status
        );
        assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), first);

        workspace.dispatch_command(WorkspaceCommand::RebuildVolumes, &context);
        finish_job(&mut workspace);
        let alert = workspace.recovery_alert().expect("the check's report");
        assert_eq!(
            alert.question,
            "Nothing in the set of “Field Notes.part01.rar” needs rebuilding."
        );
        assert!(alert.detail.contains("intact"), "{}", alert.detail);
        assert!(alert.actions.is_empty());
    }

    /// RAR 4 sets are not written with a password: the review says so as
    /// soon as both are chosen, and the check refuses a destination (#84).
    #[test]
    fn an_encrypted_rar4_volume_set_is_refused_in_the_review() {
        use crate::{PasswordAnswer, Zeroizing};
        use arcforge_core::archive::rar::RAR4_ENCRYPTED_VOLUMES;
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("README.txt"), b"Read me.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_native_password_prompt(Box::new(|_, _| {
            Box::pin(std::future::ready(PasswordAnswer::Typed {
                password: Zeroizing::new("sentinel-new".into()),
                confirmation: Some(Zeroizing::new("sentinel-new".into())),
                remember: false,
            }))
        }));
        let review = |workspace: &ArchiveWorkspace| {
            workspace
                .new_archive
                .as_ref()
                .unwrap()
                .offer(workspace.appearance, true)
                .unwrap()
                .0
                .detail
                .to_string()
        };
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        workspace.creation_sources_picked(Some(vec![source]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("Field Notes.rar"),
            PanelFormat::Rar,
        );
        choose(&mut workspace, &context, "RAR 4…");
        choose(&mut workspace, &context, "Normal");
        choose(&mut workspace, &context, "Not Solid");
        finish_job(&mut workspace);
        choose_setting(&mut workspace, &context, "Volumes…");
        choose(&mut workspace, &context, "100 MB");
        assert!(!review(&workspace).contains(RAR4_ENCRYPTED_VOLUMES));
        choose_setting(&mut workspace, &context, "Password…");
        choose(&mut workspace, &context, "Encrypt Files…");
        workspace.service_creation_alert(&NoNativeParent, &context);
        let detail = review(&workspace);
        assert!(detail.contains(RAR4_ENCRYPTED_VOLUMES), "{detail}");
        choose(&mut workspace, &context, "Choose Destination…");
        finish_job(&mut workspace);
        assert_eq!(workspace.native_picker_request, None);
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.step == Step::Review);
        let problem = creation.problem.as_deref().unwrap_or_default();
        assert!(problem.contains(RAR4_ENCRYPTED_VOLUMES), "{problem}");
        assert_eq!(
            review(&workspace).matches(RAR4_ENCRYPTED_VOLUMES).count(),
            1
        );
    }

    /// The window holds still under this prompt too (#751).
    #[test]
    fn the_new_password_prompt_holds_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        std::fs::write(&source, b"notes").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_native_password_prompt(Box::new(|_, _| Box::pin(std::future::pending())));
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        workspace.creation_sources_picked(Some(vec![source]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        workspace.new_archive.as_mut().unwrap().step = Step::Password {
            names: false,
            retry: None,
        };
        let clicks = || egui::RawInput {
            events: vec![egui::Event::Text("x".into())],
            ..Default::default()
        };
        let mut open = clicks();
        workspace.hold_input_under_a_dialog(&mut open);
        assert_eq!(open.events.len(), 1);
        workspace.service_creation_alert(&NoNativeParent, &context);
        assert!(workspace.password_on_screen());
        let mut held = clicks();
        workspace.hold_input_under_a_dialog(&mut held);
        assert!(held.events.is_empty());
    }

    #[test]
    fn a_new_rar_archive_takes_a_password_typed_twice_in_the_native_prompt() {
        use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
        use arcforge_core::archive::{
            ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy, PasswordStatus,
            open_archive,
        };
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("readings.csv"), b"time,depth\n".repeat(30)).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let asked = Arc::new(std::sync::Mutex::new(Vec::<PasswordRequest>::new()));
        let recorder = asked.clone();
        let mut answers = vec![
            ("sentinel-new", "sentinel-neW"),
            ("", ""),
            ("sentinel-new", "sentinel-new"),
        ]
        .into_iter();
        workspace.set_native_password_prompt(Box::new(move |request, _| {
            recorder.lock().unwrap().push(request);
            let answer = match answers.next() {
                Some((password, confirmation)) => PasswordAnswer::Typed {
                    password: Zeroizing::new(password.into()),
                    confirmation: Some(Zeroizing::new(confirmation.into())),
                    remember: false,
                },
                None => PasswordAnswer::Cancel,
            };
            Box::pin(std::future::ready(answer))
        }));
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        workspace.creation_sources_picked(Some(vec![source]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        let names = |workspace: &ArchiveWorkspace| {
            let (alert, _) = workspace
                .new_archive
                .as_ref()
                .unwrap()
                .offer(workspace.appearance, true)
                .unwrap();
            alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect::<Vec<_>>()
        };
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("Field Notes.rar"),
            PanelFormat::Rar,
        );
        choose(&mut workspace, &context, "RAR 5…");
        choose(&mut workspace, &context, "Normal");
        choose(&mut workspace, &context, "Not Solid");
        finish_job(&mut workspace);
        assert_eq!(
            names(&workspace),
            cased(&["Choose Destination…", "Add More Inputs…", "Options…"])
        );
        assert_eq!(
            settings(&workspace),
            cased(&["Compression…", "Password…", "Volumes…", "Recovery…"])
        );
        choose_setting(&mut workspace, &context, "Password…");
        assert_eq!(
            names(&workspace),
            cased(&["No Password", "Encrypt Files…", "Encrypt Files and Names…"])
        );
        choose(&mut workspace, &context, "Encrypt Files and Names…");
        // The prompt asks again after fields that differ and an empty one.
        for _ in 0..3 {
            workspace.service_creation_alert(&NoNativeParent, &context);
        }
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), 3);
            assert_eq!(asked[0].heading, "Enter a password for the new archive.");
            assert_eq!(
                asked[0].confirm,
                Some(super::super::password_prompt::CONFIRM)
            );
            assert!(asked[0].detail.contains("files and their names"));
            assert_eq!(asked[1].detail, Retry::Mismatch.text());
            assert_eq!(asked[2].detail, Retry::Empty.text());
        }
        let creation = workspace.new_archive.as_ref().unwrap();
        assert!(creation.step == Step::Review);
        let (review, _) = creation.offer(workspace.appearance, true).unwrap();
        assert!(
            review
                .detail
                .contains("Password protected; file names are encrypted too."),
            "{}",
            review.detail
        );
        assert!(!format!("{review:?}").contains("sentinel"));

        choose_destination(&mut workspace, &context);
        let destination = folder.path().join("Field Notes.rar");
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(
            !workspace.status.contains("sentinel"),
            "{}",
            workspace.status
        );
        // The new document keeps the password for its session; the file
        // does not open without it.
        let document = workspace.document.as_ref().unwrap();
        assert_eq!(document.snapshot.path(), destination);
        assert_ne!(document.snapshot.password_status(), PasswordStatus::Missing);
        assert!(workspace.new_archive.is_none());
        assert_eq!(
            open_archive(
                &destination,
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_err(),
            ArchiveError::PasswordRequired { entry_id: None }
        );
    }

    /// A ZIP takes a password for its files, and the question says that
    /// their names stay readable; one ZIP per input has it in each (#77).
    #[test]
    fn a_new_zip_archive_takes_a_password_for_its_files_only() {
        use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
        use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};
        use arcforge_core::archive::{
            ArchiveLimits, CancellationToken, FilenamePolicy, PasswordStatus, open_archive,
        };
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("readings.csv"), b"time,depth\n".repeat(30)).unwrap();
        let more = folder.path().join("More Notes");
        std::fs::create_dir(&more).unwrap();
        std::fs::write(more.join("plan.txt"), b"Survey the bay.\n").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_credential_store(RememberedPasswords::new(Arc::new(MemoryStore::new(
            StoreKind::Keychain,
        ))));
        let asked = Arc::new(std::sync::Mutex::new(Vec::<PasswordRequest>::new()));
        let recorder = asked.clone();
        workspace.set_native_password_prompt(Box::new(move |request, _| {
            recorder.lock().unwrap().push(request);
            Box::pin(std::future::ready(PasswordAnswer::Typed {
                password: Zeroizing::new("sentinel-new".into()),
                confirmation: Some(Zeroizing::new("sentinel-new".into())),
                remember: false,
            }))
        }));
        let status = |path: &Path| {
            let opened = open_archive(
                path,
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap();
            assert!(!opened.entries.is_empty(), "the names are readable");
            assert!(opened.entries.iter().any(|entry| entry.encrypted));
            opened.password_status()
        };
        for separate in [false, true] {
            plan(&mut workspace, &context, vec![source.clone(), more.clone()]);
            if separate {
                choose_setting(&mut workspace, &context, "One ZIP per Input…");
                finish_job(&mut workspace);
            }
            assert!(shown(&workspace).detail.contains("No password."));
            choose_setting(&mut workspace, &context, "Password…");
            let question = shown(&workspace);
            assert!(
                question
                    .detail
                    .contains("names, sizes and dates stay readable"),
                "{}",
                question.detail
            );
            assert_eq!(names(&workspace), cased(&["No Password", "Encrypt Files…"]));
            choose(&mut workspace, &context, "Encrypt Files…");
            workspace.service_creation_alert(&NoNativeParent, &context);
            {
                let asked = asked.lock().unwrap();
                let request = asked.last().unwrap();
                assert!(request.detail.contains("their names stay visible"));
                // A remembered password belongs to one archive.
                assert_eq!(request.remember.is_some(), !separate);
            }
            let review = shown(&workspace);
            assert!(
                review
                    .detail
                    .contains("Password protected; file names stay visible."),
                "{}",
                review.detail
            );
            assert!(!format!("{review:?}").contains("sentinel"));
            if separate {
                let output = folder.path().join("output");
                std::fs::create_dir(&output).unwrap();
                choose(&mut workspace, &context, "Choose Destination Folder…");
                finish_job(&mut workspace);
                save_as_reviewed(&mut workspace, output.clone(), &context);
                finish_job(&mut workspace);
                for name in ["Field Notes.zip", "More Notes.zip"] {
                    assert_eq!(status(&output.join(name)), PasswordStatus::Missing);
                }
                assert!(!shown(&workspace).detail.contains("sentinel"));
            } else {
                choose_destination(&mut workspace, &context);
                let destination = folder.path().join("Field Notes.zip");
                save_as_reviewed(&mut workspace, destination.clone(), &context);
                finish_job(&mut workspace);
                assert!(workspace.error.is_none(), "{:?}", workspace.error);
                assert!(!workspace.status.contains("sentinel"));
                // The window reads the files; another program asks.
                let document = workspace.document.as_ref().unwrap();
                assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
                assert_eq!(status(&destination), PasswordStatus::Missing);
            }
        }
    }

    /// The new-password prompt offers a suggestion and the choice to
    /// remember, and a checked choice stores the password once the archive
    /// is written (#49).
    #[test]
    fn a_new_rar_archive_suggests_a_password_and_remembers_the_one_chosen() {
        use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
        use arcforge_core::archive::credentials::{
            CredentialKey, MemoryStore, RememberedPasswords, StoreKind,
        };
        use arcforge_core::archive::passphrase;
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("readings.csv"), b"time,depth\n".repeat(30)).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = Arc::new(MemoryStore::new(StoreKind::Keychain));
        workspace.set_credential_store(RememberedPasswords::new(store.clone()));
        let asked = Arc::new(std::sync::Mutex::new(Vec::<PasswordRequest>::new()));
        let recorder = asked.clone();
        // The user takes the suggestion, as the Suggest button fills both
        // fields, and checks the choice to remember it.
        let suggested = Arc::new(std::sync::Mutex::new(None::<Zeroizing<String>>));
        let chosen = suggested.clone();
        workspace.set_native_password_prompt(Box::new(move |request, _| {
            let suggestion = request
                .aids
                .as_ref()
                .and_then(|aids| aids.suggest.make())
                .expect("a suggestion");
            *chosen.lock().unwrap() = Some(suggestion.clone());
            recorder.lock().unwrap().push(request);
            Box::pin(std::future::ready(PasswordAnswer::Typed {
                password: suggestion.clone(),
                confirmation: Some(suggestion),
                remember: true,
            }))
        }));
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        workspace.creation_sources_picked(Some(vec![source]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        panel_type(
            &mut workspace,
            &context,
            folder.path().join("Field Notes.rar"),
            PanelFormat::Rar,
        );
        choose(&mut workspace, &context, "RAR 5…");
        choose(&mut workspace, &context, "Normal");
        choose(&mut workspace, &context, "Not Solid");
        finish_job(&mut workspace);
        choose_setting(&mut workspace, &context, "Password…");
        choose(&mut workspace, &context, "Encrypt Files…");
        workspace.service_creation_alert(&NoNativeParent, &context);
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), 1);
            let aids = asked[0].aids.as_ref().expect("new-password aids");
            assert_eq!(aids.matching, "The passwords match.");
            assert_eq!(
                asked[0].remember,
                Some(crate::RememberChoice {
                    label: StoreKind::Keychain.remember_label(),
                    checked: false,
                })
            );
        }
        let suggestion = suggested.lock().unwrap().clone().unwrap();
        let words: Vec<&str> = suggestion.split(passphrase::SEPARATOR).collect();
        assert_eq!(words.len(), passphrase::WORDS);
        assert!(words.iter().all(|word| passphrase::words().contains(word)));

        choose_destination(&mut workspace, &context);
        let destination = folder.path().join("Field Notes.rar");
        save_as_reviewed(&mut workspace, destination.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        for _ in 0..8 {
            workspace.wait_for_store();
            workspace.service_store_jobs();
            if workspace.store_jobs.is_empty() {
                break;
            }
        }
        let account = CredentialKey::for_archive(&destination)
            .unwrap()
            .account()
            .to_owned();
        assert_eq!(store.accounts(), [account]);
        assert!(store.holds(suggestion.as_bytes()));
        assert!(
            workspace
                .status
                .ends_with("Password remembered in the keychain"),
            "{}",
            workspace.status
        );
        assert!(!workspace.status.contains(suggestion.as_str()));
    }

    #[test]
    fn separate_layout_previews_each_zip_and_reports_clean_outputs() {
        let folder = tempfile::tempdir().unwrap();
        let a = folder.path().join("A");
        let b = folder.path().join("B");
        let output = folder.path().join("output");
        for directory in [&a, &b, &output] {
            std::fs::create_dir(directory).unwrap();
        }
        let first = a.join("notes.txt");
        let second = b.join("notes.txt");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        choose(&mut workspace, &context, "Add Files…");
        workspace.native_picker_request.take();
        workspace.creation_sources_picked(Some(vec![first, second]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        choose_setting(&mut workspace, &context, "One ZIP per Input…");
        finish_job(&mut workspace);
        let (review, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        let rows = review
            .details
            .as_deref()
            .unwrap()
            .lines()
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], "notes.txt.zip");
        assert_eq!(rows[2], "notes.txt (2).zip");
        for row in [rows[1], rows[3]] {
            assert!(row.starts_with("    notes.txt · Modification time "));
        }
        choose(&mut workspace, &context, "Choose Destination Folder…");
        finish_job(&mut workspace);
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateDestination { separate: true })
        );
        save_as_reviewed(&mut workspace, output.clone(), &context);
        finish_job(&mut workspace);
        let (result, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        assert_eq!(result.detail, "Created 2 ZIP archives.");
        assert!(result.details.unwrap().contains("notes.txt (2).zip"));
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 2);
        assert!(workspace.document.is_none());
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert_eq!(workspace.status, "Created 2 ZIP archives.");
    }

    /// Separate Outputs writes one stream per selected file once Format…
    /// chooses a single-file format; a selected folder is listed as
    /// skipped and said why, and ZIP brings it back (#379).
    #[test]
    fn separate_outputs_compress_each_file_and_skip_folders() {
        let folder = tempfile::tempdir().unwrap();
        let notes = folder.path().join("notes.txt");
        let data = folder.path().join("data.csv");
        let photos = folder.path().join("Field Notes");
        let output = folder.path().join("output");
        std::fs::write(&notes, b"meeting notes, meeting notes").unwrap();
        std::fs::write(&data, b"time,depth\n".repeat(100)).unwrap();
        std::fs::create_dir(&photos).unwrap();
        std::fs::write(photos.join("reading.csv"), b"time,depth\n").unwrap();
        std::fs::create_dir(&output).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        plan(
            &mut workspace,
            &context,
            vec![notes.clone(), data.clone(), photos.clone()],
        );
        choose_setting(&mut workspace, &context, "One ZIP per Input…");
        finish_job(&mut workspace);
        assert_eq!(
            settings(&workspace),
            cased(&[
                "Format…",
                "Compression…",
                "Password…",
                "Volumes…",
                "Combine in One ZIP…",
                ZIP_WRITE_LIMITS
            ])
        );

        // Format… pages the types two at a time; Cancel keeps the ZIPs.
        let review = (shown(&workspace).detail, names(&workspace));
        choose_setting(&mut workspace, &context, "Format…");
        assert_eq!(shown(&workspace).question, platform_case("Output Format"));
        assert_eq!(
            names(&workspace),
            cased(&["ZIP Archives", "gzip Files", "Other Formats…"])
        );
        choose(&mut workspace, &context, "Other Formats…");
        assert_eq!(
            names(&workspace),
            cased(&["XZ Files", "Zstandard Files", "Other Formats…"])
        );
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert_eq!((shown(&workspace).detail, names(&workspace)), review);

        // XZ asks for its level, the default first, then plans again.
        choose_setting(&mut workspace, &context, "Format…");
        choose_paged(&mut workspace, &context, "XZ Files");
        assert_eq!(shown(&workspace).question, platform_case("XZ Level"));
        choose(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        let alert = shown(&workspace);
        assert_eq!(alert.question, platform_case("Review New Compressed Files"));
        assert_eq!(alert.kind, AlertKind::Warning);
        assert!(
            alert.detail.starts_with("2 entries · ")
                && alert
                    .detail
                    .contains(" · XZ level 6 · Each file on its own, without a ZIP\n"),
            "{}",
            alert.detail
        );
        assert!(alert.detail.contains("1 item will be skipped."));
        assert!(alert.detail.contains(STREAM_CREATE_POLICY.summary));
        assert!(alert.detail.contains(
            "Each XZ file is verified and saved separately. If the operation stops, the files already saved stay in the destination folder."
        ));
        // The sentence names the button as the button reads (#549).
        assert!(alert.detail.contains(&format!(
            "A selected folder is skipped: each XZ file holds one file. Choose {} in Options…, Format… to include folders.",
            platform_case("ZIP Archives")
        )));
        assert_eq!(
            alert
                .details
                .as_deref()
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            [
                "Skipped input",
                "    Field Notes/ · Skip · is a folder, and a compressed file holds one file",
                "data.csv.xz",
                "    data.csv",
                "notes.txt.xz",
                "    notes.txt",
            ]
        );
        assert_eq!(
            names(&workspace),
            cased(&["Use Eligible Items…", "Add More Inputs…", "Options…"])
        );
        assert_eq!(
            settings(&workspace),
            cased(&["Format…", "Compression…", "Volumes…", "Combine in One ZIP…"])
        );

        // The folder panel is named for the files, and the progress line
        // names each file and counts them.
        choose(&mut workspace, &context, "Use Eligible Items…");
        finish_job(&mut workspace);
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateDestination { separate: true })
        );
        assert_eq!(
            workspace.new_archive.as_ref().unwrap().folder_panel_title(),
            platform_case("Choose Folder for New Compressed Files")
        );
        workspace.show_creation_progress(
            CreateProgress {
                phase: CreatePhase::Writing,
                entries_done: 0,
                entries_total: 1,
                bytes_done: 0,
                bytes_total: 28,
            },
            Some((2, 2)),
        );
        assert_eq!(
            workspace.status,
            "Compressing notes.txt as XZ, 2 of 2 · 0% · 0 B of 28 B"
        );
        save_as_reviewed(&mut workspace, output.clone(), &context);
        finish_job(&mut workspace);
        let result = shown(&workspace);
        assert_eq!(result.question, platform_case("New Compressed Files"));
        assert_eq!(result.detail, "Created 2 XZ files. Skipped 1 item.");
        let mut written: Vec<_> = std::fs::read_dir(&output)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        written.sort();
        assert_eq!(written, ["data.csv.xz", "notes.txt.xz"]);
        for (name, input) in [("data.csv.xz", &data), ("notes.txt.xz", &notes)] {
            let opened = arcforge_core::archive::open_archive(
                &output.join(name),
                &arcforge_core::archive::FilenamePolicy::default(),
                &arcforge_core::archive::ArchiveLimits::default(),
                &arcforge_core::archive::CancellationToken::new(),
            )
            .unwrap();
            assert_eq!(opened.capabilities().format.id, "xz");
            assert_eq!(
                opened.entries[0].name.display,
                input.file_name().unwrap().to_string_lossy()
            );
        }
        workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
        assert_eq!(workspace.status, "Created 2 XZ files.");
        assert_eq!(
            std::fs::read(photos.join("reading.csv")).unwrap(),
            b"time,depth\n"
        );

        // ZIP Archives in Format… includes the folder again, and Combine
        // in One ZIP… writes one ZIP of everything.
        plan(
            &mut workspace,
            &context,
            vec![notes.clone(), data.clone(), photos.clone()],
        );
        choose_setting(&mut workspace, &context, "One ZIP per Input…");
        finish_job(&mut workspace);
        choose_setting(&mut workspace, &context, "Format…");
        choose(&mut workspace, &context, "gzip Files");
        choose(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        assert_eq!(workspace.new_archive.as_ref().unwrap().summary.skipped, 1);
        choose_setting(&mut workspace, &context, "Format…");
        choose(&mut workspace, &context, "ZIP Archives");
        assert_eq!(
            shown(&workspace).question,
            platform_case("Compression Method")
        );
        choose(&mut workspace, &context, "Store");
        choose(&mut workspace, &context, "Automatic");
        finish_job(&mut workspace);
        let alert = shown(&workspace);
        assert_eq!(alert.question, platform_case("Review New ZIP Archives"));
        assert!(alert.details.unwrap().contains("Field Notes.zip"));
        choose_setting(&mut workspace, &context, "Format…");
        choose(&mut workspace, &context, "gzip Files");
        choose(&mut workspace, &context, "Level 6");
        finish_job(&mut workspace);
        choose_setting(&mut workspace, &context, "Combine in One ZIP…");
        finish_job(&mut workspace);
        assert_eq!(
            shown(&workspace).question,
            platform_case("Review New ZIP Archive")
        );
        assert_eq!(
            workspace.new_archive.as_ref().unwrap().options.format,
            CreateFormat::Zip
        );
    }

    #[test]
    fn canceling_or_failing_creation_preserves_the_dirty_document_and_destination() {
        let folder = tempfile::tempdir().unwrap();
        let existing = folder.path().join("Existing.zip");
        let occupied = folder.path().join("Occupied.zip");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        choose_destination(&mut workspace, &context);
        save_as_reviewed(&mut workspace, existing.clone(), &context);
        finish_job(&mut workspace);
        let original = std::fs::read(&existing).unwrap();
        workspace.dispatch_command(WorkspaceCommand::NewFolder, &context);
        finish_job(&mut workspace);
        assert!(workspace.has_unsaved_changes());

        for fail in [false, true] {
            workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
            assert!(workspace.transition.is_some());
            workspace.answer_transition(Decision::Proceed, &context);
            choose(&mut workspace, &context, "Review Contents…");
            finish_job(&mut workspace);
            if fail {
                choose_destination(&mut workspace, &context);
                std::fs::write(&occupied, b"existing output").unwrap();
                save_as_reviewed(&mut workspace, occupied.clone(), &context);
                finish_job(&mut workspace);
                assert!(workspace.error.is_some());
                assert_eq!(std::fs::read(&occupied).unwrap(), b"existing output");
                choose_destination(&mut workspace, &context);
                workspace.creation_destination_picked(None, None, &context);
            }
            workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
            assert!(workspace.new_archive.is_none());
            assert!(workspace.has_unsaved_changes());
            assert_eq!(
                workspace.document.as_ref().unwrap().snapshot.path(),
                existing
            );
            assert_eq!(std::fs::read(&existing).unwrap(), original);
        }
    }
}
