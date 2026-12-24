//! State and actions for an owned desktop extraction conflict review.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use arcforge_core::archive::{ConflictChoice, ExtractionPreview, escape_display};

use super::{ArchiveWorkspace, ExtractionState, bounded_display, extract_into, native_path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractionConflictAction {
    Choose { row: usize, choice: ConflictChoice },
    ApplyToAll(ConflictChoice),
    Back,
    Cancel,
    Continue,
}

/// A read-only view of virtualized rows. The preview and row index are fixed
/// for a review. Sharing its live choices avoids copying every path when a
/// user changes one row, even after applying a choice to all items.
#[derive(Clone)]
pub struct ExtractionConflictRows {
    pub serial: u64,
    pub revision: u64,
    pub count: usize,
    pub(super) preview: Arc<ExtractionPreview>,
    pub(super) rows: Arc<[usize]>,
    pub(super) names: Arc<BTreeMap<String, usize>>,
    pub(super) choices: Arc<RwLock<BTreeMap<String, ConflictChoice>>>,
}

pub struct ExtractionConflictRow {
    /// The path, or the one in the archive and the new name.
    pub path: String,
    /// Why the item needs a choice.
    pub reason: &'static str,
    /// Keep Both gives the new name in `path`. See
    /// [`extraction_choice_label`].
    pub new_name: bool,
    pub allowed: &'static [ConflictChoice],
    pub choice: Option<ConflictChoice>,
}

impl ExtractionConflictRows {
    pub fn row(&self, index: usize) -> Option<ExtractionConflictRow> {
        let item = &self.preview.items[*self.rows.get(index)?];
        let allowed = extract_into::allowed(item);
        Some(ExtractionConflictRow {
            path: bounded_display(&extract_into::row_path(item, &self.preview, &self.names)),
            reason: extract_into::reason_label(item, &self.preview, &self.names),
            new_name: extract_into::needs_name(item),
            allowed,
            choice: extract_into::choice_for(
                item,
                &self
                    .choices
                    .read()
                    .expect("only the workspace changes choices"),
            ),
        })
    }
}

pub struct ExtractionConflictReview {
    pub rows: ExtractionConflictRows,
    pub heading: String,
    pub destination: String,
    pub summary: String,
    pub notice: String,
    pub chosen: usize,
    pub can_continue: bool,
    pub action: &'static str,
    pub apply_to_all: Vec<ConflictChoice>,
    /// Every row is about a new name, so the Keep Both button is too.
    pub new_names: bool,
}

/// The label of a choice, for a row whose Keep Both gives a `new_name`.
pub fn extraction_choice_label(choice: ConflictChoice, new_name: bool) -> &'static str {
    if new_name && choice == ConflictChoice::KeepBoth {
        extract_into::NEW_NAME
    } else {
        extract_into::choice_label(choice)
    }
}

impl ArchiveWorkspace {
    pub fn set_native_extraction_conflicts_attached(&mut self, attached: bool) {
        self.native_extraction_conflicts_attached = attached;
    }

    pub fn native_extraction_conflicts(&self) -> Option<ExtractionConflictReview> {
        let conflicts = self.visible_native_extraction_conflicts()?;
        let destination = self.extraction.target();
        let count = conflicts.rows.len();
        let folder = extract_into::folder_name(&destination);
        let names = conflicts.name_count();
        let mut notice = extract_into::conflict_notice(count, names).to_owned();
        for warning in &conflicts.preview.warnings {
            notice.push('\n');
            notice.push_str(&escape_display(warning));
        }
        Some(ExtractionConflictReview {
            rows: conflicts.native_rows(self.extraction_conflict_serial),
            heading: extract_into::conflict_heading(count, names, &folder),
            destination: native_path::bounded(&destination),
            summary: conflicts.summary().to_owned(),
            notice,
            chosen: conflicts.chosen(),
            can_continue: self.can_run_extraction() && conflicts.complete(),
            action: if conflicts.preview.metadata.is_some() {
                "Review Metadata…"
            } else {
                "Extract"
            },
            new_names: conflicts.only_names(),
            apply_to_all: extract_into::BULK_CHOICES
                .into_iter()
                .filter(|&choice| conflicts.any_allows(choice))
                .collect(),
        })
    }

    fn visible_native_extraction_conflicts(&self) -> Option<&extract_into::Conflicts> {
        if !self.native_extraction_conflicts_attached
            || !self.extraction.open
            || self.native_picker_pending()
            || self.password_pending()
            || self.modal_archive_alert_pending()
        {
            return None;
        }
        match &self.extraction.state {
            ExtractionState::Conflicts(conflicts) => Some(conflicts),
            _ => None,
        }
    }

    pub fn answer_native_extraction_conflict(
        &mut self,
        serial: u64,
        action: ExtractionConflictAction,
        context: &egui::Context,
    ) {
        if self.extraction_conflict_serial != serial
            || self.visible_native_extraction_conflicts().is_none()
        {
            return;
        }
        use ExtractionConflictAction as Action;
        use extract_into::ConflictStep;
        match action {
            Action::Choose { row, choice } => {
                if let ExtractionState::Conflicts(conflicts) = &mut self.extraction.state
                    && row < conflicts.rows.len()
                {
                    conflicts.set(row, choice);
                }
            }
            Action::ApplyToAll(choice) => {
                if extract_into::BULK_CHOICES.contains(&choice)
                    && let ExtractionState::Conflicts(conflicts) = &mut self.extraction.state
                {
                    conflicts.apply_to_all(choice);
                }
            }
            Action::Back => self.apply_conflict_step(ConflictStep::Back, context),
            Action::Cancel => self.apply_conflict_step(ConflictStep::Dismiss, context),
            Action::Continue if self.can_run_extraction() => {
                self.apply_conflict_step(ConflictStep::Extract, context);
            }
            Action::Continue => {}
        }
        context.request_repaint();
    }
}
