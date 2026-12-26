//! What New Archive can write, what it is for, and how hard it compresses.

use arcforge_core::archive::CreateFormat;
use arcforge_core::archive::ZIP_DEFLATE_LEVELS;
use arcforge_core::archive::preset::{PresetFormat, PresetSetting};
use arcforge_core::archive::rar::{
    RAR_DEFAULT_LEVEL, RAR_SMALLEST_LEVEL, RarVersion, RarWriteOptions,
};
use arcforge_core::archive::sevenz::{SEVENZ_DEFAULT_LEVEL, SEVENZ_LEVELS};
use arcforge_core::archive::stream::StreamFormat;

/// The formats one file can be compressed as on its own, and those around a
/// TAR, the most widely read first.
pub(super) const STREAMS: [StreamFormat; 7] = [
    StreamFormat::Gzip,
    StreamFormat::Xz,
    StreamFormat::Zstd,
    StreamFormat::Bzip2,
    StreamFormat::Lzip,
    StreamFormat::Brotli,
    StreamFormat::Zlib,
];

/// What a new archive is, without its settings.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ArchiveKind {
    #[default]
    Zip,
    SevenZip,
    /// A 7z after ArcForge's program for Windows, in a .exe (#120).
    SevenZipSfx,
    Rar,
    Cab,
    /// A WIM with one image (#87).
    Wim,
    Tar(Option<StreamFormat>),
    /// One file compressed on its own, without an archive.
    Stream(StreamFormat),
}

impl ArchiveKind {
    /// Every kind, in the order of the list on the page Purpose.
    pub(super) fn all() -> Vec<Self> {
        let archives = [
            Self::Zip,
            Self::SevenZip,
            Self::SevenZipSfx,
            Self::Rar,
            Self::Cab,
            Self::Wim,
            Self::Tar(None),
        ];
        archives
            .into_iter()
            .chain(STREAMS.map(|stream| Self::Tar(Some(stream))))
            .chain(STREAMS.map(Self::Stream))
            .collect()
    }

    pub(super) fn of(format: &CreateFormat) -> Self {
        match format {
            CreateFormat::Zip => Self::Zip,
            CreateFormat::Cab => Self::Cab,
            CreateFormat::Wim(_) => Self::Wim,
            CreateFormat::SevenZip(sevenz) if sevenz.self_extracting => Self::SevenZipSfx,
            CreateFormat::SevenZip(_) => Self::SevenZip,
            CreateFormat::Rar(_) => Self::Rar,
            CreateFormat::Tar(tar) => Self::Tar(tar.compression.map(|stream| stream.format)),
            CreateFormat::Stream(stream) => Self::Stream(stream.format),
        }
    }

    /// What a preset calls it. A preset has no self-extracting archive.
    pub(super) fn preset(self, rar: RarVersion) -> PresetFormat {
        match self {
            Self::Zip => PresetFormat::Zip,
            Self::SevenZip | Self::SevenZipSfx => PresetFormat::SevenZip,
            Self::Rar => PresetFormat::Rar(rar),
            Self::Cab => PresetFormat::Cab,
            Self::Wim => PresetFormat::Wim,
            Self::Tar(stream) => PresetFormat::Tar(stream),
            Self::Stream(stream) => PresetFormat::Stream(stream),
        }
    }

    /// A few words for the list of steps and for sentences.
    pub(super) fn name(self) -> String {
        match self {
            Self::Zip => "ZIP".into(),
            Self::SevenZip => "7z".into(),
            Self::SevenZipSfx => "Self-extracting 7z".into(),
            Self::Rar => "RAR".into(),
            Self::Cab => "CAB".into(),
            Self::Wim => "WIM".into(),
            Self::Tar(None) => "TAR".into(),
            Self::Tar(Some(stream)) => format!("TAR with {}", stream.name()),
            Self::Stream(stream) => stream.name().into(),
        }
    }

    /// The row of the list of formats.
    pub(super) fn title(self) -> String {
        match self {
            Self::Stream(stream) => format!("{} file", stream.name()),
            other => other.name(),
        }
    }

