//! The JSON of one preset. The names in it are ArcForge's own, kept apart
//! from the names in the code: people have these files for years.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    CreateOutputs, CreatePreset, DestinationPolicy, ExtractPreset, PasswordPolicy, Preset,
    PresetFormat, PresetKind, PresetLevel, PresetSetting, ZipCompression,
};
use crate::archive::credentials::CredentialId;
use crate::archive::post_action::{self, PostActionPlan};
use crate::archive::rar::RarRecoveryVolumes;
use crate::archive::tar::TarVariant;
use crate::archive::{
    AppleDoubleChoice, ConflictChoice, FilterRules, Placement, VolumeKind, escape_display,
};
use crate::settings::AppleDoublePolicy;

/// The newest version this ArcForge reads. A preset has the lowest version
/// that has all it uses. Older ArcForge versions preserve a newer one
/// opaquely.
pub const PRESET_VERSION: u32 = VOLUMES_VERSION;
/// The first version with a naming rule.
const NAME_PATTERN_VERSION: u32 = 2;
/// The first version that can ask what to do with macOS metadata.
const ASK_APPLE_DOUBLE_VERSION: u32 = 3;
/// The first version with volumes for other formats than RAR.
const VOLUMES_VERSION: u32 = 4;

/// Why a preset cannot be read. Nothing was changed, and no text in it
/// repeats what a password setting holds.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PresetError {
    /// Not a preset, or one with a word this version does not know.
    Invalid {
        reason: String,
    },
    /// Written by a newer ArcForge, which this one could misread.
    NewerVersion {
        version: u64,
    },
    /// One preset of a file. `position` counts from 1.
    InFile {
        position: usize,
        name: String,
        reason: String,
    },
    /// A file larger than a preset file may be.
    TooLarge,
    /// The file could not be read.
    Unreadable {
        reason: String,
    },
    Unwritable {
        reason: String,
    },
}

impl PresetError {
    pub(super) fn invalid(reason: impl Into<String>) -> Self {
        Self::Invalid {
            reason: reason.into(),
        }
    }
}

impl fmt::Display for PresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid { reason } => write!(f, "this is not a preset: {reason}"),
            Self::NewerVersion { version } => write!(
                f,
                "this preset has version {version}, from a newer ArcForge; this one reads version {PRESET_VERSION}"
            ),
            Self::InFile {
                position,
                name,
                reason,
            } => write!(
                f,
                "preset {position} (“{}”): {reason}",
                escape_display(name)
            ),
            Self::TooLarge => write!(
                f,
                "a preset file has at most {} KiB",
                super::MAX_PRESET_FILE_BYTES / 1024
            ),
            Self::Unreadable { reason } => write!(f, "the file could not be read: {reason}"),
            Self::Unwritable { reason } => write!(f, "the file could not be written: {reason}"),
        }
    }
}

impl std::error::Error for PresetError {}

/// The words of a setting, each with its value.
type Words<T> = &'static [(&'static str, T)];

const COMPRESSIONS: Words<ZipCompression> = &[
    ("stored", ZipCompression::Stored),
    ("deflate", ZipCompression::Deflate),
];
const TAR_FORMATS: Words<TarVariant> = &[
    ("ustar", TarVariant::Ustar),
    ("pax", TarVariant::Pax),
    ("gnu", TarVariant::Gnu),
];
const OUTPUTS: Words<CreateOutputs> = &[("one", CreateOutputs::One), ("each", CreateOutputs::Each)];
const PLACEMENTS: Words<Placement> = &[
    ("new_folder", Placement::NewDirectory),
    ("existing_folder", Placement::ExistingDirectory),
];
const CONFLICTS: Words<ConflictChoice> = &[
    ("stop", ConflictChoice::Stop),
    ("skip", ConflictChoice::Skip),
    ("replace", ConflictChoice::Replace),
    ("keep_both", ConflictChoice::KeepBoth),
    ("keep_newer", ConflictChoice::KeepNewer),
    ("merge", ConflictChoice::Merge),
];
const APPLE_DOUBLE: Words<AppleDoublePolicy> = &[
    ("ask", AppleDoublePolicy::Ask),
    ("apply", AppleDoublePolicy::Always(AppleDoubleChoice::Apply)),
    ("keep", AppleDoublePolicy::Always(AppleDoubleChoice::Keep)),
    ("skip", AppleDoublePolicy::Always(AppleDoubleChoice::Skip)),
];

