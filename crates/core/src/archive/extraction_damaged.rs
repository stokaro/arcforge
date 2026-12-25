//! An extraction leaves out a file whose data is damaged and goes on with the
//! others (#1061, #1062). It removes the unfinished copy, and a file that the
//! copy was to replace stays as it was.
//!
//! Only damage of the data does that: a wrong checksum, a wrong size, or data
//! that does not decode. A wrong password, a missing volume, an error of the
//! disk, a limit and Cancel stop the extraction.

use std::collections::{HashMap, HashSet};

use cap_std::fs::{Dir, File};

use super::super::{AppleDoubleSkip, ArchiveError, EntryId, EntryStream, StreamTotals};
use super::{
    ExtractionReport, Output, PlannedExtractionEntry, SkipReason, SkippedOutput, WriteKind,
    finish_replacement_stage,
};

/// How many reasons a report gives. An archive can lack thousands of files, so
/// after these the rest are only counted.
const REASONS: usize = 10;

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

/// The entries that an extraction left out because of damage.
#[derive(Default)]
pub(super) struct Damaged {
    entries: HashSet<EntryId>,
    reasons: Reasons,
    /// The first file that has a password that was not given, if it is not
    /// damaged.
    locked: Option<ArchiveError>,
    /// Whether the data of any file was right.
    pub(super) read: bool,
    /// The archive is damaged from some point on.
    cut: bool,
}

/// What is wrong, without the name of the format in front.
fn problem(error: &ArchiveError) -> String {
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
    /// Whether an entry that a hard link or copy names was left out.
    pub(super) fn has_any(&self, entries: &[EntryId]) -> bool {
        entries.iter().any(|id| self.entries.contains(id))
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
            report
                .skipped
                .retain(|output| output.reason != SkipReason::Damaged);
            report
                .completed_entries
                .retain(|id| !self.entries.contains(id));
            report.damage = None;
            return Err(locked);
        }
        report.warnings.extend(self.reasons.notes(
            "is damaged and was left out",
            "are damaged and were left out",
            "Test the archive to see them.",
        ));
        operation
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
    super::remove_temporary(directory, name, &file)
}

impl Output<'_, '_> {
    /// Whether the extraction goes on without the entry that `stream` could
    /// not read because of `error`.
    pub(super) fn goes_on_after(&self, stream: &mut dyn EntryStream, error: &ArchiveError) -> bool {
        let damaged = match error {
            ArchiveError::InvalidArchive(_) | ArchiveError::DamagedOrEncrypted { .. } => true,
            // Every planned entry can be read, so this one is after the
            // damage in its solid block.
            ArchiveError::Unsupported(_) => !self.damaged.entries.is_empty(),
            _ => false,
        };
        damaged && stream.resume_after_entry_error()
    }

    /// Report the damaged entry `id`, whose output is `path`. `before` is what
    /// the stream had given before it.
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
        self.report
            .damage
            .get_or_insert_with(|| Box::new(error.clone()));
        self.damaged.entries.insert(id);
        self.damaged.reasons.add(&problem(error), &path);
        self.report.skipped.push(SkippedOutput {
            entry_id: Some(id),
            path,
            reason: SkipReason::Damaged,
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
        match how {
            WriteKind::Replace { stage, .. } => {
                finish_replacement_stage(&stage, directory, &file, true, &mut self.report.warnings)
            }
            WriteKind::New | WriteKind::KeepBoth => {
                if let Err(problem) = remove_unfinished(directory, written, file) {
                    self.report.warnings.push(format!(
                        "Could not remove the unfinished copy of a damaged file at {path:?}: {problem}"
                    ));
                    return Err(error);
                }
            }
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
