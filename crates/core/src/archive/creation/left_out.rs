//! What a new archive does not have of its inputs, and what it has in
//! another way than the disk (#1153).

use serde::Serialize;

use super::{CreateFormat, CreateReport};
use crate::archive::inputs::{InputPlan, InputSkip, StagedInput};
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
}

impl std::fmt::Display for NoteKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TimeNearest => {
                "the format cannot hold its modification time, so it has the nearest one"
            }
            Self::TimeLeftOut => "the format cannot hold its modification time, so it has none",
        })
    }
}

impl CreateReport {
    /// Whether the archive has everything that was asked for, as it was read
    /// from disk.
    pub fn is_complete(&self) -> bool {
        self.left_out.is_empty()
    }

    /// Add what `plan`, as `format` writes it, leaves out and changes.
    pub(in crate::archive) fn describe(&mut self, plan: &InputPlan, format: &CreateFormat) {
        self.left_out.extend(plan.left_out());
        self.notes.extend(notes(plan, format));
    }
}

/// What `format` does not keep of the items that `plan` writes.
pub(super) fn notes<'a>(
    plan: &'a InputPlan,
    format: &'a CreateFormat,
) -> impl Iterator<Item = ItemNote> + 'a {
    plan.items.iter().filter_map(|item| {
        let note = time_note(format, item.staged()?)?;
        Some(ItemNote {
            path: item.path.clone(),
            note,
        })
    })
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
