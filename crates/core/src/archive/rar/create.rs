//! Write a new RAR archive from a confirmed disk-input plan (#83).
//!
//! rars writes the archive into the same private stage beside the
//! destination as a new ZIP or stream. It pulls each file through
//! [`VerifiedFile`], so a file that changes while it is read is refused, and
//! the CRC-32 of the bytes it read is kept. The stage is then decoded with
//! rars, which checks every member against its stored checksum, and each
//! member must give back the size and CRC-32 that were read from disk. Only
//! then is the stage opened as the new document and linked to the chosen
//! name.
//!
//! The ZIP write limits do not apply, as for a stream: the inputs are the
//! user's own files, the work has no time or size limit, reports progress
//! and stops when cancelled.
//!
//! With a volume size the archive is written as a volume set (#84). Every
//! volume goes into the same private stage under a provisional name; once
//! the writer has finished, the volumes take their final names inside the
//! stage, the set is opened from its first volume with the checks any set
//! gets, and every member is decoded and compared as above. Only then is
//! each volume linked to its name with an exclusive hard link, in order. A
//! set of files cannot appear at once: if one link fails, the volumes
//! already linked are removed again, and a file that was already there is
//! never replaced. While the volumes are written, each write stops once the
//! destination volume has less than its free-space reserve left.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crc32fast::Hasher;
use rars::rar50::{ReadableVolumeOutput, VolumeOutput, VolumeSink};
use rars::volume_name::{self, VolumeNaming};
use rars::{
    ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder, EntrySource, ExtractionDecision,
    ExtractionErrorAction, ReadCancellation, Timestamp, WriteProgress, WriteProgressEvent,
    WriterResources,
};
use same_file::Handle;
use serde::Serialize;

