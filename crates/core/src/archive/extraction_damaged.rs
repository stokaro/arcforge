//! An extraction leaves out a file whose data is damaged and goes on with the
//! others (#1061, #1062). It removes the unfinished copy, and a file that the
//! copy was to replace stays as it was.
//!
//! Damage of the data does that: a wrong checksum, a wrong size, or data that
//! does not decode. So does a method that ArcForge does not read and that is
//! only found in the data (#1067). A wrong password, a missing volume, an
//! error of the disk, a limit and Cancel stop the extraction.

use std::borrow::Cow;
use std::collections::HashMap;

use cap_std::fs::{Dir, File};

use super::super::{AppleDoubleSkip, ArchiveError, EntryId, EntryStream, StreamTotals};
use super::{
    ExtractionReport, Output, Placer, PlannedExtractionEntry, Quoted, SkipReason, SkippedOutput,
    WriteKind, finish_replacement_stage, remove_temporary,
};

/// How many reasons a report gives. An archive can lack thousands of files, so
/// after these the rest are only counted.
const REASONS: usize = 10;

/// What a format says about an entry that it cannot read because of damage to
/// the data before it. The entry is then damaged as well, although the error
/// is not about its own data.
pub(in crate::archive) const AFTER_DAMAGE: &str =
    "the entry comes after damaged data in its solid block";

/// Why files are missing: each reason once, with the first file that has it.
#[derive(Default)]
pub(super) struct Reasons {
    /// A reason, the first file, and how many have it.
    found: Vec<(String, String, u64)>,
    places: HashMap<String, usize>,
    /// How many files have other reasons.
    more: u64,
}

impl Reasons {
    fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    pub(super) fn add(&mut self, reason: &str, path: &str) {
        if let Some(&place) = self.places.get(reason) {
            self.found[place].2 += 1;
        } else if self.found.len() < REASONS {
            self.places.insert(reason.to_owned(), self.found.len());
            self.found.push((reason.to_owned(), path.to_owned(), 1));
        } else {
            self.more += 1;
        }
    }

    /// A sentence for each reason. `one` and `many` say what happened to a
    /// file and to several, and `where_else` where the other reasons are.
    pub(super) fn notes(&self, one: &str, many: &str, where_else: &str) -> Vec<String> {
        let mut notes: Vec<String> = self
            .found
            .iter()
            .map(|(reason, path, count)| {
                // Some reasons are a clause and others whole sentences.
                let end = if reason.ends_with('.') { "" } else { "." };
                let note = format!("“{path}” {one}: {reason}{end}");
                match count - 1 {
                    0 => note,
                    1 => format!("{note} The same is true of 1 more file."),
                    more => format!("{note} The same is true of {more} more files."),
                }
            })
            .collect();
        match self.more {
            0 => {}
            1 => notes.push(format!(
                "1 more file {one} for another reason. {where_else}"
            )),
            more => notes.push(format!(
                "{more} more files {many} for other reasons. {where_else}"
            )),
        }
        notes
    }
}

/// The entries that an extraction left out while it read them.
#[derive(Default)]
pub(super) struct Damaged {
    entries: HashMap<EntryId, SkipReason>,
    /// What is damaged.
    reasons: Reasons,
    /// What is in a method that ArcForge does not read.
    unread: Reasons,
    /// The first file that has a password that was not given, if it is not
    /// damaged.
    locked: Option<ArchiveError>,
    /// Whether the data of any file was right.
    pub(super) read: bool,
    /// The archive is damaged from some point on.
    cut: bool,
}

/// What follows the path of a damaged file in a warning.
const LEFT_OUT: (&str, &str) = (
    "is damaged and was left out",
    "are damaged and were left out",
);

/// What follows the path of a file that ArcForge cannot read.
pub(super) const NOT_READ: &str = "cannot be extracted";

/// Whether a warning of an extraction is about files left out for damage.
pub(in crate::archive) fn names_damaged(warning: &str) -> bool {
    warning.contains(&format!("” {}: ", LEFT_OUT.0)) || warning.ends_with(SEE_TEST)
}

/// Where the reasons are that a report does not give.
const SEE_TEST: &str = "Test the archive to see them.";

/// Why an entry cannot be read, when `error` says that it is in a method or
/// an encryption that ArcForge does not read.
pub(in crate::archive) fn unread(error: &ArchiveError) -> Option<Cow<'static, str>> {
    matches!(error, ArchiveError::Unsupported(_)).then(|| problem(error).into())
}

