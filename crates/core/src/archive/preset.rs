//! Presets: named settings for creating and for extracting archives (#48).
//!
//! A [`Preset`] is plain data that the settings and a file hold. Each of
//! its settings can be left out, and what is left out is decided by the
//! next one to ask: an option given for one operation wins over the preset,
//! the preset wins over the user's settings, and these win over what
//! ArcForge does by itself. [`resolve_create`] and [`resolve_extract`] do
//! that for the desktop and for the command line, and say where each value
//! came from, so one preset gives one plan in both.
//!
//! Resolving looks at nothing on the disk. `problems` of the resolved plan
//! does, and says why the plan cannot run here; nothing may be written
//! while it has one.
//!
//! A preset never holds a password, only whether to ask for one or under
//! which random name the system's credential store has it. It can hold
//! programs to run afterward. Those of an imported preset do not run until
//! the user approved them, and that mark is never part of the preset: see
//! `Settings::preset_programs_approved`.

mod document;
mod format;
mod naming;
mod problems;
mod resolve;
#[cfg(test)]
mod tests;
mod transfer;

use std::path::PathBuf;

use serde::Serialize;

pub use document::{PRESET_VERSION, PresetError};
pub use format::{PresetFormat, PresetLevel, ZipCompression};
pub use naming::NamePattern;
pub use problems::PresetProblem;
pub use resolve::{
    CreateRequest, Destination, ExtractRequest, Origin, ResolvedCreate, ResolvedExtract,
    ResolvedValue, UsedPreset, proposed_archive_name, proposed_extraction_folder, resolve_create,
    resolve_extract,
};
pub use transfer::{MAX_PRESET_FILE_BYTES, NamedPreset, PRESET_FILE_VERSION, PresetFile};

use super::credentials::CredentialId;
use super::post_action::PostActionPlan;
use super::rar::RarRecoveryVolumes;
use super::tar::TarVariant;
use super::{
    ConflictChoice, CreateCompression, CreateFormat, CreateOptions, ExtractionOptions, FilterRules,
    Placement, VolumeKind, ZipSizeMode,
};
use crate::settings::AppleDoublePolicy;

/// Named settings for one kind of operation.
#[derive(Clone, Debug, PartialEq)]
pub enum Preset {
    Create(CreatePreset),
    Extract(ExtractPreset),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetKind {
    Create,
    Extract,
}

impl PresetKind {
    pub const ALL: [Self; 2] = [Self::Create, Self::Extract];

    /// The word in a preset's JSON and on the command line.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Extract => "extract",
        }
    }

    /// What such a preset is for, inside a sentence.
    pub const fn purpose(self) -> &'static str {
        match self {
            Self::Create => "creating archives",
            Self::Extract => "extracting archives",
        }
    }
}

impl Preset {
    pub const fn kind(&self) -> PresetKind {
        match self {
            Self::Create(_) => PresetKind::Create,
            Self::Extract(_) => PresetKind::Extract,
        }
    }

    pub fn password(&self) -> Option<&PasswordPolicy> {
        match self {
            Self::Create(preset) => preset.password.as_ref(),
            Self::Extract(preset) => preset.password.as_ref(),
        }
    }

    /// What follows the operation, when the preset says.
    pub fn after(&self) -> Option<&PostActionPlan> {
        match self {
            Self::Create(preset) => preset.after.as_ref(),
            Self::Extract(preset) => preset.after.as_ref(),
        }
    }
}

/// Settings for a new archive. `None` leaves the choice to the user's
/// settings or to ArcForge.
///
/// The options of a format belong to [`Self::format`]: an operation that is
/// given another format uses none of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreatePreset {
    pub format: Option<PresetFormat>,
    /// How hard to compress, as the format counts it.
    pub level: Option<PresetLevel>,
    /// ZIP: compress the files or store them as they are.
    pub compression: Option<ZipCompression>,
    /// ZIP: write ZIP64 where a file or the archive needs it. Without it
    /// such an archive is refused.
    pub zip64: Option<bool>,
    /// TAR: the variant.
    pub tar_format: Option<TarVariant>,
    /// Group members into solid blocks in 7z or a single stream in RAR.
    pub solid: Option<bool>,
    /// Maximum LZMA2 dictionary in bytes. The level sets the default.
    pub dictionary_size: Option<u64>,
    /// Maximum worker count for one LZMA2 stream. The default is one.
    pub threads: Option<u8>,
    /// Group whole files up to this many bytes, or 256 MiB by default.
    pub solid_block_size: Option<u64>,
    /// Write the archive in parts of at most this many bytes.
    pub volume_size: Option<u64>,
    /// How the archive is cut into parts, where its format has more than
    /// one way.
    pub volume_kind: Option<VolumeKind>,
    /// RAR: a recovery record of this percent of the archive.
    pub recovery_record: Option<u8>,
    /// RAR 5 volume sets: recovery volumes.
    pub recovery_volumes: Option<RarRecoveryVolumes>,
    pub outputs: Option<CreateOutputs>,
    /// Decorate generated output names, leaving explicit file paths alone.
    pub name_pattern: Option<NamePattern>,
    pub destination: Option<DestinationPolicy>,
    /// Which of the selected files and folders go into the archive.
    pub filter: Option<FilterRules>,
    /// Leave out `.git` and what `.gitignore` files name.
    pub gitignore: Option<bool>,
    pub password: Option<PasswordPolicy>,
    /// Encrypt the list of names too.
    pub encrypt_names: Option<bool>,
    /// What follows once the archive is written and checked.
    pub after: Option<PostActionPlan>,
}

