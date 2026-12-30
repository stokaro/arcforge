//! What the user chose for a new archive, page by page.
//!
//! A choice stays here when the format has no use for it, so it counts again
//! when the user comes back to a format that has. [`Draft::unused`] names
//! such choices, and [`Draft::options`] leaves them out.

use std::path::PathBuf;

use arcforge_core::archive::post_action::PostActionPlan;
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, DestinationPolicy, NamePattern, PasswordPolicy, PresetSetting,
};
use arcforge_core::archive::rar::{RarRecoveryVolumes, RarVersion, RarWriteOptions};
use arcforge_core::archive::sevenz::SevenZipWriteOptions;
use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::wim::{WimCompression, WimWriteOptions};
use arcforge_core::archive::{
    CreateCompression, CreateFormat, CreateOptions, FilterRules, VolumeKind, VolumeOptions,
    ZipSizeMode,
};
use arcforge_core::{Edition, EditionFeature};

use super::kinds::{ArchiveKind, Effort, Purpose};
use super::parts;

/// The recovery data of a backup, in percent. RAR's default is 3%; a backup
/// is kept longer than other archives.
const BACKUP_RECOVERY: u8 = 5;

/// The settings that a person chose in this window. A purpose leaves them, and
/// one that the format has no use for is named.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Chosen {
    pub effort: bool,
    pub solid: bool,
    pub recovery: bool,
    pub size_mode: bool,
    pub rar: bool,
    pub dictionary: bool,
    pub threads: bool,
    pub solid_block: bool,
    pub x64: bool,
    pub tar: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Draft {
    pub purpose: Purpose,
    pub kind: ArchiveKind,
    /// `None` leaves these three to the purpose.
    pub effort: Option<Effort>,
    pub solid: Option<bool>,
    pub recovery: Option<Option<u8>>,
    pub chosen: Chosen,
    pub size_mode: ZipSizeMode,
    pub rar: RarVersion,
    pub dictionary: Option<u64>,
    pub threads: Option<u8>,
    pub solid_block: Option<u64>,
    /// The program of a self-extracting 7z runs on x64 although this
    /// computer has another processor.
    pub x64: bool,
    pub tar: TarVariant,
    /// The size of a part, in bytes.
    pub parts: Option<u64>,
    /// How the archive is cut, where its format has several ways.
    pub cut: Option<VolumeKind>,
    pub spare: Option<RarRecoveryVolumes>,
    /// One archive for each chosen item.
    pub each: bool,
    pub name_pattern: Option<NamePattern>,
    pub filter: Option<FilterRules>,
    pub gitignore: bool,
    pub password: PasswordPolicy,
    pub hide_names: bool,
    pub after: PostActionPlan,
    /// The name as the user typed it, with its suffix.
    pub name: Option<String>,
    pub folder: Option<PathBuf>,
}

impl Draft {
    /// The choices of a preset, or of the last new archive.
    pub fn of_preset(values: &CreatePreset, options: &CreateOptions) -> Self {
        let mut draft = Self {
            size_mode: options.size_mode,
            each: values.outputs == Some(CreateOutputs::Each),
            name_pattern: values.name_pattern.clone(),
            filter: values.filter.clone(),
            gitignore: values.gitignore == Some(true),
            password: values.password.clone().unwrap_or_default(),
            hide_names: values.encrypt_names == Some(true),
            after: values.after.clone().unwrap_or_default(),
            folder: match &values.destination {
                Some(DestinationPolicy::Folder(folder)) => Some(folder.clone()),
                _ => None,
            },
            ..Self::default()
        };
        draft.take_format(options);
        draft.chosen.solid = values.solid.is_some();
        draft.chosen.recovery = values.recovery_record.is_some();
        if let Some(volumes) = options.volumes() {
            draft.parts = Some(volumes.size);
            draft.cut = Some(volumes.kind);
        }
        draft
    }

