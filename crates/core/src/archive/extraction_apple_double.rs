//! AppleDouble members in extraction: macOS metadata stored as `._name`
//! beside `name`, and `._.` for the folder the archive was made from.
//!
//! [`AppleDoubleChoice`](super::AppleDoubleChoice) decides what happens to
//! them. Keep makes each member an ordinary file of the plan, which this
//! module only reports on; Skip leaves them all out. Apply, on macOS, sets
//! a member as the extended attributes, Finder info and resource fork of
//! the item it describes, but only on an item this extraction wrote: a
//! file or folder that existed before keeps its own metadata, and no `._`
//! file is written. Each member to apply is read where it is in the
//! archive, so a compressed TAR is still decoded in one pass. macOS tar
//! stores it just before its item, so its bytes wait in memory until the
//! item is written and are applied through the open file. A member stored
//! after its item is applied to the item written earlier, which is reopened
//! without following links and checked to be the same object. The item's
//! metadata was restored by then: its owner may write a file restored
//! read-only while the member is set, and the restored modification time,
//! which a resource fork moves, is set again through the reopened file.
//! Either counts as restored only when it is back.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;

use cap_std::fs::{Dir, File};

use super::super::apple_double::{self as format, NotAppliedMetadata};
use super::links::Identity;
use super::metadata::{Restored, restore_time, with_owner_write};
use super::{
    AppleDoubleAction, AppleDoubleItem, AppleDoubleOutcome, AppleDoubleSkip, ArchiveError, EntryId,
    EntryStream, ExtractionPlan, ExtractionReport, Output, OutputAction, Placement, PreviewItem,
    open_path, split_path,
};
use crate::archive::AppleDoubleResult;

/// The metadata held at once for items the archive stores after their
/// members. macOS tar stores each member just before its item, so one
/// member waits at a time.
pub(super) const MAX_WAITING_BYTES: u64 = 64 * 1024 * 1024;

/// A file or folder this extraction wrote before a member that describes it
/// was read.
#[derive(Clone)]
struct Written {
    /// The actual path below the destination.
    path: String,
    identity: Identity,
    folder: bool,
    /// The metadata restored on it, to keep after a member is applied.
    restored: Restored,
}

/// What putting a file's restored metadata back after a member was applied
/// to it failed with.
#[derive(Default)]
struct NotKept {
    mode: Option<io::Error>,
    time: Option<io::Error>,
}

/// Members read before their item was written, with their bytes.
type Waiting = Vec<(EntryId, Vec<u8>)>;

/// What applying each member did.
type AppliedMembers = Vec<(EntryId, Option<Applied>)>;

/// The AppleDouble members of one extraction and what became of them.
pub(super) struct AppleDoubles<'p> {
    /// Members to apply, as planned, by member.
    items: HashMap<EntryId, &'p AppleDoubleItem>,
    /// Members to apply that are not read yet, in archive order.
    unread: BTreeMap<EntryId, &'p AppleDoubleItem>,
    /// The members to apply, by the planned path they describe.
    by_path: HashMap<&'p str, Vec<EntryId>>,
    /// Members read before their item was written: their bytes, by the
    /// planned path of the item.
    waiting: HashMap<&'p str, Waiting>,
    waiting_bytes: u64,
    /// Items written before a member that describes them was read.
    written: HashMap<&'p str, Written>,
    /// Items done without being written, and why.
    not_written: HashMap<&'p str, AppleDoubleSkip>,
    /// The destination folder was created by this extraction.
    root_created: bool,
    outcomes: BTreeMap<EntryId, AppleDoubleOutcome>,
}

impl<'p> AppleDoubles<'p> {
    pub(super) fn new(plan: &'p ExtractionPlan, root_created: bool) -> Self {
        let mut items = HashMap::new();
        let mut by_path: HashMap<&str, Vec<EntryId>> = HashMap::new();
        for item in &plan.apple_double {
            if item.action == AppleDoubleAction::Apply {
                items.insert(item.entry_id, item);
                by_path
                    .entry(item.describes.as_str())
                    .or_default()
                    .push(item.entry_id);
            }
        }
        Self {
            unread: items.iter().map(|(&id, &item)| (id, item)).collect(),
            items,
            by_path,
            waiting: HashMap::new(),
            waiting_bytes: 0,
            written: HashMap::new(),
            not_written: HashMap::new(),
            root_created,
            outcomes: BTreeMap::new(),
        }
    }

