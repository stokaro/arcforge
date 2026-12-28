//! What the user has: ArcForge as it is free, Pro or Ultimate (#1161).
//!
//! The level is known only while the program runs, since it can be bought and
//! tried in the app. Which parts of the app a level has is said by
//! [`EditionFeature::level`], [`CreateFormat::level`] and the `level` of each
//! record of a format, and is asked together with the variant that was compiled.
//! docs/decisions/levels.md has the table.
//!
//! A process has [`Level::Ultimate`] until it says otherwise. So `afc`, the
//! libraries and the apps for Windows and Linux have everything without asking.
//! Only the app for the Mac and what is in its bundle call [`start`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::archive::CreateFormat;
use crate::archive::preset::PresetFormat;
use crate::archive::stream::StreamFormat;
use crate::archive::support::{FormatRecord, format_record};
use crate::{BuildVariant, EditionFeature};

/// The levels in their order: each has everything of the ones before it.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// A little more than the tools of macOS.
    Free,
    /// Everything about ordinary archives.
    Pro,
    /// Also the special formats: disks, installers, mail, firmware and games.
    #[default]
    Ultimate,
}

impl Level {
    pub const ALL: [Self; 3] = [Self::Free, Self::Pro, Self::Ultimate];

    /// The product with this level, as the user sees it.
    pub const fn product(self) -> &'static str {
        match self {
            Self::Free => "ArcForge",
            Self::Pro => "ArcForge Pro",
            Self::Ultimate => "ArcForge Ultimate",
        }
    }

    /// Whether this level has `feature`.
    pub const fn has(self, feature: EditionFeature) -> bool {
        self.includes(feature.level())
    }

    /// Whether this level has everything of `other`.
    pub const fn includes(self, other: Self) -> bool {
        self as u8 >= other as u8
    }

    /// Whether New Archive offers this format.
    pub const fn creates(self, format: CreateFormat) -> bool {
        self.includes(format.level())
    }

    const fn from_index(index: u64) -> Self {
        match index {
            0 => Self::Free,
            1 => Self::Pro,
            _ => Self::Ultimate,
        }
    }
}

impl EditionFeature {
    /// The lowest level with this part of the app. Every feature is named here,
    /// so a new one has to say where it belongs.
    pub const fn level(self) -> Level {
        match self {
            Self::Creating | Self::Passwords | Self::EveryFormat => Level::Free,
            Self::RarSevenZipCabAndWimWriting
            | Self::Conversion
            | Self::Repair
            | Self::ProtectedArchives
            | Self::Automation
            | Self::Renaming
            | Self::EditorChanges
            | Self::UpdateFromDisk
            | Self::Editing => Level::Pro,
        }
    }
}

impl CreateFormat {
    /// The lowest level that creates this format, without a password, parts or
    /// recovery data ([`EditionFeature::ProtectedArchives`]).
    pub const fn level(self) -> Level {
        match self {
            Self::Zip => Level::Free,
            Self::Tar(options) => match options.compression {
                None => Level::Free,
                Some(stream) => tar_level(stream.format),
            },
            Self::Stream(_) | Self::Rar(_) | Self::Cab | Self::Wim(_) | Self::SevenZip(_) => {
                Level::Pro
            }
        }
    }
}

impl PresetFormat {
    /// The lowest level that creates this format, as [`CreateFormat::level`].
    pub const fn level(self) -> Level {
        match self {
            Self::Zip | Self::Tar(None) => Level::Free,
            Self::Tar(Some(stream)) => tar_level(stream),
            Self::Stream(_) | Self::Rar(_) | Self::Cab | Self::Wim | Self::SevenZip => Level::Pro,
        }
    }
}

/// The lowest level that opens `format`. `around` are the formats that hold it, the
/// outermost first: the archives and disks that it was opened from, and for another
/// view of a file, the format that the file was recognized as.
///
/// The tables and file systems in a DMG or an ISO are what such an image is for, so
/// they need no more than the image. The same file system on a raw disk, and a
/// mailbox in a DMG, have their own level.
pub fn needed<'a>(format: &str, around: impl IntoIterator<Item = &'a str>) -> Level {
    let own = format_record(format).map_or(Level::Ultimate, |record| record.level);
    if own <= Level::Pro || !is_image_component(format) {
        return own;
    }
    let in_an_image = around.into_iter().fold(false, |inside, outer| {
        matches!(outer, "dmg" | "iso9660" | "udf") || inside && is_image_component(outer)
    });
    if in_an_image { Level::Pro } else { own }
}

