//! Files that change while a new archive is written (#1154).
//!
//! The inputs of a new archive are read as they are when the writer comes to
//! them, and one that something still writes to does not cost all the others.
//! A writer that can still change the record of an entry takes the file as it
//! finds it. One that needs the sizes of all files first stops, and
//! [`NewArchiveInputs::read_again`] gives it a plan in which the files that
//! changed are copied and hold still. The log names each of them for the
//! report. The inputs of a save have no log: the save stops at the first
//! change, unless the user skips problems and it is done again with
//! [`InputPlan::after_change`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cap_std::fs::Metadata;

use super::super::free_space::SpaceGuard;
use super::super::temporary::{PrivateFolder, Sensitivity, process_session};
use super::{
    ArchiveError, CancellationToken, DiskLink, DiskLocation, InputAction, InputFolder, InputPlan,
    InputSkip, InputStamp, NewArchiveInputs, StagedInput, StoredItems, link_text,
};

/// How often a creation starts anew because a file changed.
pub(in crate::archive) const MOST_ATTEMPTS: usize = 5;
/// The largest file that is copied to hold still.
const MOST_COPIED: u64 = 256 << 20;

/// What happened to the inputs of one new archive. All its inputs share it.
#[derive(Clone, Debug, Default)]
pub(in crate::archive) struct Live(Arc<Mutex<Log>>);

// It says nothing about the input itself.
impl PartialEq for Live {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Live {}

#[derive(Debug, Default)]
struct Log {
    /// Leave out a file that cannot be read, instead of stopping.
    skip_unreadable: bool,
    /// Read otherwise than planned, by their paths on disk.
    changed: BTreeSet<PathBuf>,
    left_out: BTreeMap<PathBuf, InputSkip>,
    /// The folders among them. What the plan has in one is left out as well,
    /// because its path leads somewhere else now, perhaps through a link.
    lost_folders: Vec<PathBuf>,
    /// The inputs that the writer stopped at.
    failed: BTreeSet<PathBuf>,
    /// How often it stopped at each, in all attempts.
    strikes: BTreeMap<PathBuf, usize>,
}

/// What became of the inputs that changed, for the report.
#[derive(Debug, Default)]
pub(in crate::archive) struct Happened {
    pub changed: BTreeSet<PathBuf>,
    pub left_out: BTreeMap<PathBuf, InputSkip>,
}

impl Live {
    fn log(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start the log of a creation.
    pub(in crate::archive) fn start(&self, skip_unreadable: bool) {
        *self.log() = Log {
            skip_unreadable,
            ..Log::default()
        };
    }

    /// `source` is in the archive as it is now and not as it was planned, or
    /// it changed while it was read.
    pub(in crate::archive) fn changed(&self, source: &Path) {
        self.log().changed.insert(source.to_owned());
    }

    pub(in crate::archive) fn leave_out(&self, input: &StagedInput, reason: InputSkip) {
        let mut log = self.log();
        if input.directory {
            log.lost_folders.push(input.source.clone());
        }
        log.left_out.insert(input.source.clone(), reason);
    }

    /// Leave `input` out if the folder that it was planned in is left out.
    pub(in crate::archive) fn is_lost(&self, input: &StagedInput) -> bool {
        let lost = (self.log().lost_folders.iter()).any(|folder| input.source.starts_with(folder));
        if lost {
            self.leave_out(input, InputSkip::Missing);
        }
        lost
    }

    /// Leave `input` out if the user skips problems. Otherwise its failure
    /// stops the creation.
    pub(in crate::archive) fn unreadable(&self, input: &StagedInput, reason: &str) -> bool {
        let skip = self.log().skip_unreadable;
        if skip {
            let reason = reason.to_owned();
            self.leave_out(input, InputSkip::Unreadable { reason });
        }
        skip
    }

    /// The writer stops because of `source`.
    pub(in crate::archive) fn fail(&self, source: &Path) {
        self.log().failed.insert(source.to_owned());
    }

    /// Whether a writer that reads its inputs from the disk again must leave
    /// `source` out: it already stopped there twice.
    pub(in crate::archive) fn gives_up(&self, source: &Path) -> bool {
        self.log()
            .strikes
            .get(source)
            .is_some_and(|&count| count > 1)
    }

    /// Whether a writer stopped at `source` in an earlier attempt.
    fn failed_before(&self, source: &Path) -> bool {
        self.log().strikes.contains_key(source)
    }

    /// Whether the last attempt stopped because an input changed. The next
    /// one starts with an empty log.
    pub(in crate::archive) fn start_again(&self) -> bool {
        let mut log = self.log();
        let failed = std::mem::take(&mut log.failed);
        if failed.is_empty() {
            return false;
        }
        for source in &failed {
            *log.strikes.entry(source.clone()).or_default() += 1;
        }
        log.changed.clear();
        log.left_out.clear();
        log.lost_folders.clear();
        true
    }

    pub(in crate::archive) fn take(&self) -> Happened {
        let mut log = self.log();
        Happened {
            changed: std::mem::take(&mut log.changed),
            left_out: std::mem::take(&mut log.left_out),
        }
    }
}

/// The copies of the files that changed, which hold still for the next
/// attempt.
#[derive(Default)]
pub(in crate::archive) struct Copies {
    folder: Option<Arc<PrivateFolder>>,
    count: u64,
}

impl Copies {
    fn folder(&mut self) -> Result<Arc<PrivateFolder>, ArchiveError> {
        if let Some(folder) = &self.folder {
            return Ok(Arc::clone(folder));
        }
        let session = process_session().map_err(|error| ArchiveError::Io(error.to_string()))?;
        let folder = Arc::new(session.private_folder("changing", Sensitivity::Sensitive)?);
        self.folder = Some(Arc::clone(&folder));
        Ok(folder)
    }

