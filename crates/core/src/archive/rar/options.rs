//! The choices of a new RAR archive, and what they do. They name no type of
//! rars, so a build without RAR has them too.

use std::ops::RangeInclusive;

use serde::Serialize;

use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

/// The RAR format a new archive is written in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RarVersion {
    /// RAR 5, read by RAR and WinRAR 5 and later, 7-Zip and current
    /// libarchive.
    #[default]
    Rar5,
    /// The RAR 2.9 to 4 format, for readers that predate RAR 5.
    Rar4,
}

impl RarVersion {
    pub const ALL: [Self; 2] = [Self::Rar5, Self::Rar4];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Rar5 => "RAR 5",
            Self::Rar4 => "RAR 4",
        }
    }

    /// The codec its compressed entries report.
    pub const fn codec(self) -> &'static str {
        match self {
            Self::Rar5 => "rar5",
            Self::Rar4 => "rar29",
        }
    }
}

/// RAR's levels, as `rar -m0` to `-m5` number them.
pub const RAR_LEVELS: RangeInclusive<u8> = 0..=5;
/// The level RAR uses when none is given.
pub const RAR_DEFAULT_LEVEL: u8 = 3;
/// ArcForge's choice past RAR's Best, for RAR 5 only: rars's own search at
/// level 5, which packs a little smaller than RAR's Best at several times
/// its time. The archive records level 5, as RAR has no higher one.
pub const RAR_SMALLEST_LEVEL: u8 = 6;
/// The choice that offers [`RAR_SMALLEST_LEVEL`], saying what it costs.
pub const RAR_SMALLEST_CHOICE: &str = "Smallest (slower than RAR)";
const LEVEL_NAMES: [&str; 7] = [
    "Store", "Fastest", "Fast", "Normal", "Good", "Best", "Smallest",
];

/// What a person who opens a solid RAR 4 archive with a program built on
/// libarchive gets, kept in one place so the GUI and the CLI say the same
/// and a libarchive release changes one string (#404).
pub const SOLID_RAR4_WARNING: &str = "Programs built on libarchive, such as tar on Windows, cannot open solid RAR 4 archives. No released libarchive reads them; a fix is proposed in libarchive pull request 3936. RAR 5, or RAR 4 without solid compression, avoids this.";

/// The format, level and packing of a new RAR archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RarWriteOptions {
    pub version: RarVersion,
    /// 0 stores the files; 1 to 5 compress, from fastest to smallest, as
    /// RAR's levels do. [`RAR_SMALLEST_LEVEL`] packs RAR 5 smaller still.
    pub level: u8,
    /// Compress the files as one stream, so similar files pack smaller and
    /// extracting one file decodes the files before it.
    pub solid: bool,
    /// Write a volume set whose volumes hold at most this many bytes each,
    /// as `rar -v` does, instead of one file.
    pub volume_size: Option<u64>,
    /// Add a recovery record of this percent of the archive's size, 1 to
    /// 100, as `rar -rrN%` does: RAR and ArcForge repair damage of up to
    /// about that size from it. Each volume of a set gets its own.
    pub recovery_record: Option<u8>,
    /// Write recovery volumes (`.rev` files) beside a RAR 5 volume set, as
    /// `rar -rvN` does: any as many missing or damaged volumes of the set
    /// can be rebuilt from them.
    pub recovery_volumes: Option<RarRecoveryVolumes>,
}

/// How many recovery volumes a new RAR 5 volume set gets.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "unit", content = "value")]
pub enum RarRecoveryVolumes {
    /// This many, 1 or more.
    Count(u16),
    /// This percent of the data volumes, 1 to 100, rounded up, as
    /// `rar -rvN%` counts.
    Percent(u8),
}

impl RarRecoveryVolumes {
    /// The recovery volumes for a set of `data` volumes: at least one.
    pub fn count(self, data: usize) -> usize {
        match self {
            Self::Count(count) => usize::from(count).max(1),
            Self::Percent(percent) => (data * usize::from(percent)).div_ceil(100).max(1),
        }
    }

    /// "2 recovery volumes", "Recovery volumes 10%".
    pub fn label(self) -> String {
        match self {
            Self::Count(1) => "1 recovery volume".into(),
            Self::Count(count) => format!("{count} recovery volumes"),
            Self::Percent(percent) => format!("Recovery volumes {percent}%"),
        }
    }
}

