//! One plan from the options of an operation, its preset, the user's
//! settings and the defaults.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use super::problems::{self, PresetProblem};
use super::{
    CreateOutputs, CreatePreset, DestinationPolicy, ExtractPreset, PasswordPolicy, Preset,
    PresetFormat, PresetLevel, PresetSetting, ZipCompression,
};
use crate::archive::credentials::StoreKind;
use crate::archive::post_action::{
    self, PlanSubject, PostActionOperation, PostActionPlan, ProgramAction, describe_plan,
    display_path,
};
use crate::archive::rar::{RAR_SMALLEST_LEVEL, RarWriteOptions, volume_size_label};
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::stream::StreamWriteOptions;
use crate::archive::tar::{TarVariant, TarWriteOptions};
use crate::archive::wim::WimWriteOptions;
use crate::archive::{
    AppleDoubleChoice, ConflictChoice, CreateCompression, CreateFormat, CreateOptions,
    ExtractionOptions, FilterRule, FilterRules, Placement, VolumeKind, VolumeOptions, ZipSizeMode,
};
use crate::settings::{AppleDoublePolicy, Settings, ZipWriteProfile};

/// Where a value came from, the strongest first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Given for this operation: on the command line or in its window.
    Option,
    Preset,
    /// The user's settings.
    Settings,
    /// Nothing chose it, so ArcForge did.
    Default,
}

/// The preset an operation uses.
#[derive(Clone, Copy, Debug)]
pub struct UsedPreset<'a, T> {
    pub name: &'a str,
    pub values: &'a T,
    /// Whether the user approved its programs on this computer, or allows
    /// them for this operation.
    pub programs_approved: bool,
}

/// What [`resolve_create`] puts together.
#[derive(Clone, Debug, Default)]
pub struct CreateRequest<'a> {
    /// What was chosen for this operation, in a preset's terms; the rest is
    /// `None`. A filter or a plan given here replaces the preset's whole.
    pub explicit: CreatePreset,
    /// The path chosen for this operation: the new archive, or the folder
    /// for several. The destination policies are not used then.
    pub path: Option<PathBuf>,
    /// The password comes with the operation, such as typed in its window
    /// or on standard input. `explicit.password` is not needed then.
    pub password_given: bool,
    pub zip_limits: Option<ZipWriteProfile>,
    pub preset: Option<UsedPreset<'a, CreatePreset>>,
    /// The selected files and folders, for a destination beside them.
    pub inputs: &'a [PathBuf],
}

/// What [`resolve_extract`] puts together.
#[derive(Clone, Debug)]
pub struct ExtractRequest<'a> {
    /// See [`CreateRequest::explicit`].
    pub explicit: ExtractPreset,
    /// The folder chosen for this operation: the one to create or the one
    /// to write into, as the placement says.
    pub path: Option<PathBuf>,
    /// See [`CreateRequest::password_given`].
    pub password_given: bool,
    pub preset: Option<UsedPreset<'a, ExtractPreset>>,
    /// The archive, for a destination beside it and the name of a new
    /// folder.
    pub archive: &'a Path,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Destination {
    /// Ask the user. Where nobody can be asked, the path must be given.
    Ask,
    /// The new archive or the folder for several; for an extraction the
    /// folder to create or to write into.
    Path(PathBuf),
}

/// One value of a resolved plan, for the user to see before the work.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResolvedValue {
    pub setting: PresetSetting,
    /// The value in a preset's terms, `null` for none.
    pub value: Value,
    /// The value in words, with no control character of a name in it.
    pub text: String,
    pub from: Origin,
}

/// The complete plan for a new archive.
#[derive(Clone, Debug)]
pub struct ResolvedCreate {
    /// The name of the preset that was used.
    pub preset: Option<String>,
    /// Everything but `skip_problems`, which the user decides after the
    /// review of the inputs.
    pub options: CreateOptions,
    pub zip_limits: ZipWriteProfile,
    pub outputs: CreateOutputs,
    /// Applied per root for a batch. For one archive an explicit path wins.
    pub name_pattern: Option<super::NamePattern>,
    /// The panel suggestion for a named combined archive, including its suffix.
    pub suggested_name: Option<String>,
    pub destination: Destination,
    pub filter: Option<FilterRules>,
    pub gitignore: bool,
    pub password: PasswordPolicy,
    pub encrypt_names: bool,
    pub after: PostActionPlan,
    /// Programs of the preset that the user did not approve. Nothing may
    /// run them before that.
    pub unapproved_programs: Vec<ProgramAction>,
    /// Every value that has a meaning for the format, in the order to show.
    pub values: Vec<ResolvedValue>,
    pub(super) static_problems: Vec<PresetProblem>,
    /// The folder of a preset, which has to exist.
    folder: Option<PathBuf>,
}