    /// Copy the file at `source` as it is now. The copy has the time and the
    /// permissions of the file.
    fn of(
        &mut self,
        input: &StagedInput,
        metadata: &Metadata,
        cancel: &CancellationToken,
    ) -> Result<StagedInput, ArchiveError> {
        use std::io::Read as _;
        let folder = self.folder()?;
        self.count += 1;
        let leaf = self.count.to_string();
        let mut file = super::super::source::open_for_reading(&input.source, false)?;
        let mut copy = folder.dir().open_with(
            &leaf,
            cap_std::fs::OpenOptions::new().write(true).create_new(true),
        )?;
        let volume = copy.try_clone()?;
        {
            let mut out = SpaceGuard::new(&mut copy, volume);
            let mut left = metadata.len();
            let mut buffer = vec![0; 64 * 1024];
            while left > 0 {
                cancel.check()?;
                let wanted = buffer
                    .len()
                    .min(usize::try_from(left).unwrap_or(usize::MAX));
                let count = file.read(&mut buffer[..wanted])?;
                if count == 0 {
                    break;
                }
                out.write_all(&buffer[..count])?;
                left -= count as u64;
            }
            out.flush()?;
        }
        drop(copy);
        let path = folder.path().join(leaf);
        let (copied, stamp) = InputStamp::read_path(&path)?;
        let as_found = input.found(metadata, input.stamp);
        let mut held = StagedInput::new(path, &copied, &input.zone, stamp);
        held.modified = as_found.modified;
        held.mode = as_found.mode;
        held.live.clone_from(&input.live);
        held.raw_path.clone_from(&input.raw_path);
        held.private_folder = Some(InputFolder(folder));
        Ok(held)
    }
}

impl StagedInput {
    /// The same input as it was found later, with its size, time and
    /// permissions then.
    pub(in crate::archive) fn found(&self, metadata: &Metadata, stamp: InputStamp) -> Self {
        Self {
            live: self.live.clone(),
            private_folder: self.private_folder.clone(),
            raw_path: self.raw_path.clone(),
            ..Self::new(self.source.clone(), metadata, &self.zone, stamp)
        }
    }