    /// What it is good for, in one line.
    pub(super) const fn line(self) -> &'static str {
        match self {
            Self::Zip => "Every computer and phone opens it.",
            Self::SevenZip => "Packs tighter than ZIP. Needs ArcForge, 7-Zip or a similar program.",
            Self::SevenZipSfx => "A program for Windows that unpacks its files.",
            Self::Rar => "Can hold data that repairs a damaged copy.",
            Self::Cab => "For setup programs of Windows. Not compressed.",
            Self::Wim => "An image for Windows tools such as DISM.",
            Self::Tar(None) => "For Linux and macOS. Not compressed.",
            Self::Tar(Some(StreamFormat::Gzip)) => "Every Linux system and Mac opens it.",
            Self::Tar(Some(StreamFormat::Xz)) => "The smallest TAR. Takes longer to make.",
            Self::Tar(Some(StreamFormat::Zstd)) => {
                "Fast and small. Needs a system from 2019 or later."
            }
            Self::Tar(Some(_)) => "For programs that ask for it.",
            Self::Stream(StreamFormat::Gzip) => {
                "One compressed file. Every Linux system and Mac opens it."
            }
            Self::Stream(_) => "One compressed file, without an archive around it.",
        }
    }

    /// The suffix of the file without its dot.
    pub(super) fn extension(self) -> String {
        match self {
            Self::SevenZipSfx => "exe".into(),
            other => other.preset(RarVersion::Rar5).extension(),
        }
    }

    /// Whether the format has the setting.
    pub(super) fn takes(self, setting: PresetSetting, rar: RarVersion) -> bool {
        // The program in it does not decrypt.
        let no_password = matches!(
            setting,
            PresetSetting::Password | PresetSetting::EncryptNames
        );
        !(self == Self::SevenZipSfx && no_password) && self.preset(rar).takes(setting)
    }

    pub(super) fn has_password(self) -> bool {
        self.takes(PresetSetting::Password, RarVersion::Rar5)
    }

    pub(super) fn hides_names(self) -> bool {
        self.takes(PresetSetting::EncryptNames, RarVersion::Rar5)
    }

    /// Whether each chosen item can become a file of its own.
    pub(super) const fn writes_each(self) -> bool {
        matches!(self, Self::Zip | Self::Stream(_))
    }

    pub(super) const fn is_stream(self) -> bool {
        matches!(self, Self::Stream(_))
    }

    /// The levels it has, or `None` when it does not compress.
    pub(super) fn levels(self, rar: RarVersion) -> Option<Levels> {
        let levels = |store, first: u32, usual: u32, last: u32| {
            Some(Levels {
                store,
                first,
                usual,
                last,
            })
        };
        match self {
            Self::Zip => levels(
                true,
                (*ZIP_DEFLATE_LEVELS.start()).into(),
                6,
                (*ZIP_DEFLATE_LEVELS.end()).into(),
            ),
            Self::SevenZip | Self::SevenZipSfx => levels(
                true,
                1,
                SEVENZ_DEFAULT_LEVEL.into(),
                (*SEVENZ_LEVELS.end()).into(),
            ),
            Self::Rar => levels(
                true,
                1,
                RAR_DEFAULT_LEVEL.into(),
                (*RarWriteOptions::levels(rar).end()).into(),
            ),
            // XPRESS, then LZX.
            Self::Wim => levels(true, 1, 2, 2),
            Self::Cab | Self::Tar(None) => None,
            Self::Tar(Some(stream)) | Self::Stream(stream) => {
                let range = stream.levels()?;
                if range.start() == range.end() {
                    return None;
                }
                levels(
                    false,
                    *range.start(),
                    stream.default_level().unwrap_or(*range.start()),
                    *range.end(),
                )
            }
        }
    }

    /// The name of a level: what it means, or its number.
    pub(super) fn level_name(self, level: u32, rar: RarVersion) -> String {
        let Some(levels) = self.levels(rar) else {
            return "Not compressed".into();
        };
        if levels.store && level == 0 {
            "No compression".into()
        } else if self == Self::Rar {
            let level = u8::try_from(level).unwrap_or(RAR_SMALLEST_LEVEL);
            RarWriteOptions::level_name(level)
                .unwrap_or("Normal")
                .into()
        } else if level == levels.usual {
            "Normal".into()
        } else if level == levels.first {
            "Fastest".into()
        } else if level == levels.last {
            "Smallest".into()
        } else {
            format!("Level {level}")
        }
    }
}

/// The levels of a format. The numbers are its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Levels {
    /// It can hold the files as they are, which is level 0.
    pub store: bool,
    pub first: u32,
    /// What ArcForge uses without a choice.
    pub usual: u32,
    pub last: u32,
}

/// How hard to compress, whatever the format calls it. A level has another
/// meaning in each format, so a change of the format keeps this and not the
/// number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Effort {
    /// Keep the files as they are.
    Store,
    /// Zero is the usual level, -1000 the fastest one, 1000 the one that
    /// packs smallest.
    At(i16),
}

impl Effort {
    pub(super) const USUAL: Self = Self::At(0);
    pub(super) const SMALLEST: Self = Self::At(1000);
}

impl Levels {
    /// Every level, from fast to small.
    pub(super) fn all(self) -> Vec<u32> {
        self.store
            .then_some(0)
            .into_iter()
            .chain(self.first..=self.last)
            .collect()
    }

    pub(super) fn level(self, effort: Effort) -> u32 {
        let share = |part: i16, of: u32| (u32::from(part.unsigned_abs()) * of + 500) / 1000;
        match effort {
            Effort::Store if self.store => 0,
            Effort::Store => self.first,
            Effort::At(part) if part < 0 => self.usual - share(part, self.usual - self.first),
            Effort::At(part) => self.usual + share(part, self.last - self.usual),
        }
    }