/// The recovery record sizes the desktop offers, in percent: RAR's default
/// of 3% and two larger ones.
pub const RAR_RECOVERY_RECORDS: [u8; 3] = [3, 5, 10];
/// The recovery volume shares the desktop offers, in percent of the data
/// volumes.
pub const RAR_RECOVERY_VOLUMES: [u8; 3] = [10, 30, 50];
/// Why a RAR 4 volume set gets no recovery record.
pub const RAR4_RECOVERY_RECORD_VOLUMES: &str = "ArcForge adds a recovery record to a RAR 4 archive only when it is one file. Choose RAR 5 for a volume set with recovery records, or one file.";
/// Why recovery volumes need a RAR 5 volume set.
pub const RAR_RECOVERY_VOLUMES_NEED_SET: &str = "Recovery volumes rebuild missing volumes of a volume set, so they need volumes. ArcForge writes them for RAR 5 sets only; RAR 4 sets get none.";

/// The volume sizes the desktop offers, with their labels: removable media
/// and the largest file FAT32 holds, as RAR's own list offers them.
pub const RAR_VOLUME_SIZES: [(u64, &str); 6] = [
    (100 * 1000 * 1000, "100 MB"),
    (700 * 1000 * 1000, "700 MB (CD)"),
    (1000 * 1000 * 1000, "1 GB"),
    (4_095 * 1024 * 1024, "4 GB (FAT32)"),
    (4_700 * 1000 * 1000, "4.7 GB (DVD)"),
    (25 * 1000 * 1000 * 1000, "25 GB (Blu-ray)"),
];

impl Default for RarWriteOptions {
    fn default() -> Self {
        Self {
            version: RarVersion::Rar5,
            level: RAR_DEFAULT_LEVEL,
            solid: false,
            volume_size: None,
            recovery_record: None,
            recovery_volumes: None,
        }
    }
}

impl RarWriteOptions {
    /// RAR's name for a level: Store, Fastest, Fast, Normal, Good or Best,
    /// or Smallest for [`RAR_SMALLEST_LEVEL`].
    pub fn level_name(level: u8) -> Option<&'static str> {
        LEVEL_NAMES.get(usize::from(level)).copied()
    }

    /// The levels a format offers: RAR's, and Smallest for RAR 5. RAR 4 has
    /// only RAR's own search.
    pub const fn levels(version: RarVersion) -> RangeInclusive<u8> {
        match version {
            RarVersion::Rar5 => *RAR_LEVELS.start()..=RAR_SMALLEST_LEVEL,
            RarVersion::Rar4 => RAR_LEVELS,
        }
    }

    /// Stored files are not compressed, so they have no stream to share.
    pub const fn solid_stream(&self) -> bool {
        self.solid && self.level != 0
    }

    /// "RAR 5 · Normal · Solid", and "· Volumes of 1 GB" for a set.
    pub fn summary(&self) -> String {
        let level = Self::level_name(self.level).unwrap_or("Unknown level");
        let mut summary = if self.solid_stream() {
            format!("{} · {level} · Solid", self.version.name())
        } else {
            format!("{} · {level}", self.version.name())
        };
        if let Some(size) = self.volume_size {
            summary.push_str(" · Volumes of ");
            summary.push_str(&volume_size_label(size));
        }
        if let Some(percent) = self.recovery_record {
            summary.push_str(&format!(" · Recovery record {percent}%"));
        }
        if let Some(volumes) = self.recovery_volumes {
            summary.push_str(" · ");
            summary.push_str(&volumes.label());
        }
        summary
    }

    /// Why the recovery data asked for cannot be written with these
    /// options, when it cannot.
    pub fn recovery_problem(&self) -> Option<String> {
        if let Some(percent) = self.recovery_record {
            if !(1..=100).contains(&percent) {
                return Some(format!(
                    "a recovery record must be 1% to 100% of the archive, not {percent}%"
                ));
            }
            if self.version == RarVersion::Rar4 && self.volume_size.is_some() {
                return Some(RAR4_RECOVERY_RECORD_VOLUMES.into());
            }
        }
        match self.recovery_volumes {
            None => None,
            Some(_) if self.version != RarVersion::Rar5 || self.volume_size.is_none() => {
                Some(RAR_RECOVERY_VOLUMES_NEED_SET.into())
            }
            Some(RarRecoveryVolumes::Count(0)) => {
                Some("a set with recovery volumes needs at least one".into())
            }
            Some(RarRecoveryVolumes::Percent(percent)) if !(1..=100).contains(&percent) => Some(
                format!("recovery volumes must be 1% to 100% of the volumes, not {percent}%"),
            ),
            Some(_) => None,
        }
    }

    /// Drop the recovery data these options cannot carry, after the format
    /// or the volume size changed: recovery volumes without a RAR 5 set, and
    /// a recovery record in a RAR 4 set. Says what was dropped and why.
    pub fn drop_unwritable_recovery(&mut self) -> Option<&'static str> {
        let mut dropped = None;
        if self.recovery_volumes.is_some()
            && (self.version != RarVersion::Rar5 || self.volume_size.is_none())
        {
            self.recovery_volumes = None;
            dropped = Some(RAR_RECOVERY_VOLUMES_NEED_SET);
        }
        if self.recovery_record.is_some()
            && self.version == RarVersion::Rar4
            && self.volume_size.is_some()
        {
            self.recovery_record = None;
            dropped = Some(RAR4_RECOVERY_RECORD_VOLUMES);
        }
        dropped
    }

    /// A warning about who cannot open the result, shown with the choice.
    pub fn warning(&self) -> Option<&'static str> {
        (self.version == RarVersion::Rar4 && self.solid_stream()).then_some(SOLID_RAR4_WARNING)
    }

    /// Why these options cannot be written with a password, when they
    /// cannot: rars writes no encrypted RAR 4 volume set.
    pub fn encryption_problem(&self, encrypted: bool) -> Option<&'static str> {
        (encrypted && self.version == RarVersion::Rar4 && self.volume_size.is_some())
            .then_some(RAR4_ENCRYPTED_VOLUMES)
    }
}