/// What is wrong, without the name of the format in front.
pub(in crate::archive) fn problem(error: &ArchiveError) -> String {
    let (problem, end) = match error {
        ArchiveError::InvalidArchive(problem) | ArchiveError::Unsupported(problem) => (problem, ""),
        ArchiveError::DamagedOrEncrypted { problem, .. } => {
            (problem, ", or it has a password that was not given")
        }
        other => return other.to_string(),
    };
    let plain = problem
        .strip_prefix("invalid ")
        .and_then(|rest| rest.split_once(" archive: "))
        .map_or(problem.as_str(), |(_, problem)| problem);
    format!("{}{end}", plain.trim_end_matches('.'))
}

impl Damaged {
    /// Whether an entry that a hard link or copy names was left out. The link
    /// is then left out for the same kind of reason.
    pub(super) fn of_link(&self, entries: &[EntryId], source: &str) -> Option<ArchiveError> {
        let reason = entries.iter().find_map(|id| self.entries.get(id))?;
        let source = Quoted(source);
        Some(match reason {
            SkipReason::NotRead => {
                let reason = format!("it has the data of {source}, which cannot be extracted");
                ArchiveError::Unsupported(reason)
            }
            _ => {
                let reason = format!("it has the data of {source}, which is damaged");
                ArchiveError::InvalidArchive(reason)
            }
        })
    }

    /// What the end of the stream means for the extraction. A stream that is
    /// damaged from some point on says so again there.
    pub(super) fn end(
        &mut self,
        end: Result<StreamTotals, ArchiveError>,
    ) -> Result<(), ArchiveError> {
        match end {
            Err(ArchiveError::InvalidArchive(_)) if !self.entries.is_empty() => {
                self.cut = true;
                Ok(())
            }
            end => end.map(drop),
        }
    }

    /// Say in `report` why files are missing, after `operation`. When every
    /// file could have a password that was not given, the extraction fails
    /// with that instead.
    pub(super) fn finish(
        self,
        operation: Result<(), ArchiveError>,
        report: &mut ExtractionReport,
    ) -> Result<(), ArchiveError> {
        if self.cut || matches!(operation, Err(ArchiveError::InvalidArchive(_))) {
            report
                .warnings
                .push("The archive could not be read to the end.".into());
        }
        if let Some(locked) = self.locked
            && !self.read
            && operation.is_ok()
        {
            report.skipped.retain(|output| {
                let read = output.entry_id;
                output.reason != SkipReason::Damaged
                    && !read.is_some_and(|id| self.entries.contains_key(&id))
            });
            report
                .completed_entries
                .retain(|id| !self.entries.contains_key(id));
            report.damage = None;
            return Err(locked);
        }
        let (one, many) = LEFT_OUT;
        let damaged = self.reasons.notes(one, many, SEE_TEST);
        let unread = self.unread.notes(NOT_READ, NOT_READ, SEE_TEST);
        report.warnings.extend(damaged.into_iter().chain(unread));
        operation
    }
}

impl ExtractionReport {
    /// Why the first of the files that [`Self::unread`] counts is missing,
    /// with its name, for a caller that needs every file.
    pub fn unread_file(&self) -> Option<ArchiveError> {
        let first = |reason| {
            let output = self.skipped.iter().find(|output| output.reason == reason)?;
            Some(&output.path)
        };
        if let Some(path) = first(SkipReason::Damaged) {
            return Some(match self.damage.as_deref() {
                Some(error @ (ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))) => {
                    let problem = problem(error);
                    ArchiveError::InvalidArchive(format!("“{path}” is damaged: {problem}"))
                }
                Some(error) => error.clone(),
                None => ArchiveError::InvalidArchive(format!("“{path}” is damaged")),
            });
        }
        let path = first(SkipReason::NotRead)?;
        // The warnings have each reason with the first file that has it.
        let named = format!("“{path}” {NOT_READ}");
        let reason = self.warnings.iter().find(|text| text.starts_with(&named));
        let reason = reason.map_or(&*named, |reason| reason.trim_end_matches('.'));
        Some(ArchiveError::Unsupported(reason.to_owned()))
    }
}

