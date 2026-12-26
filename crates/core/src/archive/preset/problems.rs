//! Why a plan cannot run here, found before anything is written.

use std::fmt;
use std::path::Path;

use serde::Serialize;

use super::{
    CreateOutputs, CreatePreset, PasswordPolicy, PresetFormat, PresetLevel, PresetSetting,
};
use crate::archive::credentials::StoreKind;
use crate::archive::post_action::{PostActionOperation, PostActionPlan, display_path};
use crate::archive::rar::{RarVersion, RarWriteOptions};
use crate::archive::{
    ConflictChoice, CreateFormat, CreateOptions, ExtractionOptions, FilterProgram, FilterRules,
    password_formats,
};

/// One setting that cannot be used as it is, and what to do about it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PresetProblem {
    pub setting: PresetSetting,
    /// A sentence without a period at the end, fit to follow the setting's
    /// name and a colon.
    pub reason: String,
}

impl PresetProblem {
    fn new(setting: PresetSetting, reason: impl Into<String>) -> Self {
        Self {
            setting,
            reason: reason.into(),
        }
    }
}

impl fmt::Display for PresetProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.setting.label(), self.reason)
    }
}

/// The format and its options, as they were chosen. A format this build
/// does not write gives only that problem.
pub(super) fn format(chosen: &CreatePreset) -> Vec<PresetProblem> {
    use PresetSetting as S;
    let format = chosen.format.unwrap_or_default();
    if !format.writes() {
        return vec![PresetProblem::new(
            S::Format,
            format!(
                "this version of ArcForge reads {} and does not write it. Choose another format",
                format.label()
            ),
        )];
    }
    let mut problems = Vec::new();
    for (setting, given, owner) in [
        (S::Compression, chosen.compression.is_some(), "ZIP"),
        (S::Zip64, chosen.zip64.is_some(), "ZIP"),
        (S::TarFormat, chosen.tar_format.is_some(), "TAR"),
        (S::Solid, chosen.solid == Some(true), "RAR or 7z"),
        (S::DictionarySize, chosen.dictionary_size.is_some(), "7z"),
        (S::Threads, chosen.threads.is_some(), "7z"),
        (S::SolidBlockSize, chosen.solid_block_size.is_some(), "7z"),
        (S::VolumeKind, chosen.volume_kind.is_some(), "ZIP"),
        (S::RecoveryRecord, chosen.recovery_record.is_some(), "RAR"),
        (
            S::RecoveryVolumes,
            chosen.recovery_volumes.is_some(),
            "RAR 5",
        ),
    ] {
        if given && !format.takes(setting) {
            problems.push(PresetProblem::new(
                setting,
                format!(
                    "this is an option of {owner}, and the format is {}. Remove it or choose {owner}",
                    format.label()
                ),
            ));
        }
    }
    if format == PresetFormat::SevenZip
        && let CreateFormat::SevenZip(options) = super::resolve::create_options(chosen).format
    {
        for (setting, reason) in options.tuning_problems() {
            if setting != S::Level {
                problems.push(PresetProblem::new(setting, reason));
            }
        }
    }
    if chosen.volume_size == Some(0) {
        problems.push(PresetProblem::new(
            S::VolumeSize,
            "a volume needs at least one byte. Choose a size, or one file",
        ));
    } else if chosen.volume_size.is_some()
        && let Some(reason) = super::resolve::create_options(chosen).volumes_problem()
    {
        problems.push(PresetProblem::new(S::VolumeSize, reason));
    } else if chosen.volume_kind.is_some()
        && chosen.volume_size.is_none()
        && format.takes(S::VolumeKind)
    {
        problems.push(PresetProblem::new(
            S::VolumeKind,
            "the names of volumes need a volume size. Choose one, or one file",
        ));
    }
    if let Some(level) = chosen.level
        && let Some(reason) = level_problem(format, level, chosen)
    {
        problems.push(PresetProblem::new(S::Level, reason));
    }
    problems
}

fn level_problem(
    format: PresetFormat,
    level: PresetLevel,
    chosen: &CreatePreset,
) -> Option<String> {
    let name = format.label();
    if chosen.compression == Some(super::ZipCompression::Stored) && format == PresetFormat::Zip {
        return Some("stored files have no level. Remove the level or choose Deflate".into());
    }
    let Some(levels) = format.levels() else {
        return Some(format!(
            "{name} is not compressed and has no level. Remove it, or choose a compressed TAR"
        ));
    };
    match level {
        PresetLevel::Number(number) if levels.contains(&number) => None,
        PresetLevel::Number(number) if levels.start() == levels.end() => Some(format!(
            "{name} has only level {}, not {number}",
            levels.start()
        )),
        PresetLevel::Number(number) => Some(format!(
            "{name} has levels {} to {}, not {number}",
            levels.start(),
            levels.end()
        )),
        PresetLevel::Smallest if format == PresetFormat::Rar(RarVersion::Rar5) => None,
        PresetLevel::Smallest => Some(format!(
            "only RAR 5 has the level Smallest. Choose {} to {} for {name}",
            levels.start(),
            levels.end()
        )),
    }
}