/// Whether the disk that has this name is an image as a user knows it. A DMG that can
/// be written to is a raw disk by its content.
pub(crate) fn is_image_name(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            ["dmg", "iso", "cdr", "toast"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Whether this is a component of a disk image.
fn is_image_component(format: &str) -> bool {
    format_record(format).is_some_and(FormatRecord::is_image_component)
}

/// The level of a TAR in this compressed stream.
pub(crate) const fn tar_level(stream: StreamFormat) -> Level {
    match stream {
        StreamFormat::Gzip | StreamFormat::Xz => Level::Free,
        _ => Level::Pro,
    }
}

impl BuildVariant {
    /// The level that the app of this variant starts with, before it knows what
    /// was bought.
    pub const fn first_level(self) -> Level {
        match self {
            Self::Full => Level::Ultimate,
            Self::Free | Self::AppStore | Self::UnpackerFree => Level::Free,
        }
    }

    /// Whether the level can change while the app runs. The build on GitHub is
    /// the free one, and ArcForge Unpacker has no purchases.
    pub const fn sells_levels(self) -> bool {
        matches!(self, Self::AppStore)
    }
}

/// The level in the low byte, and above it how often it changed.
struct Current(AtomicU64);

impl Current {
    const fn new(level: Level) -> Self {
        Self(AtomicU64::new(level as u64))
    }

    fn level(&self) -> Level {
        Level::from_index(self.0.load(Ordering::Acquire) & 0xff)
    }

    fn revision(&self) -> u64 {
        self.0.load(Ordering::Acquire) >> 8
    }

    fn set(&self, level: Level) -> bool {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state & 0xff != level as u64).then_some(((state >> 8) + 1) << 8 | level as u64)
            })
            .is_ok()
    }
}

static CURRENT: Current = Current::new(Level::Ultimate);

/// The level of this process now.
pub fn level() -> Level {
    CURRENT.level()
}

/// The desktop publishes the purchased level separately from any temporary
/// trial. Quick Look can outlive the app or run after a trial has expired.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoreAccess {
    pub(crate) owned: Level,
    pub(crate) trial_until: Option<SystemTime>,
}

impl StoreAccess {
    pub(crate) fn at(self, now: SystemTime) -> Level {
        if self.trial_until.is_some_and(|end| now < end) {
            Level::Ultimate
        } else {
            self.owned
        }
    }
}

static STORE_ACCESS: Mutex<Option<StoreAccess>> = Mutex::new(None);