    pub(super) fn effort(self, level: u32) -> Effort {
        let share = |part: u32, of: u32| i16::try_from((part * 1000 + of / 2) / of).unwrap_or(1000);
        if self.store && level == 0 {
            Effort::Store
        } else if level < self.usual {
            let level = level.max(self.first);
            Effort::At(-share(self.usual - level, (self.usual - self.first).max(1)))
        } else {
            let level = level.min(self.last);
            Effort::At(share(level - self.usual, (self.last - self.usual).max(1)))
        }
    }
}

/// What the user wants the archive for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Purpose {
    #[default]
    Anyone,
    Small,
    Repair,
    Linux,
    /// The user chooses the format.
    Own,
}

impl Purpose {
    pub(super) const ALL: [Self; 5] = [
        Self::Anyone,
        Self::Small,
        Self::Repair,
        Self::Linux,
        Self::Own,
    ];

    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::Anyone => "Send it to anyone",
            Self::Small => "As small as possible",
            Self::Repair => "A backup that can be repaired",
            Self::Linux => "For Linux and servers",
            Self::Own => "I choose the format myself",
        }
    }

    /// The purpose that `kind` serves, for a format that came from
    /// elsewhere: with data for a repair, and packed as small as it can.
    pub(super) fn of(kind: ArchiveKind, repairs: bool, smallest: bool) -> Self {
        match kind {
            ArchiveKind::Zip => Self::Anyone,
            ArchiveKind::SevenZip if smallest => Self::Small,
            ArchiveKind::Rar if repairs => Self::Repair,
            ArchiveKind::Tar(Some(StreamFormat::Gzip | StreamFormat::Zstd)) => Self::Linux,
            _ => Self::Own,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_comes_back_from_its_effort() {
        for kind in ArchiveKind::all() {
            for rar in RarVersion::ALL {
                let Some(levels) = kind.levels(rar) else {
                    continue;
                };
                assert!(levels.first <= levels.usual && levels.usual <= levels.last);
                for level in levels.all() {
                    assert_eq!(
                        levels.level(levels.effort(level)),
                        level,
                        "{kind:?} {rar:?} {level}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_change_of_format_keeps_what_the_level_means() {
        let of = |kind: ArchiveKind| kind.levels(RarVersion::Rar5).unwrap();
        let zip = of(ArchiveKind::Zip);
        for kind in ArchiveKind::all() {
            let Some(levels) = kind.levels(RarVersion::Rar5) else {
                continue;
            };
            assert_eq!(levels.level(zip.effort(6)), levels.usual, "{kind:?}");
            assert_eq!(levels.level(zip.effort(1)), levels.first, "{kind:?}");
            assert_eq!(levels.level(zip.effort(9)), levels.last, "{kind:?}");
            let stored = if levels.store { 0 } else { levels.first };
            assert_eq!(levels.level(zip.effort(0)), stored, "{kind:?}");
        }
    }

    #[test]
    fn a_level_has_a_name_that_says_what_it_does() {
        let name = |kind: ArchiveKind, level| kind.level_name(level, RarVersion::Rar5);
        assert_eq!(name(ArchiveKind::Zip, 0), "No compression");
        assert_eq!(name(ArchiveKind::Zip, 1), "Fastest");
        assert_eq!(name(ArchiveKind::Zip, 6), "Normal");
        assert_eq!(name(ArchiveKind::Zip, 7), "Level 7");
        assert_eq!(name(ArchiveKind::Zip, 9), "Smallest");
        assert_eq!(
            name(ArchiveKind::Rar, 4),
            "Good",
            "RAR has names of its own"
        );
        assert_eq!(name(ArchiveKind::Rar, 6), "Smallest");
        // Zero is a real level of XZ.
        let xz = ArchiveKind::Stream(StreamFormat::Xz);
        assert_eq!(name(xz, 0), "Fastest");
        assert_eq!(name(ArchiveKind::Cab, 0), "Not compressed");
    }

    #[test]
    fn only_a_self_extracting_7z_differs_from_its_preset() {
        assert!(ArchiveKind::SevenZip.has_password());
        assert!(!ArchiveKind::SevenZipSfx.has_password());
        assert!(!ArchiveKind::SevenZipSfx.hides_names());
        assert_eq!(ArchiveKind::SevenZipSfx.extension(), "exe");
        assert!(ArchiveKind::Zip.has_password() && !ArchiveKind::Zip.hides_names());
        assert!(!ArchiveKind::Tar(None).has_password());
    }

    #[test]
    fn each_kind_has_its_own_name_and_suffix_rule() {
        let kinds = ArchiveKind::all();
        for (at, kind) in kinds.iter().enumerate() {
            assert!(
                !kinds[..at]
                    .iter()
                    .any(|other| other.title() == kind.title())
            );
            assert!(kind.line().ends_with('.'), "{kind:?}");
        }
        let gzip = Some(StreamFormat::Gzip);
        assert_eq!(ArchiveKind::Tar(gzip).extension(), "tar.gz");
        assert_eq!(ArchiveKind::Stream(StreamFormat::Gzip).extension(), "gz");
    }
}
