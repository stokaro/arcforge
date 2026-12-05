//! Recovery data of RAR archives (#83): recovery volumes written with a new
//! RAR 5 volume set, a set's missing or damaged volumes rebuilt from its
//! recovery volumes, and an archive repaired from its recovery record.
//!
//! All three use rars, which reads and writes recovery data a stripe of
//! bytes at a time, so none of them holds a volume or an archive whole, with
//! two exceptions in the repair: an archive that does not open, repaired
//! from the RAR 5 record found in its bytes, and a RAR 5 archive that ends
//! at its recovery record, whose end-of-archive header is framed from the
//! repaired bytes. rars reads those whole and holds the repaired copy too.
//! None has a size or time limit. Each reports progress and stops when the
//! user cancels, and stops while the output's volume still has its
//! free-space reserve.
//!
//! Rebuilding and repairing are operations the user starts. Neither changes
//! a file it reads: every volume it rebuilds and every repaired copy is
//! written into a private stage beside the chosen destination, checked
//! there, and only then given its name, never replacing a file. A failure
//! or a cancellation leaves the stage removed and nothing else changed.
//!
//! A rebuilt volume is checked by checking the set again with it, against
//! what the recovery volumes record of every volume: in a RAR 5 set its
//! length and CRC32, in a RAR 3 set its end block, which records the CRC32
//! of the bytes before it. A repaired copy is checked by repairing it again
//! into nothing: its recovery record must find nothing left to repair.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use rars::volume_name::{self, VolumeNaming};
use rars::volume_recovery::{
    RecoveryFormat, RecoveryOutput, RecoveryProgress, RecoveryVolume, VolumeReader, VolumeState,
    check_recovery_set, rebuild_volumes, write_rev5_volumes,
};
use rars::{Archive, ArchiveReadOptions, ArchiveReader, ReadCancellation};
use serde::Serialize;

use super::super::destination::DestinationParent;
use super::super::free_space::{self, SpaceChecked, SpaceWatch};
use super::super::provider::StagingZip;
use super::super::source::{
    FileKey, PartFile, Parts, SidecarKind, SidecarPolicy, SidecarReference, SidecarResolver,
    TraversalBudget, TraversalLimits,
};
use super::super::{ArchiveError, ArchivePassword, CancellationToken, WorkPhase, WorkProgressSink};
use super::map_error;

/// The most volumes a set with RAR 5 recovery volumes has, data and
/// recovery volumes together.
const REV5_MAX_VOLUMES: usize = 65_535;

/// What progress reports count: whole MiB, so a large set reports the
/// same way as a small one.
const MIB: u64 = 1 << 20;

fn mib(bytes: u64) -> u64 {
    bytes.div_ceil(MIB)
}

/// Stops rars when the user cancels, or once the output's volume has no
/// more than its free-space reserve left, and passes its progress on.
struct Progress<'a> {
    cancel: &'a CancellationToken,
    space: Option<&'a SpaceWatch>,
    report: RefCell<&'a mut dyn FnMut(u64, u64)>,
}

impl RecoveryProgress for Progress<'_> {
    fn report(&self, done: u64, total: u64) {
        if let Ok(mut report) = self.report.try_borrow_mut() {
            report(done, total);
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.space.is_some_and(SpaceWatch::exhausted)
    }
}

/// A file being written in the stage, keeping its volume's free-space
/// reserve. rars sees only a generic I/O error, so a shortage is kept for
/// the caller.
struct StagedOutput {
    file: SpaceChecked<File>,
    failure: Option<ArchiveError>,
}

impl StagedOutput {
    fn new(file: File) -> Self {
        Self {
            file: SpaceChecked::new(file),
            failure: None,
        }
    }

    fn keep(&mut self, error: io::Error) -> io::Error {
        if error
            .get_ref()
            .is_some_and(|inner| inner.is::<ArchiveError>())
        {
            let message = error.to_string();
            self.failure.get_or_insert(ArchiveError::from(error));
            io::Error::other(message)
        } else {
            error
        }
    }
}

impl Write for StagedOutput {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.file.write(buffer).map_err(|error| self.keep(error))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Read for StagedOutput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.get_mut().read(buffer)
    }
}

impl Seek for StagedOutput {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

impl RecoveryOutput for StagedOutput {
    fn set_len(&mut self, len: u64) -> io::Result<()> {
        self.file.get_mut().set_len(len)
    }
}

/// The error a rars pass ended with, in the order that explains it best: a
/// write that ran short of space or failed, a source that changed or could
/// not be read, the reserve, Cancel, and only then rars's own.
fn pass_error(
    error: rars::Error,
    kept: impl IntoIterator<Item = Option<ArchiveError>>,
    space: Option<&SpaceWatch>,
    cancel: &CancellationToken,
) -> ArchiveError {
    if let Some(kept) = kept.into_iter().flatten().next() {
        return kept;
    }
    if let Some(shortage) = space.and_then(SpaceWatch::take_failure) {
        return shortage;
    }
    if cancel.is_cancelled() {
        return ArchiveError::Cancelled;
    }
    map_error(&error, None)
}

// ---------------------------------------------------------------------------
// Recovery volumes for a new set.

/// The volumes of a new set in the stage, read by their place in it. At
/// most [`super::super::source::MAX_OPEN_PARTS`] are open at once; each
/// one opened again must be the file that was written.
pub(super) struct StagedVolumes<'s, 'a> {
    staging: &'s StagingZip<'a>,
    volumes: Vec<(PathBuf, FileKey)>,
    open: Vec<(usize, File)>,
    failure: Option<ArchiveError>,
}

impl<'s, 'a> StagedVolumes<'s, 'a> {
    pub(super) fn new(staging: &'s StagingZip<'a>, volumes: Vec<(PathBuf, FileKey)>) -> Self {
        Self {
            staging,
            volumes,
            open: Vec::new(),
            failure: None,
        }
    }