    /// Take the format and its settings from `options`.
    fn take_format(&mut self, options: &CreateOptions) {
        self.kind = ArchiveKind::of(&options.format);
        let level = match options.format {
            CreateFormat::Zip => match options.compression {
                CreateCompression::Stored => Some(0),
                // Only Deflate is selectable here besides Stored.
                CreateCompression::Deflate { level }
                | CreateCompression::Bzip2 { level }
                | CreateCompression::Lzma { level }
                | CreateCompression::Zstd { level } => Some(level.into()),
            },
            CreateFormat::SevenZip(sevenz) => {
                self.solid = Some(sevenz.solid);
                self.dictionary = sevenz.dictionary_size;
                self.threads = sevenz.threads;
                self.solid_block = sevenz.solid_block_size;
                self.x64 = sevenz.sfx_x64;
                Some(sevenz.level.into())
            }
            CreateFormat::Rar(rar) => {
                self.rar = rar.version;
                self.solid = Some(rar.solid);
                self.recovery = Some(rar.recovery_record);
                self.spare = rar.recovery_volumes;
                Some(rar.level.into())
            }
            CreateFormat::Tar(tar) => {
                self.tar = tar.variant;
                tar.compression.map(|stream| stream.level)
            }
            CreateFormat::Stream(stream) => Some(stream.level),
            CreateFormat::Wim(wim) => Some(match wim.compression {
                WimCompression::Stored => 0,
                WimCompression::Xpress => 1,
                WimCompression::Lzx => 2,
            }),
            CreateFormat::Cab => None,
        };
        self.effort = self
            .kind
            .levels(self.rar)
            .zip(level)
            .map(|(levels, level)| levels.effort(level));
        self.purpose = self.served();
    }

    /// The purpose whose format this is, and that stands for it.
    fn named(&self) -> Purpose {
        Purpose::of(
            self.kind,
            matches!(self.recovery, Some(Some(_))),
            self.effort == Some(Effort::SMALLEST),
        )
    }

    /// The purpose that sets just these values. Any other value is the
    /// user's own choice of a format.
    fn served(&self) -> Purpose {
        let purpose = self.named();
        let of_purpose = Self {
            purpose,
            kind: self.kind,
            recovery: self.recovery,
            ..Self::default()
        };
        let here = Self {
            parts: None,
            spare: None,
            ..self.clone()
        };
        if here.options() == of_purpose.options() {
            purpose
        } else {
            Purpose::Own
        }
    }

    pub fn effort(&self) -> Effort {
        self.effort.unwrap_or(match self.purpose {
            Purpose::Small => Effort::SMALLEST,
            _ => Effort::USUAL,
        })
    }

    /// The level in the format's own numbers, if it has any.
    pub fn level(&self) -> Option<u32> {
        Some(self.kind.levels(self.rar)?.level(self.effort()))
    }

    pub fn level_name(&self) -> String {
        self.kind
            .level_name(self.level().unwrap_or_default(), self.rar)
    }

    pub fn takes(&self, setting: PresetSetting) -> bool {
        self.kind.takes(setting, self.rar)
    }

    pub fn solid(&self) -> bool {
        self.solid.unwrap_or(self.purpose == Purpose::Small) && self.takes(PresetSetting::Solid)
    }

    /// The recovery data the archive gets, in percent.
    pub fn recovery(&self) -> Option<u8> {
        self.recovery
            .unwrap_or((self.purpose == Purpose::Repair).then_some(BACKUP_RECOVERY))
            .filter(|_| parts::recovery(self).is_ok())
    }

    pub fn part_size(&self) -> Option<u64> {
        self.parts.filter(|_| parts::split(self).is_ok())
    }

    /// How it is cut into parts: as the user chose, or as the format does it
    /// first.
    pub fn cut(&self) -> Option<VolumeKind> {
        let ways = parts::ways(self);
        self.cut
            .filter(|cut| ways.contains(cut))
            .or(ways.first().copied())
    }

