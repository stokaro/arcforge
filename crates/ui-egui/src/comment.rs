//! The archive comment editor. BetterZip edits the archive comment in the
//! preview sidebar when no file is selected, with Cancel and Save under the
//! text. Save stages the comment; the next archive save writes it.

use arcforge_core::archive::MAX_ARCHIVE_COMMENT_BYTES;

use super::ArchiveWorkspace;
use super::edits::EditAction;
use super::jobs::PreparedDocument;

/// Comment text being edited, bound to the document generation it belongs
/// to. Undo, Redo, Revert and opening another archive end the draft.
pub(super) struct CommentDraft {
    generation: u64,
    text: String,
    /// Cancel and Save were scrolled into view once. A short Info pane
    /// would otherwise hide them below the text.
    revealed: bool,
}

#[cfg(feature = "native-capture")]
impl CommentDraft {
    pub(super) fn new(generation: u64, text: String) -> Self {
        Self {
            generation,
            text,
            revealed: false,
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }
}

/// The comment the next save writes, or `None` when the original's encoding
/// is unknown and no replacement is staged.
pub(super) fn effective_comment(document: &PreparedDocument) -> Option<&str> {
    document.edits.archive_comment().or_else(|| {
        let comment = &document.properties.comment;
        comment
            .text
            .as_deref()
            .or((comment.byte_length == 0).then_some(""))
    })
}

impl ArchiveWorkspace {
    pub(super) fn archive_comment_editor(
        &mut self,
        ui: &mut egui::Ui,
        document: &PreparedDocument,
    ) {
        ui.add_space(14.0);
        ui.label(egui::RichText::new("Comment").strong());
        let Some(effective) = effective_comment(document) else {
            ui.weak("The comment's encoding is unknown, so it cannot be edited here.");
            return;
        };
        if self
            .comment_draft
            .as_ref()
            .is_some_and(|draft| draft.generation != self.generation)
        {
            self.comment_draft = None;
        }
        let enabled = self.toolbar_state().can_edit_comment;
        let mut text = self
            .comment_draft
            .as_ref()
            .map_or_else(|| effective.to_owned(), |draft| draft.text.clone());
        ui.add_enabled(
            enabled,
            egui::TextEdit::multiline(&mut text)
                .id_salt("archive_comment_editor")
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text("No comment"),
        );
        let revealed = self
            .comment_draft
            .as_ref()
            .is_some_and(|draft| draft.revealed);
        self.comment_draft = (text != effective).then_some(CommentDraft {
            generation: self.generation,
            text,
            revealed,
        });
        let Some(draft) = &self.comment_draft else {
            if document.edits.archive_comment().is_some() {
                ui.small("Changed. Save the archive to write the comment.");
            }
            return;
        };
        let text = draft.text.clone();
        let length = text.len();
        let fits = length <= MAX_ARCHIVE_COMMENT_BYTES;
        if !fits {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!(
                    "{length} bytes; an archive comment holds at most {MAX_ARCHIVE_COMMENT_BYTES}."
                ),
            );
        }
        let mut save = false;
        let mut cancel = false;
        let buttons = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            save = ui
                .add_enabled(enabled && fits, egui::Button::new("Save"))
                .on_hover_text("Stage this comment. Saving the archive writes it.")
                .clicked();
            cancel = ui
                .add_enabled(enabled, egui::Button::new("Cancel"))
                .clicked();
        });
        if !revealed {
            buttons.response.scroll_to_me(Some(egui::Align::Max));
            if let Some(draft) = &mut self.comment_draft {
                draft.revealed = true;
            }
        }
        if cancel {
            self.comment_draft = None;
        } else if save {
            self.edit(EditAction::Comment(text), ui.ctx());
            // Keep the draft until the staged change arrives; a refused
            // comment leaves the text in place next to the error.
            if let Some(draft) = &mut self.comment_draft {
                draft.generation = self.generation;
            }
        }
    }
}