use super::super::destination::DestinationParent;
use super::super::free_space::{SpaceChecked, SpaceWatch};
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{StagingZip, VerifiedFile, check_zip_destination, verify_directory};
use super::super::registry::{ArchivePlacement, ArchiveProvider, ProviderSource, snapshot_id};
use super::super::source::{
    FileKey, SidecarAccess, SidecarPolicy, SidecarResolver, TraversalBudget, TraversalLimits,
};
use super::super::write_budget::WriteBudget;
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, CreatePhase, CreateProgress, CreateReport, CreatedArchive, FilenamePolicy,
    InputAction, NewArchiveEncryption, NewArchiveInputs, OpenProgressSink, StagedInput,
    StreamLimits,
};
use super::rar5_settings;
use super::{DICTIONARY_MAX, RarProvider, map_error};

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

    const fn archive_version(self) -> ArchiveVersion {
        match self {
            Self::Rar5 => ArchiveVersion::Rar50,
            Self::Rar4 => ArchiveVersion::Rar29,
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
pub const RAR_SMALLEST_LEVEL: u8 = super::levels::SMALLEST_LEVEL;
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

    /// The level the archive records. RAR has none past 5, so Smallest
    /// records 5; what it does is in [`super::levels`].
    const fn recorded_level(&self) -> u8 {
        if self.level == RAR_SMALLEST_LEVEL {
            5
        } else {
            self.level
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

/// Check a confirmed plan and the RAR options before choosing an output;
/// `encrypted` says whether a password will be given.
pub fn check_rar_creation(
    inputs: &NewArchiveInputs,
    options: &RarWriteOptions,
    encrypted: bool,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    planned(inputs, options, encrypted, skip_problems, cancel).map(|_| ())
}

pub(in crate::archive) fn new_rar_destination(
    destination: &Path,
    options: &RarWriteOptions,
) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(
        destination,
        "choose a RAR filename under an existing parent",
    )?;
    if options.volume_size.is_some() {
        check_volume_names(&target, options)?;
    } else {
        target.refuse_stage_name(&target.leaf)?;
        check_zip_destination(&target)?;
    }
    Ok(target)
}

/// The old-style names after the first: `.r00` to `.z99`.
const OLD_STYLE_NAMES: usize = 900;

/// Refuse a set whose volumes could take the name of a file in the
/// destination folder, before anything is written. The number of volumes
/// is known only once the set is written, so every name the set can have
/// counts: `name.partNN.rar` with two digits or more for RAR 5, and
/// `name.rar`, `name.r00` on for RAR 4, in any case, and `name.partNN.rev`
/// for a set with recovery volumes. A file with another name, such as
/// `name.rar` beside a RAR 5 set, is left alone. Publication checks the
/// actual names again, and never replaces a file.
fn check_volume_names(
    target: &DestinationParent,
    options: &RarWriteOptions,
) -> Result<(), ArchiveError> {
    let naming = VolumeNaming::of(options.version.archive_version());
    let recovery = options.recovery_volumes.is_some();
    let no_name = || ArchiveError::InvalidDestination("the set has no first volume name".into());
    // Every old-style name: name.rar, then name.r00 to name.z99.
    let old: Vec<std::ffi::OsString> = if naming == VolumeNaming::Old {
        (0..=OLD_STYLE_NAMES)
            .map_while(|index| volume_name::for_writing(&target.path, naming, index, 0))
            .filter_map(|path| path.file_name().map(ToOwned::to_owned))
            .collect()
    } else {
        Vec::new()
    };
    let first = volume_name::for_writing(&target.path, naming, 0, 10).ok_or_else(no_name)?;
    // No volume takes a name ArcForge keeps for its extraction stages. The
    // numbering gives each an extension a stage's name lacks, so this holds
    // the rule should the naming change.
    for name in old
        .iter()
        .map(std::ffi::OsString::as_os_str)
        .chain(first.file_name())
    {
        target.refuse_stage_name(name)?;
    }
    let ours = volume_name::parse(&first);
    if naming != VolumeNaming::Old && ours.is_none() {
        return Err(no_name());
    }
    for entry in target.parent.entries()? {
        let name = entry?.file_name();
        // A recovery volume `name.partNN.rev` is checked as the volume
        // `name.partNN.rar` it shares a number with.
        let as_volume = recovery_volume_as_volume(&name).filter(|_| recovery);
        let name = as_volume
            .as_ref()
            .map_or(name.as_os_str(), |(_, rev)| rev.as_os_str())
            .to_owned();
        let could_be_ours = if naming == VolumeNaming::Old {
            old.iter().any(|old| old.eq_ignore_ascii_case(&name))
        } else {
            volume_name::parse(Path::new(&name))
                .zip(ours)
                .is_some_and(|(theirs, ours)| {
                    theirs.naming == ours.naming
                        && !theirs.self_extracting
                        && theirs.base.eq_ignore_ascii_case(ours.base)
                        && theirs.index.is_some()
                        && theirs.width >= 2
                })
        };
        if could_be_ours {
            let found = as_volume.map_or(name, |(found, _)| found);
            return Err(ArchiveError::DestinationExists(
                target
                    .parent_path
                    .join(&found)
                    .to_string_lossy()
                    .into_owned(),
            ));
        }
    }
    Ok(())
}

/// For `name.partNN.rev`, the name as found and `name.partNN.rar`.
fn recovery_volume_as_volume(
    name: &std::ffi::OsStr,
) -> Option<(std::ffi::OsString, std::ffi::OsString)> {
    let path = Path::new(name);
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rev"))
        .then(|| (name.to_owned(), path.with_extension("rar").into_os_string()))
}

/// One planned entry: its name in the archive and its disk input.
struct Planned<'a> {
    name: &'a str,
    input: &'a StagedInput,
}

fn planned<'a>(
    inputs: &'a NewArchiveInputs,
    options: &RarWriteOptions,
    encrypted: bool,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<Vec<Planned<'a>>, ArchiveError> {
    cancel.check()?;
    if !RarWriteOptions::levels(options.version).contains(&options.level) {
        return Err(ArchiveError::Unsupported(
            if options.level == RAR_SMALLEST_LEVEL {
                "Smallest packs RAR 5 only; RAR 4 has RAR's levels 0 through 5".to_owned()
            } else {
                format!(
                    "RAR level must be {} through {}, or {RAR_SMALLEST_LEVEL} (Smallest) for RAR 5",
                    RAR_LEVELS.start(),
                    RAR_LEVELS.end()
                )
            },
        ));
    }
    if let Some(size) = options.volume_size {
        if size == 0 {
            return Err(ArchiveError::Unsupported(
                "a RAR volume must hold at least one byte".into(),
            ));
        }
        if let Some(problem) = options.encryption_problem(encrypted) {
            return Err(ArchiveError::Unsupported(problem.into()));
        }
    }
    if let Some(problem) = options.recovery_problem() {
        return Err(ArchiveError::Unsupported(problem));
    }
    if !skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let InputAction::Skip { reason } = &problem.action
    {
        return Err(ArchiveError::InputUnavailable {
            path: problem.source.as_ref().map_or_else(
                || problem.path.clone(),
                |path| path.to_string_lossy().into_owned(),
            ),
            reason: reason.to_string(),
        });
    }
    let planned: Vec<_> = inputs
        .staged()
        .map(|(name, input)| Planned {
            name: name.trim_end_matches('/'),
            input,
        })
        .collect();
    // As for a ZIP, a review with no inputs makes an empty archive, but a
    // review whose every input was skipped makes nothing.
    if planned.is_empty() && inputs.preview().summary().skipped > 0 {
        return Err(ArchiveError::Unsupported(
            "none of the selected inputs can be added; review the input plan".into(),
        ));
    }
    if planned.is_empty() && options.volume_size.is_some() {
        return Err(ArchiveError::Unsupported(
            "a volume set needs at least one entry; add inputs, or write one file".into(),
        ));
    }
    Ok(planned)
}

/// What the writer's threads share with the caller's.
struct Shared {
    cancel: CancellationToken,
    /// The first input error; the writer only sees a generic I/O error.
    failure: Mutex<Option<ArchiveError>>,
    /// Input bytes read, for progress. A file read twice counts twice.
    read: AtomicU64,
    /// Files read to their checked end at least once.
    finished: AtomicU64,
    /// The CRC-32 of each planned file, from its first complete read.
    crc32: Mutex<Vec<Option<u32>>>,
    /// The change time each planned file had when rars first opened it.
    /// Every later opening must find the same one, so all the bytes rars
    /// read come from one unchanged file, however it seeks.
    opened: Mutex<Vec<Option<ChangeTime>>>,
}

/// A file's change time where the platform has one.
type ChangeTime = Option<(i64, i64)>;

impl Shared {
    fn fail(&self, error: ArchiveError) -> io::Error {
        let message = error.to_string();
        let mut failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        failure.get_or_insert(error);
        io::Error::other(message)
    }

    fn take_failure(&self) -> Option<ArchiveError> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Check that `file` is the same unchanged file as at the first opening.
    fn opened(&self, index: usize, file: &VerifiedFile, input: &StagedInput) -> io::Result<()> {
        let mut values = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let first = values[index].get_or_insert(file.change_time());
        if *first == file.change_time() {
            Ok(())
        } else {
            drop(values);
            Err(self.fail(changed(input)))
        }
    }

    /// Keep the CRC-32 of a complete read. Reading the file again must give
    /// the same bytes.
    fn finish(&self, index: usize, crc32: u32, input: &StagedInput) -> io::Result<()> {
        let mut values = self.crc32.lock().unwrap_or_else(PoisonError::into_inner);
        match values[index] {
            None => {
                values[index] = Some(crc32);
                self.finished.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Some(earlier) if earlier == crc32 => Ok(()),
            Some(_) => {
                drop(values);
                Err(self.fail(changed(input)))
            }
        }
    }
}

fn changed(input: &StagedInput) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: input.source.to_string_lossy().into_owned(),
        reason: "changed after it was added; add it again to save its current content".into(),
    }
}

/// A planned file as rars reads it. A read from the start to the end in order
/// gives the file's CRC-32; rars also samples large files to see whether
/// they compress, which seeks.
struct InputReader {
    file: VerifiedFile,
    input: Arc<StagedInput>,
    index: usize,
    position: u64,
    reported: bool,
    shared: Arc<Shared>,
}