/// The complete plan for an extraction.
#[derive(Clone, Debug)]
pub struct ResolvedExtract {
    pub preset: Option<String>,
    /// Without choices for single paths, which belong to one extraction.
    pub options: ExtractionOptions,
    /// The user wants to be asked what happens to the macOS metadata.
    /// `options` has the default of the system, for a host that cannot ask;
    /// see [`crate::archive::ExtractionReport::could_not_ask_apple_double`].
    pub ask_apple_double: bool,
    pub destination: Destination,
    pub filter: Option<FilterRules>,
    pub password: PasswordPolicy,
    pub after: PostActionPlan,
    /// See [`ResolvedCreate::unapproved_programs`].
    pub unapproved_programs: Vec<ProgramAction>,
    pub values: Vec<ResolvedValue>,
    pub(super) static_problems: Vec<PresetProblem>,
    folder: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct Picked<T> {
    value: T,
    from: Origin,
}

struct Layers<'a, T> {
    explicit: &'a T,
    preset: Option<&'a T>,
    settings: &'a T,
}

impl<T> Layers<'_, T> {
    fn pick<V: Clone>(&self, get: impl Fn(&T) -> &Option<V>) -> Option<Picked<V>> {
        [
            (Some(self.explicit), Origin::Option),
            (self.preset, Origin::Preset),
            (Some(self.settings), Origin::Settings),
        ]
        .into_iter()
        .find_map(|(layer, from)| get(layer?).clone().map(|value| Picked { value, from }))
    }

    fn pick_or<V: Clone>(&self, get: impl Fn(&T) -> &Option<V>, default: V) -> Picked<V> {
        self.pick(get).unwrap_or(Picked {
            value: default,
            from: Origin::Default,
        })
    }
}

fn origin<T>(picked: &Option<Picked<T>>) -> Origin {
    picked
        .as_ref()
        .map_or(Origin::Default, |picked| picked.from)
}

/// The preset without its format options when the operation has another
/// format: a level or a volume size is a choice for the preset's format.
fn fitting(explicit: &CreatePreset, preset: &CreatePreset) -> CreatePreset {
    let mut preset = preset.clone();
    if explicit
        .format
        .is_some_and(|format| format != preset.format.unwrap_or_default())
    {
        preset.level = None;
        preset.compression = None;
        preset.zip64 = None;
        preset.tar_format = None;
        preset.solid = None;
        preset.dictionary_size = None;
        preset.threads = None;
        preset.solid_block_size = None;
        preset.volume_size = None;
        preset.volume_kind = None;
        preset.recovery_record = None;
        preset.recovery_volumes = None;
    }
    if explicit.solid == Some(false) {
        preset.solid_block_size = None;
    }
    if explicit.level == Some(PresetLevel::Number(0)) {
        preset.dictionary_size = None;
        preset.threads = None;
    }
    // Stored files have no level. The choice for this operation wins.
    if explicit.compression == Some(ZipCompression::Stored) {
        preset.level = None;
    }
    if explicit.level.is_some() && preset.compression == Some(ZipCompression::Stored) {
        preset.compression = None;
    }
    preset
}