/// Why a RAR 4 volume set is not written with a password.
pub const RAR4_ENCRYPTED_VOLUMES: &str = "ArcForge writes encrypted volume sets in RAR 5 only. Choose RAR 5, one file instead of volumes, or no password.";

const CREATE_RULES: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Preserve,
        description: "RAR 5 stores it to the nanosecond. RAR 4 stores local time in 2-second steps, from 1980 to 2107; a time outside that range is left out.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Preserve,
        description: "Unix permission bits; the archive records Unix as the system that made it.",
    },
    MetadataRule {
        field: MetadataField::OtherTimes,
        action: MetadataAction::Drop,
        description: "Creation and access times are not stored.",
    },
    MetadataRule {
        field: MetadataField::OwnershipAndAcls,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::ExtendedAttributesAndResourceForks,
        action: MetadataAction::Drop,
        description: "Not stored.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Unsupported,
        description: "Links and special files are skipped in the review.",
    },
];

/// A volume size as the desktop names it: the label of one of
/// [`RAR_VOLUME_SIZES`], or the byte count.
pub fn volume_size_label(size: u64) -> String {
    RAR_VOLUME_SIZES
        .iter()
        .find(|(preset, _)| *preset == size)
        .map_or_else(|| exact_size(size), |(_, label)| (*label).to_owned())
}

/// A size in the largest unit that divides it exactly, decimal first as
/// `rar -v` counts: "1 MB", "8 KiB", "1500 bytes".
fn exact_size(size: u64) -> String {
    const UNITS: [(u64, &str); 6] = [
        (1_000_000_000, "GB"),
        (1 << 30, "GiB"),
        (1_000_000, "MB"),
        (1 << 20, "MiB"),
        (1_000, "kB"),
        (1 << 10, "KiB"),
    ];
    UNITS
        .iter()
        .find(|(unit, _)| size.is_multiple_of(*unit))
        .map_or_else(
            || format!("{size} bytes"),
            |(unit, name)| format!("{} {name}", size / unit),
        )
}

pub const RAR_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Each entry keeps its modification time and Unix permissions. Ownership, other times and extended attributes are not stored.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: CREATE_RULES,
    }],
);