    fn file(&mut self, volume: usize) -> Result<&mut File, ArchiveError> {
        if let Some(at) = self.open.iter().position(|(index, _)| *index == volume) {
            let held = self.open.remove(at);
            self.open.push(held);
        } else {
            let (name, key) = self
                .volumes
                .get(volume)
                .ok_or_else(|| ArchiveError::Io("rars read a volume the set lacks".into()))?;
            let file = self.staging.open_named(name)?;
            if FileKey::of(&file)? != *key {
                return Err(ArchiveError::DestinationChanged);
            }
            if self.open.len() >= super::super::source::MAX_OPEN_PARTS {
                self.open.remove(0);
            }
            self.open.push((volume, file));
        }
        Ok(&mut self.open.last_mut().expect("just pushed").1)
    }
}

impl VolumeReader for StagedVolumes<'_, '_> {
    fn read_at(&mut self, volume: usize, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let result = self.file(volume).and_then(|file| {
            file.seek(SeekFrom::Start(offset))?;
            Ok(file.read(buf)?)
        });
        result.map_err(|error| {
            let message = error.to_string();
            self.failure.get_or_insert(error);
            io::Error::other(message)
        })
    }
}

/// The names of `count` recovery volumes for a set whose first volume is
/// `first`: `name.part01.rev` on, as wide as the volumes' numbers, as RAR
/// names them.
pub(super) fn recovery_volume_names(first: &Path, count: usize) -> Option<Vec<PathBuf>> {
    let width = volume_name::part_width(first)?;
    (0..count)
        .map(|index| {
            volume_name::part_style(first, index, width).map(|path| path.with_extension("rev"))
        })
        .collect()
}

/// Write `count` RAR 5 recovery volumes named `names` into the stage for
/// the staged set `volumes` (each one's name, identity and length), read
/// them back and check that each records the set as it is staged. Returns
/// each one's name and identity, in order. `progress` gets the bytes read
/// and the bytes there are to read.
pub(super) fn write_recovery_volumes(
    staging: &StagingZip<'_>,
    volumes: &[(PathBuf, FileKey, u64)],
    names: &[PathBuf],
    space: &SpaceWatch,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<(PathBuf, FileKey)>, ArchiveError> {
    if volumes.len() + names.len() > REV5_MAX_VOLUMES {
        return Err(ArchiveError::Unsupported(format!(
            "a set of {} volumes can have at most {} recovery volumes; choose fewer, or larger volumes",
            volumes.len(),
            REV5_MAX_VOLUMES.saturating_sub(volumes.len())
        )));
    }
    let sizes: Vec<u64> = volumes.iter().map(|(_, _, length)| *length).collect();
    let mut reader = StagedVolumes::new(
        staging,
        volumes
            .iter()
            .map(|(name, key, _)| (name.clone(), *key))
            .collect(),
    );
    let mut outputs = names
        .iter()
        .map(|name| staging.create_named(name).map(StagedOutput::new))
        .collect::<Result<Vec<_>, _>>()?;
    let watch = Progress {
        cancel,
        space: Some(space),
        report: RefCell::new(progress),
    };
    let written = {
        let mut targets: Vec<&mut dyn RecoveryOutput> = outputs
            .iter_mut()
            .map(|output| output as &mut dyn RecoveryOutput)
            .collect();
        write_rev5_volumes(&mut reader, &sizes, &mut targets, &watch)
    };
    let table = written.map_err(|error| {
        pass_error(
            error,
            std::iter::once(reader.failure.take())
                .chain(outputs.iter_mut().map(|output| output.failure.take())),
            Some(space),
            cancel,
        )
    })?;
    cancel.check()?;
    let count = outputs.len();
    let mut staged = Vec::with_capacity(count);
    for (index, (output, name)) in outputs.into_iter().zip(names).enumerate() {
        let file = output.file.finish()?;
        crate::durable::sync_in_turn(&file, index + 1 == count)?;
        staged.push((name.clone(), FileKey::of(&file)?, file.metadata()?.len()));
    }
    // Read back: each one's own checksum, and the set it records.
    let mut back = StagedVolumes::new(
        staging,
        staged
            .iter()
            .map(|(name, key, _)| (name.clone(), *key))
            .collect(),
    );
    for (index, (name, _, length)) in staged.iter().enumerate() {
        let volume = RecoveryVolume::read(&mut back, index, *length, &()).map_err(|error| {
            back.failure.take().unwrap_or_else(|| {
                ArchiveError::InvalidArchive(format!(
                    "the written recovery volume “{}” does not read back: {error}",
                    name.display()
                ))
            })
        })?;
        if volume.format != RecoveryFormat::Rar5
            || volume.data_count != volumes.len()
            || volume.recovery_count != count
            || volume.recovery_index != index
            || volume.data_volumes != table
        {
            return Err(ArchiveError::InvalidArchive(format!(
                "the written recovery volume “{}” does not record the set as it was written",
                name.display()
            )));
        }
    }
    Ok(staged
        .into_iter()
        .map(|(name, key, _)| (name, key))
        .collect())
}

// ---------------------------------------------------------------------------
// Finding a set and checking it against its recovery volumes.

/// What a check found one data volume to be.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeCondition {
    /// As the set's recovery volumes record it.
    Intact,
    /// Not in the folder.
    Missing,
    /// In the folder, but not as the recovery volumes record it.
    Damaged,
}

impl VolumeCondition {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Intact => "Intact",
            Self::Missing => "Missing",
            Self::Damaged => "Damaged",
        }
    }
}

/// One data volume of a checked set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckedVolume {
    /// Where the volume is, or would be when it is missing. JSON gives it
    /// as a display path and its native bytes.
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub path: PathBuf,
    pub condition: VolumeCondition,
}

/// One recovery volume beside a checked set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckedRecoveryVolume {
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub path: PathBuf,
    /// Whether its own checksum matched, so a rebuild can use it.
    pub usable: bool,
    /// Why it cannot be used, when it cannot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// A RAR volume set checked against its recovery volumes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VolumeSetCheck {
    /// `rar5` for RAR 5 recovery volumes, `rar3` for those of a RAR 2.9 to
    /// 4 set.
    pub format: &'static str,
    /// Every data volume of the set, in order.
    pub volumes: Vec<CheckedVolume>,
    /// The recovery volumes of the set beside it, usable or not.
    pub recovery_volumes: Vec<CheckedRecoveryVolume>,
    /// Whether the usable recovery volumes can rebuild every missing and
    /// damaged volume: each one rebuilds one volume.
    pub can_rebuild: bool,
}

impl VolumeSetCheck {
    /// The volumes a rebuild writes: the missing and the damaged ones.
    pub fn to_rebuild(&self) -> impl Iterator<Item = &CheckedVolume> {
        self.volumes
            .iter()
            .filter(|volume| volume.condition != VolumeCondition::Intact)
    }

    pub fn usable_recovery_volumes(&self) -> usize {
        self.recovery_volumes
            .iter()
            .filter(|volume| volume.usable)
            .count()
    }

    fn count(&self, condition: VolumeCondition) -> usize {
        self.volumes
            .iter()
            .filter(|volume| volume.condition == condition)
            .count()
    }