/// Put the plan for a new archive together. It reads nothing from the
/// disk: ask [`ResolvedCreate::problems`] before the work.
pub fn resolve_create(request: &CreateRequest<'_>, settings: &Settings) -> ResolvedCreate {
    let explicit = &request.explicit;
    let preset = request
        .preset
        .as_ref()
        .map(|used| fitting(explicit, used.values));
    let layers = Layers {
        explicit,
        preset: preset.as_ref(),
        // The settings have no choice a preset has for a new archive.
        settings: &CreatePreset::default(),
    };
    let format = layers.pick_or(|layer| &layer.format, PresetFormat::default());
    let compression = layers.pick(|layer| &layer.compression);
    let level = layers.pick(|layer| &layer.level);
    let zip64 = layers.pick(|layer| &layer.zip64);
    let tar_format = layers.pick(|layer| &layer.tar_format);
    let solid = layers.pick(|layer| &layer.solid);
    let dictionary_size = layers.pick(|layer| &layer.dictionary_size);
    let threads = layers.pick(|layer| &layer.threads);
    let solid_block_size = layers.pick(|layer| &layer.solid_block_size);
    let volume_size = layers.pick(|layer| &layer.volume_size);
    let volume_kind = layers.pick(|layer| &layer.volume_kind);
    let recovery_record = layers.pick(|layer| &layer.recovery_record);
    let recovery_volumes = layers.pick(|layer| &layer.recovery_volumes);
    let stored = compression
        .as_ref()
        .is_some_and(|picked| picked.value == ZipCompression::Stored);
    // All of them, so that the problems name each option that does not fit.
    let mut resolved = CreatePreset {
        format: Some(format.value),
        level: level.as_ref().map(|picked| picked.value),
        compression: compression.as_ref().map(|picked| picked.value),
        zip64: zip64.as_ref().map(|picked| picked.value),
        tar_format: tar_format.as_ref().map(|picked| picked.value),
        solid: solid.as_ref().map(|picked| picked.value),
        dictionary_size: dictionary_size.as_ref().map(|picked| picked.value),
        threads: threads.as_ref().map(|picked| picked.value),
        solid_block_size: solid_block_size.as_ref().map(|picked| picked.value),
        volume_size: volume_size.as_ref().map(|picked| picked.value),
        volume_kind: volume_kind.as_ref().map(|picked| picked.value),
        recovery_record: recovery_record.as_ref().map(|picked| picked.value),
        recovery_volumes: recovery_volumes.as_ref().map(|picked| picked.value),
        ..CreatePreset::default()
    };
    let mut static_problems = problems::format(&resolved);
    let options = create_options(&resolved);
    // What the format does with the options that were left out.
    let used = CreatePreset::of(&options);
    let kept_level = resolved.level.filter(|_| !stored);
    resolved.level = kept_level.or(used.level);

    let zip_limits = match (request.zip_limits, settings.saved_zip_write_profile()) {
        (Some(value), _) => Picked {
            value,
            from: Origin::Option,
        },
        (None, Some(value)) => Picked {
            value,
            from: Origin::Settings,
        },
        (None, None) => Picked {
            value: ZipWriteProfile::default(),
            from: Origin::Default,
        },
    };
    let outputs = layers.pick_or(|layer| &layer.outputs, CreateOutputs::default());
    let pattern = (outputs.value == CreateOutputs::Each || request.path.is_none())
        .then(|| layers.pick(|layer| &layer.name_pattern))
        .flatten();
    let mut suggested_name = None;
    // Desktop preflight runs before the user chooses the sources. The
    // fallback stem only applies to a real selection with no common name.
    if outputs.value == CreateOutputs::One
        && !request.inputs.is_empty()
        && let Some(rule) = &pattern
    {
        let stem = archive_stem(request.inputs);
        match stem
            .to_str()
            .ok_or("the source name is not Unicode")
            .and_then(|name| rule.value.filename(name, &format.value.extension()))
        {
            Ok(name) => suggested_name = Some(name),
            Err(reason) => static_problems.push(PresetProblem {
                setting: PresetSetting::NamePattern,
                reason: reason.into(),
            }),
        }
    }
    let policy = layers.pick_or(|layer| &layer.destination, DestinationPolicy::default());
    let (destination, folder, destination_from) = place(
        request.path.as_deref(),
        &policy,
        request.inputs.first().map(PathBuf::as_path),
        |folder| match outputs.value {
            CreateOutputs::One => match &suggested_name {
                Some(name) => folder.join(name),
                None => folder.join(proposed_archive_name(request.inputs, format.value)),
            },
            CreateOutputs::Each => folder.to_path_buf(),
        },
    );
    let destination =
        if outputs.value == CreateOutputs::One && pattern.is_some() && suggested_name.is_none() {
            Destination::Ask
        } else {
            destination
        };
    let filter = layers.pick(|layer| &layer.filter);
    let password = picked_password(
        layers.pick_or(|layer| &layer.password, PasswordPolicy::default()),
        request.password_given,
    );
    let gitignore = layers.pick_or(|layer| &layer.gitignore, false);
    let encrypts = password.value != PasswordPolicy::None;
    let mut encrypt_names = layers.pick_or(|layer| &layer.encrypt_names, false);
    if !encrypts && encrypt_names.from > password.from {
        // The operation was given no password, so there is nothing to hide
        // the preset's names with.
        encrypt_names.value = false;
    }
    let after = layers.pick_or(|layer| &layer.after, PostActionPlan::default());
    static_problems.extend(problems::creation(
        format.value,
        outputs.value,
        encrypts,
        encrypt_names.value,
        &options,
    ));
    static_problems.extend(problems::plan(&after.value, PostActionOperation::Create));

    let mut values = Values::default();
    let takes = |setting| format.value.takes(setting);
    values.add(
        PresetSetting::Format,
        json!(format.value.name()),
        format.value.label(),
        format.from,
    );
    if takes(PresetSetting::Compression) {
        values.add(
            PresetSetting::Compression,
            json!(if stored { "stored" } else { "deflate" }),
            if stored { "Store" } else { "Deflate" },
            origin(&compression),
        );
    }
    if let Some(value) = resolved
        .level
        .filter(|_| takes(PresetSetting::Level) && !stored)
    {
        values.add(
            PresetSetting::Level,
            match value {
                PresetLevel::Number(number) => json!(number),
                PresetLevel::Smallest => json!("smallest"),
            },
            format.value.level_label(value),
            origin(&level),
        );
    }
    if takes(PresetSetting::Zip64) {
        let allowed = options.size_mode == ZipSizeMode::AllowZip64;
        values.add(
            PresetSetting::Zip64,
            json!(allowed),
            if allowed {
                "Where it is needed"
            } else {
                "Never"
            },
            origin(&zip64),
        );
        values.add(
            PresetSetting::ZipWriteLimits,
            json!(zip_limits.value.key()),
            zip_limits.value.name(),
            zip_limits.from,
        );
    }
    if let CreateFormat::Tar(tar) = options.format {
        values.add(
            PresetSetting::TarFormat,
            json!(tar_word(tar.variant)),
            tar.variant.name(),
            origin(&tar_format),
        );
    }
    if let CreateFormat::SevenZip(sevenz) = options.format {
        values.flag(PresetSetting::Solid, sevenz.solid, origin(&solid));
        if sevenz.level != 0 && sevenz.tuning_problems().next().is_none() {
            let bytes = sevenz.dictionary_bytes(u64::MAX);
            values.add(
                PresetSetting::DictionarySize,
                json!(bytes),
                format!("{bytes} bytes"),
                origin(&dictionary_size),
            );
            values.add(
                PresetSetting::Threads,
                json!(sevenz.worker_count()),
                sevenz.worker_count().to_string(),
                origin(&threads),
            );
        }
        if sevenz.solid {
            let bytes = sevenz.block_bytes();
            values.add(
                PresetSetting::SolidBlockSize,
                json!(bytes),
                format!("{bytes} bytes"),
                origin(&solid_block_size),
            );
        }
    }
    if let CreateFormat::Rar(rar) = options.format {
        values.flag(PresetSetting::Solid, rar.solid, origin(&solid));
        values.add(
            PresetSetting::VolumeSize,
            json!(rar.volume_size),
            rar.volume_size
                .map_or_else(|| "One file".into(), volume_size_label),
            origin(&volume_size),
        );
        values.add(
            PresetSetting::RecoveryRecord,
            json!(rar.recovery_record),
            rar.recovery_record
                .map_or_else(|| "None".into(), |percent| format!("{percent}%")),
            origin(&recovery_record),
        );
        if takes(PresetSetting::RecoveryVolumes) {
            values.add(
                PresetSetting::RecoveryVolumes,
                preset_value(
                    &Preset::Create(CreatePreset {
                        recovery_volumes: rar.recovery_volumes,
                        ..CreatePreset::default()
                    }),
                    PresetSetting::RecoveryVolumes,
                ),
                rar.recovery_volumes
                    .map_or_else(|| "None".into(), |volumes| volumes.label()),
                origin(&recovery_volumes),
            );
        }
    }
    if let Some(volumes) = options.volumes {
        values.add(
            PresetSetting::VolumeSize,
            json!(volumes.size),
            volume_size_label(volumes.size),
            origin(&volume_size),
        );
        if takes(PresetSetting::VolumeKind) {
            values.add(
                PresetSetting::VolumeKind,
                json!(volumes.kind.name()),
                match volumes.kind {
                    VolumeKind::Native => "Split ZIP (.z01, .z02, .zip)",
                    VolumeKind::Numbered => "Numbered (.zip.001, .zip.002)",
                },
                origin(&volume_kind),
            );
        }
    }
    let each = outputs.value == CreateOutputs::Each;
    values.add(
        PresetSetting::Outputs,
        json!(if each { "each" } else { "one" }),
        if each {
            "One for each selected item"
        } else {
            "One for everything"
        },
        outputs.from,
    );
    if let Some(rule) = &pattern {
        let text = rule.value.as_str();
        values.add(PresetSetting::NamePattern, json!(text), text, rule.from);
    }
    values.destination(&destination, destination_from);
    values.filter(filter.as_ref());
    values.flag(PresetSetting::Gitignore, gitignore.value, gitignore.from);
    values.password(&password, request.password_given);
    if encrypts {
        values.flag(
            PresetSetting::EncryptNames,
            encrypt_names.value,
            encrypt_names.from,
        );
    }
    values.plan(&after, PostActionOperation::Create, request.inputs);
    ResolvedCreate {
        preset: request.preset.as_ref().map(|used| used.name.to_owned()),
        options,
        zip_limits: zip_limits.value,
        outputs: outputs.value,
        name_pattern: pattern.map(|rule| rule.value),
        suggested_name,
        destination,
        filter: filter.map(|picked| picked.value),
        gitignore: gitignore.value,
        password: password.value,
        encrypt_names: encrypt_names.value,
        unapproved_programs: unapproved(
            &after,
            request
                .preset
                .as_ref()
                .is_some_and(|used| used.programs_approved),
        ),
        after: after.value,
        values: values.0,
        static_problems,
        folder,
    }
}

