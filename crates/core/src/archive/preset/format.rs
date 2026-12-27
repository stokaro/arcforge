//! The formats a preset can name, and what each can be set to.

use std::ffi::OsStr;
use std::ops::RangeInclusive;
use std::path::Path;

use super::PresetSetting;
use crate::archive::creation::written_format;
use crate::archive::rar::{
    RAR_DEFAULT_LEVEL, RAR_LEVELS, RAR_SMALLEST_LEVEL, RarVersion, RarWriteOptions,
};
use crate::archive::sevenz::{SEVENZ_DEFAULT_LEVEL, SEVENZ_LEVELS};
use crate::archive::stream::StreamFormat;
use crate::archive::{CreateFormat, FormatCapabilities, ZIP_DEFLATE_LEVELS};

/// The format of a new archive, as one choice of a menu or one word of a
/// preset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PresetFormat {
    #[default]
    Zip,
    Cab,
    /// A WIM with one image, compressed with LZX.
    Wim,
    SevenZip,
    Rar(RarVersion),
    /// A TAR, raw or in a compressed stream.
    Tar(Option<StreamFormat>),
    /// One file on its own in a compressed stream.
    Stream(StreamFormat),
}

/// Whether a ZIP compresses its files.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ZipCompression {
    Stored,
    #[default]
    Deflate,
}

/// How hard to compress.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetLevel {
    /// The format's own number.
    Number(u32),
    /// ArcForge's level past RAR's Best, for RAR 5 only. It is a word: the
    /// number it has inside ArcForge is not RAR's.
    Smallest,
}

impl PresetLevel {
    pub(super) fn of_rar(level: u8) -> Self {
        if level == RAR_SMALLEST_LEVEL {
            Self::Smallest
        } else {
            Self::Number(level.into())
        }
    }
}

impl PresetFormat {
    /// Every format a preset can name, in the order of a menu. Some are
    /// only read by this build: see [`Self::writes`].
    pub fn all() -> Vec<Self> {
        [
            Self::Zip,
            Self::Cab,
            Self::Wim,
            Self::SevenZip,
            Self::Rar(RarVersion::Rar5),
            Self::Rar(RarVersion::Rar4),
            Self::Tar(None),
        ]
        .into_iter()
        .chain(StreamFormat::automatic().map(|stream| Self::Tar(Some(stream))))
        .chain(StreamFormat::automatic().map(Self::Stream))
        .collect()
    }

    /// The formats this build writes.
    pub fn writable() -> Vec<Self> {
        Self::all()
            .into_iter()
            .filter(|format| format.writes())
            .collect()
    }

    pub const fn writes(self) -> bool {
        match self {
            Self::Zip | Self::Cab | Self::Wim | Self::SevenZip | Self::Rar(_) | Self::Tar(None) => {
                true
            }
            Self::Tar(Some(stream)) | Self::Stream(stream) => stream.writes(),
        }
    }