    fn volumes(&self) -> Option<VolumeOptions> {
        Some(VolumeOptions {
            size: self.part_size()?,
            kind: self.cut()?,
        })
    }

    /// Why the parts cannot have this size.
    pub fn size_problem(&self) -> Option<String> {
        self.format().volume_problem(self.volumes()?)
    }

    pub fn spare(&self) -> Option<RarRecoveryVolumes> {
        self.spare.filter(|_| parts::spare(self).is_ok())
    }

    pub fn each(&self) -> bool {
        self.each && self.kind.writes_each()
    }

    /// The archive is to have a password.
    pub fn protected(&self) -> bool {
        self.password != PasswordPolicy::None
    }

    pub fn format(&self) -> CreateFormat {
        let level = self.level().unwrap_or_default();
        let small = u8::try_from(level).unwrap_or(u8::MAX);
        match self.kind {
            ArchiveKind::Zip => CreateFormat::Zip,
            ArchiveKind::Cab => CreateFormat::Cab,
            ArchiveKind::Wim => CreateFormat::Wim(WimWriteOptions {
                compression: match level {
                    0 => WimCompression::Stored,
                    1 => WimCompression::Xpress,
                    _ => WimCompression::Lzx,
                },
            }),
            ArchiveKind::SevenZip | ArchiveKind::SevenZipSfx => {
                let self_extracting = self.kind == ArchiveKind::SevenZipSfx;
                // Stored files have no dictionary and no compression threads.
                let compresses = level != 0;
                CreateFormat::SevenZip(SevenZipWriteOptions {
                    solid: self.solid(),
                    dictionary_size: self.dictionary.filter(|_| compresses),
                    threads: self.threads.filter(|_| compresses),
                    solid_block_size: self.solid_block.filter(|_| self.solid()),
                    self_extracting,
                    sfx_x64: self_extracting && self.x64,
                    ..SevenZipWriteOptions::level(small)
                })
            }
            ArchiveKind::Rar => CreateFormat::Rar(RarWriteOptions {
                version: self.rar,
                level: small,
                solid: self.solid() && level != 0,
                volume_size: self.part_size(),
                recovery_record: self.recovery(),
                recovery_volumes: self.spare(),
            }),
            ArchiveKind::Tar(stream) => CreateFormat::Tar(TarWriteOptions {
                variant: self.tar,
                compression: stream.map(|format| self.stream(format)),
            }),
            ArchiveKind::Stream(format) => CreateFormat::Stream(self.stream(format)),
        }
    }

    fn stream(&self, format: StreamFormat) -> StreamWriteOptions {
        let level = self.level().or(format.default_level());
        StreamWriteOptions {
            format,
            level: level.unwrap_or_default(),
        }
    }

    /// What the core writes. Files with a problem are left out of it only
    /// when the user pressed Create next to the sentence that says so.
    pub fn options(&self) -> CreateOptions {
        let deflate = CreateOptions::default().compression;
        let mut options = CreateOptions {
            format: self.format(),
            compression: match (self.kind, self.level()) {
                (ArchiveKind::Zip, Some(0)) => CreateCompression::Stored,
                (ArchiveKind::Zip, Some(level)) => CreateCompression::Deflate {
                    level: u8::try_from(level).unwrap_or(u8::MAX),
                },
                _ => deflate,
            },
            size_mode: self.size_mode,
            ..CreateOptions::default()
        };
        options.set_volumes(self.volumes());
        options
    }