/// Put the plan for an extraction together. It reads nothing from the disk:
/// ask [`ResolvedExtract::problems`] before the work.
pub fn resolve_extract(request: &ExtractRequest<'_>, settings: &Settings) -> ResolvedExtract {
    let saved = settings.extraction_choices();
    let layers = Layers {
        explicit: &request.explicit,
        preset: request.preset.as_ref().map(|used| used.values),
        settings: &saved,
    };
    let default = ExtractionOptions::default();
    let placement = layers.pick_or(|layer| &layer.placement, default.placement);
    let files = layers.pick_or(|layer| &layer.existing_files, default.files);
    let folders = layers.pick_or(|layer| &layer.existing_folders, default.folders);
    let flat = layers.pick_or(|layer| &layer.flat, default.flatten);
    let skip_empty = layers.pick_or(
        |layer| &layer.skip_empty_folders,
        default.skip_empty_folders,
    );
    let metadata = layers.pick_or(|layer| &layer.preserve_metadata, default.preserve_metadata);
    let apple_double = layers.pick_or(|layer| &layer.apple_double, AppleDoublePolicy::default());
    let no_mark = layers.pick_or(
        |layer| &layer.leave_out_download_mark,
        default.leave_out_download_mark,
    );
    let policy = layers.pick_or(|layer| &layer.destination, DestinationPolicy::default());
    let (destination, folder, destination_from) = place(
        request.path.as_deref(),
        &policy,
        Some(request.archive),
        |folder| match placement.value {
            Placement::NewDirectory => folder.join(proposed_extraction_folder(request.archive)),
            Placement::ExistingDirectory => folder.to_path_buf(),
        },
    );
    let filter = layers.pick(|layer| &layer.filter);
    let password = picked_password(
        layers.pick_or(|layer| &layer.password, PasswordPolicy::default()),
        request.password_given,
    );
    let after = layers.pick_or(|layer| &layer.after, PostActionPlan::default());
    let options = ExtractionOptions {
        placement: placement.value,
        preserve_metadata: metadata.value,
        flatten: flat.value,
        skip_empty_folders: skip_empty.value,
        files: files.value,
        folders: folders.value,
        apple_double: apple_double.value.without_asking(),
        leave_out_download_mark: no_mark.value,
        ..default
    };
    let mut static_problems = problems::extraction(&options);
    static_problems.extend(problems::plan(&after.value, PostActionOperation::Extract));

    let words = Preset::Extract(ExtractPreset::of(&options));
    let mut values = Values::default();
    values.destination(&destination, destination_from);
    values.add(
        PresetSetting::Placement,
        preset_value(&words, PresetSetting::Placement),
        match placement.value {
            Placement::NewDirectory => "A new folder",
            Placement::ExistingDirectory => "The folder itself",
        },
        placement.from,
    );
    for (setting, choice) in [
        (PresetSetting::ExistingFiles, &files),
        (PresetSetting::ExistingFolders, &folders),
    ] {
        values.add(
            setting,
            preset_value(&words, setting),
            conflict_text(choice.value),
            choice.from,
        );
    }
    for (setting, choice) in [
        (PresetSetting::Flat, &flat),
        (PresetSetting::SkipEmptyFolders, &skip_empty),
        (PresetSetting::PreserveMetadata, &metadata),
    ] {
        values.flag(setting, choice.value, choice.from);
    }
    values.add(
        PresetSetting::AppleDouble,
        json!(apple_double.value.key()),
        match apple_double.value {
            AppleDoublePolicy::Ask => "Ask",
            AppleDoublePolicy::Always(AppleDoubleChoice::Apply) => "Apply to the files",
            AppleDoublePolicy::Always(AppleDoubleChoice::Keep) => "Keep as ._ files",
            AppleDoublePolicy::Always(AppleDoubleChoice::Skip) => "Leave out",
        },
        apple_double.from,
    );
    values.flag(
        PresetSetting::LeaveOutDownloadMark,
        no_mark.value,
        no_mark.from,
    );
    values.filter(filter.as_ref());
    values.password(&password, request.password_given);
    // A preset's own summary has no archive to name.
    let archive = (!request.archive.as_os_str().is_empty()).then(|| request.archive.to_path_buf());
    values.plan(&after, PostActionOperation::Extract, archive.as_slice());
    ResolvedExtract {
        preset: request.preset.as_ref().map(|used| used.name.to_owned()),
        options,
        ask_apple_double: apple_double.value == AppleDoublePolicy::Ask,
        destination,
        filter: filter.map(|picked| picked.value),
        password: password.value,
        unapproved_programs: unapproved(
            &after,
            request
                .preset
                .as_ref()
                .is_some_and(|used| used.programs_approved),
        ),
        after: after.value,
        values: values.0,
        static_problems,
        folder,
    }
}