/// Settings for an extraction. `None` leaves the choice to the user's
/// settings or to ArcForge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtractPreset {
    pub destination: Option<DestinationPolicy>,
    /// A new folder in the destination, or directly into it.
    pub placement: Option<Placement>,
    /// For a file that exists.
    pub existing_files: Option<ConflictChoice>,
    /// For a folder that exists.
    pub existing_folders: Option<ConflictChoice>,
    /// Leave out the archive's folders.
    pub flat: Option<bool>,
    pub skip_empty_folders: Option<bool>,
    pub preserve_metadata: Option<bool>,
    /// What happens to the macOS metadata in `._` files, or to ask for each
    /// extraction. See [`ResolvedExtract::ask_apple_double`].
    pub apple_double: Option<AppleDoublePolicy>,
    pub leave_out_download_mark: Option<bool>,
    /// Which entries are extracted.
    pub filter: Option<FilterRules>,
    pub password: Option<PasswordPolicy>,
    /// What follows once everything is extracted.
    pub after: Option<PostActionPlan>,
}

/// One archive of everything that is selected, or one for each item.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CreateOutputs {
    #[default]
    One,
    Each,
}

/// Where the result goes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum DestinationPolicy {
    /// Ask for every operation. The command line needs the path then.
    #[default]
    Ask,
    /// The folder of the first selected item, or of the archive.
    Beside,
    /// Always this folder. It has to exist.
    Folder(PathBuf),
}

/// Where a password comes from. The password itself is never part of a
/// preset.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum PasswordPolicy {
    /// A new archive gets no password. An extraction brings none: the
    /// desktop asks as it does for every archive, and the command line
    /// stops at an encrypted one.
    #[default]
    None,
    Ask,
    /// The one the system's credential store has under this name. When the
    /// store does not have it, the password is asked for.
    Stored(CredentialId),
}

/// One setting of an operation, as a problem and a resolved plan name it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PresetSetting {
    Format,
    Compression,
    Level,
    Zip64,
    TarFormat,
    Solid,
    DictionarySize,
    Threads,
    SolidBlockSize,
    VolumeSize,
    VolumeKind,
    RecoveryRecord,
    RecoveryVolumes,
    /// The write limits of a ZIP. They are a setting of the user's, not of
    /// a preset.
    ZipWriteLimits,
    Outputs,
    NamePattern,
    Destination,
    Placement,
    ExistingFiles,
    ExistingFolders,
    Flat,
    SkipEmptyFolders,
    PreserveMetadata,
    AppleDouble,
    LeaveOutDownloadMark,
    Filter,
    Gitignore,
    Password,
    EncryptNames,
    After,
}

