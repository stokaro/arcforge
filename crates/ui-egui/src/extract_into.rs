//! Extraction into a folder that exists: where the items go, what happens to
//! items that are already there, and the list that asks for a choice when
//! nothing was chosen. The core checks the destination; this module only
//! collects the choices and shows the result.
//!
//! Finder's Archive Utility and The Unarchiver put an archive with a single
//! top-level item straight into the folder and wrap several items in a new
//! folder. BetterZip and Windows Explorer ask about existing files with
//! Replace, Skip and Keep Both. ArcForge does both: the sheet proposes the
//! placement, and nothing is written while an existing item has no action.

use std::collections::BTreeMap;

use arcforge_core::archive::{
    BlockReason, ConflictChoice, ExistingKind, ExtractionOptions, ExtractionPreview,
    ExtractionReport, OutputAction, Placement, PreviewItem, escape_display,
};

use super::jobs::PreparedDocument;

/// The options the sheet remembers while the application runs. Placement is
/// proposed again for every extraction from what it contains.
#[derive(Clone, Debug)]
pub(super) struct ExtractionDefaults {
    pub files: ConflictChoice,
    pub folders: ConflictChoice,
    pub flatten: bool,
    pub skip_empty_folders: bool,
}

impl Default for ExtractionDefaults {
    fn default() -> Self {
        let options = ExtractionOptions::default();
        Self {
            files: options.files,
            folders: options.folders,
            flatten: options.flatten,
            skip_empty_folders: options.skip_empty_folders,
        }
    }
}

impl ExtractionDefaults {
    pub(super) fn options(&self, placement: Placement) -> ExtractionOptions {
        ExtractionOptions {
            placement,
            flatten: self.flatten,
            skip_empty_folders: self.skip_empty_folders,
            // In a new folder only equal names in a flat extraction can meet;
            // Skip and Keep Both resolve them, the others refuse them.
            files: self.files,
            folders: self.folders,
            choices: BTreeMap::new(),
        }
    }
}

/// The top-level outputs of an extraction, as far as the placement needs
/// them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum TopLevel {
    #[default]
    Nothing,
    One(String),
    Several,
}

impl TopLevel {
    /// Wrap several items in a new folder; put a single item directly in the
    /// chosen folder, as Archive Utility does.
    pub(super) fn placement(&self) -> Placement {
        match self {
            Self::One(_) => Placement::ExistingDirectory,
            Self::Nothing | Self::Several => Placement::NewDirectory,
        }
    }
}

/// The top-level outputs of the whole archive, or of the selected rows. The
/// scan ends at the second distinct name.
pub(super) fn top_level<'a>(
    document: &'a PreparedDocument,
    paths: impl IntoIterator<Item = &'a str>,
    all: bool,
) -> TopLevel {
    let first = |path: &'a str| path.trim_start_matches('/').split('/').next();
    let mut found: Option<&str> = None;
    let mut check = |name: Option<&'a str>| -> bool {
        match (name.filter(|name| !name.is_empty()), found) {
            (Some(name), None) => {
                found = Some(name);
                true
            }
            (Some(name), Some(seen)) => name == seen,
            (None, _) => true,
        }
    };
    let single = if all {
        document
            .snapshot
            .entries
            .iter()
            .filter(|entry| !document.edits.removed.contains(&entry.id))
            .all(|entry| check(first(&entry.name.display)))
    } else {
        paths.into_iter().all(|path| check(first(path)))
    };
    match (single, found) {
        (true, Some(name)) => TopLevel::One(name.to_owned()),
        (true, None) => TopLevel::Nothing,
        (false, _) => TopLevel::Several,
    }
}

/// The items of a preview that need a choice, and the choices made so far.
pub(super) struct Conflicts {
    pub preview: ExtractionPreview,
    /// Indices into `preview.items` of the blocked items.
    pub rows: Vec<usize>,
    pub choices: BTreeMap<String, ConflictChoice>,
}

