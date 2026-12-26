//! Whether an extraction took everything out of its archive, so that the
//! archive can be moved.
//!
//! Every file, folder and link the archive holds is required. The rule does
//! not depend on why one is missing: a selection, a filter, Skip for a file
//! that exists, an unsafe link and a failure all keep the archive. Only
//! folders that a flat extraction or Skip Empty Folders leaves out are not
//! required, because they hold nothing themselves. Nor is macOS metadata that
//! has only attributes the system gives each file itself.

use std::collections::{HashMap, HashSet};

use super::plan::shown;
use crate::archive::apple_double::is_system_managed;
use crate::archive::placement::SkipReason;
use crate::archive::recovery::RECOVERED_FORMAT;
use crate::archive::source::SourceLocation;
use crate::archive::{
    AppleDoubleContent, AppleDoubleResult, ArchiveSnapshot, EntryId, ExtractionReport,
    ExtractionStatus,
};

/// Why an archive cannot be moved after any extraction, or `None`.
pub(super) fn never_whole(snapshot: &ArchiveSnapshot) -> Option<String> {
    if snapshot.is_lent()
        || snapshot
            .location
            .as_ref()
            .is_some_and(SourceLocation::is_nested)
    {
        return Some(
            "it is inside another archive, and only the file that holds both could be moved".into(),
        );
    }
    if snapshot.session.has_shared_inputs() {
        return Some("it reads shared files that must stay in place".into());
    }
    if snapshot.capabilities().format.id == RECOVERED_FORMAT {
        return Some(
            "its list was recovered by a scan, which cannot show that it is complete".into(),
        );
    }
    let layer = snapshot
        .location
        .as_ref()
        .and_then(|location| location.layers.last());
    if layer.is_some_and(|layer| layer.interpretation.starts_after_program()) {
        return Some("its file also holds a program or other data before the archive".into());
    }
    snapshot.session.unlisted_part()
}

/// Fail with the reason unless `report` says that everything `snapshot`
/// holds was extracted.
pub(super) fn check_whole(
    snapshot: &ArchiveSnapshot,
    report: &ExtractionReport,
) -> Result<(), String> {
    if let Some(reason) = never_whole(snapshot) {
        return Err(reason);
    }
    if report.status != ExtractionStatus::Completed
        || report.error.is_some()
        || report.incomplete.is_some()
    {
        return Err("the extraction did not finish".into());
    }
    let done: HashSet<EntryId> = report.completed_entries.iter().copied().collect();
    let skipped: HashMap<EntryId, SkipReason> = report
        .skipped
        .iter()
        .filter_map(|output| Some((output.entry_id?, output.reason)))
        .collect();
    let metadata: HashMap<EntryId, &AppleDoubleResult> = report
        .apple_double
        .iter()
        .map(|outcome| (outcome.entry_id, &outcome.result))
        .collect();
    let missing = snapshot.entries.iter().filter_map(|entry| {
        if entry.is_top_folder() {
            return None;
        }
        let why = match (skipped.get(&entry.id), metadata.get(&entry.id)) {
            // A folder without anything of its own.
            (Some(SkipReason::Layout | SkipReason::MacMetadataFolder), _) if entry.is_directory => {
                return None;
            }
            (Some(SkipReason::Damaged), _) => "is damaged",
            (Some(_), _) => "was skipped",
            (None, Some(AppleDoubleResult::Applied { not_applied, .. }))
                if not_applied.iter().all(|left| is_system_managed(&left.name)) =>
            {
                return None;
            }
            (None, Some(_)) if only_system_metadata(snapshot, entry.id) => return None,
            (None, Some(AppleDoubleResult::Applied { .. })) => "was applied only in part",
            (None, Some(AppleDoubleResult::Skipped { .. })) => "was not applied",
            (None, Some(AppleDoubleResult::Kept { .. })) => return None,
            (None, None) if done.contains(&entry.id) => return None,
            (None, None) => "was not selected",
        };
        Some((entry, why))
    });
    // A file says more than the metadata beside it, which comes first.
    let mut missing: Vec<_> = missing.collect();
    missing.sort_by_key(|(entry, _)| metadata.contains_key(&entry.id));
    let Some((first, why)) = missing.first() else {
        return Ok(());
    };
    let name = shown(std::path::Path::new(&first.name.display));
    Err(match missing.len() - 1 {
        0 => format!("“{name}” {why}"),
        1 => format!("“{name}” {why}, and 1 more item is not extracted"),
        more => format!("“{name}” {why}, and {more} more items are not extracted"),
    })
}

/// Whether the metadata member `id` was read and holds only attributes that
/// the system gives each file itself. macOS `tar` stores such a member for
/// every file, folder and link.
fn only_system_metadata(snapshot: &ArchiveSnapshot, id: EntryId) -> bool {
    snapshot.apple_double_member(id).is_some_and(|member| {
        matches!(member.content, AppleDoubleContent::Metadata { summary }
            if summary.is_system_managed())
    })
}
