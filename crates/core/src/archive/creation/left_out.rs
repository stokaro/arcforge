//! What a new archive does not have of its inputs, and what it has in
//! another way than the disk (#1153).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use super::{CreateFormat, CreateReport};
use crate::archive::inputs::live::{Changes, Happened};
use crate::archive::inputs::{InputPlan, InputSkip, PlannedInput, StagedInput};
use crate::archive::rar::RarVersion;
use crate::archive::tar::{TarVariant, ustar_time};

/// Something the user named, or that a named folder has, and that is not in
/// the new archive. What a filter leaves out is the choice of the user and is
/// not one of these.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LeftOut {
    /// Its path in the archive, if it were there. A folder's ends in `/`.
    pub path: String,
    pub reason: InputSkip,
}

/// An item of the new archive that is not as it is on disk.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ItemNote {
    /// The path in the archive.
    pub path: String,
    #[serde(flatten)]
    pub note: NoteKind,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NoteKind {
    /// The format cannot hold the time and has the nearest one.
    TimeNearest,
    /// The format cannot hold the time and has none.
    TimeLeftOut,
    /// Its name on disk is not UTF-8, which the format cannot hold. It has the
    /// readable one that the report shows (#1156).
    NameReadable,
    /// Something wrote to it before or while it was read. The archive has the
    /// bytes that were read (#1154).
    Changed,
}

impl std::fmt::Display for NoteKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TimeNearest => {
                "the format cannot hold its modification time, so it has the nearest one"
            }
            Self::TimeLeftOut => "the format cannot hold its modification time, so it has none",
            Self::NameReadable => {
                "its name on disk is not UTF-8, which the format cannot hold, so it is stored under this one"
            }
            Self::Changed => {
                "it changed while the archive was written, and is stored as it was read"
            }
        })
    }
}

impl CreateReport {
    /// Whether the archive has everything that was asked for, and nothing
    /// changed while it was read.
    pub fn is_complete(&self) -> bool {
        self.left_out.is_empty() && self.changed().next().is_none()
    }

    /// The paths of the items that changed while the archive was written.
    pub fn changed(&self) -> impl Iterator<Item = &str> {
        let notes = self.notes.iter();
        notes
            .filter(|item| item.note == NoteKind::Changed)
            .map(|item| item.path.as_str())
    }

    /// Add what became of the inputs that changed. `path` gives the path in
    /// the archive of one on disk.
    pub(in crate::archive) fn happened(
        &mut self,
        happened: Happened,
        path: impl Fn(&Path) -> String,
    ) {
        self.skipped += happened.left_out.len();
        let left_out = happened.left_out.into_iter();
        self.left_out
            .extend(left_out.map(|(source, reason)| LeftOut {
                path: path(&source),
                reason,
            }));
        let changed = happened.changed.iter();
        self.notes.extend(changed.map(|source| ItemNote {
            path: path(source),
            note: NoteKind::Changed,
        }));
    }

    /// Add what `plan`, as `format` writes it, leaves out and changes, and
    /// what became of the inputs that changed meanwhile.
    pub(super) fn describe(&mut self, plan: &InputPlan, format: &CreateFormat, changes: Changes) {
        self.left_out.extend(plan.left_out());
        self.notes.extend(notes(plan, format));
        let Changes {
            mut happened,
            again,
        } = changes;
        if happened.changed.is_empty() && happened.left_out.is_empty() && again.is_empty() {
            return;
        }
        // An input that was read again may be a copy, which has another path.
        let known: BTreeMap<&Path, &str> = plan
            .items
            .iter()
            .filter_map(|item| Some((item.staged()?.source.as_path(), item.path.as_str())))
            .filter(|(source, _)| {
                happened.changed.contains(*source) || happened.left_out.contains_key(*source)
            })
            .collect();
        let path = |source: &Path| {
            let path = known.get(source).copied();
            path.map_or_else(|| source.to_string_lossy().into_owned(), str::to_owned)
        };
        happened
            .changed
            .retain(|source| !again.contains(&path(source)));
        self.notes.extend(again.into_iter().map(|path| ItemNote {
            path,
            note: NoteKind::Changed,
        }));
        self.happened(happened, path);
    }
}

/// What `format` does not keep of the items that `plan` writes.
pub(super) fn notes<'a>(
    plan: &'a InputPlan,
    format: &'a CreateFormat,
) -> impl Iterator<Item = ItemNote> + 'a {
    let holds_bytes = matches!(
        format,
        CreateFormat::Zip | CreateFormat::Tar(_) | CreateFormat::Stream(_)
    );
    let of = move |item: &'a PlannedInput| {
        let input = item.staged()?;
        let name = (!holds_bytes && item.has_raw_name()).then_some(NoteKind::NameReadable);
        let notes = [name, time_note(format, input)].into_iter().flatten();
        Some(notes.map(|note| ItemNote {
            path: item.path.clone(),
            note,
        }))
    };
    plan.items.iter().filter_map(of).flatten()
}

/// What becomes of the time of `input` in `format`, if it is not kept.
pub(in crate::archive) fn time_note(
    format: &CreateFormat,
    input: &StagedInput,
) -> Option<NoteKind> {
    let modified = input.modified?;
    match format {
        CreateFormat::Zip => {
            (input.zip_time().utc_seconds().is_none()).then_some(NoteKind::TimeNearest)
        }
        CreateFormat::Cab => {
            (!input.directory && !input.zip_time().has_dos_date()).then_some(NoteKind::TimeNearest)
        }
        CreateFormat::Rar(options) if options.version == RarVersion::Rar4 => {
            (!input.zip_time().has_dos_date()).then_some(NoteKind::TimeLeftOut)
        }
        CreateFormat::Tar(options) if options.variant == TarVariant::Ustar => {
            (ustar_time(modified).is_none()).then_some(NoteKind::TimeNearest)
        }
        CreateFormat::SevenZip(_) | CreateFormat::Wim(_) => {
            (!input.has_windows_time()).then_some(NoteKind::TimeLeftOut)
        }
        // A stream has no times at all, which its policy says. The others
        // hold any time.
        CreateFormat::Stream(_) | CreateFormat::Rar(_) | CreateFormat::Tar(_) => None,
    }
}