/// What the format cannot do together with the other choices.
pub(super) fn creation(
    format: PresetFormat,
    outputs: CreateOutputs,
    encrypts: bool,
    encrypt_names: bool,
    options: &CreateOptions,
) -> Vec<PresetProblem> {
    use PresetSetting as S;
    let mut problems = Vec::new();
    if !format.writes() {
        return problems;
    }
    if outputs == CreateOutputs::Each && !format.writes_each() {
        problems.push(PresetProblem::new(
            S::Outputs,
            format!(
                "one archive for each item can be a ZIP or a compressed file, not {}. Choose one archive or another format",
                format.label()
            ),
        ));
    }
    if encrypts && !options.format.encrypts() {
        problems.push(PresetProblem::new(
            S::Password,
            format!(
                "ArcForge writes passwords only into {} archives, and the format is {}. Choose one of them or no password",
                password_formats(),
                format.label()
            ),
        ));
    }
    if encrypt_names && !encrypts {
        problems.push(PresetProblem::new(
            S::EncryptNames,
            "this needs a password. Ask for one, or leave the names readable",
        ));
    } else if encrypt_names && options.format.encrypts() && !options.format.encrypts_names() {
        problems.push(PresetProblem::new(
            S::EncryptNames,
            format!(
                "a {} archive cannot hide the names of its entries. Choose 7z or RAR, or leave the names readable",
                format.label()
            ),
        ));
    }
    if let CreateFormat::Rar(rar) = options.format {
        if let Some(reason) = rar.encryption_problem(encrypts) {
            problems.push(PresetProblem::new(S::VolumeSize, sentence(reason)));
        }
        // Each on its own, so that the reason is at the setting it is about.
        let record = RarWriteOptions {
            recovery_volumes: None,
            ..rar
        };
        let volumes = RarWriteOptions {
            recovery_record: None,
            ..rar
        };
        for (setting, options) in [(S::RecoveryRecord, record), (S::RecoveryVolumes, volumes)] {
            if format.takes(setting)
                && let Some(reason) = options.recovery_problem()
            {
                problems.push(PresetProblem::new(setting, sentence(&reason)));
            }
        }
    }
    problems
}

fn sentence(reason: &str) -> &str {
    reason.trim_end_matches('.')
}

pub(super) fn extraction(options: &ExtractionOptions) -> Vec<PresetProblem> {
    use PresetSetting as S;
    let mut problems = Vec::new();
    if !options.files.applies_to_files() {
        problems.push(PresetProblem::new(
            S::ExistingFiles,
            "files are not merged. Choose stop, skip, replace, keep both or keep newer",
        ));
    }
    if !options.folders.applies_to_folders() {
        problems.push(PresetProblem::new(
            S::ExistingFolders,
            format!(
                "a folder is never replaced, so {} is not possible. Choose merge, skip, keep both or stop",
                match options.folders {
                    ConflictChoice::KeepNewer => "keep newer",
                    _ => "replace",
                }
            ),
        ));
    }
    if !options.apple_double.is_available() {
        problems.push(PresetProblem::new(
            S::AppleDouble,
            "only macOS can apply this metadata to files. Choose keep or skip",
        ));
    }
    problems
}

pub(super) fn plan(plan: &PostActionPlan, operation: PostActionOperation) -> Vec<PresetProblem> {
    plan.check(operation)
        .err()
        .map(|error| PresetProblem::new(PresetSetting::After, sentence(&error.to_string())))
        .into_iter()
        .collect()
}

/// The problems known without the disk, what is wrong in the filter, and the
/// problems of this computer: the preset's folder and the credential store.
pub(super) fn here(
    known: &[PresetProblem],
    folder: Option<&Path>,
    filter: Option<&FilterRules>,
    password: &PasswordPolicy,
    store: Option<StoreKind>,
) -> Vec<PresetProblem> {
    let mut problems = known.to_vec();
    if let Some(reason) = folder.and_then(folder_problem) {
        problems.push(PresetProblem::new(PresetSetting::Destination, reason));
    }
    if let Some(Err(error)) = filter.map(FilterProgram::compile) {
        problems.push(PresetProblem::new(
            PresetSetting::Filter,
            sentence(&error.to_string()),
        ));
    }
    if matches!(password, PasswordPolicy::Stored(_)) && store.is_none() {
        problems.push(PresetProblem::new(
            PresetSetting::Password,
            "the password is in a credential store, and this system has none to use. Ask for the password instead",
        ));
    }
    problems
}

fn folder_problem(folder: &Path) -> Option<String> {
    let shown = display_path(folder);
    if !folder.is_absolute() {
        return Some(format!(
            "“{shown}” is not a full path on this system. Choose a folder"
        ));
    }
    match std::fs::metadata(folder) {
        Ok(found) if found.is_dir() => None,
        Ok(_) => Some(format!("“{shown}” is not a folder. Choose a folder")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(format!(
            "the folder “{shown}” is not there. Create it or choose another one"
        )),
        Err(error) => Some(format!(
            "the folder “{shown}” cannot be used: {error}. Choose another one"
        )),
    }
}
