//! The portable destination form and the shared validation used to start extraction.

use arcforge_core::archive::{ExtractionLimits, Placement};

use super::{
    ArchiveWorkspace, ExtractionDialog, ExtractionPolicy, ExtractionScope, appearance,
    bounded_display, counted, dialog_actions, extract_into, format_bytes, native_path, property,
    valid_new_folder_name,
};

#[derive(Default)]
pub(super) struct FormActions {
    pub change_parent: bool,
    pub dismiss: bool,
    pub start: bool,
    pub policy_menu: Option<(ExtractionPolicy, egui::Response)>,
}

impl ExtractionDialog {
    pub(super) fn input_error(&self, selected: usize) -> Option<&'static str> {
        if self.destination.as_os_str().is_empty()
            || (self.placement == Placement::NewDirectory
                && !valid_new_folder_name(&self.name_input))
        {
            Some("Enter a name for the new folder.")
        } else if self.scope == ExtractionScope::Selected && selected == 0 {
            Some("Select one or more archive entries to extract.")
        } else {
            None
        }
    }

    /// The displayed default may have been decoded lossily. Only an explicit,
    /// valid edit is allowed to replace the native path's final component.
    fn update_destination_name(&mut self) {
        self.destination.set_file_name(&self.name_input);
    }
}

