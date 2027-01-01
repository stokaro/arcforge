//! Windows destination review. Browsing stays live. Only the explicit button
//! below a current preview hands the request to the normal extraction job.
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use arcforge_core::archive::{
    ArchiveError, CancellationToken, EntryId, EntryKind, ExtractionOptions, ExtractionSelection,
    FilterRule, FilterRules, OutputAction, Placement, TextRule, TextTest,
    preview_extraction_outputs,
};

use arcforge_core::archive::post_action::{HostFeature, PostActionPlan};

use super::appearance::ContrastScroll as _;
use super::{
    ArchiveWorkspace, ExtractionPolicy, ExtractionScope, ExtractionState, PreparedDocument,
    WorkspaceCommand, appearance, counted, extract_into, format_bytes, jobs, native_path,
    password_prompt, valid_new_folder_name,
};

pub(super) struct Primary {
    pub label: String,
    pub enabled: bool,
    choice: ExtractionScope,
}

#[derive(Clone, PartialEq, Eq)]
struct Results {
    query: String,
    folder: Option<String>,
    changed: bool,
}

impl Results {
    fn current(workspace: &ArchiveWorkspace) -> Self {
        Self {
            query: workspace.applied_query.clone(),
            folder: workspace.applied_folder.clone(),
            changed: workspace.applied_show_changes,
        }
    }
}

#[derive(Clone)]
struct Scope {
    document: Arc<PreparedDocument>,
    entries: BTreeSet<EntryId>,
    folders: BTreeSet<String>,
    choice: ExtractionScope,
    results: Option<Results>,
    filter: Option<FilterRules>,
}

impl Scope {
    fn capture(workspace: &ArchiveWorkspace, choice: ExtractionScope) -> Self {
        Self {
            document: workspace.document.clone().expect("an open archive"),
            entries: workspace.selected_entries.clone(),
            folders: workspace.selected_folders.clone(),
            choice,
            filter: workspace.pane_filter().cloned(),
            results: (choice == ExtractionScope::Results).then(|| Results::current(workspace)),
        }
    }

    fn current(&self, workspace: &ArchiveWorkspace) -> bool {
        workspace
            .document
            .as_ref()
            .is_some_and(|doc| Arc::ptr_eq(doc, &self.document))
            && workspace.pane_filter() == self.filter.as_ref()
            && !workspace.blocks_selection
            && !workspace.source_changed
            && match self.choice {
                ExtractionScope::All => true,
                ExtractionScope::Selected => {
                    self.entries == workspace.selected_entries
                        && self.folders == workspace.selected_folders
                        && workspace.archive_selection_count() > 0
                }
                ExtractionScope::Results => {
                    self.results.as_ref() == Some(&Results::current(workspace))
                        && workspace.query == workspace.applied_query
                        && workspace.folder == workspace.applied_folder
                        && workspace.show_changes == workspace.applied_show_changes
                }
            }
    }