    /// What the user chose and the format does not have, in the words of
    /// the pages. A password is not here: without one the files would be
    /// open for everyone, so the archive waits for a decision.
    pub fn unused(&self) -> Vec<&'static str> {
        let mut unused = Vec::new();
        if self.parts.is_some() && self.part_size().is_none() {
            unused.push("parts");
        }
        let recovery = self.chosen.recovery && matches!(self.recovery, Some(Some(_)));
        if recovery && self.recovery().is_none() {
            unused.push("recovery data");
        }
        if self.spare.is_some() && self.spare().is_none() && self.parts.is_some() {
            unused.push("spare parts");
        }
        if self.chosen.solid && self.solid == Some(true) && !self.solid() {
            unused.push("solid compression");
        }
        if self.each && !self.each() {
            unused.push("one archive for each item");
        }
        unused
    }

    /// Choose what the archive is for. A purpose sets the format and every
    /// value that nobody chose in this window. What the last archive had counts
    /// only for the format that the user chooses. What a purpose is named for
    /// comes from it in any case: the smallest archive has no other level and
    /// no limits, and a backup has recovery data.
    pub fn choose_purpose(&mut self, purpose: Purpose, edition: Edition) {
        if purpose == Purpose::Own {
            self.keep_settings();
        } else if let Some(kind) = purpose.kind(edition) {
            let mut chosen = self.chosen;
            if purpose == Purpose::Small {
                chosen.effort = false;
                chosen.solid = false;
                chosen.dictionary = false;
                chosen.threads = false;
                chosen.solid_block = false;
            }
            if purpose == Purpose::Repair {
                chosen.rar = false;
                chosen.recovery &= matches!(self.recovery, Some(Some(_)));
            }
            let usual = Self::default();
            *self = Self {
                kind,
                effort: self.effort.filter(|_| chosen.effort),
                solid: self.solid.filter(|_| chosen.solid),
                recovery: self.recovery.filter(|_| chosen.recovery),
                dictionary: self.dictionary.filter(|_| chosen.dictionary),
                threads: self.threads.filter(|_| chosen.threads),
                solid_block: self.solid_block.filter(|_| chosen.solid_block),
                x64: self.x64 && chosen.x64,
                size_mode: if chosen.size_mode {
                    self.size_mode
                } else {
                    usual.size_mode
                },
                rar: if chosen.rar { self.rar } else { usual.rar },
                tar: if chosen.tar { self.tar } else { usual.tar },
                chosen,
                ..std::mem::take(self)
            };
        }
        self.purpose = purpose;
    }

    /// Choose the format itself. The settings stay as they are.
    pub fn choose_kind(&mut self, kind: ArchiveKind) {
        let purpose = self.purpose;
        self.keep_settings();
        self.kind = kind;
        self.purpose = match purpose {
            Purpose::Own => Purpose::Own,
            // Zstandard or gzip is one choice of the same purpose.
            purpose if self.named() == purpose => purpose,
            _ => self.served(),
        };
    }

    /// Make the settings that came from the purpose the ones of the archive,
    /// so that they outlive it.
    fn keep_settings(&mut self) {
        self.effort = Some(self.effort());
        if self.takes(PresetSetting::Solid) {
            self.solid = Some(self.solid());
        }
        if let Some(share) = self.recovery() {
            self.recovery = Some(Some(share));
        }
    }

    /// The choices as a preset. It says to ask for the password and never
    /// holds it.
    pub fn preset(&self) -> CreatePreset {
        CreatePreset {
            outputs: self.each().then_some(CreateOutputs::Each),
            name_pattern: self.name_pattern.clone(),
            destination: self.folder.clone().map(DestinationPolicy::Folder),
            filter: self.filter.clone(),
            gitignore: self.gitignore.then_some(true),
            // One that the store has belongs to another preset.
            password: self.protected().then_some(PasswordPolicy::Ask),
            encrypt_names: (self.protected() && self.hide_names).then_some(true),
            after: (!self.after.is_empty()).then(|| self.after.clone()),
            ..CreatePreset::of(&self.options())
        }
    }

    /// What the next new archive starts with: the format, how it compresses
    /// and the folder. The rest belongs to one archive.
    pub fn to_remember(&self) -> CreatePreset {
        CreatePreset {
            volume_size: None,
            volume_kind: None,
            recovery_record: None,
            recovery_volumes: None,
            destination: self.folder.clone().map(DestinationPolicy::Folder),
            ..CreatePreset::of(&self.options())
        }
    }
}