impl ResolvedCreate {
    /// What is wrong with the settings themselves, whatever the computer has.
    /// This reads no disk.
    pub fn static_problems(&self) -> &[PresetProblem] {
        &self.static_problems
    }

    /// Why this plan cannot run here, one reason for each setting. Nothing
    /// may be written while there is one. It looks at the folder of the
    /// preset, so call it on a worker. `store` is the system's credential
    /// store, `None` where there is none to use.
    ///
    /// Programs that are not approved are in
    /// [`Self::unapproved_programs`], because the user can allow them.
    pub fn problems(&self, store: Option<StoreKind>) -> Vec<PresetProblem> {
        problems::here(
            &self.static_problems,
            self.folder.as_deref(),
            self.filter.as_ref(),
            &self.password,
            store,
        )
    }

    /// The plan as the command line writes it.
    pub fn to_json(&self) -> Value {
        plan_json(
            self.preset.as_deref(),
            &self.values,
            &self.unapproved_programs,
        )
    }
}

impl ResolvedExtract {
    /// What is wrong with the settings themselves, whatever the computer has.
    /// This reads no disk.
    pub fn static_problems(&self) -> &[PresetProblem] {
        &self.static_problems
    }

    /// See [`ResolvedCreate::problems`].
    pub fn problems(&self, store: Option<StoreKind>) -> Vec<PresetProblem> {
        problems::here(
            &self.static_problems,
            self.folder.as_deref(),
            self.filter.as_ref(),
            &self.password,
            store,
        )
    }