/// Remove the file `name` that this extraction created in `directory`, if the
/// name still holds it.
fn remove_unfinished(directory: &Dir, name: &str, file: File) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // The file was opened without the right to delete it.
        super::links::Identity::of(&file)?.check_named(directory, name)?;
        drop(file);
        directory.remove_file(name)
    }
    #[cfg(not(windows))]
    remove_temporary(directory, name, &file)
}

impl Placer<'_> {
    /// The output `path`, written to `file` so far, is left out: another one
    /// can have the number that its name got.
    pub(super) fn give_back(&mut self, path: &str, file: &File, numbered: bool) {
        if numbered {
            self.reserved.remove(&self.rules.key(path));
        }
        self.disk.forget_file(file);
    }
}

impl Output<'_, '_> {
    /// Whether the extraction goes on without the entry that `stream` could
    /// not read because of `error`.
    pub(super) fn goes_on_after(&self, stream: &mut dyn EntryStream, error: &ArchiveError) -> bool {
        let of_the_file = matches!(
            error,
            ArchiveError::InvalidArchive(_)
                | ArchiveError::DamagedOrEncrypted { .. }
                | ArchiveError::Unsupported(_)
        );
        of_the_file && stream.resume_after_entry_error()
    }

    /// Report the entry `id`, which the stream could not read because of
    /// `error`. Its output is `path`, and `before` is what the stream had
    /// given before it.
    pub(super) fn left_out(
        &mut self,
        stream: &dyn EntryStream,
        (id, path): (EntryId, String),
        before: u64,
        error: &ArchiveError,
    ) {
        // The stream counts what it gave of the entry, and no file holds it.
        let given = stream.totals().bytes_written;
        self.link_bytes = self.link_bytes.saturating_add(given.saturating_sub(before));
        self.report.bytes_written = given
            .saturating_add(self.local_bytes)
            .saturating_sub(self.link_bytes);
        self.crc32_verified = false;
        if matches!(error, ArchiveError::DamagedOrEncrypted { .. }) {
            self.damaged.locked.get_or_insert_with(|| error.clone());
        }
        let reason = match error {
            ArchiveError::Unsupported(problem) if !problem.contains(AFTER_DAMAGE) => {
                SkipReason::NotRead
            }
            _ => SkipReason::Damaged,
        };
        let reasons = match reason {
            SkipReason::NotRead => &mut self.damaged.unread,
            _ => &mut self.damaged.reasons,
        };
        // Damage says more about the archive than an unknown method.
        if self.report.damage.is_none() || reason == SkipReason::Damaged && reasons.is_empty() {
            self.report.damage = Some(Box::new(error.clone()));
        }
        reasons.add(&problem(error), &path);
        self.damaged.entries.insert(id, reason);
        self.report.skipped.push(SkippedOutput {
            entry_id: Some(id),
            path,
            reason,
        });
    }

    /// Leave out the planned file `entry`, whose unfinished copy is `file`
    /// with the name `written` in `directory`. Fails with `error` when that
    /// copy cannot be removed: the report then names it as unfinished.
    pub(super) fn leave_out_file(
        &mut self,
        stream: &dyn EntryStream,
        entry: &PlannedExtractionEntry,
        (directory, written, path): (&Dir, &str, String),
        (file, how): (File, WriteKind),
        before: u64,
        error: ArchiveError,
    ) -> Result<(), ArchiveError> {
        self.placer
            .give_back(&path, &file, matches!(how, WriteKind::KeepBoth));
        let removed = match how {
            WriteKind::Replace { stage, .. } => {
                finish_replacement_stage(&stage, directory, &file, true, &mut self.report.warnings);
                Ok(())
            }
            #[cfg(any(unix, windows))]
            WriteKind::Whole { hidden } => remove_temporary(directory, &hidden, &file),
            WriteKind::New | WriteKind::KeepBoth => remove_unfinished(directory, written, file),
        };
        if let Err(problem) = removed {
            self.report.warnings.push(format!(
                "Could not remove the unfinished copy of a file that could not be read at {path:?}: {problem}"
            ));
            return Err(error);
        }
        self.report.incomplete = None;
        self.left_out(stream, (entry.entry_id, path), before, &error);
        self.done_without(entry);
        Ok(())
    }

    /// Count the planned `entry` as done although nothing was written.
    pub(super) fn done_without(&mut self, entry: &PlannedExtractionEntry) {
        self.report.completed_entries.push(entry.entry_id);
        self.apple
            .not_written(&entry.path, AppleDoubleSkip::NotWritten);
        self.publish(None);
    }
}
