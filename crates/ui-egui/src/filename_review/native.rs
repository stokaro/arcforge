use std::sync::Arc;

use arcforge_core::archive::{CommentChoice, FilenameChoice, FilenameEncoding};

use super::{PreparedChange, PreparedFilenameReview, ReviewPurpose, ReviewScope};
use crate::{ArchiveWorkspace, escape_display, name_candidate_origin};

/// User intents from the desktop review. The workspace validates each intent
/// before running the same worker operations used by the portable review.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FilenameReviewAction {
    Scope(usize),
    Encoding(usize),
    Recovery(bool),
    Remember(bool),
    Reset,
    Forget,
    Apply,
    Cancel,
}

pub struct FilenameReviewView {
    pub conversion: bool,
    pub scopes: Vec<String>,
    pub scope: usize,
    pub encodings: Vec<String>,
    pub encoding: usize,
    pub recovery: bool,
    pub can_recover: bool,
    pub remember: bool,
    pub can_remember: bool,
    pub can_forget: bool,
    pub applying: bool,
    pub can_apply: bool,
    pub summary: String,
    pub preview: Option<FilenameReviewPreview>,
}

#[derive(Clone)]
pub struct FilenameReviewPreview(Arc<PreparedFilenameReview>);

impl FilenameReviewPreview {
    /// Compare immutable row sources while the table retains the previous one.
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    pub fn row_count(&self) -> usize {
        match &self.0.change {
            PreparedChange::Interpretation(preview) => preview.rows.len(),
            PreparedChange::Conversion(plan) => plan.rows.len(),
        }
    }

    pub fn path(&self, index: usize, proposed: bool) -> Option<String> {
        let path = match &self.0.change {
            PreparedChange::Interpretation(preview) => {
                let row = preview.rows.get(index)?;
                if proposed {
                    &row.proposed_path
                } else {
                    &row.previous_path
                }
            }
            PreparedChange::Conversion(plan) => {
                let row = plan.rows.get(index)?;
                if proposed {
                    &row.name_after
                } else {
                    &row.name_before
                }
            }
        };
        Some(escape_display(path))
    }

    pub fn detail(&self, index: usize) -> Option<String> {
        let mut lines = vec![
            format!("Current: {}", self.path(index, false)?),
            format!("Proposed: {}", self.path(index, true)?),
        ];
        match &self.0.change {
            PreparedChange::Interpretation(preview) => {
                let row = preview.rows.get(index)?;
                #[cfg(target_os = "macos")]
                self.header_bytes(row.entry_id, &mut lines);
                lines.extend(row.problems.iter().cloned());
                lines.extend(row.diagnostics.iter().cloned());
                if row.declarations_overridden {
                    lines.push("Filename metadata will be overridden.".into());
                }
                lines.extend(row.evidence.iter().map(|candidate| {
                    format!(
                        "{}: {}",
                        name_candidate_origin(candidate.id),
                        escape_display(&candidate.display)
                    )
                }));
            }
            PreparedChange::Conversion(plan) => {
                let row = plan.rows.get(index)?;
                #[cfg(target_os = "macos")]
                {
                    self.header_bytes(row.entry_id, &mut lines);
                    conversion_bytes(row, &mut lines);
                }
                if row.representation_changed {
                    lines.push("The filename representation will be converted to UTF-8.".into());
                }
                if !row.comment_before_hex.is_empty() || !row.comment_after.is_empty() {
                    lines.push(format!(
                        "Original comment bytes: {}\nProposed comment: {}",
                        row.comment_before_hex,
                        escape_display(&row.comment_after),
                    ));
                }
                #[cfg(not(target_os = "macos"))]
                if !row.removed_central_unicode_fields.is_empty()
                    || !row.removed_local_unicode_fields.is_empty()
                {
                    lines.push("Superseded Unicode metadata will be removed.".into());
                }
            }
        }
        Some(lines.join("\n"))
    }
}

#[cfg(target_os = "macos")]
impl FilenameReviewPreview {
    fn header_bytes(&self, id: arcforge_core::archive::EntryId, lines: &mut Vec<String>) {
        let source = &self.0.document.source;
        let Some(entry) = source.entry(id) else {
            return;
        };
        if source.capabilities().format.id.starts_with("zip") {
            lines.push(format!(
                "Central directory bytes: {}",
                grouped_hex(&entry.raw_name_hex)
            ));
            lines.push(format!(
                "Local header bytes: {}",
                grouped_hex(&entry.raw_local_name_hex)
            ));
        } else {
            lines.push(format!(
                "Filename bytes: {}",
                grouped_hex(&entry.raw_name_hex)
            ));
        }
    }
}

#[cfg(target_os = "macos")]
fn grouped_hex(hex: &str) -> String {
    let mut result = String::new();
    for (index, ch) in hex.chars().enumerate() {
        if index > 0 && index % 2 == 0 {
            result.push(' ');
        }
        result.push(ch.to_ascii_uppercase());
    }
    result
}