impl Conflicts {
    /// The blocked items of `preview`. Choices made before a recheck stay in
    /// the extraction request; the preview already applied them, so every
    /// row here starts without a choice.
    pub(super) fn new(preview: ExtractionPreview) -> Self {
        let rows: Vec<usize> = preview
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item.action, OutputAction::Blocked { .. }))
            .map(|(index, _)| index)
            .collect();
        Self {
            preview,
            rows,
            choices: BTreeMap::new(),
        }
    }

    pub(super) fn item(&self, row: usize) -> &PreviewItem {
        &self.preview.items[self.rows[row]]
    }

    /// The choice for a blocked row, if one was made and still fits.
    pub(super) fn choice(&self, row: usize) -> Option<ConflictChoice> {
        let item = self.item(row);
        self.choices
            .get(&item.path)
            .copied()
            .filter(|choice| allowed(item).contains(choice))
    }

    pub(super) fn chosen(&self) -> usize {
        (0..self.rows.len())
            .filter(|row| self.choice(*row).is_some())
            .count()
    }

    pub(super) fn complete(&self) -> bool {
        self.chosen() == self.rows.len()
    }

    /// Give every blocked row that allows it the same choice.
    pub(super) fn apply_to_all(&mut self, choice: ConflictChoice) {
        for index in &self.rows {
            let item = &self.preview.items[*index];
            if allowed(item).contains(&choice) {
                self.choices.insert(item.path.clone(), choice);
            }
        }
    }

    /// Whether any blocked row allows `choice`, which decides if its
    /// apply-to-all button is offered.
    pub(super) fn any_allows(&self, choice: ConflictChoice) -> bool {
        self.rows
            .iter()
            .any(|index| allowed(&self.preview.items[*index]).contains(&choice))
    }

    /// The choices to extract with: every made choice that fits its path.
    pub(super) fn selected_choices(&self) -> BTreeMap<String, ConflictChoice> {
        (0..self.rows.len())
            .filter_map(|row| Some((self.item(row).path.clone(), self.choice(row)?)))
            .collect()
    }

    /// "14 new items · 1 folder merged · 2 replaced", from the preview.
    pub(super) fn summary(&self) -> String {
        let mut merged = 0u64;
        let mut replaced = 0u64;
        let mut kept = 0u64;
        let mut skipped = 0u64;
        for item in &self.preview.items {
            match item.action {
                OutputAction::Merge => merged += 1,
                OutputAction::Replace => replaced += 1,
                OutputAction::KeepBoth { .. } => kept += 1,
                OutputAction::Skip { .. } => skipped += 1,
                OutputAction::Blocked { .. } => {}
            }
        }
        let mut parts = vec![super::counted(
            self.preview.created,
            "new item",
            "new items",
        )];
        if merged > 0 {
            parts.push(format!(
                "{} merged",
                super::counted(merged, "folder", "folders")
            ));
        }
        if replaced > 0 {
            parts.push(format!("{replaced} replaced"));
        }
        if kept > 0 {
            parts.push(format!("{kept} kept with a new name"));
        }
        if skipped > 0 {
            parts.push(format!("{skipped} skipped"));
        }
        parts.join(" · ")
    }
}

/// The choices that can resolve a blocked item. A folder is never replaced
/// by a file, nothing is merged into a file, and the source archive is never
/// replaced, so those items can only be skipped or kept with a new name.
pub(super) fn allowed(item: &PreviewItem) -> &'static [ConflictChoice] {
    use ConflictChoice as C;
    let OutputAction::Blocked { reason } = item.action else {
        return &[];
    };
    match reason {
        BlockReason::FolderInTheWay | BlockReason::NotAFolder | BlockReason::SourceArchive => {
            &[C::KeepBoth, C::Skip]
        }
        BlockReason::Exists if item.directory => &[C::Merge, C::KeepBoth, C::Skip],
        BlockReason::Exists if item.existing == Some(ExistingKind::File) => {
            &[C::Replace, C::KeepNewer, C::KeepBoth, C::Skip]
        }
        // A link's own time says nothing about the item it names.
        BlockReason::Exists => &[C::Replace, C::KeepBoth, C::Skip],
    }
}

/// The label of a choice in the sheet. The interface asks instead of
/// stopping, so Stop reads "Ask".
pub(super) fn choice_label(choice: ConflictChoice) -> &'static str {
    match choice {
        ConflictChoice::Stop => "Ask",
        ConflictChoice::Skip => "Skip",
        ConflictChoice::Replace => "Replace",
        ConflictChoice::KeepBoth => "Keep both",
        ConflictChoice::KeepNewer => "Replace if newer",
        ConflictChoice::Merge => "Merge",
    }
}

pub(super) const FILE_CHOICES: [ConflictChoice; 5] = [
    ConflictChoice::Stop,
    ConflictChoice::Replace,
    ConflictChoice::KeepNewer,
    ConflictChoice::KeepBoth,
    ConflictChoice::Skip,
];

pub(super) const FOLDER_CHOICES: [ConflictChoice; 4] = [
    ConflictChoice::Merge,
    ConflictChoice::Stop,
    ConflictChoice::KeepBoth,
    ConflictChoice::Skip,
];