impl ArchiveWorkspace {
    pub(super) fn show_extraction_form(
        &mut self,
        ui: &mut egui::Ui,
        can_extract: bool,
    ) -> FormActions {
        let selected = self.archive_selection_count();
        let total = self
            .document
            .as_ref()
            .map_or(0, |document| document.totals.entries as usize);
        let mut actions = FormActions::default();
        ui.heading(match self.extraction.scope {
            ExtractionScope::Selected => format!(
                "Extract {}",
                counted(selected as u64, "selected item", "selected items")
            ),
            ExtractionScope::All => "Extract archive".into(),
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Scope");
            ui.add_enabled_ui(selected > 0, |ui| {
                ui.radio_value(
                    &mut self.extraction.scope,
                    ExtractionScope::Selected,
                    appearance::window_text(ui, format!("Selected ({selected})")),
                );
            });
            ui.radio_value(
                &mut self.extraction.scope,
                ExtractionScope::All,
                appearance::window_text(ui, format!("All entries ({total})")),
            );
        });
        ui.small(
            "Selected folders include their descendants. Paths inside the archive are preserved.",
        );
        if !self.selected_staged.is_empty() {
            ui.small("Save to include newly staged items in extraction.");
        }
        if self
            .document
            .as_ref()
            .is_some_and(|document| !document.edits.files().replaced.is_empty())
        {
            ui.small("Extraction reads the saved contents. Save to include staged replacements.");
        }
        ui.add_space(12.0);
        let parent = self.extraction.parent();
        ui.horizontal(|ui| {
            ui.label("Where");
            let width = (ui.available_width() - 95.0).max(60.0);
            // Cut the path at its start, so the folder's own name stays visible.
            let shown = extract_into::tail_to_fit(ui, &native_path::bounded(&parent), width);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 24.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    ui.label(shown)
                },
            )
            .inner
            .on_hover_text(native_path::display(&parent));
            actions.change_parent = ui.button("Choose…").clicked();
        });
        ui.add_space(6.0);
        let parent_name = extract_into::folder_name(&parent);
        self.extraction.placement_chosen |= ui
            .radio_value(
                &mut self.extraction.placement,
                Placement::ExistingDirectory,
                appearance::window_text(ui, format!("Directly in “{parent_name}”")),
            )
            .clicked();
        let field = ui
            .horizontal(|ui| {
                self.extraction.placement_chosen |= ui
                    .radio_value(
                        &mut self.extraction.placement,
                        Placement::NewDirectory,
                        appearance::window_text(ui, "In a new folder"),
                    )
                    .clicked();
                let new_folder = self.extraction.placement == Placement::NewDirectory;
                ui.add_enabled(
                    new_folder,
                    egui::TextEdit::singleline(&mut self.extraction.name_input)
                        .text_color_opt(appearance::editor_color(ui))
                        .desired_width(f32::INFINITY)
                        .hint_text("Folder name"),
                )
            })
            .inner;
        appearance::editor_outline(ui, &field);
        let new_folder = self.extraction.placement == Placement::NewDirectory;
        let name_valid = valid_new_folder_name(&self.extraction.name_input);
        if field.changed() && name_valid {
            self.extraction.update_destination_name();
        }
        if new_folder && !name_valid {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Use one folder name without / or \\, other than . or ..",
            );
        } else if new_folder
            && self
                .extraction
                .destination
                .file_name()
                .is_some_and(|name| name.to_str().is_none())
        {
            ui.small("Editing the name replaces characters that cannot be displayed.");
        }
        match &self.extraction.top_level {
            extract_into::TopLevel::One { folder: false, .. } => {
                ui.small("One file, so no extra folder is needed.");
            }
            extract_into::TopLevel::One { .. } if self.extraction_defaults.flatten => {
                ui.small("Leaving out the archive's folders spreads the files out; a new folder keeps them together.");
            }
            extract_into::TopLevel::One { name, .. } => {
                ui.small(format!(
                    "Everything is inside “{}”, so no extra folder is needed.",
                    bounded_display(name)
                ));
            }
            extract_into::TopLevel::Several => {
                ui.small("There are several top-level items; a new folder keeps them together.");
            }
            extract_into::TopLevel::Nothing => {}
        }
        if !new_folder {
            ui.add_space(8.0);
            egui::Grid::new("extraction_conflict_choices")
                .num_columns(2)
                .show(ui, |ui| {
                    for policy in [
                        ExtractionPolicy::ExistingFile,
                        ExtractionPolicy::ExistingFolder,
                    ] {
                        ui.label(policy.title());
                        if let Some(button) = extract_into::option_picker(
                            ui,
                            policy,
                            &mut self.extraction_defaults,
                            self.native_context_menus,
                        ) {
                            actions.policy_menu = Some((policy, button));
                        }
                        ui.end_row();
                    }
                });
        }
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.extraction_defaults.flatten,
            appearance::window_text(ui, "Leave out the archive's folders"),
        );
        if new_folder && self.extraction_defaults.flatten {
            // Nothing exists in a new folder, so only files of the
            // same name can meet; there is no list to ask with.
            ui.indent("extraction_duplicates", |ui| {
                ui.horizontal(|ui| {
                    let policy = ExtractionPolicy::DuplicateName;
                    ui.label(policy.title());
                    if let Some(button) = extract_into::option_picker(
                        ui,
                        policy,
                        &mut self.extraction_defaults,
                        self.native_context_menus,
                    ) {
                        actions.policy_menu = Some((policy, button));
                    }
                });
            });
        }
        ui.add_enabled_ui(!self.extraction_defaults.flatten, |ui| {
            ui.checkbox(
                &mut self.extraction_defaults.skip_empty_folders,
                appearance::window_text(ui, "Leave out empty folders"),
            );
        });
        ui.add_space(8.0);
        ui.small(if new_folder {
            "The new folder must not exist yet. The source archive stays unchanged. If extraction fails or is cancelled, completed files and partial output remain in the new folder."
        } else {
            "Nothing is written while an existing item has no action; with Ask, ArcForge lists those items first. The source archive is never replaced. If extraction fails or is cancelled, files written before it remain in the folder."
        });
        let limits = ExtractionLimits::default();
        ui.collapsing("Extraction limits", |ui| {
            egui::Grid::new("extraction_limits")
                .num_columns(2)
                .show(ui, |ui| {
                    // No count, size or time limit: Stop ends it,
                    // and the disk keeps the reserve free.
                    property(ui, "Entries", "No limit");
                    property(ui, "File size", "No limit");
                    property(ui, "Time", "No limit");
                    property(
                        ui,
                        "Kept free on disk",
                        &format!(
                            "Up to {}",
                            format_bytes(arcforge_core::archive::FREE_SPACE_RESERVE)
                        ),
                    );
                    property(ui, "Path depth", &limits.max_path_depth.to_string());
                    property(ui, "Path bytes", &limits.max_path_bytes.to_string());
                    property(ui, "Output paths", &limits.max_output_paths.to_string());
                });
        });
        ui.add_space(10.0);
        let action = if self.extraction.metadata_review_unavailable {
            ui.small("The native metadata review is unavailable. Extract uses the destination’s usual settings.");
            "Extract"
        } else {
            "Continue…"
        };
        let allowed = can_extract && self.extraction.input_error(selected).is_none();
        dialog_actions(ui, |ui| {
            actions.start = ui.add_enabled(allowed, egui::Button::new(action)).clicked();
            actions.dismiss = ui.button("Cancel").clicked();
        });
        actions.start |=
            allowed && field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        actions
    }
}