#[cfg(target_os = "macos")]
fn conversion_bytes(row: &arcforge_core::archive::Utf8ConversionRow, lines: &mut Vec<String>) {
    use std::fmt::Write as _;
    fn utf8(text: &str) -> String {
        let mut output = String::new();
        for byte in text.bytes() {
            if !output.is_empty() {
                output.push(' ');
            }
            write!(output, "{byte:02X}").expect("writing to a string");
        }
        output
    }
    lines.push(format!("UTF-8 name bytes: {}", utf8(&row.name_after)));
    if !row.comment_after.is_empty() {
        lines.push(format!("UTF-8 comment bytes: {}", utf8(&row.comment_after)));
    }
    for (name, flags, removed) in [
        (
            "Central directory",
            row.central_flags_before,
            &row.removed_central_unicode_fields,
        ),
        (
            "Local header",
            row.local_flags_before,
            &row.removed_local_unicode_fields,
        ),
    ] {
        // A staged payload replacement can also change unrelated bits,
        // for example the data descriptor bit. Show only the encoding bit.
        let state = |bits: u16| if bits & 0x0800 == 0 { "off" } else { "on" };
        lines.push(format!(
            "{name} UTF-8 flag: {} → {}",
            state(flags),
            state(row.flags_after)
        ));
        if !removed.is_empty() {
            let fields = removed
                .iter()
                .map(|id| format!("0x{id:04X}"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("{name} fields removed: {fields}"));
        }
    }
    if row.removed_central_unicode_fields.is_empty() && row.removed_local_unicode_fields.is_empty()
    {
        lines.push("No Unicode fields will be removed.".into());
    }
}

impl ArchiveWorkspace {
    fn native_review_scopes(&self) -> Vec<(ReviewScope, String)> {
        let mut scopes = vec![(ReviewScope::Archive, "Entire archive".into())];
        let selection = &self.filename_review.selection;
        if !selection.ids.is_empty() || !selection.folders.is_empty() {
            scopes.push((ReviewScope::Selection, "Selected files and folders".into()));
        }
        if let Some(id) = self.selected
            && let Some(entry) = self
                .document
                .as_ref()
                .and_then(|document| document.entry(id))
        {
            scopes.push((
                ReviewScope::Entry(id),
                format!("Only {}", entry.name.shown()),
            ));
        }
        scopes
    }

    fn native_review_encodings(&self) -> Vec<(FilenameChoice, String)> {
        let mut choices = vec![(FilenameChoice::default(), "Automatic".into())];
        choices.extend(FilenameEncoding::ALL.iter().map(|encoding| {
            (
                FilenameChoice {
                    encoding: Some(*encoding),
                    ..FilenameChoice::default()
                },
                encoding.label().into(),
            )
        }));
        if self.filename_review.purpose == ReviewPurpose::Interpretation
            && let ReviewScope::Entry(id) = self.filename_review.scope
            && let Some(entry) = self
                .document
                .as_ref()
                .and_then(|document| document.entry(id))
        {
            choices.extend(entry.name.candidates.iter().map(|candidate| {
                (
                    FilenameChoice {
                        representation: Some(candidate.id),
                        ..FilenameChoice::default()
                    },
                    format!(
                        "{}: {}",
                        name_candidate_origin(candidate.id),
                        escape_display(&candidate.display)
                    ),
                )
            }));
        }
        choices
    }

    fn can_remember_filename_review(&self) -> bool {
        self.filename_preferences_path.is_some()
            && self
                .document
                .as_deref()
                .is_some_and(|document| super::session_only(document).is_none())
    }

    pub fn native_filename_review(&self) -> Option<FilenameReviewView> {
        if !self.filename_review.open || !self.native_filename_review_attached {
            return None;
        }
        let review = &self.filename_review;
        let conversion = review.purpose == ReviewPurpose::Conversion;
        let choice = if conversion {
            FilenameChoice {
                encoding: review.comment_choice.encoding,
                recovery: review.comment_choice.recovery,
                representation: None,
            }
        } else {
            review.choice
        };
        let scopes = self.native_review_scopes();
        let encodings = self.native_review_encodings();
        let scope = scopes
            .iter()
            .position(|(scope, _)| *scope == review.scope)
            .unwrap_or_default();
        let encoding = encodings
            .iter()
            .position(|(option, _)| {
                option.encoding == choice.encoding && option.representation == choice.representation
            })
            .unwrap_or_default();
        let can_apply = !review.applying
            && !review.preparing
            && review.prepared.as_ref().is_some_and(|prepared| {
                prepared.can_apply() && (review.placement.is_none() || prepared.can_place())
            });
        #[cfg(target_os = "macos")]
        let needs_header = review
            .prepared
            .as_ref()
            .is_some_and(|prepared| prepared.needs_header);
        #[cfg(not(target_os = "macos"))]
        let needs_header = false;
        let summary = if review.applying {
            "Applying filename changes…".into()
        } else if review.preparing || review.needs_preview {
            "Checking filenames…".into()
        } else if let Some(error) = &self.error {
            error.clone()
        } else if needs_header {
            "The headers disagree. Choose a name for the affected entry.".into()
        } else {
            match review.prepared.as_deref().map(|prepared| &prepared.change) {
                Some(PreparedChange::Interpretation(preview)) => {
                    let mut summary = match preview.rows.len() {
                        1 => "1 path reviewed".into(),
                        count => format!("{count} paths reviewed"),
                    };
                    let unresolved = preview.unresolved_entries.len();
                    if unresolved > 0 {
                        summary.push_str(&format!(" · {unresolved} unresolved"));
                    }
                    match preview.collisions.len() {
                        0 => {}
                        1 => summary.push_str(" · 1 conflict"),
                        count => summary.push_str(&format!(" · {count} conflicts")),
                    }
                    summary
                }
                Some(PreparedChange::Conversion(plan)) => {
                    if plan.conversions.is_empty() {
                        "The selected filenames already use UTF-8.".into()
                    } else {
                        format!(
                            "{} of {} entries will be converted.",
                            plan.conversions.len(),
                            plan.rows.len()
                        )
                    }
                }
                None => String::new(),
            }
        };
        Some(FilenameReviewView {
            conversion,
            scopes: scopes.into_iter().map(|(_, label)| label).collect(),
            scope,
            encodings: encodings.into_iter().map(|(_, label)| label).collect(),
            encoding,
            recovery: choice.recovery,
            can_recover: choice.encoding.is_some(),
            remember: review.remember,
            can_remember: !conversion && self.can_remember_filename_review(),
            can_forget: !conversion
                && self
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.filename_preferences.recorded),
            applying: review.applying,
            can_apply,
            summary,
            preview: review.prepared.clone().map(FilenameReviewPreview),
        })
    }

    pub fn answer_native_filename_review(
        &mut self,
        action: FilenameReviewAction,
        context: &egui::Context,
    ) {
        use FilenameReviewAction as Action;

        if !self.native_filename_review_attached
            || !self.filename_review.open
            || (self.filename_review.applying && action != Action::Cancel)
        {
            return;
        }
        let conversion = self.filename_review.purpose == ReviewPurpose::Conversion;
        match action {
            Action::Apply => return self.apply_filename_review(context),
            Action::Cancel => return self.cancel_filename_review(),
            Action::Forget if !conversion => return self.forget_filename_decisions(context),
            Action::Forget => return,
            Action::Remember(value) => {
                self.filename_review.remember =
                    !conversion && value && self.can_remember_filename_review();
                return;
            }
            Action::Scope(index) => {
                let Some((scope, _)) = self.native_review_scopes().into_iter().nth(index) else {
                    return;
                };
                if self.filename_review.scope == scope {
                    return;
                }
                self.filename_review.scope = scope;
                #[cfg(target_os = "macos")]
                if !conversion && let Some(document) = &self.document {
                    // A reset or header choice for one path cannot become
                    // a request to discard every entry override.
                    self.filename_review.choice_changed = false;
                    self.filename_review.choice = match scope {
                        ReviewScope::Entry(id) => document.source.policy.choice_for(id),
                        _ => document.source.policy.archive,
                    };
                }
                if !matches!(scope, ReviewScope::Entry(_))
                    && self.filename_review.choice.representation.take().is_some()
                {
                    self.filename_review.choice_changed = true;
                }
            }
            Action::Encoding(index) => {
                let Some((mut choice, _)) = self.native_review_encodings().get(index).cloned()
                else {
                    return;
                };
                if conversion {
                    self.filename_review.comment_choice = CommentChoice {
                        encoding: choice.encoding,
                        recovery: choice.encoding.is_some()
                            && self.filename_review.comment_choice.recovery,
                    };
                } else {
                    choice.recovery =
                        choice.encoding.is_some() && self.filename_review.choice.recovery;
                    self.filename_review.choice = choice;
                    self.filename_review.choice_changed = true;
                }
            }
            Action::Recovery(recovery) => {
                let review = &mut self.filename_review;
                if conversion {
                    review.comment_choice.recovery =
                        review.comment_choice.encoding.is_some() && recovery;
                } else {
                    review.choice.recovery = review.choice.encoding.is_some() && recovery;
                    review.choice_changed = true;
                }
            }
            Action::Reset if !conversion => {
                self.filename_review.choice = FilenameChoice::default();
                self.filename_review.choice_changed = true;
            }
            Action::Reset => {
                self.filename_review.comment_choice = CommentChoice::default();
            }
        }
        self.filename_review.needs_preview = true;
        self.pump_filename_review(context);
    }
}