    /// [`Self::found`] for a symbolic link with this target.
    pub(in crate::archive) fn found_link(
        &self,
        metadata: &Metadata,
        stamp: InputStamp,
        target: String,
    ) -> Self {
        Self {
            live: self.live.clone(),
            raw_path: self.raw_path.clone(),
            ..Self::symbolic_link(self.source.clone(), metadata, &self.zone, stamp, target)
        }
    }
}

/// Refuse a new archive of `planned` inputs, the first of them `first`, when
/// all of them were left out. An archive with nothing in it is no result.
pub(in crate::archive) fn require_some(
    written: usize,
    planned: usize,
    first: Option<&Path>,
) -> Result<(), ArchiveError> {
    match first {
        Some(first) if written == 0 && planned > 0 => Err(ArchiveError::InputUnavailable {
            path: first.to_string_lossy().into_owned(),
            reason: "is gone, and nothing else that was to be packed is there".into(),
        }),
        _ => Ok(()),
    }
}

impl NewArchiveInputs {
    /// [`require_some`] of these inputs.
    pub(in crate::archive) fn require_some(&self, written: usize) -> Result<(), ArchiveError> {
        let first = self
            .staged()
            .next()
            .map(|(_, input)| input.source.as_path());
        require_some(written, self.staged().count(), first)
    }
}

/// The inputs of a save that changed after its plan was made.
#[derive(Default)]
pub struct ChangedInputs {
    live: Live,
    copies: Copies,
    paths: BTreeSet<String>,
    attempts: usize,
}

impl ChangedInputs {
    /// The paths in the archive of the files that are saved as they were
    /// found then, and not as they were planned.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.paths.iter().map(String::as_str)
    }
}

impl InputPlan {
    /// The plan with every input as it is on disk now, after a save stopped
    /// with `error` because one of them changed. An input that is gone, or
    /// that does not hold still, is left out, and an entry that it was to
    /// replace stays. `None` when a new attempt does not help.
    pub fn after_change(
        &self,
        error: &ArchiveError,
        changes: &mut ChangedInputs,
        cancel: &CancellationToken,
    ) -> Result<Option<Self>, ArchiveError> {
        let ArchiveError::InputUnavailable { path, .. } = error else {
            return Ok(None);
        };
        changes.attempts += 1;
        if changes.attempts == MOST_ATTEMPTS {
            return Ok(None);
        }
        let inputs = self.items.iter().filter_map(|item| item.staged.as_ref());
        for input in inputs.filter(|input| input.source.to_string_lossy() == *path) {
            changes.live.fail(&input.source);
        }
        if !changes.live.start_again() {
            return Ok(None);
        }
        let ChangedInputs {
            live,
            copies,
            paths,
            ..
        } = changes;
        plan_again(self, Some(live), copies, paths, cancel).map(Some)
    }
}

/// `plan` with every input as it is on disk now. The names of the inputs that
/// changed are added to `changed`. An input that is gone is left out, and so
/// is one that is too large to be copied and changed once more.
fn plan_again(
    plan: &InputPlan,
    live: Option<&Live>,
    copies: &mut Copies,
    changed: &mut BTreeSet<String>,
    cancel: &CancellationToken,
) -> Result<InputPlan, ArchiveError> {
    let mut plan = plan.clone();
    let mut lost_folder: Option<PathBuf> = None;
    for item in &mut plan.items {
        cancel.check()?;
        let Some(input) = item.staged.take() else {
            continue;
        };
        // The path of something in such a folder leads somewhere else now.
        let is_lost = (lost_folder.as_ref()).is_some_and(|folder| input.source.starts_with(folder));
        let now = if is_lost {
            Again::Gone(InputSkip::Missing)
        } else {
            look_again(live, &input, copies, cancel)?
        };
        match now {
            Again::Same => item.staged = Some(input),
            Again::Changed(found) => {
                changed.insert(item.path.clone());
                item.size = found.size;
                if let (Some(link), Some(target)) = (&mut item.link, &found.link) {
                    link.target.clone_from(target);
                }
                item.staged = Some(*found);
            }
            Again::Gone(reason) => {
                if input.directory && !is_lost {
                    lost_folder = Some(input.source.clone());
                }
                changed.remove(&item.path);
                item.leave_out(InputAction::Skip { reason });
            }
        }
    }
    Ok(plan)
}

impl NewArchiveInputs {
    /// A preview can be reused by concurrent writers. Attach the same new
    /// log to every live input of this write, including its retries. Copies
    /// of converted entries have no log and must stay strict.
    pub(in crate::archive) fn for_write(mut self) -> Self {
        if self.live.is_some() {
            let live = Live::default();
            for item in &mut self.plan.items {
                if let Some(input) = &mut item.staged
                    && input.live.is_some()
                {
                    input.live = Some(live.clone());
                }
            }
            self.live = Some(live);
        }
        self
    }

    /// The log of what changes while the archive is written.
    pub(in crate::archive) fn live(&self) -> Option<&Live> {
        self.live.as_ref()
    }

    /// The plan with every input as it is on disk now, after a writer stopped
    /// at one that changed. See [`plan_again`].
    pub(in crate::archive) fn read_again(
        &self,
        copies: &mut Copies,
        changed: &mut BTreeSet<String>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let plan = plan_again(&self.plan, self.live(), copies, changed, cancel)?;
        Ok(Self {
            plan,
            live: self.live.clone(),
        })
    }