    /// The plan as the command line writes it.
    pub fn to_json(&self) -> Value {
        plan_json(
            self.preset.as_deref(),
            &self.values,
            &self.unapproved_programs,
        )
    }
}

impl Preset {
    /// What the preset sets, in words and in the order of a plan, for a list
    /// or an editor. What it leaves to the next layer is not in it.
    pub fn summary(&self) -> Vec<ResolvedValue> {
        let settings = Settings::default();
        let (policy, beside, mut values) = match self {
            Self::Create(values) => (
                values.destination.as_ref(),
                "Beside the source files",
                resolve_create(
                    &CreateRequest {
                        preset: Some(UsedPreset {
                            name: "",
                            values,
                            programs_approved: true,
                        }),
                        ..CreateRequest::default()
                    },
                    &settings,
                )
                .values,
            ),
            Self::Extract(values) => (
                values.destination.as_ref(),
                "Beside the archive",
                resolve_extract(
                    &ExtractRequest {
                        explicit: ExtractPreset::default(),
                        path: None,
                        password_given: false,
                        preset: Some(UsedPreset {
                            name: "",
                            values,
                            programs_approved: true,
                        }),
                        archive: Path::new(""),
                    },
                    &settings,
                )
                .values,
            ),
        };
        values.retain(|value| value.from == Origin::Preset);
        // There is no source yet that the destination could be named after.
        if let Some(policy) = policy
            && let Some(value) = values
                .iter_mut()
                .find(|value| value.setting == PresetSetting::Destination)
        {
            value.value = preset_value(self, PresetSetting::Destination);
            value.text = match policy {
                DestinationPolicy::Ask => "Ask each time".into(),
                DestinationPolicy::Beside => beside.into(),
                DestinationPolicy::Folder(folder) => display_path(folder),
            };
        }
        values
    }
}

fn plan_json(
    preset: Option<&str>,
    values: &[ResolvedValue],
    unapproved: &[ProgramAction],
) -> Value {
    json!({
        "name": preset,
        "settings": values,
        "unapproved_programs": unapproved,
    })
}

/// The name a new archive gets in a folder a preset chose. One item gives
/// the archive its name, suffix and all, as the desktop proposes it; several
/// from one folder the name of that folder.
pub fn proposed_archive_name(inputs: &[PathBuf], format: PresetFormat) -> OsString {
    let mut name = archive_stem(inputs);
    name.push(".");
    name.push(format.extension());
    name
}

fn archive_stem(inputs: &[PathBuf]) -> OsString {
    let whole = |path: &PathBuf| std::path::absolute(path).unwrap_or_else(|_| path.clone());
    let name = match inputs {
        [one] => whole(one).file_name().map(OsStr::to_owned),
        [] => None,
        [first, rest @ ..] => {
            let folder = whole(first).parent().map(Path::to_path_buf);
            folder
                .filter(|folder| {
                    rest.iter()
                        .all(|path| whole(path).parent() == Some(folder.as_path()))
                })
                .and_then(|folder| folder.file_name().map(OsStr::to_owned))
        }
    };
    name.unwrap_or_else(|| "Archive".into())
}