impl Purpose {
    /// The purposes that `edition` has a format for.
    pub(super) fn offered(edition: Edition) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |purpose| *purpose == Self::Own || purpose.kind(edition).is_some())
    }

    /// The format for this purpose in `edition`. `None` where the edition
    /// cannot write one that serves it, and for the user's own choice.
    pub(super) fn kind(self, edition: Edition) -> Option<ArchiveKind> {
        let rich = edition.has(EditionFeature::RarSevenZipCabAndWimWriting);
        match self {
            Self::Anyone => Some(ArchiveKind::Zip),
            Self::Small if rich => Some(ArchiveKind::SevenZip),
            Self::Small => Some(ArchiveKind::Tar(Some(StreamFormat::Xz))),
            Self::Repair => {
                (rich && edition.has(EditionFeature::ProtectedArchives)).then_some(ArchiveKind::Rar)
            }
            Self::Linux if rich => Some(ArchiveKind::Tar(Some(StreamFormat::Zstd))),
            Self::Linux => Some(ArchiveKind::Tar(Some(StreamFormat::Gzip))),
            Self::Own => None,
        }
    }

    /// The line under the choice.
    pub(super) fn line(self, edition: Edition) -> &'static str {
        match (self, self.kind(edition)) {
            (Self::Anyone, _) => "ZIP. Every computer and phone opens it.",
            (Self::Small, Some(ArchiveKind::SevenZip)) => {
                "7z. Packs tighter than ZIP. Opening it needs ArcForge, 7-Zip or a similar program."
            }
            (Self::Small, _) => "TAR with XZ. Packs tighter than ZIP.",
            (Self::Repair, _) => "RAR with recovery data. A damaged copy can be repaired.",
            (Self::Linux, Some(ArchiveKind::Tar(Some(StreamFormat::Gzip)))) => {
                "TAR with gzip. Keeps permissions and links."
            }
            (Self::Linux, _) => "TAR with Zstandard. Keeps permissions and links.",
            (Self::Own, _) => "Shows every format that ArcForge writes.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::BuildVariant;
    use arcforge_core::archive::preset::PresetLevel;

    const FULL: Edition = Edition::at(arcforge_core::Level::Ultimate);

    fn draft(purpose: Purpose) -> Draft {
        let mut draft = Draft::default();
        draft.choose_purpose(purpose, FULL);
        draft
    }

    #[test]
    fn without_a_choice_it_is_the_zip_that_arcforge_always_wrote() {
        assert_eq!(Draft::default().options(), CreateOptions::default());
        assert!(Draft::default().unused().is_empty());
    }

    #[test]
    fn a_purpose_chooses_the_format_and_what_belongs_to_it() {
        assert_eq!(draft(Purpose::Anyone).format(), CreateFormat::Zip);
        assert_eq!(
            draft(Purpose::Small).format(),
            CreateFormat::SevenZip(SevenZipWriteOptions {
                solid: true,
                ..SevenZipWriteOptions::level(9)
            })
        );
        assert_eq!(
            draft(Purpose::Repair).format(),
            CreateFormat::Rar(RarWriteOptions {
                recovery_record: Some(BACKUP_RECOVERY),
                ..RarWriteOptions::default()
            })
        );
        let CreateFormat::Tar(tar) = draft(Purpose::Linux).format() else {
            panic!("a TAR");
        };
        assert_eq!(tar.compression.unwrap().format, StreamFormat::Zstd);
    }

    /// Values that nobody chose here come from the purpose, whatever they
    /// were. The answers of the other pages stay.
    #[test]
    fn a_purpose_sets_what_nobody_chose_and_no_answer_of_another_page() {
        for purpose in &Purpose::ALL[..4] {
            let mut tuned = Draft {
                effort: Some(Effort::At(-1000)),
                solid: Some(true),
                recovery: Some(Some(10)),
                size_mode: ZipSizeMode::Classic,
                rar: RarVersion::Rar4,
                dictionary: Some(4096),
                threads: Some(2),
                solid_block: Some(1 << 20),
                tar: TarVariant::Ustar,
                parts: Some(100_000_000),
                password: PasswordPolicy::Ask,
                each: true,
                ..Draft::default()
            };
            tuned.choose_purpose(*purpose, FULL);
            let mut fresh = draft(*purpose);
            fresh.parts = Some(100_000_000);
            fresh.password = PasswordPolicy::Ask;
            fresh.each = true;
            assert_eq!(tuned, fresh, "{purpose:?}");
        }
        let mut own = draft(Purpose::Small);
        own.effort = Some(Effort::At(-1000));
        let before = own.format();
        own.choose_purpose(Purpose::Own, FULL);
        assert_eq!(own.format(), before, "the own choice goes on with it");
    }

    /// What a person chose here comes back with the purpose it belongs to.
    #[test]
    fn a_purpose_leaves_what_a_person_chose_in_this_window() {
        let mut draft = draft(Purpose::Repair);
        draft.recovery = Some(Some(10));
        draft.effort = Some(Effort::At(-1000));
        draft.chosen.recovery = true;
        draft.chosen.effort = true;
        draft.choose_purpose(Purpose::Anyone, FULL);
        assert_eq!(draft.recovery(), None);
        assert_eq!(draft.unused(), ["recovery data"]);
        assert_eq!(draft.level(), Some(1), "fast, as it was chosen");
        draft.choose_purpose(Purpose::Repair, FULL);
        assert_eq!(draft.recovery(), Some(10));

        // What a purpose is named for is not taken away from it.
        draft.choose_purpose(Purpose::Small, FULL);
        assert_eq!(draft.level_name(), "Smallest");
        draft.recovery = Some(None);
        draft.choose_purpose(Purpose::Repair, FULL);
        assert_eq!(draft.recovery(), Some(BACKUP_RECOVERY));
    }

    #[test]
    fn a_purpose_does_what_it_says_whatever_the_last_archive_was() {
        for edition in [BuildVariant::Full, BuildVariant::Free].map(Edition::from) {
            let mut draft = Draft {
                effort: Some(Effort::At(-1000)),
                ..Draft::default()
            };
            draft.choose_purpose(Purpose::Small, edition);
            let levels = draft.kind.levels(draft.rar).unwrap();
            assert_eq!(draft.level(), Some(levels.last));
            draft.choose_purpose(Purpose::Anyone, edition);
            assert_eq!(draft.level_name(), "Normal");
        }

        let plain = CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions::default()),
            ..CreateOptions::default()
        };
        let mut draft = Draft::of_preset(&CreatePreset::of(&plain), &plain);
        assert_eq!((draft.purpose, draft.recovery()), (Purpose::Own, None));
        draft.choose_purpose(Purpose::Repair, FULL);
        assert_eq!(draft.recovery(), Some(BACKUP_RECOVERY));
    }

    /// A preset or the last archive is a purpose only when it has just the
    /// values of that purpose.
    #[test]
    fn other_values_than_those_of_a_purpose_are_an_own_choice() {
        let of = |options: &CreateOptions| Draft::of_preset(&CreatePreset::of(options), options);
        for purpose in Purpose::ALL.into_iter().filter(|it| *it != Purpose::Own) {
            assert_eq!(of(&draft(purpose).options()).purpose, purpose);
        }
        let fast = Draft {
            effort: Some(Effort::At(-1000)),
            ..Draft::default()
        };
        assert_eq!(of(&fast.options()).purpose, Purpose::Own);
        let old = Draft {
            size_mode: ZipSizeMode::Classic,
            ..Draft::default()
        };
        assert_eq!(of(&old.options()).purpose, Purpose::Own);
    }

    #[test]
    fn another_format_alone_changes_no_setting() {
        let mut normal = draft(Purpose::Anyone);
        normal.choose_kind(ArchiveKind::SevenZip);
        assert_eq!(normal.level_name(), "Normal");
        assert_eq!(normal.purpose, Purpose::Own, "it is not the smallest");

        let mut draft = draft(Purpose::Small);
        assert!(draft.solid());
        draft.choose_kind(ArchiveKind::Rar);
        assert_eq!(
            (draft.level_name().as_str(), draft.solid()),
            ("Smallest", true)
        );
        draft.choose_kind(ArchiveKind::Zip);
        assert_eq!(draft.level_name(), "Smallest");
        draft.choose_kind(ArchiveKind::SevenZip);
        assert_eq!((draft.purpose, draft.solid()), (Purpose::Own, true));
    }

    #[test]
    fn the_own_choice_starts_with_the_format_on_screen() {
        for purpose in Purpose::ALL {
            let mut draft = draft(purpose);
            let before = draft.format();
            draft.choose_purpose(Purpose::Own, FULL);
            assert_eq!(draft.format(), before, "{purpose:?}");
            assert_eq!(draft.purpose, Purpose::Own);
        }
    }

    #[test]
    fn choices_without_a_use_are_named_and_come_back() {
        let mut draft = draft(Purpose::Repair);
        draft.parts = Some(100_000_000);
        draft.spare = Some(RarRecoveryVolumes::Percent(10));
        draft.recovery = Some(Some(10));
        draft.chosen.recovery = true;
        let rar = draft.format();
        assert!(draft.unused().is_empty());

        draft.choose_kind(ArchiveKind::Zip);
        assert_eq!(draft.part_size(), Some(100_000_000), "a ZIP has parts too");
        assert_eq!(draft.cut(), Some(VolumeKind::Native));
        assert_eq!(draft.unused(), ["recovery data", "spare parts"]);
        assert_eq!(draft.purpose, Purpose::Anyone);

        draft.choose_kind(ArchiveKind::SevenZipSfx);
        assert_eq!(draft.options().volumes(), None);
        assert_eq!(draft.unused(), ["parts", "recovery data", "spare parts"]);

        draft.choose_kind(ArchiveKind::Rar);
        assert_eq!(draft.format(), rar, "nothing was lost");
        // A format that serves none of the purposes is the user's own
        // choice, and so is what follows it.
        assert_eq!(draft.purpose, Purpose::Own);
    }

    #[test]
    fn a_zip_can_be_cut_in_two_ways_and_the_choice_waits_for_it() {
        let mut draft = draft(Purpose::Anyone);
        draft.parts = Some(5_000_000_000);
        assert!(
            draft.size_problem().is_some(),
            "a split ZIP has no such parts"
        );
        draft.cut = Some(VolumeKind::Numbered);
        assert_eq!(draft.size_problem(), None);
        assert_eq!(
            draft.options().volumes(),
            Some(VolumeOptions {
                size: 5_000_000_000,
                kind: VolumeKind::Numbered,
            })
        );
        draft.choose_kind(ArchiveKind::Rar);
        assert_eq!(draft.cut(), Some(VolumeKind::Native));
        draft.choose_kind(ArchiveKind::Zip);
        assert_eq!(draft.cut(), Some(VolumeKind::Numbered));
    }

    #[test]
    fn a_rar_4_has_no_spare_parts_and_as_a_set_no_recovery_data() {
        let mut draft = draft(Purpose::Repair);
        draft.recovery = Some(Some(3));
        draft.chosen.recovery = true;
        draft.rar = RarVersion::Rar4;
        assert_eq!(draft.recovery(), Some(3), "one file can have it");
        draft.parts = Some(100_000_000);
        draft.spare = Some(RarRecoveryVolumes::Percent(10));
        assert_eq!((draft.recovery(), draft.spare()), (None, None));
        assert_eq!(draft.unused(), ["recovery data", "spare parts"]);
    }

    #[test]
    fn stored_files_have_no_dictionary_threads_or_solid_stream() {
        let mut draft = draft(Purpose::Small);
        draft.dictionary = Some(1 << 20);
        draft.threads = Some(4);
        draft.effort = Some(Effort::Store);
        let CreateFormat::SevenZip(sevenz) = draft.format() else {
            panic!("a 7z");
        };
        assert_eq!(
            (sevenz.level, sevenz.dictionary_size, sevenz.threads),
            (0, None, None)
        );
        assert!(sevenz.tuning_problems().next().is_none());
        draft.choose_kind(ArchiveKind::Rar);
        let CreateFormat::Rar(rar) = draft.format() else {
            panic!("a RAR");
        };
        assert!(!rar.solid);
        // Without solid blocks their size means nothing.
        draft.choose_kind(ArchiveKind::SevenZip);
        draft.solid = Some(false);
        draft.solid_block = Some(1 << 20);
        let CreateFormat::SevenZip(sevenz) = draft.format() else {
            panic!("a 7z");
        };
        assert_eq!(sevenz.solid_block_size, None);
    }

    #[test]
    fn the_free_level_offers_only_the_purposes_that_it_serves() {
        let free = Edition::from(BuildVariant::Free);
        let offered: Vec<_> = Purpose::offered(free)
            .map(|purpose| (purpose, purpose.kind(free)))
            .collect();
        assert_eq!(
            offered,
            [
                (Purpose::Anyone, Some(ArchiveKind::Zip)),
                (
                    Purpose::Small,
                    Some(ArchiveKind::Tar(Some(StreamFormat::Xz)))
                ),
                (
                    Purpose::Linux,
                    Some(ArchiveKind::Tar(Some(StreamFormat::Gzip)))
                ),
                (Purpose::Own, None),
            ]
        );
        assert_eq!(Purpose::offered(FULL).count(), Purpose::ALL.len());
        for purpose in Purpose::ALL {
            let line = purpose.line(free);
            assert!(!line.contains("Pro") && !line.contains("Free"), "{line}");
        }
    }

    #[test]
    fn a_preset_keeps_every_choice_but_the_password_itself() {
        let mut draft = draft(Purpose::Repair);
        draft.parts = Some(100_000_000);
        draft.effort = Some(Effort::At(1000));
        draft.password = PasswordPolicy::Ask;
        draft.hide_names = true;
        draft.gitignore = true;
        draft.after.reveal = true;
        draft.folder = Some("/archives".into());
        let preset = draft.preset();
        assert_eq!(preset.level, Some(PresetLevel::Smallest));
        assert_eq!(preset.password, Some(PasswordPolicy::Ask));
        let again = Draft::of_preset(&preset, &draft.options());
        assert_eq!(again.format(), draft.format());
        assert_eq!(again.preset(), preset);
    }

    #[test]
    fn the_next_archive_starts_without_what_belonged_to_the_last_one() {
        let mut draft = draft(Purpose::Repair);
        draft.parts = Some(100_000_000);
        draft.effort = Some(Effort::At(1000));
        draft.password = PasswordPolicy::Ask;
        draft.each = true;
        draft.after.notify = true;
        draft.folder = Some("/archives".into());
        let kept = draft.to_remember();
        let options = CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions {
                level: 6,
                ..RarWriteOptions::default()
            }),
            ..CreateOptions::default()
        };
        let next = Draft::of_preset(&kept, &options);
        assert_eq!(next.level_name(), "Smallest");
        assert_eq!(next.folder.as_deref(), Some("/archives".as_ref()));
        assert_eq!((next.parts, next.recovery()), (None, None));
        assert!(!next.protected() && !next.each && next.after.is_empty());
    }
}