    /// The word in a preset, the same as after `--format` on the command
    /// line: `zip`, `cab`, `wim`, `7z`, `rar` (RAR 5), `rar4`, `tar`, `tar.gz`,
    /// `gzip`.
    pub fn name(self) -> String {
        match self {
            Self::Zip => "zip".into(),
            Self::Cab => "cab".into(),
            Self::Wim => "wim".into(),
            Self::SevenZip => "7z".into(),
            Self::Rar(RarVersion::Rar5) => "rar".into(),
            Self::Rar(RarVersion::Rar4) => "rar4".into(),
            Self::Tar(None) => "tar".into(),
            Self::Tar(Some(stream)) => format!("tar.{}", stream.extension()),
            Self::Stream(stream) => stream.id().into(),
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::all().into_iter().find(|format| format.name() == name)
    }

    pub fn of(format: &CreateFormat) -> Self {
        match format {
            CreateFormat::Zip => Self::Zip,
            CreateFormat::Cab => Self::Cab,
            CreateFormat::Wim(_) => Self::Wim,
            CreateFormat::SevenZip(_) => Self::SevenZip,
            CreateFormat::Rar(rar) => Self::Rar(rar.version),
            CreateFormat::Tar(tar) => Self::Tar(tar.compression.map(|stream| stream.format)),
            CreateFormat::Stream(stream) => Self::Stream(stream.format),
        }
    }

    /// "ZIP", "RAR 5", "TAR, gzip", "gzip, one file".
    pub fn label(self) -> String {
        match self {
            Self::Zip => "ZIP".into(),
            Self::Cab => "CAB".into(),
            Self::Wim => "WIM".into(),
            Self::SevenZip => "7z".into(),
            Self::Rar(version) => version.name().into(),
            Self::Tar(None) => "TAR".into(),
            Self::Tar(Some(stream)) => format!("TAR, {}", stream.name()),
            Self::Stream(stream) => format!("{}, one file", stream.name()),
        }
    }

    /// The suffix of a new file, without the leading dot.
    pub fn extension(self) -> String {
        match self {
            Self::Rar(_) => "rar".into(),
            Self::Stream(stream) => stream.extension().into(),
            Self::Zip | Self::Cab | Self::Wim | Self::SevenZip | Self::Tar(_) => self.name(),
        }
    }

    /// The format that the name of a new archive says, from its longest
    /// suffix: `src.tar.gz` and `src.tgz` are a TAR in gzip, `notes.gz` is
    /// one file in gzip, `set.rar` is RAR 5. It can be a format that is only
    /// read: see [`Self::writes`].
    pub fn of_file_name(path: &Path) -> Option<Self> {
        let suffix = path.extension()?.to_str()?;
        let is_tar = |suffix: &OsStr| suffix.eq_ignore_ascii_case("tar");
        Some(match Self::of_last_suffix(suffix)? {
            Self::Stream(stream)
                if stream
                    .tar_suffixes()
                    .iter()
                    .any(|own| own.eq_ignore_ascii_case(suffix))
                    || path
                        .file_stem()
                        .and_then(|stem| Path::new(stem).extension())
                        .is_some_and(is_tar) =>
            {
                Self::Tar(Some(stream))
            }
            format => format,
        })
    }

    /// The format of a file that ends in `suffix`. For a compressed stream
    /// it is the one of a single file, also after a short TAR suffix.
    fn of_last_suffix(suffix: &str) -> Option<Self> {
        Self::all()
            .into_iter()
            .filter(|format| !matches!(format, Self::Stream(_)))
            .find(|format| format.extension().eq_ignore_ascii_case(suffix))
            .or_else(|| StreamFormat::of_suffix(suffix).map(Self::Stream))
    }

    /// The suffix of `path` when it is the one of another format, so that
    /// the name would say the wrong thing about the archive. A missing
    /// suffix, or one that no format here has, says nothing.
    pub fn suffix_of_another(self, path: &Path) -> Option<String> {
        let suffix = path.extension()?.to_str()?;
        let named = Self::of_last_suffix(suffix)?;
        // What the last suffix tells: not the version of a RAR, and not
        // whether a compressed file is a TAR.
        let own = match self {
            Self::Rar(_) => Self::Rar(RarVersion::default()),
            Self::Tar(Some(stream)) => Self::Stream(stream),
            format => format,
        };
        (named != own).then(|| suffix.to_owned())
    }

    /// The numbers its level can have, or `None` without a level.
    /// [`PresetLevel::Smallest`] is one more choice of RAR 5.
    pub fn levels(self) -> Option<RangeInclusive<u32>> {
        let wide = |levels: RangeInclusive<u8>| {
            Some(u32::from(*levels.start())..=u32::from(*levels.end()))
        };
        match self {
            Self::Zip => wide(ZIP_DEFLATE_LEVELS),
            Self::SevenZip => wide(SEVENZ_LEVELS),
            Self::Rar(_) => wide(RAR_LEVELS),
            Self::Cab | Self::Wim | Self::Tar(None) => None,
            Self::Tar(Some(stream)) | Self::Stream(stream) => stream.levels(),
        }
    }

    /// The level used when nothing chose one.
    pub fn default_level(self) -> Option<PresetLevel> {
        let number = match self {
            Self::Zip => 6,
            Self::SevenZip => SEVENZ_DEFAULT_LEVEL.into(),
            Self::Rar(_) => RAR_DEFAULT_LEVEL.into(),
            Self::Cab | Self::Wim | Self::Tar(None) => return None,
            Self::Tar(Some(stream)) | Self::Stream(stream) => stream.default_level()?,
        };
        Some(PresetLevel::Number(number))
    }

    /// The level's name: "Normal" for RAR, "Level 6" elsewhere.
    pub fn level_label(self, level: PresetLevel) -> String {
        let number = match level {
            PresetLevel::Number(number) => number,
            PresetLevel::Smallest => RAR_SMALLEST_LEVEL.into(),
        };
        match self {
            Self::Rar(_) => u8::try_from(number)
                .ok()
                .and_then(RarWriteOptions::level_name)
                .map(str::to_owned),
            Self::SevenZip if number == 0 => Some("Store".into()),
            _ => None,
        }
        .unwrap_or_else(|| format!("Level {number}"))
    }

    /// Whether the setting means something for this format, so that an
    /// editor shows only what can be set.
    pub fn takes(self, setting: PresetSetting) -> bool {
        use PresetSetting as S;
        let rar = matches!(self, Self::Rar(_));
        match setting {
            S::Compression | S::Zip64 | S::ZipWriteLimits => self == Self::Zip,
            S::Level => self.levels().is_some(),
            S::TarFormat => matches!(self, Self::Tar(_)),
            S::VolumeSize => self.writes(),
            S::VolumeKind => self == Self::Zip,
            S::RecoveryRecord => rar,
            S::RecoveryVolumes => self == Self::Rar(RarVersion::Rar5),
            S::Solid => rar || self == Self::SevenZip,
            S::DictionarySize | S::Threads | S::SolidBlockSize => self == Self::SevenZip,
            S::Password => self.written_as(|format| !format.write_encryption.is_empty()),
            S::EncryptNames => self.written_as(|format| {
                !format.write_encryption.is_empty() && format.encrypted_headers
            }),
            _ => true,
        }
    }

    /// Ask the provider that writes this format about it.
    fn written_as(self, asks: impl FnOnce(&FormatCapabilities) -> bool) -> bool {
        written_format(&self.extension()).is_some_and(asks)
    }

    /// Whether one archive for each selected item can have this format.
    pub const fn writes_each(self) -> bool {
        matches!(self, Self::Zip | Self::Stream(_))
    }
}
