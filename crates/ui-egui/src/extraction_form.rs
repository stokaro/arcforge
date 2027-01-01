//! The portable destination form and the shared validation used to start extraction.

use arcforge_core::archive::{ExtractionLimits, Placement};

use super::appearance::ContrastScroll as _;
use super::{
    ArchiveWorkspace, ExtractionDialog, ExtractionPolicy, ExtractionScope, ExtractionState,
    appearance, bounded_display, counted, dialog_actions, extract_into, format_bytes, native_path,
    property, valid_new_folder_name,
};

/// Intent from the desktop's extraction form. Policy choices use the order
/// of the labels in the corresponding form control.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExtractionFormAction {
    Options(bool),
    ScopeAll(bool),
    NewFolder(bool),
    FolderName(String),
    Flatten(bool),
    SkipEmptyFolders(bool),
    #[cfg(target_os = "macos")]
    KeepDownloadMark(bool),
    #[cfg(target_os = "macos")]
    ShowLimits(bool),
    ConflictChoice {
        policy: ExtractionPolicy,
        choice: usize,
    },
    ChooseParent,
    #[cfg(target_os = "macos")]
    ShowAll,
    #[cfg(target_os = "macos")]
    EditFilter,
    #[cfg(target_os = "macos")]
    RemoveFilter,
    #[cfg(target_os = "macos")]
    FilterChoice(usize),
    #[cfg(target_os = "macos")]
    Include(String),
    #[cfg(target_os = "macos")]
    Exclude(String),
    #[cfg(target_os = "macos")]
    ApplyFilter,
    #[cfg(target_os = "macos")]
    EditAfter,
    #[cfg(target_os = "macos")]
    RevealAfter(bool),
    #[cfg(target_os = "macos")]
    NotifyAfter(bool),
    #[cfg(target_os = "macos")]
    ProgramsAfter(bool),
    #[cfg(target_os = "macos")]
    ApplyAfter,
    Continue,
    Cancel,
}

pub struct ExtractionFormPolicy {
    pub policy: ExtractionPolicy,
    pub title: &'static str,
    pub choices: Vec<&'static str>,
    pub selected: usize,
}

pub struct ExtractionFormView {
    #[cfg(target_os = "macos")]
    pub filter_active: bool,
    #[cfg(target_os = "macos")]
    pub can_filter: bool,
    #[cfg(target_os = "macos")]
    pub can_choose_after: bool,
    #[cfg(target_os = "macos")]
    pub after: Option<super::extraction_after::Choices>,
    #[cfg(target_os = "macos")]
    pub filter: Option<super::extraction_filter::FilterFields>,
    pub expanded: bool,
    pub serial: u64,
    pub title: String,
    pub parent: String,
    pub parent_name: String,
    pub all: bool,
    pub selected: usize,
    pub total: usize,
    pub new_folder: bool,
    pub folder_name: String,
    pub flatten: bool,
    pub skip_empty_folders: bool,
    #[cfg(target_os = "macos")]
    pub keep_download_mark: bool,
    #[cfg(target_os = "macos")]
    pub show_limits: bool,
    pub policies: Vec<ExtractionFormPolicy>,
    pub note: String,
    pub folder_error: Option<&'static str>,
    pub limits: String,
    pub action: &'static str,
    pub can_continue: bool,
}

/// The room for the options in the drawn window: what the buttons, the space
/// above them and the window's frame leave.
fn options_height(ui: &egui::Ui) -> f32 {
    let buttons = 10.0 + extract_into::control_height(ui) + 2.0 * ui.spacing().item_spacing.y;
    let frame = ui.spacing().window_margin.bottomf() + 8.0;
    (ui.ctx().content_rect().bottom() - ui.cursor().top() - buttons - frame).max(80.0)
}

/// The desktop extraction worker uses user-started stream limits on every platform.
pub(super) fn limit_summary(limits: &ExtractionLimits) -> String {
    format!(
        "Entries, file size, and time: No limit\nKept free on disk: Up to {}\nPath depth: {}   Path bytes: {}",
        format_bytes(arcforge_core::archive::FREE_SPACE_RESERVE),
        limits.max_path_depth,
        limits.max_path_bytes
    )
}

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
    pub(super) fn update_destination_name(&mut self) {
        self.destination.set_file_name(&self.name_input);
    }
}

