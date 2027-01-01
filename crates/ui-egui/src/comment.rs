//! The archive comment editor. BetterZip edits the archive comment in the
//! preview sidebar when no file is selected, with Cancel and Save under the
//! text. Save stages the comment; the next archive save writes it.

use super::ArchiveWorkspace;
use super::appearance;
use super::edits::EditAction;
use super::jobs::PreparedDocument;

/// Comment text being edited, bound to the document generation it belongs
/// to. Undo, Redo, Revert and opening another archive end the draft.
pub(super) struct CommentDraft {
    generation: u64,
    text: String,
    /// The pass that scrolled Cancel and Save into view. A short Info pane
    /// would otherwise hide them below the text.
    revealed_at: Option<u64>,
}

impl CommentDraft {
    pub(super) fn reveal_after_expansion(&mut self) {
        self.revealed_at = None;
    }

    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn new(generation: u64, text: String) -> Self {
        Self {
            generation,
            text,
            revealed_at: None,
        }
    }
}

#[cfg(feature = "native-capture")]
impl CommentDraft {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn revealed_at(&self) -> Option<u64> {
        self.revealed_at
    }
}

impl ArchiveWorkspace {
    /// The typed comment of the current document that is not yet staged.
    pub(super) fn pending_comment_draft(&self) -> Option<String> {
        self.comment_draft
            .as_ref()
            .filter(|draft| draft.generation == self.generation)
            .map(|draft| draft.text.clone())
    }

    /// Bind the draft to a new generation started for its own save.
    pub(super) fn keep_comment_draft(&mut self) {
        if let Some(draft) = &mut self.comment_draft {
            draft.generation = self.generation;
        }
    }
}

/// Characters that `escape_display` escapes, other than line breaks and tabs.
fn hidden_characters(text: &str) -> bool {
    text.chars().any(|character| {
        (character.is_control() && !matches!(character, '\n' | '\t'))
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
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
        ui.label(appearance::strong(ui, "Comment"));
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
        let field = egui::TextEdit::multiline(&mut text)
            .text_color_opt(appearance::editor_color(ui))
            .id_salt("archive_comment_editor")
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .hint_text("No comment");
        #[cfg(not(target_os = "macos"))]
        let editor = ui.add_enabled(enabled, field);
        #[cfg(target_os = "macos")]
        let editor = {
            use super::appearance::ContrastScroll as _;
            // A long comment scrolls inside its field. Keep the byte count
            // and the two actions within reach, even at the ZIP limit.
            let area = egui::ScrollArea::vertical()
                .id_salt("comment_scroll")
                .max_height(110.0)
                .auto_shrink([false, true])
                .show_contrasted(ui, |ui| ui.add_enabled(enabled, field));
            let mut editor = area.inner;
            editor.rect = editor.rect.intersect(area.inner_rect);
            editor
        };
        ui.ctx()
            .accesskit_node_builder(editor.id, |node| node.set_label("Comment"));
        appearance::editor_outline(ui, &editor);
        let revealed_at = self
            .comment_draft
            .as_ref()
            .and_then(|draft| draft.revealed_at);
        self.comment_draft = (text != effective).then_some(CommentDraft {
            generation: self.generation,
            text,
            revealed_at,
        });
        // The editor shows the text as stored. Say so when it holds
        // characters that other views escape, such as direction overrides.
        let shown = self
            .comment_draft
            .as_ref()
            .map_or(effective, |draft| draft.text.as_str());
        if hidden_characters(shown) {
            ui.small(
                "The comment contains control or text-direction characters that are not visible here.",
            );
        }
        let Some(draft) = &self.comment_draft else {
            if document.edits.archive_comment().is_some() {
                ui.small("Changed. Save the archive to write the comment.");
            }
            return;
        };
        let text = draft.text.clone();
        let length = text.len();
        let limit = document.snapshot.archive_comment_limit();
        let fits = limit.is_none_or(|limit| length <= limit);
        #[cfg(target_os = "macos")]
        {
            use super::open_failure::group_digits;
            let bytes = group_digits(length as u64);
            let count = match limit {
                Some(limit) => format!("{bytes} of {} bytes", group_digits(limit as u64)),
                None if length == 1 => "1 byte".to_owned(),
                None => format!("{bytes} bytes"),
            };
            if fits {
                ui.small(count);
            } else {
                ui.colored_label(ui.visuals().error_fg_color, count);
            }
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(limit) = limit.filter(|_| !fits) {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{length} bytes; this archive's comment holds at most {limit}."),
            );
        }
        let mut save = false;
        let mut cancel = false;
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let actions = |ui: &mut egui::Ui| {
            save = ui
                .add_enabled(enabled && fits, egui::Button::new("Save"))
                .on_hover_text("Stage this comment. Saving the archive writes it.")
                .clicked();
            cancel = ui
                .add_enabled(enabled, egui::Button::new("Cancel"))
                .clicked();
        };
        #[cfg(not(target_os = "macos"))]
        let buttons = ui.with_layout(layout, actions);
        #[cfg(target_os = "macos")]
        let buttons = ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
            layout,
            actions,
        );
        if revealed_at.is_none() {
            buttons.response.scroll_to_me_animation(
                Some(egui::Align::Max),
                egui::style::ScrollAnimation::none(),
            );
            if let Some(draft) = &mut self.comment_draft {
                draft.revealed_at = Some(ui.ctx().cumulative_pass_nr());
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