impl Read for InputReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Err(error) = self.shared.cancel.check() {
            return Err(self.shared.fail(error));
        }
        let count = self
            .file
            .read(&self.input, buffer)
            .map_err(|error| self.shared.fail(error))?;
        if count == 0
            && let (Some(crc32), false) = (self.file.crc32(), self.reported)
        {
            self.reported = true;
            self.shared.finish(self.index, crc32, &self.input)?;
        }
        self.position += count as u64;
        self.shared.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

impl Seek for InputReader {
    /// Reading on after a seek is checked at the end as any read is, but
    /// gives no CRC-32; the file's change time ties it to the other reads.
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self.input.size.checked_add_signed(delta),
        };
        let Some(target) = target else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of a file being added",
            ));
        };
        self.file
            .seek_to(&self.input, target)
            .map_err(|error| self.shared.fail(error))?;
        self.position = target;
        Ok(target)
    }
}

/// Stops the writer when the caller cancels, or once the output's volume
/// has no more than its free-space reserve left.
struct Watch<'s> {
    cancel: CancellationToken,
    space: &'s SpaceWatch,
}

impl WriteProgress for Watch<'_> {
    fn report(&self, _event: WriteProgressEvent<'_>) {}

    fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.space.exhausted()
    }
}

fn modified(time: Option<SystemTime>) -> Option<Timestamp> {
    Timestamp::try_from(time?).ok()
}

fn builder(
    planned: &[Planned<'_>],
    options: &RarWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    shared: &Arc<Shared>,
) -> Result<Builder, ArchiveError> {
    let level = options.recorded_level();
    let mut builder = Builder::new(options.version.archive_version())
        .compression_level(Some(level))
        .store(level == 0)
        .solid(options.solid_stream())
        .recovery_percent(options.recovery_record.map(u64::from));
    if options.version == RarVersion::Rar5
        && let Some(settings) = rar5_settings(options.level)?
    {
        builder = builder.rar50_settings(settings);
    }
    if let Some(encryption) = encryption {
        // rars keeps its own copy of the bytes while it writes; it drops
        // the builder, and that copy, when the write ends. RAR 5 encrypts
        // with AES-256 and RAR 4 with AES-128, each with a password check
        // value only in RAR 5.
        builder = builder
            .password(Some(encryption.password.expose().to_vec()))
            .header_encryption(encryption.encrypt_names);
    }
    for (index, entry) in planned.iter().enumerate() {
        let input = entry.input;
        let name = entry.name.as_bytes().to_vec();
        let mtime = modified(input.modified);
        let added = if input.directory {
            let mode = Some(0o040_000 | input.mode);
            // A time the format cannot hold is left out, as the policy says.
            builder
                .add_directory(name.clone(), mtime, mode)
                .or_else(|_| builder.add_directory(name, None, mode))
        } else {
            let staged = Arc::new(input.clone());
            let shared = Arc::clone(shared);
            let source = EntrySource::from_opener(input.size, move || {
                let file = VerifiedFile::open(&staged).map_err(|error| shared.fail(error))?;
                shared.opened(index, &file, &staged)?;
                Ok(Box::new(InputReader {
                    file,
                    input: Arc::clone(&staged),
                    index,
                    position: 0,
                    reported: false,
                    shared: Arc::clone(&shared),
                }))
            });
            let mode = Some(0o100_000 | input.mode);
            builder
                .add_source(name.clone(), source.clone(), mtime, mode)
                .or_else(|_| builder.add_source(name, source, None, mode))
        };
        added.map_err(|error| ArchiveError::Unsupported(format!("{}: {error}", entry.name)))?;
    }
    Ok(builder)
}

/// Write the planned inputs as a new RAR archive at an unused `destination`,
/// verify the stage by decoding it, then publish it with an exclusive link.
/// There is no time limit unless `limits` sets one: progress reports each
/// phase, and cancellation stops the work and removes the stage. The time
/// and the archive bytes read back are held to `limits`; the caller checks
/// the entries.
#[allow(clippy::too_many_arguments)]
pub fn create_rar(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &RarWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let budget = WriteBudget::new("RAR creation", limits);
    budget.run(cancel, |cancel| {
        let request = Request {
            inputs,
            destination,
            options,
            encryption,
            skip_problems,
            budget: &budget,
        };
        match options.volume_size {
            Some(volume_size) => create_volumes(&request, volume_size, cancel, progress),
            None => create_single(&request, cancel, progress),
        }
    })
}

/// What a RAR create writes, where, and the budget it keeps.
struct Request<'a> {
    inputs: &'a NewArchiveInputs,
    destination: &'a Path,
    options: &'a RarWriteOptions,
    encryption: Option<&'a NewArchiveEncryption>,
    skip_problems: bool,
    budget: &'a WriteBudget,
}