    fn selection(&self, cancel: &CancellationToken) -> Result<ExtractionSelection, ArchiveError> {
        let doc = &self.document;
        if let Some(results) = &self.results {
            // Outline also shows ancestors of hits. Expanding those rows
            // would extract non-matching siblings, so take actual hits only.
            let mut ids = Vec::new();
            for index in doc.filter(&results.query, results.folder.as_deref(), cancel)? {
                jobs::check_cancel(cancel)?;
                if let Some(entry) = doc.snapshot.entries.get(index)
                    && (!results.changed || doc.row_changed(index))
                {
                    ids.push(entry.id);
                }
            }
            if ids.is_empty() {
                return Err(ArchiveError::FilterTakesNothing);
            }
            return Ok(ExtractionSelection::ExactEntries(ids));
        }
        let selection = if self.choice == ExtractionScope::All {
            ExtractionSelection::All
        } else {
            ExtractionSelection::Entries(self.entries.iter().copied().collect())
        };
        jobs::exact_selection(doc, &selection, &self.folders, cancel)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Target {
    filter: Option<FilterRules>,
    path: PathBuf,
    options: ExtractionOptions,
    placement_chosen: bool,
}

enum Checked {
    Propose(extract_into::TopLevel),
    Ready(Plan),
}

struct Plan {
    top_level: Option<extract_into::TopLevel>,
    selection: ExtractionSelection,
    paths: Vec<String>,
    can_summarize_paths: bool,
    files: usize,
    folders: usize,
    bytes: u64,
    conflicts: u64,
    warnings: Vec<String>,
}

impl Plan {
    /// A skipped path is still shown in the review. Only an output or a
    /// decision that could produce one can enable the next step.
    fn has_output(&self) -> bool {
        self.files != 0 || self.folders != 0 || self.conflicts != 0
    }
}

fn calculate(
    scope: &Scope,
    target: Target,
    cancel: &CancellationToken,
) -> Result<Checked, ArchiveError> {
    let doc = &scope.document;
    let selection = scope.selection(cancel)?;
    let (preset, mut undecided) =
        jobs::filtered_by_rules(doc, selection, scope.filter.as_ref(), cancel)?;
    let (filtered, omitted) = jobs::filtered_by_rules(doc, preset, target.filter.as_ref(), cancel)?;
    undecided += omitted;
    // Search hits, not the selection or the ancestors displayed in Outline,
    // decide where the outputs belong. The same names also determine which
    // destinations the scheduler must reserve for a direct extraction.
    let top_level = match &filtered {
        ExtractionSelection::ExactEntries(ids)
            if scope.results.is_some() || scope.filter.is_some() || target.filter.is_some() =>
        {
            let apple = target.options.apple_double;
            let metadata = if doc.snapshot.has_apple_double() {
                extract_into::metadata_folders(doc, apple)
            } else {
                BTreeSet::new()
            };
            let entries = ids
                .iter()
                .filter(|id| !metadata.contains(id))
                .filter_map(|id| doc.entry(*id))
                .filter(|entry| extract_into::is_output(doc, entry, apple));
            let level = if target.options.flatten {
                let mut files = entries.filter(|entry| !entry.is_directory);
                match (files.next(), files.next()) {
                    (None, _) => extract_into::TopLevel::Nothing,
                    (Some(entry), None) => extract_into::TopLevel::One {
                        name: entry
                            .name
                            .display
                            .rsplit('/')
                            .next()
                            .unwrap_or_default()
                            .into(),
                        folder: false,
                    },
                    _ => extract_into::TopLevel::Several,
                }
            } else {
                extract_into::top_level(doc, entries.map(|e| e.name.display.as_str()), false, apple)
            };
            jobs::check_cancel(cancel)?;
            if !target.placement_chosen
                && target.options.placement != level.placement(target.options.flatten)
            {
                return Ok(Checked::Propose(level));
            }
            Some(level)
        }
        _ => None,
    };
    let (preview, entries) = preview_extraction_outputs(
        &doc.snapshot,
        &filtered,
        &target.path,
        &target.options,
        &jobs::document_limits(doc),
        cancel,
        &mut |_| {},
    )?;
    let mut existing = HashMap::new();
    let mut paths = Vec::with_capacity(entries.len());
    let mut files = 0;
    let mut folders = 0;
    for item in &preview.items {
        if let Some(id) = item.entry_id {
            existing.insert(id, item);
        } else {
            paths.push(describe(&target.path, &item.path, Some(&item.action)));
        }
    }
    for entry in entries {
        jobs::check_cancel(cancel)?;
        let action = existing.remove(&entry.entry_id).map(|row| &row.action);
        if !matches!(action, Some(OutputAction::Skip { .. })) {
            if entry.kind == EntryKind::Directory {
                folders += 1;
            } else {
                files += 1;
            }
        }
        paths.push(describe(&target.path, &entry.path, action));
    }
    for item in &preview.items {
        if item.entry_id.is_some_and(|id| existing.contains_key(&id)) {
            paths.push(describe(&target.path, &item.path, Some(&item.action)));
        }
    }
    let mut warnings = preview.warnings;
    if undecided > 0 {
        warnings.push(format!(
            "{undecided} left out because filter values are missing."
        ));
    }
    Ok(Checked::Ready(Plan {
        top_level,
        selection: filtered,
        can_summarize_paths: preview.items.is_empty()
            && preview.blocked == 0
            && warnings.is_empty()
            && folders == 0
            && paths.len() == files,
        paths,
        files,
        folders,
        bytes: preview.total_bytes,
        conflicts: preview.blocked,
        warnings,
    }))
}

fn describe(root: &std::path::Path, path: &str, action: Option<&OutputAction>) -> String {
    let (path, note) = match action {
        Some(OutputAction::Skip { .. }) => (path, " · Skip"),
        Some(OutputAction::Blocked { .. }) => (path, " · Needs a decision"),
        Some(OutputAction::Merge) => (path, " · Merge"),
        Some(OutputAction::Replace) => (path, " · Replace"),
        Some(OutputAction::KeepBoth { written }) => (written.as_str(), " · Keep both"),
        None => (path, ""),
    };
    let output = path
        .split('/')
        .fold(root.to_path_buf(), |dir, name| dir.join(name));
    format!("{}{note}", native_path::display(&output))
}

// At most one read in flight per draft. A superseded worker must finish
// before its successor starts, even if a decoder is slow to observe Stop.
struct Read {
    cancel: CancellationToken,
    reply: mpsc::Receiver<Result<Checked, ArchiveError>>,
}

impl Drop for Read {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// An additional restriction on this extraction. A preset can only narrow
/// the scope further, and neither filter changes the document selection.
#[derive(Clone, Default)]
pub(super) struct OutputFilter {
    pub(super) include: String,
    pub(super) exclude: String,
    saved: Option<(String, FilterRules)>,
}

impl OutputFilter {
    fn active(&self) -> bool {
        self.saved.is_some() || !self.include.is_empty() || !self.exclude.is_empty()
    }

    fn rules(&self) -> Option<FilterRules> {
        if let Some((_, rules)) = &self.saved {
            return Some(rules.clone());
        }
        let name = |value: &str| {
            (!value.is_empty()).then(|| {
                FilterRule::Name(TextRule {
                    test: TextTest::Glob,
                    value: value.to_owned(),
                    match_case: false,
                })
            })
        };
        let include = name(&self.include);
        let exclude = name(&self.exclude);
        (include.is_some() || exclude.is_some())
            .then(|| FilterRules::new(include.unwrap_or(FilterRule::Everything), exclude))
    }

    fn summary(&self, ui: &mut egui::Ui) {
        if let Some((name, _)) = &self.saved {
            ui.label(format!("Filter: {name}"));
        } else {
            if !self.include.is_empty() {
                ui.label(format!("Include: {}", self.include));
            }
            if !self.exclude.is_empty() {
                ui.label(format!("Exclude: {}", self.exclude));
            }
        }
    }

    fn show(&mut self, workspace: &ArchiveWorkspace, ui: &mut egui::Ui) {
        ui.heading("Filters");
        ui.label(native_path::display(&workspace.extraction.parent()));
        if workspace.pane_filter().is_some() {
            ui.label("The preset filter also applies.");
        }
        let selected = self
            .saved
            .as_ref()
            .map_or("Custom", |(name, _)| name.as_str());
        ui.collapsing(format!("Saved filter: {selected}"), |ui| {
            if ui
                .selectable_label(self.saved.is_none(), "Custom")
                .clicked()
            {
                self.saved = None;
            }
            for item in workspace.saved_filters.items() {
                if let Ok(rules) = &item.value
                    && ui
                        .selectable_label(
                            self.saved
                                .as_ref()
                                .is_some_and(|(name, _)| name == &item.name),
                            &item.name,
                        )
                        .clicked()
                {
                    self.saved = Some((item.name.clone(), rules.clone()));
                }
            }
        });
        if self.saved.is_none() {
            ui.small("Match names with * and ?. Leave both fields empty to remove the filter.");
            for (name, value) in [
                ("Include", &mut self.include),
                ("Exclude", &mut self.exclude),
            ] {
                ui.label(name);
                let edit = ui.add(
                    egui::TextEdit::singleline(value)
                        .id_salt(("output-filter", name))
                        .desired_width(f32::INFINITY),
                );
                ui.ctx()
                    .accesskit_node_builder(edit.id, |node| node.set_label(name));
            }
        }
        ui.separator();
    }
}

pub(super) struct Draft {
    /// Per-run choices override only the matching parts of an approved preset.
    pub(super) after: PostActionPlan,
    filter: OutputFilter,
    editing: Option<OutputFilter>,
    scope: Arc<Scope>,
    target: Option<Target>,
    running: Option<Read>,
    plan: Option<Result<Plan, String>>,
    show_all: bool,
    stale: bool,
    locked: Option<Option<EntryId>>,
}

impl Draft {
    pub(super) fn new(workspace: &ArchiveWorkspace, scope: ExtractionScope) -> Self {
        Self {
            after: workspace
                .extraction
                .preset
                .as_ref()
                .map(|preset| preset.plan())
                .unwrap_or_default(),
            filter: OutputFilter::default(),
            editing: None,
            scope: Arc::new(Scope::capture(workspace, scope)),
            target: None,
            running: None,
            plan: None,
            show_all: false,
            stale: false,
            locked: None,
        }
    }

    pub(super) fn edit_filter(&mut self) -> &mut OutputFilter {
        self.editing.get_or_insert_with(|| self.filter.clone())
    }

    pub(super) fn apply_filter(&mut self) {
        if let Some(filter) = self.editing.take() {
            self.filter = filter;
        }
    }

    pub(super) fn filtered(&self) -> bool {
        self.filter.active()
    }

    pub(super) fn needs_review(&self) -> bool {
        matches!(&self.plan, Some(Ok(plan)) if plan.conflicts > 0)
    }

    fn reset(&mut self, workspace: &ArchiveWorkspace, choice: ExtractionScope) {
        self.invalidate();
        self.scope = Arc::new(Scope::capture(workspace, choice));
        self.stale = false;
    }

    fn invalidate(&mut self) {
        if let Some(read) = &self.running {
            read.cancel.cancel();
        }
        self.plan = None;
        self.target = None;
        self.locked = None;
    }

    fn poll(&mut self, workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        let target = workspace.pane_target(self);
        if self.target.as_ref() != Some(&target) {
            self.invalidate();
        }
        if let Some(read) = &self.running {
            let reply = match read.reply.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                _ if read.cancel.is_cancelled() => {
                    self.running = None;
                    context.request_repaint();
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => Err("Output preview stopped.".to_owned()),
                Ok(Err(ArchiveError::PasswordRequired { entry_id })) => {
                    self.locked = Some(entry_id);
                    Err("Unlock the archive to preview the output.".into())
                }
                Ok(Err(error)) => Err(native_path::archive_error(&error)),
                Ok(Ok(Checked::Propose(level))) => {
                    workspace.extraction.placement = level.placement(target.options.flatten);
                    workspace.extraction.top_level = level;
                    self.running = None;
                    self.invalidate();
                    context.request_repaint();
                    return;
                }
                Ok(Ok(Checked::Ready(mut plan))) => {
                    if let Some(level) = plan.top_level.take() {
                        workspace.extraction.top_level = level;
                    }
                    Ok(plan)
                }
            };
            self.plan = Some(reply);
            self.running = None;
        }
        if self.plan.is_some() {
            return;
        }
        self.target = Some(target.clone());
        self.locked = None;
        let scope = Arc::clone(&self.scope);
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let repaint = context.clone();
        let (sender, reply) = mpsc::channel();
        match std::thread::Builder::new()
            .name("extraction-preview".into())
            .spawn(move || {
                let result = calculate(&scope, target, &token);
                let _ = sender.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => self.running = Some(Read { cancel, reply }),
            Err(error) => self.plan = Some(Err(error.to_string())),
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn inline_extraction(&self) -> bool {
        self.extraction.pane.is_some()
            && self.extraction.open
            && matches!(self.extraction.state, ExtractionState::Editing)
            && !self.extraction.background_review
    }

    /// Only replace an idle status with a measured count. A stale selection,
    /// filter or skipped output must never describe a different set of files.
    pub(super) fn reviewed_selection_summary(&self) -> Option<String> {
        let pane = self.extraction.pane.as_ref()?;
        if !self.inline_extraction()
            || pane.scope.choice != ExtractionScope::Selected
            || pane.stale
            || pane.editing.is_some()
            || !pane.scope.folders.is_empty()
            || !pane.scope.current(self)
            || pane.target.as_ref() != Some(&self.pane_target(pane))
        {
            return None;
        }
        let plan = pane.plan.as_ref()?.as_ref().ok()?;
        if plan.files != pane.scope.entries.len() || plan.folders != 0 || plan.conflicts != 0 {
            return None;
        }
        Some(format!(
            "{} selected · {}",
            counted(plan.files as u64, "file", "files"),
            format_bytes(plan.bytes)
        ))
    }

    pub(super) fn has_result_scope(&self) -> bool {
        !self.query.is_empty()
            || !self.applied_query.is_empty()
            || self.folder.is_some()
            || self.applied_folder.is_some()
            || self.show_changes
            || self.applied_show_changes
    }

    pub(super) fn can_review_results(&self) -> bool {
        self.has_result_scope()
            && self.toolbar_state().can_extract_all
            && !self.rows.is_empty()
            && self.query == self.applied_query
            && self.folder == self.applied_folder
            && self.show_changes == self.applied_show_changes
    }

    pub(super) fn review_filtered_results(&mut self) {
        if self.windows_workspace && self.can_review_results() {
            self.open_extraction(ExtractionScope::Results);
        }
    }

    pub(super) fn extraction_places(&self) -> Vec<super::MenuEntry> {
        self.favorite_places
            .iter()
            .map(|place| {
                let path = native_path::display(&place.path);
                let name = if place.label.is_empty() {
                    path
                } else {
                    format!("{} · {path}", place.label)
                };
                super::row_menu::named_item(
                    &name,
                    true,
                    None,
                    super::MenuCommand::ExtractTo(place.path.clone()),
                )
            })
            .collect()
    }

    pub(super) fn review_with_preset(&mut self, choice: super::PresetChoice) {
        use arcforge_core::archive::preset::PresetKind;
        // A popup can return after the selection or the source has changed.
        // Never reinterpret a stale selection as a new extraction.
        if !self.windows_workspace
            || !self.inline_extraction()
            || self.native_picker_pending()
            || self.password_pending()
            || self.extraction.metadata_review.is_some()
            || !self.has(super::EditionFeature::Automation)
            || !self
                .extraction
                .pane
                .as_ref()
                .is_some_and(|p| !p.stale && p.editing.is_none() && p.scope.current(self))
        {
            return;
        }
        if let super::PresetChoice::Listed(i) = choice
            && i >= self.preset_menu(PresetKind::Extract).titles.len()
        {
            return;
        }
        let Ok(next) = self.extraction_preset(Some(choice)) else {
            return;
        };
        self.next_extraction_preset = next;
        let destination = self.extraction_preset_parent();
        self.preset_left_out = None;
        self.forget_extraction_preset();
        self.extraction.preset = self.fill_in_extraction_preset();
        if let Some(parent) = destination {
            let name = self.extraction.destination.file_name().unwrap_or_default();
            self.extraction.destination = parent.join(name);
        }
        if let Some(placement) = self
            .extraction
            .preset
            .as_ref()
            .and_then(|p| p.used.values.placement)
        {
            self.extraction.placement = placement;
            self.extraction.placement_chosen = true;
        }
        self.extraction.proposed_for = None;
        self.refresh_extraction_proposal();
        let filter = self.pane_filter().cloned();
        if let Some(pane) = self.extraction.pane.as_mut() {
            pane.invalidate();
            pane.locked = None;
            // Keep the immutable document, result set, explicit selection and
            // additional user filters. Only the preset's own rules change.
            Arc::make_mut(&mut pane.scope).filter = filter;
            pane.after = self
                .extraction
                .preset
                .as_ref()
                .map(|p| p.plan())
                .unwrap_or_default();
        }
    }

    fn review_preset_picker(&mut self, ui: &mut egui::Ui, stale: bool) {
        use arcforge_core::archive::preset::PresetKind;
        let choices = self.preset_menu(PresetKind::Extract);
        let current = self.extraction.preset.as_ref().map_or_else(
            || "Default".to_owned(),
            |p| super::bounded_display(&p.used.name),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(31.);
            ui.set_row_height(super::extract_into::control_height(ui));
            let label = ui.label("Preset");
            let remaining = ui.available_size_before_wrap().x;
            let indent = (65. - label.rect.width()).clamp(0., (remaining - 134.).max(0.));
            if indent > 0. {
                ui.add_space(indent);
            }
            let width = (ui.available_size_before_wrap().x - 1.).max(60.);
            let available = !choices.titles.is_empty();
            if !ui.visuals().dark_mode && appearance::system_contrast(ui.ctx()).is_none() {
                ui.visuals_mut().widgets.inactive.weak_bg_fill = super::content_color(ui);
            }
            let button = super::row_menu::popup_button(
                ui,
                !stale && available,
                "Preset",
                &current,
                Some(width),
            );
            super::windows_workspace::field_edge(ui, &button, super::quiet_color(ui));
            if !available {
                button.on_disabled_hover_text("Add extraction presets in Settings");
                return;
            }
            if button.clicked() {
                let item = |name: &str, choice| {
                    super::row_menu::named_item(
                        name,
                        true,
                        None,
                        super::MenuCommand::ReviewPreset(choice),
                    )
                };
                let mut entries = vec![item(
                    super::preset_use::NO_PRESET,
                    super::PresetChoice::Nothing,
                )];
                entries.extend(
                    choices
                        .titles
                        .iter()
                        .enumerate()
                        .map(|(index, name)| item(name, super::PresetChoice::Listed(index))),
                );
                self.open_choice_menu(entries, &button);
            }
        });
    }

    pub(super) fn review_at_place(&mut self, path: PathBuf) {
        if !self.windows_workspace || self.native_picker_pending() || self.password_pending() {
            return;
        }
        if self.inline_extraction() {
            if self.extraction.metadata_review.is_none() {
                self.present_extraction(self.extraction.scope, path, true);
            }
            return;
        }
        let primary = self.primary_extraction();
        if !primary.enabled || !self.can_open_extraction(primary.choice) || self.extraction.open {
            return;
        }
        let Ok(preset) = self.extraction_preset(None) else {
            return;
        };
        self.preset_left_out = None;
        self.next_extraction_preset = preset;
        self.present_extraction(primary.choice, path, false);
    }

    pub(super) fn primary_extraction(&self) -> Primary {
        let state = self.toolbar_state();
        let count = self.archive_selection_count();
        if self.selection_count() != 0 {
            let files = self.selected_folders.is_empty()
                && count <= 100
                && self.selected_entries.iter().all(|id| {
                    self.document
                        .as_ref()
                        .and_then(|doc| doc.entry(*id))
                        .is_some_and(|entry| !entry.is_directory)
                });
            let label = if files && count > 0 {
                format!("Extract {}", counted(count as u64, "file", "files"))
            } else {
                "Extract selection".into()
            };
            Primary {
                label,
                choice: ExtractionScope::Selected,
                enabled: state.can_extract_selected
                    && count != 0
                    && self.query == self.applied_query,
            }
        } else if self.has_result_scope() {
            Primary {
                label: "Extract results".into(),
                choice: ExtractionScope::Results,
                enabled: self.can_review_results(),
            }
        } else {
            Primary {
                label: "Extract all".into(),
                choice: ExtractionScope::All,
                enabled: state.can_extract_all,
            }
        }
    }

    pub(super) fn prepare_primary_extraction(&mut self, context: &egui::Context) {
        let primary = self.primary_extraction();
        if !primary.enabled || self.inline_extraction() {
            return;
        }
        match primary.choice {
            ExtractionScope::Results => self.open_extraction(ExtractionScope::Results),
            ExtractionScope::Selected => {
                self.dispatch_command(WorkspaceCommand::ExtractSelected, context)
            }
            ExtractionScope::All => self.dispatch_command(WorkspaceCommand::ExtractAll, context),
        }
    }

    pub(super) fn refresh_unlocked_plan(&mut self) {
        if let Some(mut pane) = self.extraction.pane.take() {
            pane.reset(self, self.extraction.scope);
            self.extraction.pane = Some(pane);
        }
    }

    pub(super) fn effective_extraction_options(&self) -> ExtractionOptions {
        let choices = self
            .extraction
            .preset
            .as_ref()
            .map(|preset| &preset.used.values);
        ExtractionOptions {
            #[cfg(target_os = "macos")]
            leave_out_download_mark: !self.keep_extraction_download_mark(),
            #[cfg(not(target_os = "macos"))]
            leave_out_download_mark: choices
                .and_then(|v| v.leave_out_download_mark)
                .unwrap_or(self.leave_out_download_mark),
            preserve_metadata: choices.and_then(|v| v.preserve_metadata).unwrap_or(false),
            ..self.extraction_defaults.options(
                self.extraction.placement,
                self.extraction_apple_double().without_asking(),
            )
        }
    }

    fn pane_filter(&self) -> Option<&FilterRules> {
        self.extraction.preset.as_ref()?.used.values.filter.as_ref()
    }

    pub(super) fn back_from_output_filters(&mut self) -> bool {
        if let Some(pane) = &mut self.extraction.pane
            && pane.editing.take().is_some()
        {
            pane.invalidate();
            self.extraction.proposed_for = None;
            return true;
        }
        false
    }

    fn pane_target(&self, pane: &Draft) -> Target {
        let filter = pane.editing.as_ref().unwrap_or(&pane.filter).rules();
        let mut options = self.effective_extraction_options();
        options.selected_by_rule =
            pane.scope.results.is_some() || pane.scope.filter.is_some() || filter.is_some();
        Target {
            filter,
            path: self.extraction.target(),
            options,
            placement_chosen: self.extraction.placement_chosen,
        }
    }

    pub(super) fn confirmed_selection(&self) -> Option<ExtractionSelection> {
        if let Some(pane) = &self.extraction.pane {
            let plan = pane.plan.as_ref()?.as_ref().ok()?;
            return (plan.has_output()
                && pane.editing.is_none()
                && !pane.stale
                && pane.scope.current(self)
                && pane.target.as_ref() == Some(&self.pane_target(pane)))
            .then(|| plan.selection.clone());
        }
        Some(match self.extraction.scope {
            ExtractionScope::Results => return None,
            ExtractionScope::All => ExtractionSelection::All,
            ExtractionScope::Selected => {
                ExtractionSelection::Entries(self.selected_entries.iter().copied().collect())
            }
        })
    }

    fn review_destination(&mut self, ui: &mut egui::Ui, full: &str) -> bool {
        let mut browse = false;
        let wide =
            ui.available_width() >= 230. && ui.text_style_height(&egui::TextStyle::Body) < 23.;
        let mut path = |ui: &mut egui::Ui| {
            let field = egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(9, 4))
                .corner_radius(4)
                .fill(super::content_color(ui))
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .show(ui, |ui| {
                    let pinned = !self.favorite_places.is_empty() && ui.available_width() > 70.;
                    let width = (ui.available_width() - if pinned { 30. } else { 0. }).max(1.);
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, 21.),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(width);
                                ui.add(egui::Label::new(full).wrap().selectable(true))
                                    .on_hover_text(full);
                            },
                        );
                        if pinned {
                            let places = ui.add(
                                egui::Button::new("")
                                    .frame(false)
                                    .min_size(egui::vec2(20., 21.)),
                            );
                            chevron(ui, places.rect.center(), false, ui.visuals().text_color());
                            places.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    places.enabled(),
                                    "Pinned…",
                                )
                            });
                            let places = places.on_hover_text("Pinned…");
                            if places.clicked() {
                                self.open_choice_menu(self.extraction_places(), &places);
                            }
                        }
                    });
                });
            super::windows_workspace::field_edge(ui, &field.response, super::quiet_color(ui));
        };
        if wide {
            ui.horizontal_top(|ui| {
                let field = (ui.available_width() - ui.spacing().item_spacing.x - 83.).max(80.);
                ui.allocate_ui_with_layout(
                    egui::vec2(field, 31.),
                    egui::Layout::top_down(egui::Align::Min),
                    path,
                );
                browse = ui
                    .add(review_button(ui, "Browse…").min_size(egui::vec2(82., 31.)))
                    .clicked();
            });
        } else {
            path(ui);
            browse = ui.button("Browse…").clicked();
        }
        browse
    }

    fn output_review(
        &mut self,
        ui: &mut egui::Ui,
        pane: &mut Draft,
        title: &str,
        measured: bool,
    ) -> (bool, &'static str) {
        let mut action = "Extract";
        let mut allowed = false;
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.;
        if appearance::system_contrast(ui.ctx()).is_none() {
            ui.visuals_mut().hyperlink_color = super::windows_workspace::accent(ui);
        }
        let grouped =
            matches!(&pane.plan, Some(Ok(plan)) if common_output_parent(&plan.paths).is_some());
        ui.horizontal_wrapped(|ui| {
            ui.label(appearance::window_text(
                ui,
                egui::RichText::new("Output preview").font(super::typography::semibold(13.)),
            ));
            if grouped {
                let text = if pane.show_all {
                    "Show fewer"
                } else {
                    "Show all"
                };
                let remaining = ui.available_size_before_wrap().x;
                let width = ui
                    .painter()
                    .layout_no_wrap(
                        text.into(),
                        super::typography::regular(super::METRICS.body),
                        super::quiet_color(ui),
                    )
                    .size()
                    .x;
                if remaining > width + 12. {
                    ui.add_space(remaining - width - 1.);
                }
                if ui.link(text).clicked() {
                    pane.show_all = !pane.show_all;
                }
            }
        });
        if pane.stale {
            ui.label("Choose a scope above to see the new paths.");
        } else if let Some(reason) = self.extraction.input_error(self.archive_selection_count()) {
            pane.invalidate();
            ui.label(reason);
        } else {
            if pane.target.is_none() && pane.running.is_none() {
                ui.ctx().request_repaint();
            }
            match &pane.plan {
                None => {
                    ui.label("Checking paths…");
                }
                Some(Err(message)) => {
                    ui.label(message);
                    if pane.locked.is_some() {
                        action = "Unlock…";
                        allowed = true;
                    } else if ui.button("Check again").clicked() {
                        pane.invalidate();
                        ui.ctx().request_repaint();
                    }
                }
                Some(Ok(plan)) => {
                    allowed = plan.has_output();
                    // A selection count can include filtered or skipped
                    // entries. Always report the actual number to write
                    // when it differs from the primary action.
                    let files = counted(plan.files as u64, "file", "files");
                    if !measured || !grouped || pane.show_all {
                        ui.label(format!("{} · {}", files, format_bytes(plan.bytes)));
                    } else if title != format!("Extract {files}") {
                        ui.label(files);
                    }
                    if plan.folders != 0 {
                        ui.label(counted(plan.folders as u64, "folder", "folders"));
                    }
                    if !plan.has_output() {
                        ui.label("The current layout and filters produce no output.");
                    }
                    if plan.conflicts != 0 {
                        ui.label(counted(plan.conflicts, "conflict", "conflicts"));
                        action = "Review conflicts…";
                    }
                    for warning in &plan.warnings {
                        ui.label(warning);
                    }
                    show_plan_paths(
                        ui,
                        &mut self.file_icons,
                        &plan.paths,
                        plan.can_summarize_paths,
                        &mut pane.show_all,
                    );
                }
            }
        }
        (allowed, action)
    }

    pub(super) fn show_extraction_pane(&mut self, ui: &mut egui::Ui) {
        let Some(mut pane) = self.extraction.pane.take() else {
            return;
        };
        let mut start = false;
        let mut cancel = false;
        let mut browse = false;
        let mut back = false;
        if !pane.scope.current(self) {
            pane.invalidate();
            pane.stale = true;
            pane.editing = None;
        }
        if self.native_picker_pending()
            || self.password_pending()
            || self.extraction.metadata_review.is_some()
        {
            ui.disable();
        }
        egui::Frame::NONE.inner_margin(16).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let height = ui.available_height();
            let top = ui.cursor().top();
            let mut allowed = false;
            let mut action = "Extract";
            let bottom = if height >= 450. { 53. } else { 46. };
            egui::ScrollArea::vertical()
                .id_salt("output-plan")
                .max_height((height - bottom - 6.).max(20.))
                .show_contrasted(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if let Some(filter) = &mut pane.editing {
                        filter.show(self, ui);
                        // Clearing the last rule also restores the normal
                        // placement proposal unless the user chose one.
                        if !filter.active()
                            && pane
                                .target
                                .as_ref()
                                .is_some_and(|target| target.filter.is_some())
                        {
                            self.extraction.proposed_for = None;
                            self.refresh_extraction_proposal();
                        }
                        pane.poll(self, ui.ctx());
                        match &pane.plan {
                            Some(Ok(plan)) => {
                                allowed = plan.has_output();
                                ui.label(appearance::strong(
                                    ui,
                                    format!(
                                        "{} to extract",
                                        counted(plan.files as u64, "file", "files")
                                    ),
                                ));
                                ui.label(format_bytes(plan.bytes));
                                if plan.folders != 0 {
                                    ui.label(counted(plan.folders as u64, "folder", "folders"));
                                }
                                for warning in &plan.warnings {
                                    ui.label(warning);
                                }
                            }
                            Some(Err(message)) => {
                                ui.label(message);
                            }
                            None => {
                                ui.label("Checking paths…");
                            }
                        }
                        appearance::reveal_focus(ui);
                        return;
                    }
                    let label = match pane.scope.choice {
                        ExtractionScope::All => "Extract all",
                        ExtractionScope::Selected => "Extract selection",
                        ExtractionScope::Results => "Extract results",
                    };
                    let primary = self.primary_extraction();
                    let title = if !pane.stale && primary.choice == pane.scope.choice {
                        primary.label.as_str()
                    } else {
                        label
                    };
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(appearance::window_text(
                                ui,
                                egui::RichText::new(title).font(super::typography::semibold(16.)),
                            ))
                            .wrap(),
                        );
                        if ui.available_width() > 30. {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let close = ui.add(
                                    egui::Button::new(
                                        egui::RichText::new("×").font(super::typography::regular(19.)),
                                    )
                                    .frame(false)
                                    .min_size(egui::vec2(24., 24.)),
                                );
                                close.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        close.enabled(),
                                        "Close extraction review",
                                    )
                                });
                                cancel |= close.on_hover_text("Cancel (Esc)").clicked();
                            });
                        }
                    });
                    ui.add_space(-7.);
                    // Read a completed plan once before laying out its scope
                    // and rows. A result arriving later must not enable an
                    // action underneath a header from a different frame.
                    if !pane.stale
                        && self
                            .extraction
                            .input_error(self.archive_selection_count())
                            .is_none()
                    {
                        pane.poll(self, ui.ctx());
                    }
                    let measured = pane
                        .target
                        .as_ref()
                        .is_some_and(|target| *target == self.pane_target(&pane));
                    if measured && let Some(Ok(plan)) = &pane.plan {
                        let scope = match pane.scope.choice {
                            ExtractionScope::Selected => "Selection",
                            ExtractionScope::All => "Entire archive",
                            ExtractionScope::Results => "Results",
                        };
                        ui.label(
                            egui::RichText::new(format!("{scope} · {}", format_bytes(plan.bytes)))
                                .font(super::typography::regular(13.))
                                .color(super::quiet_color(ui)),
                        );
                    }
                    if pane.stale {
                        ui.label("The scope changed. Choose what to extract.");
                    }
                    if pane.stale || primary.choice != pane.scope.choice {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(primary.enabled, egui::Button::new(&primary.label))
                                .clicked()
                            {
                                self.extraction.scope = primary.choice;
                                pane.reset(self, primary.choice);
                            }
                            if primary.choice != ExtractionScope::All
                                && ui.button("Extract all").clicked()
                            {
                                self.extraction.scope = ExtractionScope::All;
                                pane.reset(self, ExtractionScope::All);
                            }
                        });
                    }
                    ui.add_space(4.);
                    ui.label(appearance::window_text(
                        ui,
                        egui::RichText::new("Destination"),
                    ));
                    ui.add_space(-4.);
                    let parent = self.extraction.parent();
                    let full = native_path::display(&parent);
                    browse = self.review_destination(ui, &full);
                    let mut wrapper = self.extraction.placement == Placement::NewDirectory;
                    ui.add_space(6.);
                    if review_checkbox(ui, &mut wrapper, "Create a subfolder") {
                        self.extraction.placement_chosen = true;
                        self.extraction.placement = if wrapper {
                            Placement::NewDirectory
                        } else {
                            Placement::ExistingDirectory
                        };
                    }
                    if wrapper {
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut self.extraction.name_input)
                                .desired_width(f32::INFINITY)
                                .hint_text("Folder name"),
                        );
                        ui.ctx()
                            .accesskit_node_builder(edit.id, |node| node.set_label("Folder name"));
                        if edit.changed() && valid_new_folder_name(&self.extraction.name_input) {
                            self.extraction.update_destination_name();
                        }
                    }
                    let mut keep = !self.extraction_defaults.flatten;
                    if review_checkbox(ui, &mut keep, "Keep folder structure") {
                        self.extraction_defaults.flatten = !keep;
                    }
                    self.refresh_extraction_proposal();
                    if let Some(note) = self.extraction_preset_note() {
                        ui.label(note);
                    }
                    pane.filter.summary(ui);
                    // A preset can override Settings. Report the effective policy
                    // before confirmation, even when the options are folded.
                    let options = self.effective_extraction_options();
                    if options.leave_out_download_mark {
                        ui.label("Leave out the download mark. Windows may open these files without a warning.");
                    }
                    if !self.selected_staged.is_empty()
                        || self
                            .document
                            .as_ref()
                            .is_some_and(|doc| !doc.edits.files().replaced.is_empty())
                    {
                        ui.label("Save first to include staged file contents.");
                    }
                    ui.add_space(2.);
                    (allowed, action) = egui::Frame::NONE
                        .inner_margin(egui::Margin { bottom: 18, ..egui::Margin::same(12) })
                        .corner_radius(6)
                        .fill(super::chrome_color(ui))
                        .show(ui, |ui| self.output_review(ui, &mut pane, title, measured))
                        .inner;
                    ui.add_space(7.);
                    self.review_preset_picker(ui, pane.stale);
                    let expanded = self.extraction.expanded;
                    let title = if expanded {
                        "Fewer options"
                    } else {
                        "More options"
                    };
                    let accent = appearance::system_contrast(ui.ctx())
                        .is_none()
                        .then(|| super::windows_workspace::accent(ui));
                    let arrow = egui::Atom::paint(egui::vec2(10., 10.), |ui, atom| {
                        chevron(ui, atom.rect.center(), expanded, accent.unwrap_or(atom.fallback_text_color));
                    });
                    let label = match accent {
                        Some(color) => egui::RichText::new(title).color(color),
                        None => egui::RichText::new(title),
                    };
                    let disclosure = egui::Button::new((arrow, label))
                        .frame_when_inactive(accent.is_none());
                    if ui.add(disclosure).clicked() {
                        self.extraction.expanded = !expanded;
                    }
                    if self.extraction.expanded && ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(full);
                    }
                    if self.extraction.expanded
                        && ui
                            .add_enabled(
                                !pane.stale
                                    && self
                                        .extraction
                                        .input_error(self.archive_selection_count())
                                        .is_none(),
                                egui::Button::new("Filters…"),
                            )
                            .clicked()
                    {
                        pane.edit_filter();
                        ui.ctx().request_repaint();
                    }
                    if self.extraction.expanded {
                        if let Some(host) = self.post_action_host() {
                            ui.label(appearance::strong(ui, "After extraction"));
                            if host.unavailable(HostFeature::Reveal).is_none() {
                                ui.checkbox(&mut pane.after.reveal, "Show extracted files");
                            }
                            if host.unavailable(HostFeature::Notify).is_none() {
                                ui.checkbox(&mut pane.after.notify, "Notify when finished");
                            }
                        }
                    } else {
                        if pane.after.reveal {
                            ui.label("Show extracted files");
                        }
                        if pane.after.notify {
                            ui.label("Notify when finished");
                        }
                    }
                    // Let the first output remain visible while editing the
                    // policies, even in a short Inspector.
                    if self.extraction.expanded {
                        if !options.leave_out_download_mark {
                            ui.label("Keep the download mark when present");
                        }
                        if pane.scope.document.snapshot.has_apple_double() {
                            ui.label(super::preferences::mac_metadata_line(
                                self.extraction_apple_double(),
                            ));
                        }
                        ui.collapsing("Output limits", |ui| {
                            let limits = jobs::document_limits(&pane.scope.document);
                            ui.label(super::extraction_form::limit_summary(&limits));
                        });
                        for policy in [
                            ExtractionPolicy::ExistingFile,
                            ExtractionPolicy::ExistingFolder,
                            ExtractionPolicy::DuplicateName,
                        ] {
                            if policy
                                .is_visible(self.extraction.placement, self.extraction_defaults.flatten)
                            {
                                ui.label(policy.title());
                                if let Some(button) =
                                    extract_into::option_picker(ui, policy, &self.extraction_defaults)
                                {
                                    self.open_extraction_policy_menu(policy, &button);
                                }
                            }
                        }
                        if keep {
                            ui.checkbox(
                                &mut self.extraction_defaults.skip_empty_folders,
                                "Skip empty folders",
                            );
                        }
                        ui.small(if wrapper {
                            "Stopping keeps completed files and partial output in the new folder."
                        } else {
                            "Stopping keeps files already written to the destination."
                        });
                        if self
                            .extraction
                            .preset
                            .as_ref()
                            .and_then(|preset| preset.used.values.preserve_metadata)
                            .is_none()
                            && !self.extraction.metadata_review_unavailable
                        {
                            ui.small("Continue to review metadata and permissions.");
                            if action == "Extract" {
                                action = "Continue…";
                            }
                        }
                    } else {
                        let note = self.extraction_summary();
                        if !note.is_empty() {
                            ui.label(note);
                        }
                    }
                    if pane
                        .target
                        .as_ref()
                        .is_some_and(|target| *target != self.pane_target(&pane))
                    {
                        pane.invalidate();
                        allowed = false;
                        ui.ctx().request_repaint();
                    }
                    appearance::reveal_focus(ui);
                });
            ui.add_space((top + height - bottom - ui.cursor().top()).max(0.0));
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if pane.editing.is_some() {
                    if ui
                        .add_enabled(
                            allowed,
                            egui::Button::new("Apply").min_size(egui::vec2(98., 30.)),
                        )
                        .clicked()
                    {
                        pane.apply_filter();
                        ui.ctx().request_repaint();
                    }
                    back = ui
                        .add_sized([80., 30.], egui::Button::new("Back"))
                        .clicked();
                    return;
                }
                let ready = allowed && !browse && self.can_run_extraction();
                let space =
                    ((ui.available_width() - ui.spacing().item_spacing.x - 1.) * 0.5).max(0.);
                let mut primary = egui::Button::new(action);
                if ready && appearance::system_contrast(ui.ctx()).is_none() {
                    let foreground = if ui.visuals().dark_mode {
                        egui::Color32::BLACK
                    } else {
                        egui::Color32::WHITE
                    };
                    primary = egui::Button::new(
                        egui::RichText::new(action)
                            .font(super::typography::semibold(super::METRICS.body))
                            .color(foreground),
                    )
                    .fill(super::windows_workspace::accent(ui))
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(4);
                }
                start = ui
                    .add_enabled(ready, primary.min_size(egui::vec2(space, 31.)))
                    .clicked();
                cancel |= ui
                    .add(review_button(ui, "Cancel").min_size(egui::vec2(space, 31.)))
                    .clicked();
            });
        });
        let locked = pane.locked;
        self.extraction.pane = Some(pane);
        if back {
            self.back_from_output_filters();
            ui.ctx().request_repaint();
        } else if cancel {
            self.close_extraction_sheet();
        } else if browse {
            self.request_extraction_parent(self.extraction.scope, crate::ExtractionParent::Browse);
        } else if start && let Some(entry) = locked {
            if let Some(document) = self.document.clone() {
                self.ask_password(
                    password_prompt::Purpose::Unlock {
                        document,
                        entry,
                        resume: password_prompt::Resume::Extract,
                    },
                    None,
                );
            }
        } else if start && self.confirmed_selection().is_some() {
            self.submit_extraction_form(ui.ctx());
        }
    }
}