    /// The members the extraction reads, for the stream's preflight.
    pub(super) fn reads(plan: &ExtractionPlan) -> impl Iterator<Item = EntryId> + '_ {
        plan.apple_double
            .iter()
            .filter(|item| item.action == AppleDoubleAction::Apply)
            .map(|item| item.entry_id)
    }

    /// The planned path `planned` as the plan holds it, when a member to
    /// apply describes it.
    fn key(&self, planned: &str) -> Option<&'p str> {
        self.by_path.get_key_value(planned).map(|(&key, _)| key)
    }

    /// Whether a member that is not read yet describes `path`.
    fn unread_for(&self, path: &str) -> bool {
        self.by_path
            .get(path)
            .is_some_and(|ids| ids.iter().any(|id| self.unread.contains_key(id)))
    }

    fn skipped(&mut self, id: EntryId, describes: &str, reason: AppleDoubleSkip) {
        let Some(item) = self.items.get(&id) else {
            return;
        };
        self.outcomes.insert(
            id,
            AppleDoubleOutcome {
                entry_id: id,
                path: item.path.clone(),
                describes: describes.to_owned(),
                result: AppleDoubleResult::Skipped { reason },
            },
        );
    }

    fn applied(
        &mut self,
        id: EntryId,
        describes: &str,
        (applied, not_applied): (Vec<String>, Vec<NotAppliedMetadata>),
    ) {
        let Some(item) = self.items.get(&id) else {
            return;
        };
        self.outcomes.insert(
            id,
            AppleDoubleOutcome {
                entry_id: id,
                path: item.path.clone(),
                describes: describes.to_owned(),
                result: AppleDoubleResult::Applied {
                    applied,
                    not_applied,
                },
            },
        );
    }

    /// The bytes waiting for the item at `path`, taken out.
    pub(super) fn take_waiting(&mut self, path: &str) -> Waiting {
        let waiting = self.waiting.remove(path).unwrap_or_default();
        for (_, bytes) in &waiting {
            self.waiting_bytes = self.waiting_bytes.saturating_sub(bytes.len() as u64);
        }
        waiting
    }

    /// Apply the members waiting for the file at `planned` to `file`, which
    /// holds its data and is not published yet.
    pub(super) fn apply_to_file(&mut self, planned: &str, file: &File) -> AppliedMembers {
        self.take_waiting(planned)
            .into_iter()
            .map(|(id, bytes)| (id, set_on(file, &bytes, false)))
            .collect()
    }

    /// As [`Self::apply_to_file`], for a staged file that may yet be
    /// written another way: the members are returned with what was done,
    /// for [`Self::put_back`].
    pub(super) fn apply_to_staged(
        &mut self,
        planned: &str,
        file: &File,
    ) -> (AppliedMembers, Waiting) {
        let waiting = self.take_waiting(planned);
        let applied = waiting
            .iter()
            .map(|(id, bytes)| (*id, set_on(file, bytes, false)))
            .collect();
        (applied, waiting)
    }

    /// Return members taken for the file at `planned` that wait for it
    /// again.
    pub(super) fn put_back(&mut self, planned: &str, waiting: Waiting) {
        let Some(key) = self.key(planned) else {
            return;
        };
        for (_, bytes) in &waiting {
            self.waiting_bytes = self.waiting_bytes.saturating_add(bytes.len() as u64);
        }
        if !waiting.is_empty() {
            self.waiting.entry(key).or_default().extend(waiting);
        }
    }

    /// Record what `set_on` did with member `id`.
    fn set(&mut self, id: EntryId, describes: &str, result: Option<Applied>) {
        match result {
            Some(result) => self.applied(id, describes, result),
            None => self.skipped(id, describes, AppleDoubleSkip::Malformed),
        }
    }

    /// The file planned at `planned` is published at `actual`, with the
    /// members in `applied` on it and the metadata in `restored`. A member
    /// still to come is applied later through `file`'s identity.
    pub(super) fn file_written(
        &mut self,
        planned: &str,
        actual: &str,
        (file, restored): (&File, Restored),
        applied: AppliedMembers,
        warnings: &mut Vec<String>,
    ) {
        for (id, result) in applied {
            self.set(id, actual, result);
        }
        let Some(planned) = self.key(planned) else {
            return;
        };
        if self.unread_for(planned) {
            match Identity::of(file) {
                Ok(identity) => {
                    self.written.insert(
                        planned,
                        Written {
                            path: actual.to_owned(),
                            identity,
                            folder: false,
                            restored,
                        },
                    );
                }
                Err(error) => {
                    warnings.push(format!(
                        "Could not identify {actual:?} after writing it ({error}), so the macOS metadata stored after it is not applied."
                    ));
                    self.not_written
                        .insert(planned, AppleDoubleSkip::NotWritten);
                }
            }
        }
    }

    /// The item planned at `planned` was not written, or was not written
    /// by this extraction.
    pub(super) fn not_written(&mut self, planned: &str, reason: AppleDoubleSkip) {
        let Some(planned) = self.key(planned) else {
            return;
        };
        for (id, _) in self.take_waiting(planned) {
            self.skipped(id, planned, reason);
        }
        self.not_written.insert(planned, reason);
    }

    /// The folder planned at `planned` is at `actual`, created by this
    /// extraction when `created`.
    pub(super) fn folder_placed(
        &mut self,
        planned: &str,
        actual: &str,
        directory: Option<&Dir>,
        warnings: &mut Vec<String>,
    ) {
        let Some(planned) = self.key(planned) else {
            return;
        };
        let Some(directory) = directory else {
            self.not_written(planned, AppleDoubleSkip::Existed);
            return;
        };
        for (id, bytes) in self.take_waiting(planned) {
            let result = set_on(directory, &bytes, true);
            self.set(id, actual, result);
        }
        if self.unread_for(planned) {
            match folder_identity(directory) {
                Ok(identity) => {
                    self.written.insert(
                        planned,
                        Written {
                            path: actual.to_owned(),
                            identity,
                            folder: true,
                            restored: Restored::default(),
                        },
                    );
                }
                Err(error) => {
                    warnings.push(format!(
                        "Could not identify the folder {actual:?} after creating it ({error}), so the macOS metadata stored after it is not applied."
                    ));
                    self.not_written
                        .insert(planned, AppleDoubleSkip::NotWritten);
                }
            }
        }
    }

    /// The outcome of every selected member, in archive order. A member to
    /// apply whose item was never reached is reported as not written. A
    /// member kept as a file is kept when `report` has its file written,
    /// under the name it was written at.
    pub(super) fn finish(
        mut self,
        plan: &ExtractionPlan,
        report: &ExtractionReport,
    ) -> Vec<AppleDoubleOutcome> {
        let kept = plan
            .apple_double
            .iter()
            .any(|item| matches!(item.action, AppleDoubleAction::Keep { .. }));
        let (done, skipped): (HashSet<EntryId>, HashSet<EntryId>) = if kept {
            (
                report.completed_entries.iter().copied().collect(),
                report
                    .skipped
                    .iter()
                    .filter_map(|output| output.entry_id)
                    .collect(),
            )
        } else {
            Default::default()
        };
        let renamed = || {
            report
                .kept_both
                .iter()
                .map(|output| (output.path.as_str(), output.written.as_str()))
        };
        plan.apple_double
            .iter()
            .map(|item| {
                if let Some(outcome) = self.outcomes.remove(&item.entry_id) {
                    return outcome;
                }
                let result = match &item.action {
                    AppleDoubleAction::Skip { reason } => {
                        AppleDoubleResult::Skipped { reason: *reason }
                    }
                    AppleDoubleAction::Apply => AppleDoubleResult::Skipped {
                        reason: AppleDoubleSkip::NotWritten,
                    },
                    AppleDoubleAction::Keep { written }
                        if done.contains(&item.entry_id) && !skipped.contains(&item.entry_id) =>
                    {
                        AppleDoubleResult::Kept {
                            written: moved(written, renamed(), true)
                                .unwrap_or_else(|| written.clone()),
                        }
                    }
                    AppleDoubleAction::Keep { .. } => AppleDoubleResult::Skipped {
                        reason: AppleDoubleSkip::FileNotWritten,
                    },
                };
                AppleDoubleOutcome {
                    entry_id: item.entry_id,
                    path: item.path.clone(),
                    describes: item.describes.clone(),
                    result,
                }
            })
            .collect()
    }
}