fn create_single(
    request: &Request<'_>,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let &Request {
        inputs,
        destination,
        options,
        encryption,
        skip_problems,
        budget,
    } = request;
    let password = encryption.map(|encryption| &encryption.password);
    let planned = planned(inputs, options, encryption.is_some(), skip_problems, cancel)?;
    let target = new_rar_destination(destination, options)?;
    for entry in planned.iter().filter(|entry| entry.input.directory) {
        verify_directory(entry.input)?;
    }
    let files = planned
        .iter()
        .filter(|entry| !entry.input.directory)
        .count();
    let folders = planned.len() - files;
    let shared = Arc::new(Shared {
        cancel: cancel.clone(),
        failure: Mutex::new(None),
        read: AtomicU64::new(0),
        finished: AtomicU64::new(0),
        crc32: Mutex::new(vec![None; planned.len()]),
        opened: Mutex::new(vec![None; planned.len()]),
    });
    let builder = builder(&planned, options, encryption, &shared)?;
    let bytes_total = inputs.preview().summary().bytes;
    let staging = StagingZip::new(&target)?;
    let file = staging.create_file()?;
    let mut file = file.into_std();
    // rars writes the file itself, so it keeps the reserve through its
    // cancellation poll.
    let space = SpaceWatch::new(&target.parent)?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: planned.len() as u64,
        bytes_done: 0,
        bytes_total,
    };
    progress(sample);
    let mut resources = WriterResources::default();
    if let Some(parent) = target
        .path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        // A spool goes beside the output, never into a small temporary
        // file system.
        resources = resources.with_temp_dir(parent);
    }
    let watch = Watch {
        cancel: cancel.clone(),
        space: &space,
    };
    let written = std::thread::scope(|scope| {
        let (done, finished) = mpsc::channel::<()>();
        let writer = scope.spawn(|| {
            let result = builder.write_to_file(&mut file, &resources, Some(&watch));
            // The builder holds rars's copy of the password; drop it now.
            drop(builder);
            drop(done);
            result
        });
        while let Err(mpsc::RecvTimeoutError::Timeout) =
            finished.recv_timeout(Duration::from_millis(100))
        {
            sample.bytes_done = shared.read.load(Ordering::Relaxed).min(bytes_total);
            sample.entries_done = folders as u64 + shared.finished.load(Ordering::Relaxed);
            progress(sample);
        }
        writer
            .join()
            .unwrap_or(Err(rars::Error::InvalidArgument("the RAR writer panicked")))
    });
    if let Some(error) = shared.take_failure().or_else(|| space.take_failure()) {
        return Err(error);
    }
    cancel.check()?;
    written.map_err(|error| match map_error(&error, None) {
        ArchiveError::InvalidArchive(message) => {
            ArchiveError::Io(format!("the RAR archive could not be written: {message}"))
        }
        other => other,
    })?;
    let expected = expected_files(&planned, &shared, cancel)?;
    sample.bytes_done = bytes_total;
    sample.entries_done = planned.len() as u64;
    progress(sample);
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let written_identity = Handle::from_file(file.try_clone()?)?;
    let identity = Handle::from_file(staging.open_file()?)?;
    if identity != written_identity {
        return Err(ArchiveError::DestinationChanged);
    }
    drop(written_identity);
    drop(file);

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    verify(
        &staged,
        &planned,
        &expected,
        password,
        budget,
        cancel,
        &mut |done, bytes| {
            sample.entries_done = done;
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;
    // Open the verified stage under its new name before publishing, as the
    // ZIP writer does, so nothing after publication can fail or be cancelled.
    staged.rewind()?;
    let snapshot = open_created(
        ProviderSource {
            meter: budget.meter().clone(),
            ..ProviderSource::new(target.path.clone(), staged)
        },
        password,
        cancel,
    )?;

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = planned.len() as u64;
    progress(sample);
    cancel.check()?;
    budget.check()?;
    staging.publish(&identity)?;
    let warning = target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    });
    drop(staging);
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: if options.version == RarVersion::Rar5 {
                "rar5".into()
            } else {
                "rar4".into()
            },
            files,
            folders,
            skipped: inputs.preview().summary().skipped,
            bytes_written,
            post_commit_warnings: warning.into_iter().collect(),
            volumes: Vec::new(),
            recovery_volumes: Vec::new(),
        },
        metadata_policy: RAR_CREATE_POLICY,
        snapshot,
    })
}

/// A volume of a new set in the stage: its provisional name there, the
/// file's identity and the bytes the writer reported once it finished the
/// volume. The identity is taken then, through a second handle that is
/// kept only while the volume is written: FAT on macOS numbers an empty
/// file provisionally, and a large set must not hold a handle per volume.
struct StagedVolume {
    name: PathBuf,
    writing: Option<File>,
    key: Option<FileKey>,
    length: Option<u64>,
}

/// The provisional name of volume `index` in the stage, before the set's
/// size, and so its final names, are known.
fn provisional_name(index: u64) -> PathBuf {
    PathBuf::from(format!("arcforge-volume-{index:06}.stage"))
}

/// Receives the volumes rars writes, each into a new file in the stage.
struct StageSink<'s, 'a> {
    staging: &'s StagingZip<'a>,
    shared: &'s Arc<Shared>,
    volumes: Vec<StagedVolume>,
}

impl StageSink<'_, '_> {
    fn open(&mut self, index: u64) -> rars::Result<GuardedVolume> {
        if index != self.volumes.len() as u64 {
            return Err(rars::Error::InvalidArgument(
                "the RAR writer started volumes out of order",
            ));
        }
        let name = provisional_name(index);
        let fail = |error: ArchiveError| rars::Error::from(self.shared.fail(error));
        let file = self.staging.create_named(&name).map_err(fail)?;
        let writing = file
            .try_clone()
            .map_err(|error| fail(ArchiveError::from(error)))?;
        self.volumes.push(StagedVolume {
            name,
            writing: Some(writing),
            key: None,
            length: None,
        });
        Ok(GuardedVolume {
            file: SpaceChecked::new(file),
            shared: Arc::clone(self.shared),
        })
    }
}

impl VolumeSink for StageSink<'_, '_> {
    fn start_volume(&mut self, index: u64) -> rars::Result<Box<dyn VolumeOutput>> {
        Ok(Box::new(self.open(index)?))
    }

    fn start_readable_volume(
        &mut self,
        index: u64,
    ) -> rars::Result<Option<Box<dyn ReadableVolumeOutput>>> {
        Ok(Some(Box::new(self.open(index)?)))
    }

    fn finish_volume(&mut self, index: u64, len: u64) -> rars::Result<()> {
        let volume = usize::try_from(index)
            .ok()
            .and_then(|index| self.volumes.get_mut(index))
            .ok_or(rars::Error::InvalidArgument(
                "the RAR writer finished a volume it did not start",
            ))?;
        volume.length = Some(len);
        if let Some(file) = volume.writing.take() {
            volume.key = Some(
                FileKey::of(&file).map_err(|error| rars::Error::from(self.shared.fail(error)))?,
            );
        }
        Ok(())
    }
}

/// A staged volume that keeps its volume's free-space reserve. rars sees
/// only a generic I/O error, so the shortage is kept for the caller.
struct GuardedVolume {
    file: SpaceChecked<File>,
    shared: Arc<Shared>,
}