    /// Have `write` write an archive of the inputs. When it stops because one
    /// of them changed, it is called again with a plan of the inputs as they
    /// are then. It gets `true` with such a plan, in which an input that is
    /// gone is a problem to skip, and so is what the format, which holds only
    /// `stored`, has no room for then. Returns the plan that was written, too.
    pub(in crate::archive) fn write_with<T>(
        self,
        stored: StoredItems,
        skip_problems: bool,
        cancel: &CancellationToken,
        write: &mut dyn FnMut(&Self, bool) -> Result<T, ArchiveError>,
    ) -> Result<(T, Self, Changes), ArchiveError> {
        let Some(live) = self.live.clone() else {
            let written = write(&self, false)?;
            return Ok((written, self, Changes::default()));
        };
        live.start(skip_problems);
        let mut copies = Copies::default();
        let mut again = BTreeSet::new();
        let mut inputs = self;
        for attempt in 1.. {
            match write(&inputs, attempt > 1) {
                Ok(written) => {
                    let changes = Changes {
                        happened: live.take(),
                        again,
                    };
                    return Ok((written, inputs, changes));
                }
                Err(error) => {
                    let changed = matches!(error, ArchiveError::InputUnavailable { .. });
                    if attempt == MOST_ATTEMPTS || !live.start_again() || !changed {
                        return Err(error);
                    }
                    let next = inputs.read_again(&mut copies, &mut again, cancel)?;
                    if next.plan.items.iter().all(|item| item.staged.is_none()) {
                        // There is nothing to write any more.
                        for item in &inputs.plan.items {
                            if let Some(input) = &item.staged {
                                live.leave_out(input, InputSkip::Changing);
                            }
                        }
                        return Err(error);
                    }
                    inputs = next.for_formats_with(stored);
                }
            }
        }
        unreachable!("the last attempt returns")
    }
}

fn look_again(
    live: Option<&Live>,
    input: &StagedInput,
    copies: &mut Copies,
    cancel: &CancellationToken,
) -> Result<Again, ArchiveError> {
    let log = |ask: fn(&Live, &Path) -> bool| live.is_some_and(|live| ask(live, &input.source));
    let failed_before = log(Live::failed_before);
    let unreadable = |error: &dyn std::fmt::Display| {
        Again::Gone(InputSkip::Unreadable {
            reason: error.to_string(),
        })
    };
    let (metadata, stamp) = match InputStamp::read_path(&input.source) {
        Ok(found) => found,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Again::Gone(InputSkip::Missing));
        }
        Err(error) => return Ok(unreadable(&error)),
    };
    let kind = metadata.file_type();
    if input.link.is_some() {
        if !kind.is_symlink() {
            return Ok(Again::Gone(InputSkip::Changing));
        }
        let found = DiskLocation::Ambient.read_link(&input.source, &metadata);
        let Ok(DiskLink::Symbolic(target, stamp)) = found else {
            return Ok(Again::Gone(InputSkip::Changing));
        };
        return Ok(match link_text(&target) {
            Ok(target) if Some(&target) == input.link.as_ref() && stamp == input.stamp => {
                Again::Same
            }
            Ok(target) => Again::Changed(Box::new(input.found_link(&metadata, stamp, target))),
            Err(reason) => Again::Gone(InputSkip::LinkTarget { reason }),
        });
    }
    if input.directory {
        return Ok(if !kind.is_dir() {
            Again::Gone(InputSkip::Changing)
        } else if input.stamp.same_file(stamp) && input.verify_permissions(&metadata).is_ok() {
            Again::Same
        } else {
            Again::Changed(Box::new(input.found(&metadata, stamp)))
        });
    }
    if !kind.is_file() || log(Live::gives_up) {
        return Ok(Again::Gone(InputSkip::Changing));
    }
    if input.matches_reviewed_file(stamp)
        && input.stamp.same_file(stamp)
        && input.verify_permissions(&metadata).is_ok()
        && !failed_before
    {
        return Ok(Again::Same);
    }
    if metadata.len() <= MOST_COPIED {
        match copies.of(input, &metadata, cancel) {
            Ok(copy) => return Ok(Again::Changed(Box::new(copy))),
            Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
            // Without room for a copy it is read where it is.
            Err(ArchiveError::InsufficientSpace { .. }) => {}
            Err(error) => return Ok(unreadable(&error)),
        }
    }
    Ok(Again::Changed(Box::new(input.found(&metadata, stamp))))
}

/// The inputs of a new archive that differ from its plan.
#[derive(Debug, Default)]
pub(in crate::archive) struct Changes {
    pub happened: Happened,
    /// The paths in the archive of those that a new plan has as they are now.
    pub again: BTreeSet<String>,
}

/// An input when a plan is read again.
enum Again {
    Same,
    Changed(Box<StagedInput>),
    Gone(InputSkip),
}
