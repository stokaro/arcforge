//! Save a reusable preset in the same AppKit sheet. The original archive
//! draft owns the inputs and secrets throughout the question.

use super::*;

impl NewArchive {
    pub(super) fn preset_question(&self, name: &str) -> Form {
        let title = "Save as Preset";
        let summary = [Step::Purpose, Step::Compression, Step::Parts]
            .map(|step| self.state(step))
            .join(" · ");
        let mut rows = vec![row(
            key::PRESET_NAME,
            "Preset name",
            summary,
            Control::Text {
                value: name.to_owned(),
                hint: String::new(),
                live: true,
            },
        )];
        if self.draft.protected() {
            rows.push(note(
                key::PASSWORD,
                false,
                "The preset will ask for a password each time.",
                None,
            ));
        }
        if let Some(folder) = self.folder() {
            rows.push(row(
                key::INCLUDE_FOLDER,
                "Include the destination folder",
                native_path::bounded(&folder),
                Control::Toggle(self.view.include_folder),
            ));
        }
        if let Some(error) = &self.view.preset_saved {
            rows.push(note(key::PROBLEM, true, error, None));
        }
        Form {
            title: title.into(),
            pages: vec![Page {
                title: title.into(),
                question: title.into(),
                rows,
                ..Page::default()
            }],
            assistant: Some(Assistant {
                finish: "Save Preset".into(),
                can_finish: !name.trim().is_empty(),
                question: Some((key::CONFIRM_PRESET, key::CANCEL_PRESET)),
                enter: Some((key::PRESET_NAME, key::CONFIRM_PRESET)),
                brief: Some(Brief {
                    shown: true,
                    focus: key::PRESET_NAME,
                    ..Brief::default()
                }),
                ..Assistant::default()
            }),
            ..Form::default()
        }
    }
}

impl ArchiveWorkspace {
    /// Discard delayed edits from a dismissed question and block the
    /// enclosing assistant's commands while this question has the sheet.
    pub(super) fn handle_preset_question(
        &mut self,
        event: &FormEvent,
        context: &egui::Context,
    ) -> bool {
        let Some(creation) = &mut self.new_archive else {
            return false;
        };
        let view = &mut creation.view;
        let Some(name) = &mut view.preset_name else {
            return matches!(
                event,
                FormEvent::Edit {
                    row: key::PRESET_NAME,
                    ..
                } | FormEvent::Toggle {
                    row: key::INCLUDE_FOLDER,
                    ..
                } | FormEvent::Press {
                    row: key::CONFIRM_PRESET | key::CANCEL_PRESET
                }
            );
        };
        match event {
            FormEvent::Edit {
                row: key::PRESET_NAME,
                text,
            } => {
                name.clone_from(text);
                view.preset_saved = None;
            }
            FormEvent::Toggle {
                row: key::INCLUDE_FOLDER,
                on,
            } => view.include_folder = *on,
            FormEvent::Press {
                row: key::CANCEL_PRESET,
            } => {
                view.preset_name = None;
                view.preset_saved = None;
            }
            FormEvent::Press {
                row: key::CONFIRM_PRESET,
            } if !name.trim().is_empty() => {
                self.save_creation_preset(context);
            }
            _ => {}
        }
        true
    }
}