/// Factor only a common *immediate* parent from a short group. The strings
/// are display values from the planner. Never use them for a filesystem call.
fn common_output_parent(paths: &[String]) -> Option<&str> {
    if !(2..=3).contains(&paths.len()) {
        return None;
    }
    let first = paths.first()?;
    let end = first.rfind(['/', '\\'])? + 1;
    let parent = &first[..end];
    paths
        .iter()
        .all(|path| {
            path.strip_prefix(parent)
                .is_some_and(|tail| !tail.is_empty() && !tail.contains(['/', '\\']))
        })
        .then_some(parent)
}

fn review_button<'a>(ui: &egui::Ui, text: &'a str) -> egui::Button<'a> {
    let button = egui::Button::new(text).corner_radius(4);
    if appearance::system_contrast(ui.ctx()).is_some() || ui.visuals().dark_mode {
        button
    } else {
        button.fill(super::content_color(ui))
    }
}

fn chevron(ui: &egui::Ui, center: egui::Pos2, expanded: bool, fg: egui::Color32) {
    let dy = if expanded { -2. } else { 2. };
    ui.painter().add(egui::Shape::line(
        vec![
            center + egui::vec2(-4., -dy),
            center + egui::vec2(0., dy),
            center + egui::vec2(4., -dy),
        ],
        egui::Stroke::new(1., fg),
    ));
}