/// Where `path` went when Keep Both wrote it, or a folder above it, under
/// another name: the nearest of `renamed`, pairs of the path that existed
/// and the path written instead. `itself` counts `path` as its own nearest
/// folder.
fn moved<'a>(
    path: &str,
    renamed: impl Iterator<Item = (&'a str, &'a str)>,
    itself: bool,
) -> Option<String> {
    renamed
        .filter_map(|(existed, written)| {
            let rest = path.strip_prefix(existed)?;
            if rest.is_empty() && itself {
                Some((existed.len(), written.to_owned()))
            } else {
                rest.starts_with('/')
                    .then(|| (existed.len(), format!("{written}{rest}")))
            }
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, path)| path)
}

/// The names applied and the pieces left out.
pub(super) type Applied = (Vec<String>, Vec<NotAppliedMetadata>);

/// A member's bytes, kept to at most the AppleDouble size limit.
struct Limited(Vec<u8>);

impl io::Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if (self.0.len() + bytes.len()) as u64 > format::MAX_BYTES {
            return Err(io::Error::other(
                "the AppleDouble member is longer than its recorded size",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'p> Output<'_, 'p> {
    /// Read the members to apply that the archive stores before `place`, or
    /// all that are left when `place` is `None`. A member whose item is
    /// written is applied now; one whose item is to come waits for it.
    pub(super) fn read_apple_double(
        &mut self,
        stream: &mut dyn EntryStream,
        place: Option<EntryId>,
    ) -> Result<(), ArchiveError> {
        loop {
            let Some((&id, &item)) = self.apple.unread.first_key_value() else {
                return Ok(());
            };
            if place.is_some_and(|place| id >= place) {
                return Ok(());
            }
            self.check()?;
            self.apple.unread.remove(&id);
            let describes = item.describes.as_str();
            let size = self
                .snapshot
                .entry(id)
                .ok_or(ArchiveError::EntryNotFound(id))?
                .size;
            let waits = !describes.is_empty()
                && !self.apple.written.contains_key(describes)
                && !self.apple.not_written.contains_key(describes);
            if size > format::MAX_BYTES
                || (waits && self.apple.waiting_bytes.saturating_add(size) > MAX_WAITING_BYTES)
            {
                self.apple.skipped(id, describes, AppleDoubleSkip::TooLarge);
                continue;
            }
            let mut sink = Limited(Vec::new());
            let before = stream.totals().bytes_written;
            let read = match stream.copy_entry(id, &mut sink, &mut |_| {}) {
                Ok(read) => read,
                Err(error) if self.goes_on_after(stream, &error) => {
                    self.left_out(stream, (id, item.path.clone()), before, &error);
                    self.apple
                        .skipped(id, describes, AppleDoubleSkip::Malformed);
                    continue;
                }
                Err(error) => return Err(error),
            };
            // The stream counts these bytes as written; no file holds them.
            self.link_bytes = self.link_bytes.saturating_add(read.bytes_written);
            let bytes = sink.0;
            if let Err(reason) = format::parse(&bytes) {
                self.report.warnings.push(format!(
                    "{:?} no longer reads as AppleDouble metadata ({reason}): it changed after the archive was opened, so it was neither applied nor written.",
                    item.path
                ));
                self.apple
                    .skipped(id, describes, AppleDoubleSkip::Malformed);
                continue;
            }
            if describes.is_empty() {
                if self.apple.root_created {
                    let result = set_on(self.root, &bytes, true);
                    self.apple.set(id, "", result);
                } else {
                    self.apple.skipped(id, "", AppleDoubleSkip::Existed);
                }
            } else if let Some(&reason) = self.apple.not_written.get(describes) {
                self.apple.skipped(id, describes, reason);
            } else if let Some(written) = self.apple.written.get(describes) {
                let written = written.clone();
                let path = written.path.as_str();
                match self.reopen_and_apply(&written, &bytes) {
                    Ok((result, not_kept)) => {
                        self.apple.set(id, path, result);
                        self.not_kept(describes, &written, not_kept);
                    }
                    Err(error) => {
                        self.report.warnings.push(format!(
                            "The macOS metadata in {:?} was not applied: {path:?} changed after it was written ({error}).",
                            item.path
                        ));
                        self.apple.skipped(id, path, AppleDoubleSkip::NotWritten);
                    }
                }
            } else {
                self.apple.waiting_bytes =
                    self.apple.waiting_bytes.saturating_add(bytes.len() as u64);
                self.apple
                    .waiting
                    .entry(describes)
                    .or_default()
                    .push((id, bytes));
            }
        }
    }

    /// Apply `bytes` to an item written earlier, reopened without following
    /// links and checked to be the item written. A file keeps the mode and
    /// time restored on it, as far as they can be put back.
    fn reopen_and_apply(
        &self,
        written: &Written,
        bytes: &[u8],
    ) -> io::Result<(Option<Applied>, NotKept)> {
        if written.folder {
            // Folders stay writable by their owner, and their metadata
            // does not change their time.
            let directory = open_path(self.root, &written.path).map_err(io::Error::other)?;
            if folder_identity(&directory)? != written.identity {
                return Err(io::Error::other("another folder now has its name"));
            }
            return Ok((set_on(&directory, bytes, true), NotKept::default()));
        }
        let (parent, name) = split_path(&written.path);
        let directory = open_path(self.root, parent).map_err(io::Error::other)?;
        let file = written.identity.open_named(&directory, name)?;
        let (result, mode) = with_owner_write(&file, || set_on(&file, bytes, false));
        // Setting a resource fork sets the modification time to now.
        let time = written.restored.time.map(|time| {
            #[cfg(test)]
            if let Some(hook) = self.hook {
                hook(super::TestStage::RestoreTimeAgain)?;
            }
            restore_time(&file, time)
        });
        Ok((
            result,
            NotKept {
                mode: mode.err(),
                time: time.and_then(Result::err),
            },
        ))
    }

    /// Warn about a mode or time not put back on the file planned at
    /// `planned` after a member was applied to it, and stop counting it as
    /// restored. A later member does not set that time again.
    fn not_kept(&mut self, planned: &'p str, written: &Written, not_kept: NotKept) {
        let path = &written.path;
        let warn = |field: &str, error: io::Error| {
            format!(
                "Could not restore {field} for {path:?} after applying its macOS metadata: {error}"
            )
        };
        let counts = &mut self.report.metadata;
        if let Some(error) = not_kept.mode {
            self.report.warnings.push(warn("permissions", error));
            if written.restored.mode
                && let Some(counts) = counts
            {
                counts.permissions_restored = counts.permissions_restored.saturating_sub(1);
            }
            if let Some(written) = self.apple.written.get_mut(planned) {
                written.restored.mode = false;
            }
        }
        if let Some(error) = not_kept.time {
            self.report.warnings.push(warn("modification time", error));
            if let Some(counts) = counts {
                counts.modification_times_restored =
                    counts.modification_times_restored.saturating_sub(1);
            }
            if let Some(written) = self.apple.written.get_mut(planned) {
                written.restored.time = None;
            }
        }
    }

    /// Report the folder an explicit folder entry was placed at: apply the
    /// metadata waiting for it when this extraction created it.
    pub(super) fn apple_double_folder(&mut self, planned: &str, actual: Option<&str>) {
        if !self.apple.by_path.contains_key(planned) {
            return;
        }
        let Some(actual) = actual else {
            self.apple.not_written(planned, AppleDoubleSkip::NotWritten);
            return;
        };
        if !self.placer.created.contains(planned) {
            self.apple
                .folder_placed(planned, actual, None, &mut self.report.warnings);
            return;
        }
        match open_path(self.root, actual) {
            Ok(directory) => {
                self.apple.folder_placed(
                    planned,
                    actual,
                    Some(&directory),
                    &mut self.report.warnings,
                );
            }
            Err(error) => {
                self.report.warnings.push(format!(
                    "Could not open the folder {actual:?} to apply its macOS metadata: {error}."
                ));
                self.apple.not_written(planned, AppleDoubleSkip::NotWritten);
            }
        }
    }
}

pub(super) fn folder_identity(directory: &Dir) -> io::Result<Identity> {
    #[cfg(unix)]
    {
        Ok(Identity::from_metadata(&directory.dir_metadata()?))
    }
    #[cfg(not(unix))]
    {
        Identity::of(&File::from_std(directory.try_clone()?.into_std_file()))
    }
}

/// Set the metadata in a member's `bytes` on `target`, a file or folder
/// this extraction wrote. The bytes were checked when they were read;
/// `None` if they no longer parse.
#[cfg(target_os = "macos")]
pub(super) fn set_on(
    target: &impl std::os::fd::AsFd,
    bytes: &[u8],
    folder: bool,
) -> Option<Applied> {
    let metadata = format::parse(bytes).ok()?;
    Some(format::apply(&metadata, folder, |name, value| {
        rustix::fs::fsetxattr(target, name, value, rustix::fs::XattrFlags::empty())
            .map_err(io::Error::from)
    }))
}

/// Only macOS stores this metadata; the plan applies none elsewhere.
#[cfg(not(target_os = "macos"))]
pub(super) fn set_on<T>(_target: &T, bytes: &[u8], folder: bool) -> Option<Applied> {
    let metadata = format::parse(bytes).ok()?;
    Some(format::apply(&metadata, folder, |_, _| {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }))
}

/// The members of a preview, checked against what exists: a member whose
/// item is skipped or merged into an existing folder is not applied, and
/// one whose item is kept under a new name describes that name. A member
/// kept as a file whose path is skipped is not written, and one kept under
/// a new name, or in a folder kept under one, is written there.
pub(super) fn review(
    plan: &ExtractionPlan,
    items: &[PreviewItem],
    placement: Placement,
) -> Vec<AppleDoubleItem> {
    if plan.apple_double.is_empty() {
        return Vec::new();
    }
    let actions: HashMap<&str, &OutputAction> = items
        .iter()
        .map(|item| (item.path.as_str(), &item.action))
        .collect();
    let renamed = || {
        items.iter().filter_map(|item| match &item.action {
            OutputAction::KeepBoth { written } => Some((item.path.as_str(), written.as_str())),
            _ => None,
        })
    };
    let skip = |reason| AppleDoubleAction::Skip { reason };
    plan.apple_double
        .iter()
        .map(|item| {
            let mut item = item.clone();
            match &mut item.action {
                AppleDoubleAction::Skip { .. } => {}
                AppleDoubleAction::Keep { written } => {
                    if let Some(OutputAction::Skip { .. }) = actions.get(written.as_str()) {
                        item.action = skip(AppleDoubleSkip::FileNotWritten);
                    } else if let Some(path) = moved(written, renamed(), true) {
                        *written = path;
                    }
                }
                AppleDoubleAction::Apply if item.describes.is_empty() => {
                    if placement == Placement::ExistingDirectory {
                        item.action = skip(AppleDoubleSkip::Existed);
                    }
                }
                AppleDoubleAction::Apply => match actions.get(item.describes.as_str()) {
                    Some(OutputAction::Skip { .. }) => {
                        item.action = skip(AppleDoubleSkip::NotWritten);
                    }
                    Some(OutputAction::Merge) => item.action = skip(AppleDoubleSkip::Existed),
                    _ => {
                        if let Some(path) = moved(&item.describes, renamed(), true) {
                            item.describes = path;
                        }
                    }
                },
            }
            item
        })
        .collect()
}