impl Write for GuardedVolume {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.file.write(buffer).map_err(|error| {
            if error
                .get_ref()
                .is_some_and(|inner| inner.is::<ArchiveError>())
            {
                self.shared.fail(ArchiveError::from(error))
            } else {
                error
            }
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Read for GuardedVolume {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.get_mut().read(buffer)
    }
}

impl Seek for GuardedVolume {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

/// Write the planned inputs as a RAR volume set named from `destination`,
/// verify the whole set in the stage, then link its volumes in order. On
/// any failure or cancellation before the links, nothing is published; a
/// failed link removes the volumes already linked.
fn create_volumes(
    request: &Request<'_>,
    volume_size: u64,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let &Request {
        inputs,
        destination,
        options,
        encryption,
        skip_problems,
        budget,
    } = request;
    let password = encryption.map(|encryption| &encryption.password);
    let planned = planned(inputs, options, encryption.is_some(), skip_problems, cancel)?;
    let target = new_rar_destination(destination, options)?;
    for entry in planned.iter().filter(|entry| entry.input.directory) {
        verify_directory(entry.input)?;
    }
    let files = planned
        .iter()
        .filter(|entry| !entry.input.directory)
        .count();
    let folders = planned.len() - files;
    let shared = Arc::new(Shared {
        cancel: cancel.clone(),
        failure: Mutex::new(None),
        read: AtomicU64::new(0),
        finished: AtomicU64::new(0),
        crc32: Mutex::new(vec![None; planned.len()]),
        opened: Mutex::new(vec![None; planned.len()]),
    });
    let builder = builder(&planned, options, encryption, &shared)?
        .volume_size(Some(usize::try_from(volume_size).unwrap_or(usize::MAX)));
    let bytes_total = inputs.preview().summary().bytes;
    let staging = StagingZip::new(&target)?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: planned.len() as u64,
        bytes_done: 0,
        bytes_total,
    };
    progress(sample);
    let resources = WriterResources::default().with_temp_dir(&target.parent_path);
    // Each volume keeps the reserve as a SpaceChecked file; the watch on
    // the folder covers what rars spools there before a volume grows.
    let space = SpaceWatch::new(&target.parent)?;
    let watch = Watch {
        cancel: cancel.clone(),
        space: &space,
    };
    let mut sink = StageSink {
        staging: &staging,
        shared: &shared,
        volumes: Vec::new(),
    };
    let written = std::thread::scope(|scope| {
        let (done, finished) = mpsc::channel::<()>();
        let sink = &mut sink;
        let writer = scope.spawn(|| {
            let result = builder.write_volumes_to(sink, &resources, Some(&watch));
            // The builder holds rars's copy of the password; drop it now.
            drop(builder);
            drop(done);
            result
        });
        while let Err(mpsc::RecvTimeoutError::Timeout) =
            finished.recv_timeout(Duration::from_millis(100))
        {
            sample.bytes_done = shared.read.load(Ordering::Relaxed).min(bytes_total);
            sample.entries_done = folders as u64 + shared.finished.load(Ordering::Relaxed);
            progress(sample);
        }
        writer
            .join()
            .unwrap_or(Err(rars::Error::InvalidArgument("the RAR writer panicked")))
    });
    if let Some(error) = shared.take_failure().or_else(|| space.take_failure()) {
        return Err(error);
    }
    cancel.check()?;
    written.map_err(|error| {
        // rars says so only in its message.
        if let rars::Error::InvalidArgument(message) = error.root_cause()
            && message.contains("volume size is too small")
        {
            return ArchiveError::VolumeTooSmall { volume_size };
        }
        match map_error(&error, None) {
            ArchiveError::InvalidArchive(message) => ArchiveError::Io(format!(
                "the RAR volume set could not be written: {message}"
            )),
            other => other,
        }
    })?;
    let mut staged = sink.volumes;
    let expected = expected_files(&planned, &shared, cancel)?;
    sample.bytes_done = bytes_total;
    sample.entries_done = planned.len() as u64;
    progress(sample);

    let names = volume_names(&target.path, options.version, staged.len())?;
    if let Some(name) = names
        .iter()
        .find(|name| staged.iter().any(|volume| volume.name == **name))
    {
        return Err(ArchiveError::InvalidDestination(format!(
            "“{}” is the name ArcForge stages a volume under; choose another name",
            name.display()
        )));
    }
    let mut bytes_written = 0_u64;
    let count = staged.len();
    for (index, (volume, name)) in staged.iter_mut().zip(&names).enumerate() {
        cancel.check()?;
        let file = staging.open_named_to_sync(&volume.name)?;
        let length = file.metadata()?.len();
        if volume.key.is_none()
            || Some(FileKey::of(&file)?) != volume.key
            || Some(length) != volume.length
        {
            return Err(ArchiveError::DestinationChanged);
        }
        crate::durable::sync_in_turn(&file, index + 1 == count)?;
        bytes_written = bytes_written.saturating_add(length);
        drop(file);
        staging.rename_named(&volume.name, name)?;
        // Windows gives a renamed FAT file a new file ID.
        let renamed = staging.open_named(name)?;
        if renamed.metadata()?.len() != length {
            return Err(ArchiveError::DestinationChanged);
        }
        volume.key = Some(FileKey::of(&renamed)?);
    }

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let first = staging.open_named(&names[0])?;
    if Some(FileKey::of(&first)?) != staged[0].key {
        return Err(ArchiveError::DestinationChanged);
    }
    verify_set(
        &staging.named_path(&names[0]),
        first,
        &planned,
        &expected,
        password,
        budget,
        cancel,
        &mut |done, bytes| {
            sample.entries_done = done;
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;

    let mut linked: Vec<(PathBuf, FileKey)> = staged
        .iter()
        .zip(&names)
        .filter_map(|(volume, name)| Some((name.clone(), volume.key?)))
        .collect();
    let mut recovery_names = Vec::new();
    if let Some(recovery) = options.recovery_volumes {
        // Read the staged set once more, a stripe at a time, for the
        // recovery volumes; then read them back.
        let count = recovery.count(names.len());
        recovery_names =
            super::recovery::recovery_volume_names(&names[0], count).ok_or_else(|| {
                ArchiveError::InvalidDestination("the set's recovery volumes have no names".into())
            })?;
        let volumes: Vec<(PathBuf, FileKey, u64)> = staged
            .iter()
            .zip(&names)
            .filter_map(|(volume, name)| Some((name.clone(), volume.key?, volume.length?)))
            .collect();
        sample.phase = CreatePhase::RecoveryVolumes;
        sample.entries_done = 0;
        sample.entries_total = count as u64;
        sample.bytes_done = 0;
        sample.bytes_total = bytes_written;
        progress(sample);
        let revs = super::recovery::write_recovery_volumes(
            &staging,
            &volumes,
            &recovery_names,
            &space,
            cancel,
            &mut |done, total| {
                sample.bytes_done = done;
                sample.bytes_total = total;
                progress(sample);
            },
        )?;
        sample.entries_done = count as u64;
        progress(sample);
        linked.extend(revs);
    }

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = planned.len() as u64;
    sample.entries_total = planned.len() as u64;
    progress(sample);
    cancel.check()?;
    budget.check()?;
    drop(staged);
    let published = staging.publish_all(&linked)?;
    #[cfg(test)]
    if CANCEL_AFTER_PUBLICATION.with(std::cell::Cell::take) {
        cancel.cancel();
    }
    // The set is published, so Cancel can no longer undo anything: the
    // reopening below runs to its end rather than report a published set
    // as a failure.
    let uncancelled = CancellationToken::new();
    let mut warnings: Vec<String> = target
        .sync_parent()
        .err()
        .map(|error| {
            format!("the volume set is published, but flushing its folder entries failed: {error}")
        })
        .into_iter()
        .collect();
    let paths: Vec<PathBuf> = names
        .iter()
        .map(|name| target.parent_path.join(name))
        .collect();
    let recovery_paths: Vec<PathBuf> = recovery_names
        .iter()
        .map(|name| target.parent_path.join(name))
        .collect();
    // Opened while the publication still holds the first volume, so the
    // name cannot give another file that took its freed identity.
    let first = super::super::source::open_regular(&paths[0])
        .map_err(ArchiveError::from)
        .and_then(|file| {
            if FileKey::of(&file)? == published[0].key {
                Ok(file)
            } else {
                Err(ArchiveError::DestinationChanged)
            }
        });
    // The stage's links go first: a published volume is then the only name
    // of its file, as a set from elsewhere is.
    drop(published);
    drop(staging);
    let snapshot = first
        .and_then(|file| open_published(&paths[0], file, password, &uncancelled))
        .map_err(|error| {
            ArchiveError::Io(format!(
                "the volume set was published as “{}” and the {} volumes after it, but opening it again failed: {error}",
                paths[0].display(),
                paths.len() - 1
            ))
        },
    )?;
    warnings.extend(snapshot.1);
    Ok(CreatedArchive {
        report: CreateReport {
            destination: paths[0].to_string_lossy().into_owned(),
            format: if options.version == RarVersion::Rar5 {
                "rar5".into()
            } else {
                "rar4".into()
            },
            files,
            folders,
            skipped: inputs.preview().summary().skipped,
            bytes_written,
            post_commit_warnings: warnings,
            volumes: paths,
            recovery_volumes: recovery_paths,
        },
        metadata_policy: RAR_CREATE_POLICY,
        snapshot: snapshot.0,
    })
}

#[cfg(test)]
thread_local! {
    /// Cancel the next volume set's creation just after it is published,
    /// as a user can while the set is opened again.
    pub(super) static CANCEL_AFTER_PUBLICATION: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// The file names of a `total`-volume set named from `destination`, as rars
/// names a set it writes: `name.part01.rar` and on for RAR 5, `name.rar`,
/// `name.r00` and on for RAR 4. Every one is in the destination's folder.
fn volume_names(
    destination: &Path,
    version: RarVersion,
    total: usize,
) -> Result<Vec<PathBuf>, ArchiveError> {
    if total == 0 {
        return Err(ArchiveError::Io("the RAR writer wrote no volume".into()));
    }
    let naming = VolumeNaming::of(version.archive_version());
    (0..total)
        .map(|index| {
            let path = volume_name::for_writing(destination, naming, index, total)
                .filter(|path| path.parent() == destination.parent())
                .ok_or_else(|| {
                    ArchiveError::Unsupported(format!(
                        "a set of {total} volumes needs more names than RAR 4's old-style names have (name.rar, then name.r00 to name.z99); choose larger volumes or RAR 5"
                    ))
                })?;
            path.file_name()
                .map(PathBuf::from)
                .ok_or_else(|| ArchiveError::InvalidDestination("a volume has no file name".into()))
        })
        .collect()
}

/// Open the set ArcForge wrote, from its first volume in the stage, with
/// the checks any set gets; then decode every member and compare the set
/// with the plan, as [`verify`] does for one file.
#[expect(
    clippy::too_many_arguments,
    reason = "the set, the plan and the creation's budget, cancel and progress"
)]
fn verify_set(
    path: &Path,
    file: File,
    planned: &[Planned<'_>],
    expected: &[Option<u32>],
    password: Option<&ArchivePassword>,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), ArchiveError> {
    let mismatch =
        |what: String| ArchiveError::InvalidArchive(format!("the written RAR volume set {what}"));
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let mut read = ArchiveReadOptions::new().with_cancellation(&token);
    read.password = password.map(ArchivePassword::expose);
    let access = written_set_access(path, &file, cancel)?;
    let counted = budget.meter().counter();
    let set = super::volumes::open_set(super::volumes::SetRequest {
        path,
        file,
        start: 0,
        selected: None,
        access: &access,
        options: read,
        // ArcForge wrote this set itself, so the listing limits for
        // archives from elsewhere would only refuse a large one after all
        // the work was done.
        limits: &ArchiveLimits::user_started(),
        cancel,
        read: &counted,
        progress: &super::super::OpenProgressSink::default(),
    })?;
    let members = set.members()?;
    if let Some(member) = members
        .iter()
        .find(|member| member.meta.is_encrypted != password.is_some() && !member.meta.is_directory)
    {
        return Err(mismatch(format!(
            "does not encrypt {} as planned",
            String::from_utf8_lossy(&member.meta.name)
        )));
    }
    if members.len() != planned.len() {
        return Err(mismatch(format!(
            "has {} entries instead of {}",
            members.len(),
            planned.len()
        )));
    }
    for (member, entry) in members.iter().zip(planned) {
        if member.meta.is_directory != entry.input.directory
            || member.meta.name != entry.name.as_bytes()
            || (!entry.input.directory && member.meta.unpacked_size != entry.input.size)
        {
            return Err(mismatch(format!("does not list {} as planned", entry.name)));
        }
    }
    let wanted: std::collections::BTreeSet<usize> = (0..members.len())
        .filter(|&index| !members[index].meta.is_directory)
        .collect();
    let decoded: RefCell<Vec<Option<Rc<RefCell<Decoded>>>>> =
        RefCell::new(vec![None; members.len()]);
    let mut extract = ArchiveReadOptions::new()
        .with_cancellation(&token)
        .with_solid_skip_budget(u64::MAX)
        // The writer fitted each dictionary to the data, at most 16 MiB,
        // and packing took more memory than reading back takes.
        .with_max_rar50_dictionary_bytes(DICTIONARY_MAX);
    extract.password = password.map(ArchivePassword::expose);
    let mut done = 0_u64;
    let mut bytes = 0_u64;
    super::volumes::walk_set(
        &set,
        &members,
        &wanted,
        extract,
        &mut |index| {
            let value = Rc::new(RefCell::new(Decoded::default()));
            if let Some(slot) = decoded.borrow_mut().get_mut(index) {
                *slot = Some(Rc::clone(&value));
            }
            progress(done, bytes);
            done += 1;
            bytes += planned.get(index).map_or(0, |entry| entry.input.size);
            Ok(Box::new(DecodedWriter(value)))
        },
        &mut |_, _| {
            Err(rars::Error::InvalidArgument(
                "the written set holds a link it was not given",
            ))
        },
    )
    .map_err(|error| match map_error(&error, None) {
        ArchiveError::InvalidArchive(message) => mismatch(format!("cannot be read: {message}")),
        other => other,
    })?;
    cancel.check()?;
    for (index, entry) in planned.iter().enumerate() {
        if entry.input.directory {
            continue;
        }
        let value = decoded.borrow_mut()[index].take();
        let Some(value) = value else {
            return Err(mismatch(format!("does not decode {}", entry.name)));
        };
        let value = Rc::try_unwrap(value)
            .map(RefCell::into_inner)
            .unwrap_or_else(|shared| std::mem::take(&mut shared.borrow_mut()));
        if value.size != entry.input.size || Some(value.hasher.finalize()) != expected[index] {
            return Err(mismatch(format!(
                "does not decode {} to the selected file",
                entry.name
            )));
        }
    }
    progress(planned.len() as u64, bytes);
    Ok(())
}

/// How the set ArcForge wrote reaches its other volumes: beside the first,
/// with no deadline, as the user is waiting for it.
fn written_set_access(
    path: &Path,
    file: &File,
    cancel: &CancellationToken,
) -> Result<SidecarAccess, ArchiveError> {
    Ok(SidecarAccess {
        resolver: Arc::new(SidecarResolver::new(SidecarPolicy::siblings_of(path))),
        budget: TraversalBudget::new(
            TraversalLimits {
                time_limit: Duration::MAX,
                ..TraversalLimits::default()
            },
            cancel,
        ),
        selected: FileKey::of(file)?,
    })
}

/// Open the published set from its first volume, `file`, which the caller
/// checked is the file ArcForge staged, as the document the caller shows.
/// Returns the snapshot and any warning.
fn open_published(
    first: &Path,
    file: File,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
) -> Result<(ArchiveSnapshot, Option<String>), ArchiveError> {
    let access = written_set_access(first, &file, cancel)?;
    let snapshot = open_snapshot(
        ProviderSource::new(first.to_owned(), file),
        Some(&access),
        password,
        cancel,
    )?;
    Ok((snapshot, None))
}

/// The size and CRC-32 each planned file must decode to. An empty file
/// may never be opened by the writer, so it is checked here.
fn expected_files(
    planned: &[Planned<'_>],
    shared: &Shared,
    cancel: &CancellationToken,
) -> Result<Vec<Option<u32>>, ArchiveError> {
    let mut values = shared
        .crc32
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let opened = shared
        .opened
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let mut buffer = vec![0_u8; 64 * 1024];
    for ((entry, value), first) in planned.iter().zip(&mut values).zip(opened) {
        cancel.check()?;
        if entry.input.directory || value.is_some() {
            continue;
        }
        if entry.input.size != 0 && first.is_none() {
            return Err(ArchiveError::Io(format!(
                "the RAR writer did not read {}",
                entry.name
            )));
        }
        // An empty file, or one rars read only in parts, is read here once
        // more; it must still be the file rars read.
        let mut file = VerifiedFile::open(entry.input)?;
        if first.is_some_and(|first| first != file.change_time()) {
            return Err(changed(entry.input));
        }
        while file.read(entry.input, &mut buffer)? != 0 {
            cancel.check()?;
        }
        *value = file.crc32();
    }
    Ok(values)
}

/// What one member decoded to.
#[derive(Default)]
struct Decoded {
    size: u64,
    hasher: Hasher,
}

struct DecodedWriter(Rc<RefCell<Decoded>>);

/// The planned index of the member being decoded, and what it gave so far.
type Current = Option<(usize, Rc<RefCell<Decoded>>)>;

impl Write for DecodedWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut decoded = self.0.borrow_mut();
        decoded.size += buffer.len() as u64;
        decoded.hasher.update(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Decode the whole stage with rars and compare it with the plan: the same
/// entries in the same order, and every file the size and CRC-32 that was
/// read from disk.
fn verify(
    staged: &File,
    planned: &[Planned<'_>],
    expected: &[Option<u32>],
    password: Option<&ArchivePassword>,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), ArchiveError> {
    let mismatch =
        |what: String| ArchiveError::InvalidArchive(format!("the written RAR archive {what}"));
    let token = ReadCancellation::from_flag(cancel.shared_flag());
    let mut read = ArchiveReadOptions::new().with_cancellation(&token);
    read.password = password.map(ArchivePassword::expose);
    // Reading the stage back counts against the creation's read limit.
    let counted = super::Counted {
        file: staged.try_clone()?,
        read: budget.meter().counter(),
        start: 0,
        position: None,
        progress: super::HeaderProgress::default(),
    };
    let archive = ArchiveReader::read_reader_with_options(counted, read)
        .map_err(|error| map_error(&error, None))?;
    if let Some(member) = archive
        .members()
        .find(|member| member.meta.is_encrypted != password.is_some() && !member.meta.is_directory)
    {
        return Err(mismatch(format!(
            "does not encrypt {} as planned",
            String::from_utf8_lossy(&member.meta.name)
        )));
    }
    let members: Vec<_> = archive.members().collect();
    if members.len() != planned.len() {
        return Err(mismatch(format!(
            "has {} entries instead of {}",
            members.len(),
            planned.len()
        )));
    }
    for (member, entry) in members.iter().zip(planned) {
        if member.meta.is_directory != entry.input.directory
            || member.meta.name != entry.name.as_bytes()
            || (!entry.input.directory && member.meta.unpacked_size != entry.input.size)
        {
            return Err(mismatch(format!("does not list {} as planned", entry.name)));
        }
    }
    let current: Rc<RefCell<Current>> = Rc::default();
    let mut next = 0;
    let mut done = 0_u64;
    let mut bytes = 0_u64;
    let mut failure: Option<ArchiveError> = None;
    let check = |current: &mut Current,
                 done: &mut u64,
                 bytes: &mut u64|
     -> Result<(), ArchiveError> {
        let Some((index, decoded)) = current.take() else {
            return Ok(());
        };
        let decoded = Rc::try_unwrap(decoded)
            .map(RefCell::into_inner)
            .unwrap_or_else(|shared| std::mem::take(&mut shared.borrow_mut()));
        let entry = &planned[index];
        if decoded.size != entry.input.size || Some(decoded.hasher.finalize()) != expected[index] {
            return Err(mismatch(format!(
                "does not decode {} to the selected file",
                entry.name
            )));
        }
        *done += 1;
        *bytes += entry.input.size;
        Ok(())
    };
    let mut extract = ArchiveReadOptions::new()
        .with_cancellation(&token)
        .with_solid_skip_budget(u64::MAX)
        // The writer fitted each dictionary to the data, at most 16 MiB,
        // and packing took more memory than reading back takes.
        .with_max_rar50_dictionary_bytes(DICTIONARY_MAX);
    extract.password = password.map(ArchivePassword::expose);
    let result = archive.extract_with_control_and_errors(
        extract,
        |member| {
            if let Err(error) = check(&mut current.borrow_mut(), &mut done, &mut bytes) {
                failure.get_or_insert(error);
                return Ok(ExtractionDecision::Stop);
            }
            progress(done, bytes);
            let index = next;
            next += 1;
            if member.meta.is_directory {
                done += 1;
                return Ok(ExtractionDecision::Skip);
            }
            let decoded = Rc::new(RefCell::new(Decoded::default()));
            *current.borrow_mut() = Some((index, Rc::clone(&decoded)));
            Ok(ExtractionDecision::Extract(Box::new(DecodedWriter(
                decoded,
            ))))
        },
        |_member, _error| Ok(ExtractionErrorAction::Abort),
    );
    result.map_err(|error| match map_error(&error, None) {
        ArchiveError::InvalidArchive(message) => mismatch(format!("cannot be read: {message}")),
        other => other,
    })?;
    if let Some(error) = failure {
        return Err(error);
    }
    check(&mut current.borrow_mut(), &mut done, &mut bytes)?;
    if next != planned.len() {
        return Err(mismatch("ends before its last entry".into()));
    }
    progress(done, bytes);
    Ok(())
}

/// Open the verified stage as the document the caller shows.
fn open_created(
    source: ProviderSource,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    open_snapshot(source, None, password, cancel)
}

/// Open an archive ArcForge wrote, or the first volume of a set it wrote
/// with `sidecars` to reach the others.
fn open_snapshot(
    source: ProviderSource,
    sidecars: Option<&SidecarAccess>,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let path = source.path.clone();
    // ArcForge wrote and decoded this archive itself, so the listing limits
    // for archives from elsewhere would only refuse a large one after all
    // the work was done.
    let limits = ArchiveLimits::user_started();
    let policy = FilenamePolicy::default();
    let opened = RarProvider
        .open_with_sidecars(
            source,
            ArchivePlacement::Whole,
            sidecars,
            &policy,
            &limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )?
        .ok_or_else(|| ArchiveError::InvalidArchive("the written archive is not a RAR".into()))?;
    let descriptor = RarProvider.descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written RAR".into()))?;
    Ok(ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path,
        opened.metadata_revision,
        opened.contents,
        policy,
        ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled),
        Arc::clone(&opened.session),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::super::free_space::{FREE_SPACE_RESERVE, test_space};
    use super::super::tests::Scratch;
    use super::*;

    /// rars sees only a generic I/O error from a volume, so a volume that
    /// would go below its free-space reserve keeps the shortage for the
    /// caller to report.
    #[test]
    fn a_volume_at_its_reserve_keeps_the_shortage_for_the_caller() {
        let scratch = Scratch::new();
        let shared = Arc::new(Shared {
            cancel: CancellationToken::new(),
            failure: Mutex::new(None),
            read: AtomicU64::new(0),
            finished: AtomicU64::new(0),
            crc32: Mutex::new(Vec::new()),
            opened: Mutex::new(Vec::new()),
        });
        let volume = |name: &str| GuardedVolume {
            file: SpaceChecked::new(File::create(scratch.0.join(name)).unwrap()),
            shared: Arc::clone(&shared),
        };
        let roomy = test_space::set(FREE_SPACE_RESERVE + 1_000);
        volume("roomy").write_all(&[1; 1_000]).unwrap();
        assert_eq!(shared.take_failure(), None);
        drop(roomy);
        let _space = test_space::set(FREE_SPACE_RESERVE);
        assert!(volume("full").write(&[1]).is_err());
        assert_eq!(
            shared.take_failure(),
            Some(ArchiveError::InsufficientSpace {
                available: FREE_SPACE_RESERVE,
                needed: None,
                reserve: FREE_SPACE_RESERVE,
            })
        );
    }
}