/// The name of the new folder for an archive, as the desktop proposes it:
/// `notes-extracted` for `notes.zip`.
pub fn proposed_extraction_folder(archive: &Path) -> OsString {
    let mut name = archive
        .file_stem()
        .unwrap_or(OsStr::new("archive"))
        .to_os_string();
    name.push("-extracted");
    name
}

/// The destination, the folder that has to exist for it, and which layer
/// chose it. `beside` is the item a destination beside it means.
fn place(
    chosen: Option<&Path>,
    policy: &Picked<DestinationPolicy>,
    beside: Option<&Path>,
    inside: impl Fn(&Path) -> PathBuf,
) -> (Destination, Option<PathBuf>, Origin) {
    if let Some(path) = chosen {
        return (Destination::Path(path.to_path_buf()), None, Origin::Option);
    }
    let folder = match &policy.value {
        DestinationPolicy::Ask => None,
        DestinationPolicy::Beside => beside
            .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
            .and_then(|path| path.parent().map(Path::to_path_buf)),
        DestinationPolicy::Folder(folder) => Some(folder.clone()),
    };
    match folder {
        Some(folder) => (
            Destination::Path(inside(&folder)),
            Some(folder),
            policy.from,
        ),
        None => (Destination::Ask, None, policy.from),
    }
}

fn picked_password(picked: Picked<PasswordPolicy>, given: bool) -> Picked<PasswordPolicy> {
    if given {
        Picked {
            value: PasswordPolicy::Ask,
            from: Origin::Option,
        }
    } else {
        picked
    }
}

/// A plan the user typed for this operation is approved by that.
fn unapproved(after: &Picked<PostActionPlan>, approved: bool) -> Vec<ProgramAction> {
    if after.from == Origin::Preset && !approved {
        after.value.programs.clone()
    } else {
        Vec::new()
    }
}

/// The options the core writes with. A value out of range stays out of
/// range, and the problems name it.
pub(super) fn create_options(resolved: &CreatePreset) -> CreateOptions {
    let format = resolved.format.unwrap_or_default();
    let level = resolved.level.or(format.default_level());
    let wide = match level {
        Some(PresetLevel::Number(number)) => number,
        Some(PresetLevel::Smallest) => RAR_SMALLEST_LEVEL.into(),
        None => 0,
    };
    let narrow = u8::try_from(wide).unwrap_or(u8::MAX);
    let stream = |format| StreamWriteOptions {
        format,
        level: wide,
    };
    let defaults = CreateOptions::default();
    let mut options = CreateOptions {
        format: match format {
            PresetFormat::Zip => CreateFormat::Zip,
            PresetFormat::Cab => CreateFormat::Cab,
            PresetFormat::Wim => CreateFormat::Wim(WimWriteOptions::default()),
            PresetFormat::SevenZip => CreateFormat::SevenZip(SevenZipWriteOptions {
                level: narrow,
                solid: resolved.solid.unwrap_or(false),
                dictionary_size: resolved.dictionary_size,
                threads: resolved.threads,
                solid_block_size: resolved.solid_block_size,
                self_extracting: false,
                sfx_x64: false,
            }),
            PresetFormat::Rar(version) => CreateFormat::Rar(RarWriteOptions {
                version,
                // RAR's numbers end at 5, and the one past them is a word.
                level: match level {
                    Some(PresetLevel::Number(number))
                        if number == u32::from(RAR_SMALLEST_LEVEL) =>
                    {
                        u8::MAX
                    }
                    _ => narrow,
                },
                solid: resolved.solid.unwrap_or(false),
                volume_size: resolved.volume_size,
                recovery_record: resolved.recovery_record,
                recovery_volumes: resolved.recovery_volumes,
            }),
            PresetFormat::Tar(compression) => CreateFormat::Tar(TarWriteOptions {
                variant: resolved.tar_format.unwrap_or(TarVariant::Pax),
                compression: compression.map(stream),
            }),
            PresetFormat::Stream(format) => CreateFormat::Stream(stream(format)),
        },
        compression: if format != PresetFormat::Zip {
            defaults.compression
        } else if resolved.compression == Some(ZipCompression::Stored) {
            CreateCompression::Stored
        } else {
            CreateCompression::Deflate { level: narrow }
        },
        size_mode: if format == PresetFormat::Zip && resolved.zip64 == Some(false) {
            ZipSizeMode::Classic
        } else {
            ZipSizeMode::AllowZip64
        },
        skip_problems: false,
        volumes: None,
    };
    if !matches!(format, PresetFormat::Rar(_))
        && let Some(size) = resolved.volume_size
        && let Some(&default) = options.format.volume_kinds().first()
    {
        options.volumes = Some(VolumeOptions {
            size,
            kind: resolved.volume_kind.unwrap_or(default),
        });
    }
    options
}