impl ArchiveWorkspace {
    #[cfg(target_os = "macos")]
    pub(super) fn keep_extraction_download_mark(&self) -> bool {
        self.extraction.keep_download_mark.unwrap_or_else(|| {
            !self
                .extraction
                .preset
                .as_ref()
                .and_then(|preset| preset.used.values.leave_out_download_mark)
                .unwrap_or(self.leave_out_download_mark)
        })
    }

    /// An empty folder is a valid selection. The layout may remove
    /// that folder without removing a single zero-byte file.
    #[cfg(target_os = "macos")]
    pub(super) fn empty_extraction_layout(&self) -> Option<&'static str> {
        let options = &self.extraction_defaults;
        let reason = if options.flatten {
            "Nothing to extract. Keep the archive’s folders to include empty folders."
        } else if options.skip_empty_folders {
            "Nothing to extract. Turn off “Leave out empty folders” to include them."
        } else {
            return None;
        };
        let document = self.document.as_ref()?;
        let form = &self.extraction;
        let only_folders = if form.filters.active() {
            form.filters.only_folders(self)
        } else if form.scope == ExtractionScope::All {
            document.only_folders()
        } else {
            let empty = |path: &str| {
                document
                    .folders
                    .binary_search(path)
                    .is_ok_and(|index| document.folder_totals[index].entries == 0)
            };
            let count = self.archive_selection_count();
            (1..=Self::MAX_SELECTION_SUMMARY).contains(&count)
                && self
                    .selected_entries
                    .iter()
                    .all(|id| document.extraction_folder(*id).is_some_and(empty))
                && self.selected_folders.iter().all(|path| empty(path))
        };
        only_folders.then_some(reason)
    }

    pub fn set_native_extraction_form_attached(&mut self, attached: bool) {
        self.native_extraction_form_attached = attached;
    }

    fn native_extraction_form_visible(&self) -> bool {
        self.native_extraction_form_attached
            && !self.inline_extraction()
            && self.extraction.open
            && matches!(self.extraction.state, ExtractionState::Editing)
            && !self.extraction.recheck
            && !self.native_picker_pending()
            && !self.password_pending()
            && !self.modal_archive_alert_pending()
            && !self.filename_review.open
            && !self.filename_review.check_placement
            && !self.filename_review.preparing
    }

    pub fn native_extraction_form(&self) -> Option<ExtractionFormView> {
        if !self.native_extraction_form_visible() {
            return None;
        }
        let form = &self.extraction;
        let defaults = &self.extraction_defaults;
        let selected = self.archive_selection_count();
        let parent = form.parent();
        let new_folder = form.placement == Placement::NewDirectory;
        let all = form.scope == ExtractionScope::All;
        let mut notes = Vec::new();
        let hidden = self.extraction_summary();
        if !form.expanded && !hidden.is_empty() {
            notes.push(hidden.as_str());
        }
        #[cfg(target_os = "macos")]
        let keep_download_mark = self.keep_extraction_download_mark();
        #[cfg(target_os = "macos")]
        if !keep_download_mark {
            notes.push("This extraction leaves out the download mark. Continue only if you trust these files.");
        }
        if !self.selected_staged.is_empty() {
            notes.push("Save to include newly staged items in extraction.");
        }
        if self
            .document
            .as_ref()
            .is_some_and(|doc| !doc.edits.files().replaced.is_empty())
        {
            notes.push("Save to extract staged replacement contents.");
        }
        if new_folder
            && form
                .destination
                .file_name()
                .is_some_and(|name| name.to_str().is_none())
        {
            notes.push("Editing the folder name replaces characters that cannot be displayed.");
        }
        if form.metadata_review_unavailable {
            notes.push("Extract uses the destination’s usual settings.");
        }
        let preset = self.extraction_preset_note();
        if let Some(preset) = &preset {
            notes.insert(0, preset);
        }
        notes.push(match form.placement {
            Placement::NewDirectory => {
                "The new folder must not exist yet. If extraction is interrupted, completed files and partial output stay in the new folder."
            }
            #[cfg(target_os = "macos")]
            Placement::ExistingDirectory
                if defaults.files != arcforge_core::archive::ConflictChoice::Stop =>
            {
                "If extraction is interrupted, files written before it stay in the destination."
            }
            Placement::ExistingDirectory => {
                "Ask reviews existing items before writing. If extraction is interrupted, files written before it stay in the destination."
            }
        });
        let limits = ExtractionLimits::default();
        #[cfg(target_os = "macos")]
        let after_note = self.after_note();
        #[cfg(target_os = "macos")]
        if let Some(note) = &after_note {
            if form.after.draft.is_some() {
                notes.clear();
            }
            notes.insert(0, note);
        }
        #[cfg(target_os = "macos")]
        let filter_note = if form.after.draft.is_none() {
            form.filters.note(self)
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        if let Some(note) = &filter_note {
            if form.filters.editing() {
                notes.clear();
            }
            notes.insert(0, note);
        }
        #[cfg(target_os = "macos")]
        if !form.filters.editing()
            && form.after.draft.is_none()
            && let Some(reason) = self.empty_extraction_layout()
        {
            notes.clear();
            notes.push(reason);
            if !keep_download_mark {
                notes.push("This extraction leaves out the download mark.");
            }
        }
        let can_continue = self.can_run_extraction() && form.input_error(selected).is_none();
        #[cfg(target_os = "macos")]
        let can_continue = if form.after.draft.is_some() {
            self.offers_after() && !self.source_changed
        } else if form.filters.editing() {
            self.has(super::EditionFeature::Automation)
                && form.filters.ids(self).is_some()
                && !self.source_changed
        } else {
            can_continue
        };
        Some(ExtractionFormView {
            #[cfg(target_os = "macos")]
            filter_active: form.filters.active(),
            #[cfg(target_os = "macos")]
            can_filter: self.has(super::EditionFeature::Automation),
            #[cfg(target_os = "macos")]
            can_choose_after: self.offers_after(),
            #[cfg(target_os = "macos")]
            after: form.after.draft,
            #[cfg(target_os = "macos")]
            filter: form.filters.fields(),
            expanded: form.expanded,
            serial: self.extraction_form_serial,
            title: if all {
                "Extract Archive".into()
            } else {
                format!(
                    "Extract {}",
                    counted(selected as u64, "Selected Item", "Selected Items")
                )
            },
            parent: native_path::bounded(&parent),
            parent_name: extract_into::folder_name(&parent),
            all,
            selected,
            total: self
                .document
                .as_ref()
                .map_or(0, |doc| doc.totals.entries as usize),
            new_folder,
            folder_name: form.name_input.clone(),
            flatten: defaults.flatten,
            skip_empty_folders: defaults.skip_empty_folders,
            #[cfg(target_os = "macos")]
            keep_download_mark,
            policies: [
                ExtractionPolicy::ExistingFile,
                ExtractionPolicy::ExistingFolder,
                ExtractionPolicy::DuplicateName,
            ]
            .into_iter()
            .filter(|policy| policy.is_visible(form.placement, defaults.flatten))
            .map(|policy| {
                let choices = policy.choices();
                ExtractionFormPolicy {
                    policy,
                    title: policy.title(),
                    choices: choices.iter().map(|&choice| policy.label(choice)).collect(),
                    selected: choices
                        .iter()
                        .position(|&choice| choice == policy.current(defaults))
                        .unwrap_or_default(),
                }
            })
            .collect(),
            note: notes.join(" "),
            folder_error: (new_folder && !valid_new_folder_name(&form.name_input))
                .then_some("Enter one folder name without / or \\, other than . or .."),
            #[cfg(target_os = "macos")]
            show_limits: form.space.visible(),
            #[cfg(target_os = "macos")]
            limits: self.extraction_limit_text(&limits),
            #[cfg(not(target_os = "macos"))]
            limits: limit_summary(&limits),
            action: if !form.expanded || form.metadata_review_unavailable {
                "Extract"
            } else {
                "Continue…"
            },
            can_continue,
        })
    }

    pub fn answer_native_extraction_form(
        &mut self,
        serial: u64,
        action: ExtractionFormAction,
        context: &egui::Context,
    ) {
        if self.extraction_form_serial != serial || !self.native_extraction_form_visible() {
            return;
        }
        use ExtractionFormAction as Action;
        #[cfg(target_os = "macos")]
        if self.change_after(&action) || self.change_extraction_filter(&action) {
            context.request_repaint();
            return;
        }
        match action {
            Action::Options(expanded) => {
                self.extraction.expanded = expanded;
                #[cfg(target_os = "macos")]
                if !expanded {
                    self.extraction.space = Default::default();
                }
            }
            #[cfg(target_os = "macos")]
            Action::ShowLimits(show) if self.extraction.expanded => {
                self.extraction.space = super::extraction_space::Disclosure::new(show);
            }
            Action::ScopeAll(all) if all || self.archive_selection_count() > 0 => {
                self.extraction.scope = if all {
                    ExtractionScope::All
                } else {
                    ExtractionScope::Selected
                };
            }
            Action::NewFolder(new) => {
                self.extraction.placement = if new {
                    Placement::NewDirectory
                } else {
                    Placement::ExistingDirectory
                };
                self.extraction.placement_chosen = true;
            }
            Action::FolderName(name)
                if self.extraction.placement == Placement::NewDirectory
                    && self.extraction.name_input != name =>
            {
                #[cfg(target_os = "macos")]
                {
                    // Typing in the proposed name chooses that folder just
                    // as explicitly as selecting In a New Folder. A scope
                    // change must not bypass the name or its validation.
                    self.extraction.placement_chosen = true;
                }
                self.extraction.name_input = name;
                if valid_new_folder_name(&self.extraction.name_input) {
                    self.extraction.update_destination_name();
                }
            }
            Action::Flatten(flatten) => self.extraction_defaults.flatten = flatten,
            #[cfg(target_os = "macos")]
            Action::KeepDownloadMark(keep) if self.extraction.expanded => {
                self.extraction.keep_download_mark = Some(keep);
            }
            Action::SkipEmptyFolders(skip) if !self.extraction_defaults.flatten => {
                self.extraction_defaults.skip_empty_folders = skip;
            }
            Action::ConflictChoice { policy, choice }
                if policy
                    .is_visible(self.extraction.placement, self.extraction_defaults.flatten)
                    && let Some(&choice) = policy.choices().get(choice)
                    && policy.current(&self.extraction_defaults) != choice =>
            {
                policy.set(&mut self.extraction_defaults, choice);
            }
            Action::ChooseParent => self
                .request_extraction_parent(self.extraction.scope, crate::ExtractionParent::Browse),
            #[cfg(target_os = "macos")]
            Action::ShowAll => {
                self.extraction.show_all = true;
                self.extraction.use_defaults = !self.extraction.expanded;
                self.start_extraction(context);
            }
            Action::Continue => self.submit_extraction_form(context),
            Action::Cancel => self.close_extraction_sheet(),
            _ => return,
        }
        self.refresh_extraction_proposal();
        context.request_repaint();
    }

    pub(super) fn submit_extraction_form(&mut self, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        {
            self.extraction.show_all = false;
        }
        self.extraction.use_defaults = !self.extraction.expanded;
        self.start_extraction(context);
    }

    /// A collapsed sheet still names effective choices that differ from the
    /// defaults, especially a decision to replace an existing file.
    pub(super) fn extraction_summary(&self) -> String {
        let options = &self.extraction_defaults;
        let usual = extract_into::ExtractionDefaults::default();
        let mut parts = Vec::new();
        if options.flatten {
            parts.push("Leave out folders".to_owned());
        } else if options.skip_empty_folders {
            parts.push("Leave out empty folders".to_owned());
        }
        for policy in [
            ExtractionPolicy::ExistingFile,
            ExtractionPolicy::ExistingFolder,
            ExtractionPolicy::DuplicateName,
        ] {
            if policy.is_visible(self.extraction.placement, options.flatten)
                && policy.current(options) != policy.current(&usual)
            {
                parts.push(format!(
                    "{} — {}",
                    policy.title(),
                    policy.label(policy.current(options))
                ));
            }
        }
        let summary = parts.join(" · ");
        #[cfg(target_os = "macos")]
        if !summary.is_empty() {
            return format!("{summary}.");
        }
        summary
    }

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
            ExtractionScope::Results => "Extract results".into(),
        });
        ui.add_space(10.0);
        // The options scroll in a window too low for them; the buttons stay.
        // The scroll bar stands beside the options, not over them.
        let over = ui.spacing().scroll.floating_allocated_width;
        ui.spacing_mut().scroll.floating_allocated_width = 12.0;
        let field = egui::ScrollArea::vertical()
            .id_salt("extraction-options")
            .max_height(options_height(ui))
            .show_contrasted(ui, |ui| {
                ui.spacing_mut().scroll.floating_allocated_width = over;
                let field = self.extraction_options(ui, selected, total, &mut actions);
                appearance::reveal_focus(ui);
                field
            })
            .inner;
        ui.add_space(10.0);
        let action = if self.extraction.metadata_review_unavailable {
            ui.small("The native metadata review is unavailable. Extract uses the destination’s usual settings.");
            "Extract"
        } else if self.extraction.expanded {
            "Continue…"
        } else {
            "Extract"
        };
        let allowed = can_extract && self.extraction.input_error(selected).is_none();
        dialog_actions(ui, |ui| {
            actions.start = ui.add_enabled(allowed, egui::Button::new(action)).clicked();
            actions.dismiss = ui.button("Cancel").clicked();
            if ui
                .button(if self.extraction.expanded {
                    "Fewer Options"
                } else {
                    "More Options"
                })
                .clicked()
            {
                self.extraction.expanded = !self.extraction.expanded;
            }
        });
        actions.start |=
            allowed && field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        actions
    }

    fn extraction_options(
        &mut self,
        ui: &mut egui::Ui,
        selected: usize,
        total: usize,
        actions: &mut FormActions,
    ) -> egui::Response {
        if self.extraction.expanded {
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
        }
        if let Some(note) = self.extraction_preset_note() {
            ui.add_space(4.0);
            ui.label(note);
        }
        if self.extraction.expanded && !self.extraction_defaults.flatten {
            ui.small("Selected folders include their descendants. Paths inside the archive are preserved.");
        }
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
        extract_into::control_row(ui, |ui| {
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
        let field = extract_into::control_row(ui, |ui| {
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
        ui.ctx()
            .accesskit_node_builder(field.id, |node| node.set_label("Folder name"));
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
        if !self.extraction.expanded {
            let summary = self.extraction_summary();
            if !summary.is_empty() {
                ui.label(summary);
            }
            return field;
        }
        if !new_folder {
            ui.add_space(8.0);
            egui::Grid::new("extraction_conflict_choices")
                .num_columns(2)
                .min_row_height(extract_into::control_height(ui))
                .show(ui, |ui| {
                    for policy in [
                        ExtractionPolicy::ExistingFile,
                        ExtractionPolicy::ExistingFolder,
                    ] {
                        ui.label(policy.title());
                        if let Some(button) =
                            extract_into::option_picker(ui, policy, &self.extraction_defaults)
                        {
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
                extract_into::control_row(ui, |ui| {
                    let policy = ExtractionPolicy::DuplicateName;
                    ui.label(policy.title());
                    if let Some(button) =
                        extract_into::option_picker(ui, policy, &self.extraction_defaults)
                    {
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
            "The new folder must not exist yet. The source archive stays unchanged. If extraction fails or is canceled, completed files and partial output remain in the new folder."
        } else {
            "Nothing is written while an existing item has no action; with Ask, ArcForge lists those items first. The source archive is never replaced. If extraction fails or is canceled, files written before it remain in the folder."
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
                });
        });
        field
    }
}