const VOLUME_KINDS: Words<VolumeKind> = &[
    (VolumeKind::Native.name(), VolumeKind::Native),
    (VolumeKind::Numbered.name(), VolumeKind::Numbered),
];

fn word<T: PartialEq>(words: Words<T>, value: &T) -> String {
    words
        .iter()
        .find(|(_, candidate)| candidate == value)
        .map(|(word, _)| (*word).to_owned())
        .expect("every value has a word")
}

fn value<T: Copy>(
    words: Words<T>,
    setting: PresetSetting,
    word: Option<String>,
) -> Result<Option<T>, PresetError> {
    let Some(word) = word else {
        return Ok(None);
    };
    match words.iter().find(|(candidate, _)| *candidate == word) {
        Some((_, value)) => Ok(Some(*value)),
        None => {
            let known: Vec<_> = words.iter().map(|(word, _)| *word).collect();
            Err(wrong(
                setting,
                &format!("“{word}” is not one of {}", known.join(", ")),
            ))
        }
    }
}

fn wrong(setting: PresetSetting, reason: &str) -> PresetError {
    PresetError::invalid(format!("{}: {reason}", setting.key()))
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum StoredLevel {
    Number(u32),
    Word(String),
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum StoredRecoveryVolumes {
    Count(u16),
    Percent(u8),
}

/// A destination: `{"place": "folder", "folder": "/srv/backup"}`.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredDestination {
    place: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<StoredPath>,
}

#[derive(Deserialize, Serialize)]
#[serde(transparent)]
struct StoredPath(#[serde(with = "post_action::path")] PathBuf);

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
struct StoredCreate {
    version: u32,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compression: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<StoredLevel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zip64: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tar_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    solid: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dictionary_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    threads: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    solid_block_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    volume_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    volume_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_record: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_volumes: Option<StoredRecoveryVolumes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outputs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name_pattern: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<StoredDestination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filter: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gitignore: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encrypt_names: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<Value>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
struct StoredExtract {
    version: u32,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<StoredDestination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    placement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    existing_files: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    existing_folders: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    flat: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skip_empty_folders: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preserve_metadata: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    apple_double: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    leave_out_download_mark: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filter: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<Value>,
}

impl Preset {
    /// Read a preset. Every word of it must be known: a setting that was
    /// skipped would change what the operation does. Values that are known
    /// and do not work here, such as a level out of range, are read, and
    /// the resolved plan says what is wrong with them.
    pub fn from_value(preset: &Value) -> Result<Self, PresetError> {
        let version = Self::version_of(preset)?;
        if version > u64::from(PRESET_VERSION) {
            return Err(PresetError::NewerVersion { version });
        }
        let kind = preset
            .get("kind")
            .and_then(Value::as_str)
            .and_then(|name| PresetKind::ALL.into_iter().find(|kind| kind.name() == name))
            .ok_or_else(|| PresetError::invalid("its kind must be create or extract"))?;
        let invalid = |error: serde_json::Error| PresetError::invalid(error.to_string());
        match kind {
            PresetKind::Create => StoredCreate::deserialize(preset)
                .map_err(invalid)?
                .try_into()
                .map(Self::Create),
            PresetKind::Extract => StoredExtract::deserialize(preset)
                .map_err(invalid)?
                .try_into()
                .map(Self::Extract),
        }
    }

    fn version_of(preset: &Value) -> Result<u64, PresetError> {
        preset
            .get("version")
            .and_then(Value::as_u64)
            .filter(|version| *version > 0)
            .ok_or_else(|| PresetError::invalid("it has no version number"))
    }

    /// Whether a newer ArcForge wrote `preset`, so that this one keeps it
    /// and does not judge it.
    pub(super) fn is_newer(preset: &Value) -> bool {
        Self::version_of(preset).is_ok_and(|version| version > u64::from(PRESET_VERSION))
    }

    pub fn to_value(&self) -> Value {
        let stored = match self {
            Self::Create(preset) => serde_json::to_value(StoredCreate::from(preset)),
            Self::Extract(preset) => serde_json::to_value(StoredExtract::from(preset)),
        };
        stored.expect("a preset has only words, numbers and paths")
    }
}

impl From<&CreatePreset> for StoredCreate {
    fn from(preset: &CreatePreset) -> Self {
        Self {
            version: if preset.volume_kind.is_some()
                || preset.volume_size.is_some()
                    && !matches!(preset.format, Some(PresetFormat::Rar(_)))
            {
                VOLUMES_VERSION
            } else if preset.name_pattern.is_some() {
                NAME_PATTERN_VERSION
            } else {
                1
            },
            kind: PresetKind::Create.name().into(),
            format: preset.format.map(PresetFormat::name),
            compression: preset.compression.map(|value| word(COMPRESSIONS, &value)),
            level: preset.level.map(|level| match level {
                PresetLevel::Number(number) => StoredLevel::Number(number),
                PresetLevel::Smallest => StoredLevel::Word(SMALLEST.into()),
            }),
            zip64: preset.zip64,
            tar_format: preset.tar_format.map(|value| word(TAR_FORMATS, &value)),
            solid: preset.solid,
            dictionary_size: preset.dictionary_size,
            threads: preset.threads,
            solid_block_size: preset.solid_block_size,
            volume_size: preset.volume_size,
            volume_kind: preset.volume_kind.map(|value| word(VOLUME_KINDS, &value)),
            recovery_record: preset.recovery_record,
            recovery_volumes: preset.recovery_volumes.map(|volumes| match volumes {
                RarRecoveryVolumes::Count(count) => StoredRecoveryVolumes::Count(count),
                RarRecoveryVolumes::Percent(percent) => StoredRecoveryVolumes::Percent(percent),
            }),
            outputs: preset.outputs.map(|value| word(OUTPUTS, &value)),
            name_pattern: preset
                .name_pattern
                .as_ref()
                .map(|pattern| pattern.as_str().to_owned()),
            destination: preset.destination.as_ref().map(stored_destination),
            filter: preset.filter.as_ref().map(stored_filter),
            gitignore: preset.gitignore,
            password: preset.password.as_ref().map(stored_password),
            encrypt_names: preset.encrypt_names,
            after: preset.after.as_ref().map(stored_plan),
        }
    }
}

const SMALLEST: &str = "smallest";

impl TryFrom<StoredCreate> for CreatePreset {
    type Error = PresetError;

    fn try_from(stored: StoredCreate) -> Result<Self, PresetError> {
        use PresetSetting as S;
        let format = match stored.format {
            None => None,
            Some(name) => Some(PresetFormat::parse(&name).ok_or_else(|| {
                let known: Vec<_> = PresetFormat::writable()
                    .into_iter()
                    .map(PresetFormat::name)
                    .collect();
                wrong(
                    S::Format,
                    &format!("“{name}” is not one of {}", known.join(", ")),
                )
            })?),
        };
        let level = match stored.level {
            None => None,
            Some(StoredLevel::Number(number)) => Some(PresetLevel::Number(number)),
            Some(StoredLevel::Word(word)) if word == SMALLEST => Some(PresetLevel::Smallest),
            Some(StoredLevel::Word(word)) => {
                return Err(wrong(
                    S::Level,
                    &format!("“{word}” is neither a number nor {SMALLEST}"),
                ));
            }
        };
        if stored.volume_kind.is_some() && stored.version < VOLUMES_VERSION {
            return Err(wrong(
                S::VolumeKind,
                "the names of volumes need preset version 4",
            ));
        }
        Ok(Self {
            format,
            level,
            compression: value(COMPRESSIONS, S::Compression, stored.compression)?,
            zip64: stored.zip64,
            tar_format: value(TAR_FORMATS, S::TarFormat, stored.tar_format)?,
            solid: stored.solid,
            dictionary_size: stored.dictionary_size,
            threads: stored.threads,
            solid_block_size: stored.solid_block_size,
            volume_size: stored.volume_size,
            volume_kind: value(VOLUME_KINDS, S::VolumeKind, stored.volume_kind)?,
            recovery_record: stored.recovery_record,
            recovery_volumes: stored.recovery_volumes.map(|volumes| match volumes {
                StoredRecoveryVolumes::Count(count) => RarRecoveryVolumes::Count(count),
                StoredRecoveryVolumes::Percent(percent) => RarRecoveryVolumes::Percent(percent),
            }),
            outputs: value(OUTPUTS, S::Outputs, stored.outputs)?,
            name_pattern: stored
                .name_pattern
                .as_deref()
                .map(|text| {
                    if stored.version < NAME_PATTERN_VERSION {
                        return Err(wrong(
                            S::NamePattern,
                            "a name pattern needs preset version 2",
                        ));
                    }
                    super::NamePattern::parse(text).map_err(|why| wrong(S::NamePattern, why))
                })
                .transpose()?,
            destination: stored.destination.map(destination).transpose()?,
            filter: stored.filter.as_ref().map(filter).transpose()?,
            gitignore: stored.gitignore,
            password: stored.password.as_ref().map(password).transpose()?,
            encrypt_names: stored.encrypt_names,
            after: stored.after.as_ref().map(plan).transpose()?,
        })
    }
}

impl From<&ExtractPreset> for StoredExtract {
    fn from(preset: &ExtractPreset) -> Self {
        Self {
            version: if preset.apple_double == Some(AppleDoublePolicy::Ask) {
                ASK_APPLE_DOUBLE_VERSION
            } else {
                1
            },
            kind: PresetKind::Extract.name().into(),
            destination: preset.destination.as_ref().map(stored_destination),
            placement: preset.placement.map(|value| word(PLACEMENTS, &value)),
            existing_files: preset.existing_files.map(|value| word(CONFLICTS, &value)),
            existing_folders: preset.existing_folders.map(|value| word(CONFLICTS, &value)),
            flat: preset.flat,
            skip_empty_folders: preset.skip_empty_folders,
            preserve_metadata: preset.preserve_metadata,
            apple_double: preset.apple_double.map(|value| word(APPLE_DOUBLE, &value)),
            leave_out_download_mark: preset.leave_out_download_mark,
            filter: preset.filter.as_ref().map(stored_filter),
            password: preset.password.as_ref().map(stored_password),
            after: preset.after.as_ref().map(stored_plan),
        }
    }
}

impl TryFrom<StoredExtract> for ExtractPreset {
    type Error = PresetError;

    fn try_from(stored: StoredExtract) -> Result<Self, PresetError> {
        use PresetSetting as S;
        let apple_double = value(APPLE_DOUBLE, S::AppleDouble, stored.apple_double)?;
        if apple_double == Some(AppleDoublePolicy::Ask) && stored.version < ASK_APPLE_DOUBLE_VERSION
        {
            return Err(wrong(S::AppleDouble, "“ask” needs preset version 3"));
        }
        Ok(Self {
            destination: stored.destination.map(destination).transpose()?,
            placement: value(PLACEMENTS, S::Placement, stored.placement)?,
            existing_files: value(CONFLICTS, S::ExistingFiles, stored.existing_files)?,
            existing_folders: value(CONFLICTS, S::ExistingFolders, stored.existing_folders)?,
            flat: stored.flat,
            skip_empty_folders: stored.skip_empty_folders,
            preserve_metadata: stored.preserve_metadata,
            apple_double,
            leave_out_download_mark: stored.leave_out_download_mark,
            filter: stored.filter.as_ref().map(filter).transpose()?,
            password: stored.password.as_ref().map(password).transpose()?,
            after: stored.after.as_ref().map(plan).transpose()?,
        })
    }
}

fn stored_destination(destination: &DestinationPolicy) -> StoredDestination {
    let (place, folder) = match destination {
        DestinationPolicy::Ask => ("ask", None),
        DestinationPolicy::Beside => ("beside", None),
        DestinationPolicy::Folder(folder) => ("folder", Some(StoredPath(folder.clone()))),
    };
    StoredDestination {
        place: place.into(),
        folder,
    }
}

fn destination(stored: StoredDestination) -> Result<DestinationPolicy, PresetError> {
    let reason = match (stored.place.as_str(), stored.folder) {
        ("ask", None) => return Ok(DestinationPolicy::Ask),
        ("beside", None) => return Ok(DestinationPolicy::Beside),
        ("folder", Some(StoredPath(folder))) => return Ok(DestinationPolicy::Folder(folder)),
        ("folder", None) => "the place folder needs a folder".to_owned(),
        ("ask" | "beside", Some(_)) => format!("the place {} takes no folder", stored.place),
        (other, _) => format!("“{other}” is not one of ask, beside, folder"),
    };
    Err(wrong(PresetSetting::Destination, &reason))
}

fn stored_password(password: &PasswordPolicy) -> Value {
    match password {
        PasswordPolicy::None => serde_json::json!({"use": "none"}),
        PasswordPolicy::Ask => serde_json::json!({"use": "ask"}),
        PasswordPolicy::Stored(id) => serde_json::json!({"use": "stored", "id": id.as_str()}),
    }
}

/// Read where a password comes from. What is written here by mistake may
/// be a password, so no message repeats it.
fn password(stored: &Value) -> Result<PasswordPolicy, PresetError> {
    let refused = || {
        wrong(
            PresetSetting::Password,
            "a preset never holds a password. Write {\"use\": \"ask\"}, {\"use\": \"none\"}, or {\"use\": \"stored\"} with the id of a password in the system's credential store",
        )
    };
    let fields = stored.as_object().ok_or_else(refused)?;
    let id = match fields.get("id") {
        None => None,
        Some(id) => Some(
            id.as_str()
                .and_then(CredentialId::parse)
                .ok_or_else(refused)?,
        ),
    };
    if fields.keys().any(|key| key != "use" && key != "id") {
        return Err(refused());
    }
    match (fields.get("use").and_then(Value::as_str), id) {
        (Some("none"), None) => Ok(PasswordPolicy::None),
        (Some("ask"), None) => Ok(PasswordPolicy::Ask),
        (Some("stored"), Some(id)) => Ok(PasswordPolicy::Stored(id)),
        _ => Err(refused()),
    }
}

fn stored_filter(filter: &FilterRules) -> Value {
    serde_json::to_value(filter).expect("a filter has only strings and numbers")
}

fn filter(stored: &Value) -> Result<FilterRules, PresetError> {
    FilterRules::from_value(stored)
        .map_err(|error| wrong(PresetSetting::Filter, &error.to_string()))
}

fn stored_plan(plan: &PostActionPlan) -> Value {
    serde_json::to_value(plan).expect("a plan has only text, numbers and paths")
}

fn plan(stored: &Value) -> Result<PostActionPlan, PresetError> {
    PostActionPlan::deserialize(stored)
        .map_err(|error| wrong(PresetSetting::After, &error.to_string()))
}