    /// One sentence on what the check found, for the CLI and the desktop.
    pub fn summary(&self) -> String {
        let missing = self.count(VolumeCondition::Missing);
        let damaged = self.count(VolumeCondition::Damaged);
        let usable = self.usable_recovery_volumes();
        let volumes = counted(self.volumes.len(), "volume", "volumes");
        let recovery = format!(
            "{usable} of {} usable",
            counted(
                self.recovery_volumes.len(),
                "recovery volume",
                "recovery volumes"
            )
        );
        match (missing, damaged) {
            (0, 0) => format!("All {volumes} are intact; {recovery}."),
            _ => {
                let mut problems = Vec::new();
                if missing > 0 {
                    problems.push(format!("{missing} missing"));
                }
                if damaged > 0 {
                    problems.push(format!("{damaged} damaged"));
                }
                let verdict = if self.can_rebuild {
                    "ArcForge can rebuild them"
                } else {
                    "too few to rebuild them, as each rebuilds one volume"
                };
                format!(
                    "Of {volumes}, {}; {recovery}, {verdict}.",
                    problems.join(" and ")
                )
            }
        }
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// How the files of a set are named: `name.partN.rar` and `name.partN.rev`,
/// or `name.rar`, `name.r00` on and `nameN.rev`, as RAR names them. `base`
/// is matched without regard to ASCII case, as RAR matches names.
#[derive(Clone, Debug, Eq, PartialEq)]
struct SetKey {
    base: Vec<u8>,
    naming: VolumeNaming,
}

impl SetKey {
    fn matches(&self, base: &[u8], naming: VolumeNaming) -> bool {
        self.naming == naming && self.base.eq_ignore_ascii_case(base)
    }
}

fn native_bytes(name: &OsStr) -> Option<Vec<u8>> {
    rars::filename::native_bytes(name).ok().map(<[u8]>::to_vec)
}

fn native_name(bytes: &[u8]) -> Option<OsString> {
    rars::filename::native_string(bytes).ok()
}

/// The sets a recovery volume named `name` may belong to, each with the
/// number width its name shows: `name.partN.rev` is a volume of the set of
/// `name.partN.rar`; `nameN.rev` of `name.rar`, `name.r00` on, where any of
/// the trailing digits may be the number; and RAR 3.0's
/// `name.partV_R_F.rev` or `nameV_R_F.rev` as the name without `_R_F`.
fn recovery_sets(name: &OsStr) -> Vec<(SetKey, Option<usize>)> {
    let Some(bytes) = native_bytes(name) else {
        return Vec::new();
    };
    let Some(stem) = bytes
        .len()
        .checked_sub(4)
        .filter(|&start| bytes[start..].eq_ignore_ascii_case(b".rev"))
        .map(|start| &bytes[..start])
    else {
        return Vec::new();
    };
    let mut stems = vec![stem];
    if let Some(prefix) = old_style_prefix(stem) {
        stems.push(prefix);
    }
    let mut sets = Vec::new();
    for stem in stems {
        let mut volume = stem.to_vec();
        volume.extend_from_slice(b".rar");
        if let Some(parsed) = native_name(&volume).as_deref().and_then(|name| {
            volume_name::parse(Path::new(name)).map(|parsed| {
                (
                    parsed.base.to_vec(),
                    parsed.naming,
                    parsed.index,
                    parsed.width,
                )
            })
        }) && parsed.1 == VolumeNaming::Part
            && parsed.2.is_some()
        {
            sets.push((
                SetKey {
                    base: parsed.0,
                    naming: VolumeNaming::Part,
                },
                Some(parsed.3),
            ));
        }
        let digits = stem
            .iter()
            .rev()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        for cut in 1..=digits {
            let base = &stem[..stem.len() - cut];
            if !base.is_empty() {
                sets.push((
                    SetKey {
                        base: base.to_vec(),
                        naming: VolumeNaming::Old,
                    },
                    None,
                ));
            }
        }
    }
    sets
}

/// `stem` without RAR 3.0's `_R_F`, when it ends in `V_R_F`: three numbers
/// from 1 to 255.
fn old_style_prefix(stem: &[u8]) -> Option<&[u8]> {
    old_style_numbers(stem).map(|(prefix, _)| prefix)
}

/// The data volumes, the recovery volumes and one recovery volume's place
/// from 0, as RAR 3.0's `V_R_F` names give them.
type OldStyleNumbers = (usize, usize, usize);

/// RAR 3.0's `V_R_F` at the end of `stem`: the stem up to and with `V`,
/// and its numbers.
fn old_style_numbers(stem: &[u8]) -> Option<(&[u8], OldStyleNumbers)> {
    let mut rest = stem;
    let mut numbers = [0_usize; 3];
    for (place, slot) in numbers.iter_mut().enumerate().rev() {
        let digits = rest
            .iter()
            .rev()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digits == 0 || digits > 3 {
            return None;
        }
        let at = rest.len() - digits;
        let value: usize = std::str::from_utf8(&rest[at..]).ok()?.parse().ok()?;
        if !(1..=255).contains(&value) {
            return None;
        }
        *slot = value;
        if place > 0 {
            rest = rest[..at].strip_suffix(b"_")?;
        } else {
            return Some((
                &stem[..at + digits],
                (numbers[0], numbers[1], numbers[2] - 1),
            ));
        }
    }
    None
}

/// The files of a set found beside the file the user chose.
struct FoundSet {
    parts: Arc<Parts>,
    folder: PathBuf,
    key: SetKey,
    /// The width of the set's part numbers, when its names show one.
    width: Option<usize>,
    /// The data volumes in the folder, by their place in the set.
    data: BTreeMap<usize, Arc<PartFile>>,
    /// The recovery volumes in the folder.
    recovery: Vec<Arc<PartFile>>,
}

fn budget(cancel: &CancellationToken) -> TraversalBudget {
    TraversalBudget::new(
        TraversalLimits {
            time_limit: Duration::MAX,
            ..TraversalLimits::default()
        },
        cancel,
    )
}

/// Find the set that `selected`, a volume or a recovery volume, belongs to,
/// and its files in the same folder.
fn find_set(selected: &Path, budget: &TraversalBudget) -> Result<FoundSet, ArchiveError> {
    let name = selected
        .file_name()
        .ok_or_else(|| ArchiveError::InvalidDestination("choose a file, not a folder".into()))?;
    let folder = selected
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let resolver = Arc::new(SidecarResolver::new(SidecarPolicy::siblings_of(selected)));
    let mut names = resolver.names(budget)?;
    names.sort();
    let volume_key = |name: &OsStr| {
        volume_name::parse(Path::new(name)).and_then(|parsed| {
            let index = parsed.index?;
            (!parsed.self_extracting || index == 0).then(|| {
                (
                    SetKey {
                        base: parsed.base.to_vec(),
                        naming: parsed.naming,
                    },
                    index,
                    (parsed.naming == VolumeNaming::Part).then_some(parsed.width),
                )
            })
        })
    };
    let candidates: Vec<(SetKey, Option<usize>)> = match volume_key(name) {
        Some((key, _, width)) => vec![(key, width)],
        None => recovery_sets(name),
    };
    if candidates.is_empty() {
        return Err(ArchiveError::Unsupported(format!(
            "“{}” is not named as a volume of a RAR set or as one of its recovery volumes (.rev)",
            selected.display()
        )));
    }
    // The set whose volumes are in the folder; of several, the one with
    // the most.
    let volumes_of = |key: &SetKey, width: Option<usize>| {
        names
            .iter()
            .filter(|name| {
                volume_key(name).is_some_and(|(found, _, found_width)| {
                    found.matches(&key.base, key.naming)
                        && (width.is_none() || found_width == width)
                })
            })
            .count()
    };
    let (key, width) = candidates
        .iter()
        .max_by_key(|(key, width)| (volumes_of(key, *width), key.naming == VolumeNaming::Part))
        .cloned()
        .expect("not empty");
    let parts = Parts::new(Arc::clone(&resolver), Arc::new(AtomicU64::new(0)), budget);
    let mut chain = Vec::new();
    let mut data = BTreeMap::new();
    let mut recovery = Vec::new();
    let mut width = width;
    for found in &names {
        budget.check()?;
        let is_recovery = recovery_sets(found).iter().any(|(set, set_width)| {
            set.matches(&key.base, key.naming) && (width.is_none() || set_width == &width)
        });
        let as_volume = volume_key(found).filter(|(set, _, found_width)| {
            set.matches(&key.base, key.naming) && (width.is_none() || *found_width == width)
        });
        if !is_recovery && as_volume.is_none() {
            continue;
        }
        let index = as_volume.as_ref().map_or(0, |(_, index, _)| *index);
        let file = parts.resolve(
            SidecarKind::Volume {
                index: index as u64,
            },
            SidecarReference::Derived(found.clone()),
            &chain,
            budget,
        )?;
        chain.push(file.key());
        if let Some((_, index, found_width)) = as_volume {
            width = width.or(found_width);
            data.entry(index).or_insert(file);
        } else {
            recovery.push(file);
        }
    }
    Ok(FoundSet {
        parts,
        folder,
        key,
        width,
        data,
        recovery,
    })
}

/// Reads the files of a set by their place: data volumes by their place in
/// the set, recovery volumes by their place in the list found.
struct FoundFiles {
    files: Vec<Option<Arc<PartFile>>>,
    failure: Option<ArchiveError>,
}

impl VolumeReader for FoundFiles {
    fn read_at(&mut self, volume: usize, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let result = match self.files.get(volume) {
            Some(Some(file)) => file.read_at(offset, buf),
            _ => Err(ArchiveError::Io("rars read a file the set lacks".into())),
        };
        result.map_err(|error| {
            let message = error.to_string();
            self.failure.get_or_insert(error);
            io::Error::other(message)
        })
    }
}

/// A set found and checked, ready to rebuild.
struct Checked {
    found: FoundSet,
    set: rars::volume_recovery::RecoverySet,
    report: VolumeSetCheck,
    /// The recovery volumes usable, read by their place in this list.
    recovery: FoundFiles,
    /// The data volumes, by their place in the set.
    data: FoundFiles,
}

/// The name volume `index` of the set has, or would have.
fn volume_path(found: &FoundSet, index: usize) -> Result<PathBuf, ArchiveError> {
    if let Some(file) = found.data.get(&index) {
        return Ok(file.path().to_path_buf());
    }
    let no_name = || {
        ArchiveError::Unsupported(format!(
            "volume {} of the set has no name RAR would give it",
            index + 1
        ))
    };
    let base = native_name(&found.key.base).ok_or_else(no_name)?;
    let mut first = found.folder.join(base);
    match found.key.naming {
        VolumeNaming::Part => {
            let width = found.width.unwrap_or(1);
            let mut name = first.into_os_string();
            name.push(".part1.rar");
            first = PathBuf::from(name);
            volume_name::part_style(&first, index, width).ok_or_else(no_name)
        }
        VolumeNaming::Old => {
            // The first volume's own name keeps its case for the rest.
            let first = found
                .data
                .get(&0)
                .map(|file| file.path().to_path_buf())
                .unwrap_or_else(|| {
                    let mut name = first.clone().into_os_string();
                    name.push(".rar");
                    PathBuf::from(name)
                });
            volume_name::old_style(&first, index).ok_or_else(no_name)
        }
    }
}

fn check_found(
    found: FoundSet,
    selected: &Path,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<Checked, ArchiveError> {
    // Each recovery volume's own checksum, which reads it whole.
    let mut recovery_files = FoundFiles {
        files: found.recovery.iter().cloned().map(Some).collect(),
        failure: None,
    };
    let recovery_total: u64 = found.recovery.iter().map(|file| file.len()).sum();
    let mut read_before = 0_u64;
    let mut usable = Vec::new();
    let mut listed = Vec::new();
    for (index, file) in found.recovery.iter().enumerate() {
        cancel.check()?;
        let mut report = |done: u64, _total: u64| {
            progress.step(
                WorkPhase::Checking,
                mib(read_before + done),
                mib(recovery_total),
                read_before + done,
            );
        };
        let watch = Progress {
            cancel,
            space: None,
            report: RefCell::new(&mut report),
        };
        let read = match RecoveryVolume::read(&mut recovery_files, index, file.len(), &watch) {
            Ok(volume) => Ok(volume),
            Err(error) if error.kind() == rars::ErrorKind::Cancelled => {
                Err(ArchiveError::Cancelled)
            }
            // A file that could not be read, or changed, stops the check.
            Err(_) if recovery_files.failure.is_some() => {
                Err(recovery_files.failure.take().expect("checked"))
            }
            Err(error) => {
                old_style(&mut recovery_files, index, file, &watch).ok_or_else(|| problem(&error))
            }
        };
        if let Some(failure) = recovery_files.failure.take() {
            return Err(failure);
        }
        read_before += file.len();
        cancel.check()?;
        match read {
            Ok(volume) => {
                usable.push(volume);
                listed.push(CheckedRecoveryVolume {
                    path: file.path().to_path_buf(),
                    usable: true,
                    problem: None,
                });
            }
            Err(ArchiveError::InvalidArchive(problem)) => listed.push(CheckedRecoveryVolume {
                path: file.path().to_path_buf(),
                usable: false,
                problem: Some(problem),
            }),
            Err(other) => return Err(other),
        }
    }
    if found.recovery.is_empty() {
        return Err(ArchiveError::Unsupported(format!(
            "no recovery volumes (.rev) of the set of “{}” are beside it",
            selected.display()
        )));
    }
    // The set the chosen recovery volume belongs to, or the one most of
    // them belong to.
    let chosen = found
        .recovery
        .iter()
        .position(|file| file.path() == selected)
        .and_then(|at| usable.iter().find(|volume| volume.source == at));
    let set_of = |volume: &RecoveryVolume| {
        (
            volume.format,
            volume.data_count,
            volume.recovery_count,
            volume.payload_len,
            volume.crc32.is_some(),
            volume.data_volumes.clone(),
        )
    };
    let mut groups: Vec<(_, Vec<RecoveryVolume>)> = Vec::new();
    for volume in &usable {
        let identity = set_of(volume);
        match groups.iter_mut().find(|(group, _)| *group == identity) {
            Some((_, members)) => members.push(volume.clone()),
            None => groups.push((identity, vec![volume.clone()])),
        }
    }
    let group = match chosen {
        Some(chosen) => {
            let identity = set_of(chosen);
            groups
                .into_iter()
                .find(|(group, _)| *group == identity)
                .map(|(_, members)| members)
        }
        None => {
            groups.sort_by_key(|(_, members)| std::cmp::Reverse(members.len()));
            if groups.len() > 1 && groups[0].1.len() == groups[1].1.len() {
                return Err(ArchiveError::Unsupported(
                    "recovery volumes of more than one set are beside it; choose one of the set's recovery volumes".into(),
                ));
            }
            groups.into_iter().next().map(|(_, members)| members)
        }
    };
    let Some(mut group) = group else {
        return Err(ArchiveError::InvalidArchive(
            "every recovery volume of the set is damaged".into(),
        ));
    };
    // Recovery volumes of another set beside this one cannot be used.
    for entry in &mut listed {
        let in_group = found
            .recovery
            .iter()
            .position(|file| file.path() == entry.path)
            .is_some_and(|at| group.iter().any(|volume| volume.source == at));
        if entry.usable && !in_group {
            entry.usable = false;
            entry.problem = Some("belongs to another set".into());
        }
    }
    // A recovery volume given twice, as under two names, is used once.
    group.sort_by_key(|volume| volume.recovery_index);
    group.dedup_by_key(|volume| volume.recovery_index);
    let data_count = group[0].data_count;
    let mut data_files: Vec<Option<Arc<PartFile>>> = vec![None; data_count];
    for (index, file) in &found.data {
        if let Some(slot) = data_files.get_mut(*index) {
            *slot = Some(Arc::clone(file));
        }
    }
    let lengths: Vec<Option<u64>> = data_files
        .iter()
        .map(|file| file.as_ref().map(|file| file.len()))
        .collect();
    let data_total: u64 = lengths.iter().flatten().sum();
    let mut data = FoundFiles {
        files: data_files,
        failure: None,
    };
    let mut report = |done: u64, _total: u64| {
        progress.step(WorkPhase::Checking, mib(done), mib(data_total), done);
    };
    let watch = Progress {
        cancel,
        space: None,
        report: RefCell::new(&mut report),
    };
    let set = check_recovery_set(group, &mut data, &lengths, &watch)
        .map_err(|error| pass_error(error, [data.failure.take()], None, cancel))?;
    let volumes = set
        .data
        .iter()
        .enumerate()
        .map(|(index, state)| {
            Ok(CheckedVolume {
                path: volume_path(&found, index)?,
                condition: match state {
                    VolumeState::Intact => VolumeCondition::Intact,
                    VolumeState::Missing => VolumeCondition::Missing,
                    _ => VolumeCondition::Damaged,
                },
            })
        })
        .collect::<Result<Vec<_>, ArchiveError>>()?;
    let report = VolumeSetCheck {
        format: match set.format {
            RecoveryFormat::Rar3 => "rar3",
            _ => "rar5",
        },
        volumes,
        recovery_volumes: listed,
        can_rebuild: set.can_rebuild(),
    };
    Ok(Checked {
        found,
        set,
        report,
        recovery: recovery_files,
        data,
    })
}

/// Why a recovery volume cannot be used.
fn problem(error: &rars::Error) -> ArchiveError {
    ArchiveError::InvalidArchive(match error.root_cause() {
        rars::Error::Crc32Mismatch { .. } => "damaged: its checksum does not match".into(),
        other => format!("not a usable recovery volume: {other}"),
    })
}

/// A RAR 3.0 recovery volume, which records nothing of itself: its name
/// gives its numbers.
fn old_style(
    files: &mut FoundFiles,
    index: usize,
    file: &PartFile,
    progress: &Progress<'_>,
) -> Option<RecoveryVolume> {
    let name = native_bytes(file.path().file_name()?)?;
    let stem = name.get(..name.len().checked_sub(4)?)?;
    let (_, numbers) = old_style_numbers(stem)?;
    RecoveryVolume::old_style(files, index, file.len(), numbers, progress).ok()
}

/// Check the RAR volume set that `path`, one of its volumes or recovery
/// volumes, belongs to against the recovery volumes beside it, and say
/// which volumes are missing or damaged and whether they can be rebuilt.
/// Reads every file of the set; writes nothing.
pub fn check_rar_volume_set(
    path: &Path,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<VolumeSetCheck, ArchiveError> {
    let budget = budget(cancel);
    let found = find_set(path, &budget)?;
    let checked = check_found(found, path, cancel, progress)?;
    checked.found.parts.check_unchanged()?;
    Ok(checked.report)
}

/// What a rebuild found and wrote.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RebuildReport {
    pub check: VolumeSetCheck,
    /// The volumes written, in order; none when every volume was intact.
    #[serde(serialize_with = "super::super::inventory::native_paths")]
    pub written: Vec<PathBuf>,
    pub bytes: u64,
    pub post_commit_warnings: Vec<String>,
}

/// Rebuild the missing and damaged volumes of the RAR volume set that
/// `path` belongs to from its recovery volumes, into `folder` under the
/// names the volumes have in the set. Nothing in the set is changed: a
/// damaged volume stays as it is, so it is rebuilt into another folder, as
/// a file is never replaced. Every rebuilt volume is checked as the check
/// checks a volume before any of them appears in `folder`.
pub fn rebuild_rar_volume_set(
    path: &Path,
    folder: &Path,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<RebuildReport, ArchiveError> {
    let budget = budget(cancel);
    let found = find_set(path, &budget)?;
    let mut checked = check_found(found, path, cancel, progress)?;
    let rebuilt = checked.set.rebuilt();
    if rebuilt.is_empty() {
        checked.found.parts.check_unchanged()?;
        return Ok(RebuildReport {
            check: checked.report,
            written: Vec::new(),
            bytes: 0,
            post_commit_warnings: Vec::new(),
        });
    }
    if !checked.report.can_rebuild {
        return Err(ArchiveError::InvalidArchive(format!(
            "{} {} missing or damaged, and {} usable recovery {} can rebuild only as many volumes as there are recovery volumes",
            counted(rebuilt.len(), "volume", "volumes"),
            if rebuilt.len() == 1 { "is" } else { "are" },
            checked.report.usable_recovery_volumes(),
            if checked.report.usable_recovery_volumes() == 1 {
                "volume"
            } else {
                "volumes"
            },
        )));
    }
    let names: Vec<OsString> = rebuilt
        .iter()
        .map(|&index| {
            checked.report.volumes[index]
                .path
                .file_name()
                .map(OsStr::to_owned)
                .ok_or_else(|| ArchiveError::InvalidDestination("a volume has no name".into()))
        })
        .collect::<Result<_, _>>()?;
    let target = DestinationParent::open_file(
        &folder.join(&names[0]),
        "choose an existing folder for the rebuilt volumes",
    )?;
    for name in &names {
        target.refuse_stage_name(name)?;
        match target.parent.symlink_metadata(name) {
            Ok(_) => {
                return Err(ArchiveError::DestinationExists(
                    target.parent_path.join(name).to_string_lossy().into_owned(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    let total: u64 = rebuilt
        .iter()
        .map(|&index| checked.set.rebuilt_len(index))
        .sum();
    free_space::check_needed(free_space::volume_space(&target.parent), total)?;
    let staging = StagingZip::new(&target)?;
    let space = SpaceWatch::new(&target.parent)?;
    let mut outputs = names
        .iter()
        .map(|name| staging.create_named(Path::new(name)).map(StagedOutput::new))
        .collect::<Result<Vec<_>, _>>()?;
    let mut report = |done: u64, all: u64| {
        progress.step(WorkPhase::Writing, mib(done), mib(all), done);
    };
    let watch = Progress {
        cancel,
        space: Some(&space),
        report: RefCell::new(&mut report),
    };
    let written = {
        let mut targets: Vec<&mut dyn RecoveryOutput> = outputs
            .iter_mut()
            .map(|output| output as &mut dyn RecoveryOutput)
            .collect();
        rebuild_volumes(
            &checked.set,
            &mut checked.data,
            &mut checked.recovery,
            &mut targets,
            &watch,
        )
    };
    let lengths = written.map_err(|error| {
        pass_error(
            error,
            [checked.data.failure.take(), checked.recovery.failure.take()]
                .into_iter()
                .chain(outputs.iter_mut().map(|output| output.failure.take())),
            Some(&space),
            cancel,
        )
    })?;
    if let Some(shortage) = space.take_failure() {
        return Err(shortage);
    }
    cancel.check()?;
    let mut staged = Vec::with_capacity(names.len());
    for (place, (output, name)) in outputs.into_iter().zip(&names).enumerate() {
        let file = output.file.finish()?;
        crate::durable::sync_in_turn(&file, place + 1 == names.len())?;
        let length = file.metadata()?.len();
        if length != lengths[place] {
            return Err(ArchiveError::DestinationChanged);
        }
        staged.push((PathBuf::from(name), FileKey::of(&file)?, length));
    }
    // Check the set again with the staged volumes in their places: each
    // must now be as the recovery volumes record it.
    let mut again: Vec<Option<StagedFile>> = (0..checked.set.data_count).map(|_| None).collect();
    let mut again_lengths = vec![None; checked.set.data_count];
    for (&index, (name, key, length)) in rebuilt.iter().zip(&staged) {
        again[index] = Some(StagedFile {
            path: staging.named_path(name),
            key: *key,
        });
        again_lengths[index] = Some(*length);
    }
    let mut back = StagedFiles {
        staging: &staging,
        files: again,
        failure: None,
    };
    let mut report = |done: u64, _all: u64| {
        progress.step(WorkPhase::CheckingWritten, mib(done), mib(total), done);
    };
    let watch = Progress {
        cancel,
        space: None,
        report: RefCell::new(&mut report),
    };
    let rechecked = check_recovery_set(
        checked.set.recovery.clone(),
        &mut back,
        &again_lengths,
        &watch,
    )
    .map_err(|error| pass_error(error, [back.failure.take()], None, cancel))?;
    if let Some(&index) = rebuilt
        .iter()
        .find(|&&index| rechecked.data[index] != VolumeState::Intact)
    {
        return Err(ArchiveError::InvalidArchive(format!(
            "the rebuilt “{}” does not match what the recovery volumes record of it",
            checked.report.volumes[index].path.display()
        )));
    }
    checked.found.parts.check_unchanged()?;
    cancel.check()?;
    let linked: Vec<(PathBuf, FileKey)> = staged
        .iter()
        .map(|(name, key, _)| (name.clone(), *key))
        .collect();
    staging.publish_all(&linked)?;
    let warning = target.sync_parent().err().map(|error| {
        format!(
            "the rebuilt volumes are published, but flushing their folder entries failed: {error}"
        )
    });
    drop(staging);
    Ok(RebuildReport {
        check: checked.report,
        written: names
            .iter()
            .map(|name| target.parent_path.join(name))
            .collect(),
        bytes: staged.iter().map(|(_, _, length)| length).sum(),
        post_commit_warnings: warning.into_iter().collect(),
    })
}

struct StagedFile {
    path: PathBuf,
    key: FileKey,
}

/// Rebuilt volumes in the stage, read back by their place in the set.
struct StagedFiles<'s, 'a> {
    staging: &'s StagingZip<'a>,
    files: Vec<Option<StagedFile>>,
    failure: Option<ArchiveError>,
}

impl VolumeReader for StagedFiles<'_, '_> {
    fn read_at(&mut self, volume: usize, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let result = (|| {
            let staged = self
                .files
                .get(volume)
                .and_then(Option::as_ref)
                .ok_or_else(|| ArchiveError::Io("rars read a volume it did not rebuild".into()))?;
            let name = staged
                .path
                .file_name()
                .ok_or_else(|| ArchiveError::Io("a staged volume has no name".into()))?;
            let mut file = self.staging.open_named(Path::new(name))?;
            if FileKey::of(&file)? != staged.key {
                return Err(ArchiveError::DestinationChanged);
            }
            file.seek(SeekFrom::Start(offset))?;
            Ok(file.read(buf)?)
        })();
        result.map_err(|error| {
            let message = error.to_string();
            self.failure.get_or_insert(error);
            io::Error::other(message)
        })
    }
}

// ---------------------------------------------------------------------------
// Repair from a recovery record.

/// What a repair from a recovery record wrote.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RepairReport {
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub source: PathBuf,
    #[serde(serialize_with = "super::super::inventory::native_path")]
    pub destination: PathBuf,
    pub bytes: u64,
    /// Whether the recovery record found damage and repaired it.
    pub data_repaired: bool,
    /// Whether a damaged recovery record was written again.
    pub recovery_record_rebuilt: bool,
    /// Whether the end of the archive was written again.
    pub end_record_rebuilt: bool,
    pub post_commit_warnings: Vec<String>,
}

impl RepairReport {
    /// One sentence on what the repair did.
    pub fn summary(&self) -> String {
        let mut done = Vec::new();
        if self.data_repaired {
            done.push("repaired damaged data");
        }
        if self.recovery_record_rebuilt {
            done.push("rebuilt the recovery record");
        }
        if self.end_record_rebuilt {
            done.push("rebuilt the end of the archive");
        }
        if done.is_empty() {
            "The recovery record found no damage; the copy is the same as the archive.".into()
        } else {
            let mut sentence = done.join(" and ");
            if let Some(first) = sentence.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            format!("{sentence}; the repaired copy checks out against its recovery record.")
        }
    }
}

/// The archive as rars reads it, counting the bytes read for progress.
struct Counted {
    file: File,
    read: Arc<AtomicU64>,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buffer)?;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

/// The file as it was opened, to notice a change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    key: FileKey,
    length: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            key: FileKey::of(file)?,
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// Run `work` on its own thread with a cancellation token rars polls, which
/// is set once the user cancels or `space` runs down to its reserve, and
/// report the bytes `read` has counted meanwhile.
fn watched<T: Send>(
    cancel: &CancellationToken,
    space: Option<&SpaceWatch>,
    read: &AtomicU64,
    total: u64,
    phase: WorkPhase,
    progress: &WorkProgressSink,
    work: impl FnOnce(&ReadCancellation) -> rars::Result<T> + Send,
) -> rars::Result<T> {
    let token = ReadCancellation::new();
    std::thread::scope(|scope| {
        let (done, finished) = mpsc::channel::<()>();
        let token = &token;
        let worker = scope.spawn(move || {
            let result = work(token);
            drop(done);
            result
        });
        while let Err(mpsc::RecvTimeoutError::Timeout) =
            finished.recv_timeout(Duration::from_millis(10))
        {
            if cancel.is_cancelled() || space.is_some_and(SpaceWatch::exhausted) {
                token.cancel();
            }
            let bytes = read.load(Ordering::Relaxed).min(total);
            progress.step(phase, mib(bytes), mib(total), bytes);
        }
        // The phase reports where it ended, even when it took less than one
        // interval; the caller checks for a cancel right after.
        let bytes = read.load(Ordering::Relaxed).min(total);
        progress.step(phase, mib(bytes), mib(total), bytes);
        worker
            .join()
            .unwrap_or(Err(rars::Error::InvalidArgument("the RAR repair panicked")))
    })
}

/// Repair the RAR archive at `source` from its recovery record into a new
/// file at `destination`, as RAR's `r` command does, and check the copy:
/// repaired again, its recovery record must find nothing left to repair.
/// The source is not changed, and a file at `destination` is never
/// replaced. An archive whose headers are damaged so that it does not
/// open is repaired from the RAR 5 recovery record found in its bytes.
/// `password` reads an archive whose headers are encrypted.
pub fn repair_rar(
    source: &Path,
    destination: &Path,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<RepairReport, ArchiveError> {
    cancel.check()?;
    let file = super::super::source::open_regular(source)?;
    let stamp = Stamp::of(&file)?;
    let target = DestinationParent::open_file(
        destination,
        "choose a new file for the repaired archive under an existing folder",
    )?;
    target.refuse_stage_name(&target.leaf)?;
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => {
            return Err(ArchiveError::DestinationExists(
                target.path.to_string_lossy().into_owned(),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    // An archive that opens and has no recovery record has nothing to be
    // repaired from.
    let read = Arc::new(AtomicU64::new(0));
    let parsed = {
        let mut options = ArchiveReadOptions::new();
        options.password = password.map(ArchivePassword::expose);
        ArchiveReader::read_reader_with_options(
            Counted {
                file: file.try_clone()?,
                read: Arc::clone(&read),
            },
            options,
        )
    };
    match &parsed {
        Ok(archive) if !archive.has_recovery_record() => {
            return Err(ArchiveError::Unsupported(format!(
                "“{}” has no recovery record, so it cannot be repaired from one",
                source.display()
            )));
        }
        Ok(Archive::Rar13(_)) => {
            return Err(ArchiveError::Unsupported(
                "RAR 1.3 and 1.4 archives have no recovery record".into(),
            ));
        }
        Err(error) if error.kind() == rars::ErrorKind::PasswordRequired => {
            return Err(map_error(error, None));
        }
        _ => {}
    }
    drop(parsed);
    free_space::check_needed(free_space::volume_space(&target.parent), stamp.length)?;
    let leaf = PathBuf::from(&target.leaf);
    let staging = StagingZip::new(&target)?;
    let space = SpaceWatch::new(&target.parent)?;
    let staged_path = staging.named_path(&leaf);
    // rars writes the copy by path and gives it its name when it is done;
    // the stage owns that name from the start, so a copy finished after a
    // cancel or a failed check is removed with the stage.
    staging.adopt_named(&leaf)?;
    read.store(0, Ordering::Relaxed);
    let input = Counted {
        file: file.try_clone()?,
        read: Arc::clone(&read),
    };
    let secret = password.map(ArchivePassword::expose);
    let repaired = watched(
        cancel,
        Some(&space),
        &read,
        stamp.length,
        WorkPhase::Writing,
        progress,
        |token| {
            let mut options = ArchiveReadOptions::new().with_cancellation(token);
            options.password = secret;
            ArchiveReader::repair_reader_to_path_with_options(input, &staged_path, options)
        },
    );
    if let Some(shortage) = space.take_failure() {
        return Err(shortage);
    }
    cancel.check()?;
    let report = repaired.map_err(|error| repair_error(source, &error))?;
    let written = staging.open_named_to_sync(&leaf)?;
    crate::durable::sync_all(&written)?;
    let key = FileKey::of(&written)?;
    let bytes = written.metadata()?.len();
    drop(written);
    // Check the copy: its recovery record finds nothing to repair.
    let copy = staging.open_named(&leaf)?;
    if FileKey::of(&copy)? != key {
        return Err(ArchiveError::DestinationChanged);
    }
    read.store(0, Ordering::Relaxed);
    let checked = watched(
        cancel,
        None,
        &read,
        bytes,
        WorkPhase::CheckingWritten,
        progress,
        |token| {
            let mut options = ArchiveReadOptions::new().with_cancellation(token);
            options.password = secret;
            let archive = ArchiveReader::read_reader_with_options(
                Counted {
                    file: copy,
                    read: Arc::clone(&read),
                },
                options,
            )?;
            let mut sink = io::sink();
            match &archive {
                Archive::Rar50Plus(archive) => {
                    archive.repair_recovery_to_with_options(&mut sink, options)
                }
                Archive::Rar15To40(archive) => {
                    archive.repair_protect_head_to_with_options(&mut sink, options)
                }
                _ => Err(rars::Error::InvalidArgument(
                    "the repaired copy has no recovery record to check it against",
                )),
            }
        },
    );
    cancel.check()?;
    match checked {
        Ok(again) if !again.changed => {}
        Ok(_) => {
            return Err(ArchiveError::InvalidArchive(
                "the repaired copy still differs from its recovery record".into(),
            ));
        }
        Err(error) => {
            return Err(ArchiveError::InvalidArchive(format!(
                "the repaired copy does not read back: {}",
                map_error(&error, None)
            )));
        }
    }
    if Stamp::of(&super::super::source::open_regular(source)?)? != stamp {
        return Err(ArchiveError::SourceChanged);
    }
    cancel.check()?;
    staging.publish_all(&[(leaf, key)])?;
    let warning = target.sync_parent().err().map(|error| {
        format!("the repaired copy is published, but flushing its folder entry failed: {error}")
    });
    drop(staging);
    Ok(RepairReport {
        source: source.to_path_buf(),
        destination: target.path.clone(),
        bytes,
        data_repaired: report.data_repaired,
        recovery_record_rebuilt: report.recovery_record_rebuilt,
        end_record_rebuilt: report.end_record_rebuilt,
        post_commit_warnings: warning.into_iter().collect(),
    })
}

/// What a failed repair says: rars's reason, with what was not a RAR
/// archive named as such.
fn repair_error(source: &Path, error: &rars::Error) -> ArchiveError {
    match error.root_cause() {
        rars::Error::UnsupportedSignature => {
            ArchiveError::Unsupported(format!("“{}” is not a RAR archive", source.display()))
        }
        _ => match map_error(error, None) {
            ArchiveError::InvalidArchive(message) => ArchiveError::InvalidArchive(format!(
                "the recovery record cannot repair “{}”: {message}",
                source.display()
            )),
            other => other,
        },
    }
}

/// Whether a file named as a recovery volume (.rev) of the RAR set of the
/// volume at `path` is beside it: `name.partN.rev` for `name.partN.rar`,
/// `nameN.rev` for `name.rar` and `name.r00`, matched without regard to
/// case as RAR matches names. The check of the set reads the files; this
/// only looks at names. Blocking.
pub fn recovery_volumes_beside(path: &Path) -> bool {
    let Some(name) = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
    else {
        return false;
    };
    let Some(stem) = name.rsplit_once('.').map(|(stem, _)| stem) else {
        return false;
    };
    // "name.part2" is "name"; "name" stays as it is.
    let base = match stem.rsplit_once(".part") {
        Some((base, number))
            if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            base
        }
        _ => stem,
    };
    let folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let other = entry.file_name().to_string_lossy().to_lowercase();
        other.len() > base.len() + 4 && other.starts_with(base) && other.ends_with(".rev")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(name: &str) -> Vec<(String, VolumeNaming, Option<usize>)> {
        recovery_sets(OsStr::new(name))
            .into_iter()
            .map(|(key, width)| (String::from_utf8(key.base).unwrap(), key.naming, width))
            .collect()
    }

    #[test]
    fn a_recovery_volume_name_gives_the_sets_it_may_belong_to() {
        assert_eq!(
            keys("set.part01.rev"),
            [
                ("set".into(), VolumeNaming::Part, Some(2)),
                ("set.part0".into(), VolumeNaming::Old, None),
                ("set.part".into(), VolumeNaming::Old, None),
            ]
        );
        assert_eq!(
            keys("old41.rev"),
            [
                ("old4".into(), VolumeNaming::Old, None),
                ("old".into(), VolumeNaming::Old, None),
            ]
        );
        assert!(keys("rev_oldstyle.part4_2_1.rev").contains(&(
            "rev_oldstyle".into(),
            VolumeNaming::Part,
            Some(1)
        )));
        assert!(keys("notes.txt").is_empty());
    }

    #[test]
    fn rar30_names_give_their_numbers() {
        assert_eq!(
            old_style_numbers(b"set.part4_2_1"),
            Some((&b"set.part4"[..], (4, 2, 0)))
        );
        assert_eq!(old_style_numbers(b"set_0_2_1"), None);
        assert_eq!(old_style_numbers(b"set_2_1"), None);
        assert_eq!(old_style_numbers(b"set.part256_2_1"), None);
    }

    #[test]
    fn recovery_volumes_are_named_as_wide_as_the_volumes() {
        assert_eq!(
            recovery_volume_names(Path::new("dir/Set.part01.rar"), 3).unwrap(),
            [
                PathBuf::from("dir/Set.part01.rev"),
                PathBuf::from("dir/Set.part02.rev"),
                PathBuf::from("dir/Set.part03.rev"),
            ]
        );
        assert_eq!(
            recovery_volume_names(Path::new("Set.part001.rar"), 1).unwrap(),
            [PathBuf::from("Set.part001.rev")]
        );
    }
}