impl PresetSetting {
    /// Its name in JSON.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Format => "format",
            Self::Compression => "compression",
            Self::Level => "level",
            Self::Zip64 => "zip64",
            Self::TarFormat => "tar_format",
            Self::Solid => "solid",
            Self::DictionarySize => "dictionary_size",
            Self::Threads => "threads",
            Self::SolidBlockSize => "solid_block_size",
            Self::VolumeSize => "volume_size",
            Self::VolumeKind => "volume_kind",
            Self::RecoveryRecord => "recovery_record",
            Self::RecoveryVolumes => "recovery_volumes",
            Self::ZipWriteLimits => "zip_write_limits",
            Self::Outputs => "outputs",
            Self::NamePattern => "name_pattern",
            Self::Destination => "destination",
            Self::Placement => "placement",
            Self::ExistingFiles => "existing_files",
            Self::ExistingFolders => "existing_folders",
            Self::Flat => "flat",
            Self::SkipEmptyFolders => "skip_empty_folders",
            Self::PreserveMetadata => "preserve_metadata",
            Self::AppleDouble => "apple_double",
            Self::LeaveOutDownloadMark => "leave_out_download_mark",
            Self::Filter => "filter",
            Self::Gitignore => "gitignore",
            Self::Password => "password",
            Self::EncryptNames => "encrypt_names",
            Self::After => "after",
        }
    }

    /// Its name for people.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Format => "Format",
            Self::Compression => "Compression",
            Self::Level => "Level",
            Self::Zip64 => "ZIP64",
            Self::TarFormat => "TAR format",
            Self::Solid => "Solid",
            Self::DictionarySize => "Dictionary limit",
            Self::Threads => "Compression threads",
            Self::SolidBlockSize => "Solid block size",
            Self::VolumeSize => "Volume size",
            Self::VolumeKind => "Volume names",
            Self::RecoveryRecord => "Recovery record",
            Self::RecoveryVolumes => "Recovery volumes",
            Self::ZipWriteLimits => "ZIP write limits",
            Self::Outputs => "Archives",
            Self::NamePattern => "Name pattern",
            Self::Destination => "Destination",
            Self::Placement => "Extract into",
            Self::ExistingFiles => "If a file exists",
            Self::ExistingFolders => "If a folder exists",
            Self::Flat => "Leave out the archive's folders",
            Self::SkipEmptyFolders => "Leave out empty folders",
            Self::PreserveMetadata => "Restore times and permissions",
            Self::AppleDouble => "macOS metadata",
            Self::LeaveOutDownloadMark => "Leave out the download mark",
            Self::Filter => "Filter",
            Self::Gitignore => "Leave out what Git ignores",
            Self::Password => "Password",
            Self::EncryptNames => "Encrypt the names",
            Self::After => "Afterward",
        }
    }
}

impl Serialize for PresetSetting {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl CreatePreset {
    /// The format and its options as `options` has them. Skipping inputs
    /// with problems is a choice for one operation and is left out.
    pub fn of(options: &CreateOptions) -> Self {
        let mut preset = Self {
            format: Some(PresetFormat::of(&options.format)),
            ..Self::default()
        };
        match options.format {
            // A preset has no choice of the WIM compression: it means LZX.
            CreateFormat::Cab | CreateFormat::Wim(_) => {}
            CreateFormat::Zip => {
                (preset.compression, preset.level) = match options.compression {
                    CreateCompression::Stored => (Some(ZipCompression::Stored), None),
                    CreateCompression::Deflate { level } => (
                        Some(ZipCompression::Deflate),
                        Some(PresetLevel::Number(level.into())),
                    ),
                    // A preset has no choice of these.
                    CreateCompression::Bzip2 { .. }
                    | CreateCompression::Lzma { .. }
                    | CreateCompression::Zstd { .. } => (None, None),
                };
                preset.zip64 = Some(options.size_mode == ZipSizeMode::AllowZip64);
            }
            CreateFormat::Stream(stream) => {
                preset.level = Some(PresetLevel::Number(stream.level));
            }
            CreateFormat::SevenZip(sevenz) => {
                preset.level = Some(PresetLevel::Number(sevenz.level.into()));
                preset.solid = Some(sevenz.solid);
                preset.dictionary_size = sevenz.dictionary_size;
                preset.threads = sevenz.threads;
                preset.solid_block_size = sevenz.solid_block_size;
            }
            CreateFormat::Tar(tar) => {
                preset.tar_format = Some(tar.variant);
                preset.level = tar
                    .compression
                    .map(|stream| PresetLevel::Number(stream.level));
            }
            CreateFormat::Rar(rar) => {
                preset.level = Some(PresetLevel::of_rar(rar.level));
                preset.solid = Some(rar.solid);
                preset.recovery_record = rar.recovery_record;
                preset.recovery_volumes = rar.recovery_volumes;
            }
        }
        if let Some(volumes) = options.volumes() {
            preset.volume_size = Some(volumes.size);
            // Only a choice between two is one.
            preset.volume_kind = (options.format.volume_kinds().len() > 1).then_some(volumes.kind);
        }
        preset
    }
}

impl ExtractPreset {
    /// The layout and the choices as `options` has them. Choices for single
    /// paths belong to one extraction and are left out.
    pub fn of(options: &ExtractionOptions) -> Self {
        Self {
            placement: Some(options.placement),
            existing_files: Some(options.files),
            existing_folders: Some(options.folders),
            flat: Some(options.flatten),
            skip_empty_folders: Some(options.skip_empty_folders),
            preserve_metadata: Some(options.preserve_metadata),
            apple_double: Some(AppleDoublePolicy::Always(options.apple_double)),
            leave_out_download_mark: Some(options.leave_out_download_mark),
            ..Self::default()
        }
    }
}