fn review_checkbox(ui: &mut egui::Ui, value: &mut bool, title: &str) -> bool {
    ui.scope(|ui| {
        ui.spacing_mut().icon_width = 16.;
        ui.spacing_mut().icon_width_inner = 10.;
        ui.spacing_mut().icon_spacing = 9.;
        ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(25.);
        if appearance::system_contrast(ui.ctx()).is_some() {
            return ui.checkbox(value, title).changed();
        }
        let fg = ui.visuals().text_color();
        let background = super::content_color(ui);
        let accent = super::windows_workspace::accent(ui);
        let check = if ui.visuals().dark_mode {
            egui::Color32::BLACK
        } else {
            egui::Color32::WHITE
        };
        let normal = &mut ui.visuals_mut().widgets.inactive;
        normal.corner_radius = 3.into();
        normal.bg_fill = if *value { accent } else { background };
        normal.bg_stroke = egui::Stroke::new(
            1.,
            if *value {
                accent
            } else {
                fg.gamma_multiply(0.72)
            },
        );
        if *value {
            normal.fg_stroke = egui::Stroke::new(1.5, check);
        }
        ui.checkbox(value, egui::RichText::new(title).color(fg))
            .changed()
    })
    .inner
}

fn show_plan_paths(
    ui: &mut egui::Ui,
    icons: &mut Option<super::file_icons::FileIcons>,
    paths: &[String],
    simple: bool,
    all: &mut bool,
) {
    let Some(parent) = common_output_parent(paths) else {
        return show_paths(ui, paths, all);
    };
    if *all {
        for path in paths {
            ui.add(egui::Label::new(path).wrap().selectable(true));
        }
        return;
    }
    // Never collapse a path that carries a decision or a warning.
    let limit = if simple { 2 } else { paths.len() };
    let icon = |ui: &mut egui::Ui,
                icons: &mut Option<super::file_icons::FileIcons>,
                name: Option<&str>| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14., 14.), egui::Sense::hover());
        super::paint_file_type_icon(icons, ui, r, name, None, false, ui.visuals().text_color());
    };
    ui.horizontal(|ui| {
        icon(ui, icons, None);
        ui.add(egui::Label::new(parent).wrap().selectable(true));
    });
    for (index, path) in paths.iter().take(limit).enumerate() {
        ui.horizontal(|ui| {
            ui.add_space(21.);
            let name = &path[parent.len()..];
            icon(ui, icons, Some(name));
            let more = index + 1 == limit && paths.len() > limit;
            let width = (ui.available_width() - if more { 62. } else { 0. }).max(40.);
            let item = ui
                .allocate_ui_with_layout(
                    egui::vec2(width, 18.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(width);
                        ui.add(egui::Label::new(name).wrap().selectable(true))
                            .on_hover_text(path)
                    },
                )
                .inner;
            if more {
                ui.label(
                    egui::RichText::new(format!("+ {} more", paths.len() - limit))
                        .font(super::typography::regular(13.))
                        .color(super::quiet_color(ui)),
                );
            }
            // Give a screen reader the entire absolute path and any decision,
            // including when it visits a row without visiting the parent first.
            // UI Automation derives a text element's Name from its value.
            ui.ctx()
                .accesskit_node_builder(item.id, |node| node.set_value(path.as_str()));
        });
    }
}