/// What is at a blocked item's path, in the list's second column.
pub(super) fn existing_label(item: &PreviewItem) -> &'static str {
    if matches!(
        item.action,
        OutputAction::Blocked {
            reason: BlockReason::SourceArchive
        }
    ) {
        return "This archive";
    }
    match item.existing {
        Some(ExistingKind::File) => "File",
        Some(ExistingKind::Directory) => "Folder",
        Some(ExistingKind::Link) => "Link",
        Some(ExistingKind::Other) | None => "Other item",
    }
}

/// The counts a finished report adds for an existing folder, or `None` when
/// it has none.
pub(super) fn report_counts(report: &ExtractionReport) -> Option<String> {
    let mut parts = Vec::new();
    if !report.replaced.is_empty() {
        parts.push(format!("{} replaced", report.replaced.len()));
    }
    if !report.kept_both.is_empty() {
        parts.push(format!("{} kept with a new name", report.kept_both.len()));
    }
    if !report.skipped.is_empty() {
        parts.push(format!("{} skipped", report.skipped.len()));
    }
    if report.directories_merged > 0 {
        parts.push(format!(
            "{} merged",
            super::counted(report.directories_merged, "folder", "folders")
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A popup that picks one of `choices`.
pub(super) fn choice_picker(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: &mut Option<ConflictChoice>,
    choices: &[ConflictChoice],
    width: f32,
) -> bool {
    let previous = *current;
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(current.map_or("Choose…", choice_label))
        .show_ui(ui, |ui| {
            for choice in choices {
                ui.selectable_value(current, Some(*choice), choice_label(*choice));
            }
        });
    *current != previous
}

/// What the conflict list asks the sheet to do next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ConflictStep {
    Stay,
    Extract,
    Back,
    Dismiss,
}

/// The last component of a destination path, for headings.
pub(super) fn folder_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path);
    super::bounded_display(name)
}

/// The list of items that need a choice, with a choice per row and buttons
/// that apply one choice to every row.
pub(super) fn conflicts_ui(ui: &mut egui::Ui, conflicts: &mut Conflicts) -> ConflictStep {
    let folder = folder_name(&conflicts.preview.destination);
    let count = conflicts.rows.len();
    ui.heading(match count {
        0 => format!("Nothing in “{folder}” needs a choice now"),
        1 => format!("1 item already exists in “{folder}”"),
        count => format!("{count} items already exist in “{folder}”"),
    });
    ui.add_space(6.0);
    ui.label(if count == 0 {
        "The items that were in the way are gone. Nothing has been written yet."
    } else {
        "Choose what to do with each one. Nothing has been written yet."
    });
    ui.small(conflicts.summary());
    let mut step = ConflictStep::Stay;
    if count > 0 {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Apply to all:");
            for choice in [
                ConflictChoice::Replace,
                ConflictChoice::KeepBoth,
                ConflictChoice::Skip,
            ] {
                if conflicts.any_allows(choice) && ui.button(choice_label(choice)).clicked() {
                    conflicts.apply_to_all(choice);
                }
            }
        });
        ui.add_space(4.0);
        let row_height = ui.spacing().interact_size.y + 4.0;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("extraction_conflicts")
                .max_height(row_height * 8.0)
                .auto_shrink([false, true])
                .show_rows(ui, row_height, count, |ui, rows| {
                    for row in rows {
                        let item = conflicts.item(row);
                        let path = item.path.clone();
                        let shown = escape_display(&item.path);
                        let kind = existing_label(item);
                        let choices = allowed(item);
                        let mut choice = conflicts.choice(row);
                        ui.horizontal(|ui| {
                            let width = (ui.available_width() - 250.0).max(80.0);
                            ui.add_sized(
                                [width, row_height],
                                egui::Label::new(super::bounded_display(&shown)).truncate(),
                            )
                            .on_hover_text(shown.as_str());
                            ui.add_sized([90.0, row_height], egui::Label::new(kind));
                            if choice_picker(
                                ui,
                                ("extraction_conflict", row),
                                &mut choice,
                                choices,
                                140.0,
                            ) && let Some(choice) = choice
                            {
                                conflicts.choices.insert(path, choice);
                            }
                        });
                    }
                });
        });
        let chosen = conflicts.chosen();
        if chosen < count {
            ui.small(format!("{chosen} of {count} items have a choice."));
        }
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ui.button("Back").clicked() {
            step = ConflictStep::Back;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(conflicts.complete(), egui::Button::new("Extract"))
                .clicked()
            {
                step = ConflictStep::Extract;
            }
            if ui.button("Cancel").clicked() {
                step = ConflictStep::Dismiss;
            }
        });
    });
    step
}