#[cfg(target_os = "macos")]
pub(crate) fn store_access() -> Option<StoreAccess> {
    *STORE_ACCESS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Apply a verified StoreKit result. A purchase during a trial changes what
/// the extension should use later, even when today's level stays Ultimate.
pub fn set_store_access(owned: Level, trial_until: Option<SystemTime>) {
    if !BuildVariant::CURRENT.sells_levels() {
        return;
    }
    let access = StoreAccess { owned, trial_until };
    {
        let mut saved = STORE_ACCESS.lock().unwrap_or_else(PoisonError::into_inner);
        if saved.replace(access) == Some(access) {
            return;
        }
        if !CURRENT.set(access.at(SystemTime::now())) {
            CURRENT.0.fetch_add(1 << 8, Ordering::AcqRel);
        }
    }
    let listeners = LISTENERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for listener in listeners {
        listener();
    }
}

/// Revision of the level or its trial terms, observed by each window.
pub fn revision() -> u64 {
    CURRENT.revision()
}

type Listener = std::sync::Arc<dyn Fn() + Send + Sync>;

static LISTENERS: Mutex<Vec<Listener>> = Mutex::new(Vec::new());

/// Call `listener` after each change, on the thread that made it, for the rest of
/// the process. The app wakes its windows with it.
pub fn on_change(listener: impl Fn() + Send + Sync + 'static) {
    LISTENERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(std::sync::Arc::new(listener));
}

/// Only StoreKit can raise the store app's level. In particular, never
/// initialize the host from the preview preferences that it shares with Finder.
pub fn start() {
    CURRENT.set(BuildVariant::CURRENT.first_level());
}

/// The level of the app, for a part of its bundle that runs by itself, such as the
/// Quick Look extension: what the app wrote down when it changed last, or what the
/// variant starts with. It is read again at each call, as such a part can run for
/// longer than a level lasts.
pub fn of_the_app() -> Level {
    let variant = BuildVariant::CURRENT;
    #[cfg(target_os = "macos")]
    let saved = crate::settings::preview_policy::level();
    #[cfg(not(target_os = "macos"))]
    let saved = None;
    saved
        .filter(|_| variant.sells_levels())
        .unwrap_or(variant.first_level())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_store_app_accepts_purchase_updates() {
        assert_eq!(BuildVariant::AppStore.first_level(), Level::Free);
        assert!(BuildVariant::AppStore.sells_levels());
        for variant in [
            BuildVariant::Full,
            BuildVariant::Free,
            BuildVariant::UnpackerFree,
        ] {
            assert!(!variant.sells_levels(), "{variant:?}");
        }
    }

    #[test]
    fn a_preview_after_the_trial_uses_what_was_bought_even_with_the_app_closed() {
        use std::time::{Duration, UNIX_EPOCH};

        let end = UNIX_EPOCH + Duration::from_secs(1234);
        for owned in [Level::Free, Level::Pro] {
            let access = StoreAccess {
                owned,
                trial_until: Some(end),
            };
            // Windows rounds a single nanosecond down to zero in SystemTime.
            let before = end - Duration::from_micros(1);
            assert!(before < end);
            assert_eq!(access.at(before), Level::Ultimate);
            assert_eq!(access.at(end), owned);
            assert_eq!(access.at(end + Duration::from_secs(1)), owned);
        }
    }

    #[test]
    fn a_level_has_everything_of_the_ones_below_it() {
        for (index, level) in Level::ALL.into_iter().enumerate() {
            assert_eq!(Level::from_index(index as u64), level);
            for (other_index, other) in Level::ALL.into_iter().enumerate() {
                assert_eq!(level.includes(other), index >= other_index);
                assert_eq!(level.includes(other), level >= other);
            }
        }
    }

    /// The table of the owner (#1161).
    #[test]
    fn free_creates_and_reads_and_pro_changes_and_automates() {
        let free: Vec<_> = EditionFeature::ALL
            .into_iter()
            .filter(|feature| Level::Free.has(*feature))
            .collect();
        assert_eq!(
            free,
            [
                EditionFeature::Creating,
                EditionFeature::EveryFormat,
                EditionFeature::Passwords
            ]
        );
        for feature in EditionFeature::ALL {
            assert!(Level::Pro.has(feature), "{feature:?}");
            assert!(Level::Ultimate.has(feature), "{feature:?}");
        }
    }

    #[test]
    fn free_creates_zip_and_tar_raw_or_in_gzip_or_xz() {
        use crate::archive::tar::TarWriteOptions;
        assert!(Level::Free.creates(CreateFormat::Zip));
        for stream in [None].into_iter().chain(StreamFormat::ALL.map(Some)) {
            let compression = match stream {
                None => None,
                Some(format) => match CreateFormat::stream(format) {
                    Some(CreateFormat::Stream(options)) => Some(options),
                    // ArcForge does not write this one.
                    _ => continue,
                },
            };
            let format = CreateFormat::Tar(TarWriteOptions {
                compression,
                ..TarWriteOptions::default()
            });
            let free = matches!(stream, None | Some(StreamFormat::Gzip | StreamFormat::Xz));
            assert_eq!(Level::Free.creates(format), free, "{stream:?}");
            assert!(Level::Pro.creates(format));
            // The stream alone is a tool of its own.
            if let Some(options) = compression {
                assert!(!Level::Free.creates(CreateFormat::Stream(options)));
            }
        }
    }

    /// Each format of the table in the issue, and those that the owner added to it.
    #[test]
    fn each_format_opens_with_the_level_of_the_table() {
        let at = |level: Level| -> Vec<&str> {
            crate::archive::support::RECORDS
                .iter()
                .filter(|record| record.provider.is_some() && record.level == level)
                .map(|record| record.id)
                .collect()
        };
        let has = |level: Level, formats: &str| {
            for format in formats.split(' ') {
                assert!(at(level).contains(&format), "{format}: {level:?}");
            }
        };
        assert_eq!(
            at(Level::Free),
            [
                "zip",
                "zip64",
                "zip-recovered",
                "tar-ustar",
                "tar-pax",
                "tar-gnu"
            ]
        );
        has(
            Level::Pro,
            "7z rar gzip xz zstd brotli lz4 cab wim iso9660 udf dmg el-torito",
        );
        has(
            Level::Pro,
            "deb rpm pkg cpio ar xar aar lha arj ace arc stuffit binhex macbinary",
        );
        has(Level::Pro, "applesingle appledouble chm");
        has(
            Level::Ultimate,
            "vdi vhd vhdx vmdk qcow2 raw-disk mbr gpt apm ntfs ext4 xfs btrfs btrfs-subvolumes lvm apfs hfsplus",
        );
        has(
            Level::Ultimate,
            "exfat fat squashfs cramfs cue nrg mds isz msi inno nsis wise install4j",
        );
        has(
            Level::Ultimate,
            "createinstall installshield-cab pst ost mbox tbb eml mht tnef uefi ihex",
        );
        has(
            Level::Ultimate,
            "pe object-files vpk quake-pak unity godot-pck mpq renpy rpg-maker asar",
        );
        has(Level::Ultimate, "pdf ole-cfb");
    }

    #[test]
    fn the_file_system_in_a_dmg_or_an_iso_needs_no_more_than_the_image() {
        for (format, around, level) in [
            ("hfsplus", &["dmg"][..], Level::Pro),
            ("apfs", &["dmg", "gpt"], Level::Pro),
            ("apfs-snapshots", &["zip", "dmg", "gpt"], Level::Pro),
            ("hfs", &["iso9660"], Level::Pro),
            ("raw-disk", &["udf"], Level::Pro),
            ("vdi", &["iso9660"], Level::Ultimate),
            ("vhdx", &["dmg", "hfsplus"], Level::Ultimate),
            ("ext4", &["dmg", "qcow2", "gpt"], Level::Ultimate),
            ("apfs", &["gpt"], Level::Ultimate),
            ("ntfs", &[], Level::Ultimate),
            ("ext4", &["dmg", "zip"], Level::Ultimate),
            ("ext4", &["qcow2", "gpt"], Level::Ultimate),
            ("pst", &["dmg", "hfsplus"], Level::Ultimate),
            ("zip", &["qcow2", "ext4"], Level::Free),
            ("dmg", &["zip"], Level::Pro),
        ] {
            assert_eq!(
                needed(format, around.iter().copied()),
                level,
                "{format} {around:?}"
            );
        }
        assert!(is_image_name("Tools.DMG") && is_image_name("disc.iso"));
        assert!(!is_image_name("disk.img") && !is_image_name("dmg"));
    }

    #[test]
    fn a_format_of_a_preset_has_the_level_of_the_archive_it_makes() {
        use crate::archive::preset::{CreatePreset, CreateRequest, resolve_create};
        for format in PresetFormat::writable() {
            let request = CreateRequest {
                explicit: CreatePreset {
                    format: Some(format),
                    ..CreatePreset::default()
                },
                ..CreateRequest::default()
            };
            let made = resolve_create(&request, &crate::settings::Settings::default());
            assert_eq!(format.level(), made.options.format.level(), "{format:?}");
        }
    }

    #[test]
    fn a_change_is_counted_once_and_the_same_level_is_no_change() {
        let current = Current::new(Level::Free);
        assert_eq!((current.level(), current.revision()), (Level::Free, 0));
        assert!(!current.set(Level::Free));
        assert!(current.set(Level::Ultimate));
        assert!(!current.set(Level::Ultimate));
        assert_eq!((current.level(), current.revision()), (Level::Ultimate, 1));
        assert!(current.set(Level::Pro));
        assert_eq!((current.level(), current.revision()), (Level::Pro, 2));
    }

    /// `afc` and the libraries never call [`start`].
    #[test]
    fn a_process_that_says_nothing_has_everything() {
        assert_eq!(level(), Level::Ultimate);
        assert_eq!(Level::default(), Level::Ultimate);
    }
}