fn show_paths(ui: &mut egui::Ui, paths: &[String], show_all: &mut bool) {
    const SAMPLE: usize = 3;
    // A merge or conflict decision can disappear between two drafts.
    // Once the sample shows everything there is no "Show fewer" control.
    if paths.len() <= SAMPLE {
        *show_all = false;
    } else if ui
        .link(if *show_all { "Show fewer" } else { "Show all" })
        .clicked()
    {
        *show_all = !*show_all;
    }
    let visible = if *show_all {
        paths.len()
    } else {
        SAMPLE.min(paths.len())
    };
    // Small plans use the Inspector's outer scroll area. Wrap the entire
    // path so a long shared prefix never hides all the filenames.
    if visible <= 12 {
        for path in &paths[..visible] {
            ui.add(egui::Label::new(path).wrap().selectable(true));
        }
    } else {
        // Keep large plans virtualized, with horizontal access to the full
        // text instead of making the filename available only on hover.
        let row = ui.text_style_height(&egui::TextStyle::Body);
        egui::ScrollArea::both()
            .max_height(240.0)
            .id_salt("all-paths")
            .show_rows(ui, row, paths.len(), |ui, range| {
                for path in &paths[range] {
                    ui.add(egui::Label::new(path).extend().selectable(true))
                        .on_hover_text(path);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::show_paths;

    #[test]
    fn short_output_groups_only_siblings_and_keeps_each_action() {
        use super::common_output_parent;
        let paths = [
            r"C:\Data\Illustrations\Lake.png · Keep both",
            r"C:\Data\Illustrations\Blue hour.png · Needs a decision",
            r"C:\Data\Illustrations\First light.png",
        ];
        let paths = paths.map(str::to_owned);
        let prefix = common_output_parent(&paths).unwrap();
        assert_eq!(prefix, r"C:\Data\Illustrations\");
        assert_eq!(paths[0].strip_prefix(prefix), Some("Lake.png · Keep both"));
        assert_eq!(
            paths[1].strip_prefix(prefix),
            Some("Blue hour.png · Needs a decision")
        );
        assert_eq!(
            common_output_parent(&["one/A".into(), "one/two/B".into()]),
            None
        );
        assert_eq!(common_output_parent(&["A".into(), "B".into()]), None);
        assert_eq!(common_output_parent(&[]), None);
    }

    #[test]
    fn short_output_exposes_full_paths_to_accessibility_clients() {
        let paths = [
            "C:/Data/Illustrations/Lake.png",
            "C:/Data/Illustrations/First light.png · Needs a decision",
        ]
        .map(str::to_owned);
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut expanded = false;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            super::show_plan_paths(ui, &mut None, &paths, false, &mut expanded)
        });
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        for path in &paths {
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.role() == egui::accesskit::Role::Label
                        && node.value() == Some(path.as_str()))
            );
        }
    }

    #[test]
    fn expanding_four_paths_then_removing_the_merge_row_keeps_filenames_visible() {
        let paths = [
            "Illustrations · Merge",
            "Illustrations/Alpine lake.png · Needs a decision",
            "Illustrations/Blue hour.png · Needs a decision",
            "Illustrations/First light.png",
        ]
        .map(|name| format!("C:/Users/Example/Documents/Projects/{name}"));
        let context = egui::Context::default();
        let mut expanded = true;
        for items in [&paths[..], &paths[1..]] {
            let mut frame = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(260., 500.),
                    )),
                    ..Default::default()
                },
                |ui| show_paths(ui, items, &mut expanded),
            );
            frame.textures_delta.clear();
            let mut shown = 0;
            for shape in frame.shapes {
                if let egui::Shape::Text(text) = shape.shape
                    && items.contains(&text.galley.job.text)
                {
                    assert!(!text.galley.elided, "{}", text.galley.job.text);
                    assert!(text.galley.rows.len() > 1);
                    shown += 1;
                }
            }
            assert_eq!(shown, items.len());
        }
        assert!(!expanded);
    }
}