/// The value of one setting as `preset`'s JSON has it.
fn preset_value(preset: &Preset, setting: PresetSetting) -> Value {
    preset
        .to_value()
        .get(setting.key())
        .cloned()
        .unwrap_or_default()
}

fn tar_word(variant: TarVariant) -> Value {
    preset_value(
        &Preset::Create(CreatePreset {
            tar_format: Some(variant),
            ..CreatePreset::default()
        }),
        PresetSetting::TarFormat,
    )
}

fn conflict_text(choice: ConflictChoice) -> &'static str {
    match choice {
        ConflictChoice::Stop => "Stop before anything is written",
        ConflictChoice::Skip => "Skip",
        ConflictChoice::Replace => "Replace",
        ConflictChoice::KeepBoth => "Keep both",
        ConflictChoice::KeepNewer => "Replace if newer",
        ConflictChoice::Merge => "Merge",
    }
}

/// How many tests a filter has, groups aside.
fn tests(rule: &FilterRule) -> usize {
    match rule {
        FilterRule::All(rules) | FilterRule::Any(rules) | FilterRule::None(rules) => {
            rules.iter().map(tests).sum()
        }
        FilterRule::Everything => 0,
        _ => 1,
    }
}

#[derive(Default)]
struct Values(Vec<ResolvedValue>);

impl Values {
    fn add(&mut self, setting: PresetSetting, value: Value, text: impl Into<String>, from: Origin) {
        self.0.push(ResolvedValue {
            setting,
            value,
            text: text.into(),
            from,
        });
    }

    fn flag(&mut self, setting: PresetSetting, value: bool, from: Origin) {
        self.add(
            setting,
            json!(value),
            if value { "Yes" } else { "No" },
            from,
        );
    }

    fn destination(&mut self, destination: &Destination, from: Origin) {
        let (value, text) = match destination {
            Destination::Ask => (json!("ask"), "Ask".to_owned()),
            Destination::Path(path) => (
                post_action::path::serialize(path, serde_json::value::Serializer)
                    .unwrap_or_default(),
                display_path(path),
            ),
        };
        self.add(PresetSetting::Destination, value, text, from);
    }

    fn filter(&mut self, filter: Option<&Picked<FilterRules>>) {
        let Some(picked) = filter else {
            return self.add(PresetSetting::Filter, Value::Null, "None", Origin::Default);
        };
        let take = |rules: usize| {
            if rules == 1 {
                "1 rule takes".to_owned()
            } else {
                format!("{rules} rules take")
            }
        };
        let exclude = picked.value.exclude.as_ref().map(tests);
        let text = match (tests(&picked.value.include), exclude) {
            (0, None) => "Everything".to_owned(),
            (0, Some(exclude)) => format!("Everything but what {}", take(exclude)),
            (include, None) => format!("Only what {}", take(include)),
            (include, Some(exclude)) => {
                format!(
                    "Only what {}, but not what {}",
                    take(include),
                    take(exclude)
                )
            }
        };
        self.add(
            PresetSetting::Filter,
            serde_json::to_value(&picked.value).unwrap_or_default(),
            text,
            picked.from,
        );
    }

    fn password(&mut self, password: &Picked<PasswordPolicy>, given: bool) {
        let value = preset_value(
            &Preset::Create(CreatePreset {
                password: Some(password.value.clone()),
                ..CreatePreset::default()
            }),
            PresetSetting::Password,
        );
        if given {
            return self.add(
                PresetSetting::Password,
                json!({"use": "given"}),
                "Given for this operation",
                password.from,
            );
        }
        let text = match password.value {
            PasswordPolicy::None => "None",
            PasswordPolicy::Ask => "Ask",
            PasswordPolicy::Stored(_) => "From the system's credential store",
        };
        self.add(PresetSetting::Password, value, text, password.from);
    }

    fn plan(
        &mut self,
        after: &Picked<PostActionPlan>,
        operation: PostActionOperation,
        sources: &[PathBuf],
    ) {
        let lines = describe_plan(&after.value, PlanSubject { operation, sources });
        let text = if lines.is_empty() {
            "Nothing".to_owned()
        } else {
            lines
                .into_iter()
                .map(|line| line.text)
                .collect::<Vec<_>>()
                .join(" ")
        };
        self.add(
            PresetSetting::After,
            serde_json::to_value(&after.value).unwrap_or_default(),
            text,
            after.from,
        );
    }
}
