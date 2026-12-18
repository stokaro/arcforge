//! Collect Mode (#103): a window without an archive gathers the files the
//! user copies in other applications, from as many folders as needed, and
//! makes one new archive of them.
//!
//! The window reads the clipboard only while the user has the mode on, and
//! only its list of files: text is never read, so a copied password cannot
//! end up in a collection. What the clipboard held when the mode was turned
//! on is not taken, since the user copied it before. The mode is not saved:
//! a window that opens, or ArcForge after a restart, does not collect.
//!
//! The clipboard has no notice of a change that works on every system, so
//! the window looks at it about once a second, on its own thread of
//! events; a busy clipboard is tried again at the next look.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use arcforge_core::EditionFeature;

use super::ArchiveWorkspace;
use super::system_clipboard::ClipboardError;

/// How often the clipboard is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(1000);
/// The most items a collection holds. More would not stay usable in one
/// list, and New Archive reviews each of them.
pub(super) const COLLECTION_LIMIT: usize = 10_000;

/// The items gathered so far.
pub(super) struct Collection {
    items: Vec<PathBuf>,
    known: HashSet<PathBuf>,
    selected: HashSet<usize>,
    /// What the clipboard held at the last look: the same copy is taken
    /// once.
    seen: Option<Vec<PathBuf>>,
    next_look: Instant,
    /// Items left out because the collection was full.
    left_out: usize,
}

impl Collection {
    fn new(seen: Option<Vec<PathBuf>>) -> Self {
        Self {
            items: Vec::new(),
            known: HashSet::new(),
            selected: HashSet::new(),
            seen,
            next_look: Instant::now() + LOOK_EVERY,
            left_out: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn items(&self) -> &[PathBuf] {
        &self.items
    }

    pub(super) fn is_selected(&self, index: usize) -> bool {
        self.selected.contains(&index)
    }

    /// Add `paths` that are not in the collection yet, up to the limit.
    /// Returns how many were added.
    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut added = 0;
        for path in paths {
            // ArcForge's own copies for other applications go when it quits.
            if arcforge_core::archive::temporary::in_recovery_root(&path)
                || self.known.contains(&path)
            {
                continue;
            }
            if self.items.len() >= COLLECTION_LIMIT {
                self.left_out += 1;
                continue;
            }
            self.known.insert(path.clone());
            self.items.push(path);
            added += 1;
        }
        added
    }

    /// Select the item at `index`: alone, or added to or taken out of the
    /// selection.
    pub(super) fn select(&mut self, index: usize, toggle: bool) {
        if index >= self.items.len() {
            return;
        }
        if toggle {
            if !self.selected.remove(&index) {
                self.selected.insert(index);
            }
        } else {
            self.selected.clear();
            self.selected.insert(index);
        }
    }

    /// Remove the selected items. Returns how many.
    fn remove_selected(&mut self) -> usize {
        let before = self.items.len();
        let mut index = 0;
        let selected = std::mem::take(&mut self.selected);
        self.items.retain(|_| {
            let keep = !selected.contains(&index);
            index += 1;
            keep
        });
        self.known = self.items.iter().cloned().collect();
        before - self.items.len()
    }
}

/// "3 items", "1 item".
fn items(count: usize) -> String {
    if count == 1 {
        "1 item".into()
    } else {
        format!("{count} items")
    }
}

/// What the status line says after a copy or a drop added `added` items;
/// the total only when the collection held some before.
fn collected(added: usize, total: usize) -> String {
    if added == total {
        format!("Collected {}.", items(added))
    } else {
        format!("Collected {}: {} in all.", items(added), items(total))
    }
}

impl ArchiveWorkspace {
    /// The edition makes archives and has the conveniences of presets.
    fn collect_in_edition(&self) -> bool {
        self.has(EditionFeature::Creating) && self.has(EditionFeature::Automation)
    }

    /// File > Collect Copied Files can be chosen: to turn the mode on in a
    /// window without an archive, or off.
    pub(super) fn can_toggle_collect(&self) -> bool {
        self.collect_in_edition()
            && (self.collection.is_some()
                || (self.document.is_none()
                    && self.current.is_none()
                    && self.new_archive.is_none()
                    && self.has_file_clipboard()))
    }

    /// Why Collect Mode cannot be turned on, for the menu's hint.
    pub(super) fn collect_unavailable(&self) -> Option<String> {
        if self.can_toggle_collect() || !self.collect_in_edition() {
            return None;
        }
        if self.document.is_some() || self.current.is_some() {
            return Some(
                "Collect Mode gathers files for a new archive in a window without an archive."
                    .into(),
            );
        }
        self.file_clipboard_missing()
            .map(|reason| format!("Collect Mode cannot read the clipboard: {reason}."))
    }

    pub(super) fn collecting(&self) -> bool {
        self.collection.is_some()
    }

    /// The collected items, in the order they were copied.
    #[cfg(feature = "native-capture")]
    pub(super) fn collected_items(&self) -> &[PathBuf] {
        self.collection
            .as_ref()
            .map_or(&[], |collection| collection.items.as_slice())
    }

    pub(super) fn toggle_collect(&mut self) {
        if self.collection.is_some() {
            self.stop_collecting();
        } else if self.can_toggle_collect() {
            // What is on the clipboard now was copied before.
            let seen = self.read_collect_clipboard().ok().flatten();
            self.collection = Some(Collection::new(seen));
            self.error = None;
            self.status =
                "Collect Mode is on: copy files in another application to add them.".into();
        }
    }

    /// Turn the mode off. The collection goes with it.
    pub(super) fn stop_collecting(&mut self) {
        if let Some(collection) = self.collection.take() {
            self.status = if collection.items.is_empty() {
                "Collect Mode is off.".into()
            } else {
                format!(
                    "Collect Mode is off. The {} collected stay where they are.",
                    items(collection.items.len())
                )
            };
        }
    }

    /// Look at the clipboard at the next frame.
    #[cfg(test)]
    pub(super) fn collect_look_now(&mut self) {
        if let Some(collection) = &mut self.collection {
            collection.next_look = Instant::now();
        }
    }

    /// One look at the clipboard's files, waiting a little for a clipboard
    /// another process holds.
    fn read_collect_clipboard(&mut self) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        self.read_clipboard_files().unwrap_or(Ok(None))
    }

    /// Look at the clipboard if it is time, and take what was copied since
    /// the last look.
    pub(super) fn service_collect(&mut self, context: &egui::Context) {
        let Some(collection) = &self.collection else {
            return;
        };
        let now = Instant::now();
        if now < collection.next_look {
            context.request_repaint_after(collection.next_look - now);
            return;
        }
        let read = self.read_collect_clipboard();
        let Some(collection) = &mut self.collection else {
            return;
        };
        collection.next_look = now + LOOK_EVERY;
        context.request_repaint_after(LOOK_EVERY);
        let files = match read {
            Ok(files) => files,
            // Tried again at the next look.
            Err(ClipboardError::Busy) => return,
            Err(error) => {
                self.error = Some(format!("Collect Mode cannot read the clipboard: {error}."));
                return;
            }
        };
        if files == collection.seen {
            return;
        }
        collection.seen.clone_from(&files);
        let Some(files) = files else {
            return;
        };
        let added = collection.add(files);
        let total = collection.items.len();
        let left_out = collection.left_out;
        if left_out > 0 {
            self.status = format!(
                "The collection is full: it holds {COLLECTION_LIMIT} items, and {} were left out.",
                left_out
            );
        } else if added > 0 {
            self.status = collected(added, total);
        }
    }

    /// Files dropped on a collecting window join the collection.
    pub(super) fn collect_dropped(&mut self, sources: Vec<PathBuf>) -> bool {
        let Some(collection) = &mut self.collection else {
            return false;
        };
        let added = collection.add(sources);
        let total = collection.items.len();
        self.status = collected(added, total);
        true
    }

    /// File > New Archive from Collection… can be chosen.
    pub(super) fn can_create_from_collection(&self) -> bool {
        self.collection
            .as_ref()
            .is_some_and(|collection| !collection.items.is_empty())
            && self.workspace_idle()
            && self.new_archive.is_none()
    }

    /// New Archive with the collected items, as with files chosen in its
    /// panel: the same review, filter, metadata and conflict rules. The
    /// collection stays until the archive is written, so a canceled review
    /// loses nothing.
    pub(super) fn create_from_collection(&mut self, context: &egui::Context) {
        if !self.can_create_from_collection() {
            return;
        }
        let Some(collection) = &self.collection else {
            return;
        };
        let (present, missing): (Vec<_>, Vec<_>) = collection
            .items
            .iter()
            .cloned()
            .partition(|path| path.symlink_metadata().is_ok());
        if present.is_empty() {
            self.error = Some("None of the collected items is where it was copied from.".into());
            return;
        }
        self.request_new_archive(None, context);
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.from_collection = true;
        self.creation_sources_picked(Some(present));
        if !missing.is_empty() {
            self.status = format!(
                "{} left out: {} no longer where it was copied from.",
                items(missing.len()),
                if missing.len() == 1 {
                    "it is"
                } else {
                    "they are"
                }
            );
        }
    }

    /// The archive of the collection was written: Collect Mode is done.
    pub(super) fn collection_written(&mut self) {
        if self.collection.take().is_some() {
            self.status.push_str(" Collect Mode is off.");
        }
    }

    pub(super) fn can_clear_collection(&self) -> bool {
        self.collection
            .as_ref()
            .is_some_and(|collection| !collection.items.is_empty())
    }

    /// Empty the collection; the mode stays on.
    pub(super) fn clear_collection(&mut self) {
        if let Some(collection) = &mut self.collection {
            let removed = collection.items.len();
            collection.items.clear();
            collection.known.clear();
            collection.selected.clear();
            collection.left_out = 0;
            self.status = format!("Removed {} from the collection.", items(removed));
        }
    }

    pub(super) fn can_remove_from_collection(&self) -> bool {
        self.collection
            .as_ref()
            .is_some_and(|collection| !collection.selected.is_empty())
    }

    /// Remove the selected items from the collection. The files stay.
    pub(super) fn remove_from_collection(&mut self) {
        if let Some(collection) = &mut self.collection {
            let removed = collection.remove_selected();
            if removed > 0 {
                self.status = format!("Removed {} from the collection.", items(removed));
            }
        }
    }

    /// The line that says the mode is on: the window's subtitle on macOS,
    /// the status bar elsewhere.
    pub(super) fn collect_indicator(&self) -> Option<String> {
        let collection = self.collection.as_ref()?;
        Some(match collection.items.len() {
            0 => "Collecting copied files".into(),
            count => format!("Collecting copied files: {}", items(count)),
        })
    }
}

/// The folder an item is in, as the list shows it.
fn folder_of(path: &Path) -> String {
    path.parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default()
}

/// Where the user copies files on this system.
const FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Finder"
} else if cfg!(windows) {
    "File Explorer"
} else {
    "the file manager"
};

/// The height of the window's buttons under the list.
const FOOTER: f32 = 52.0;

impl ArchiveWorkspace {
    /// The window while it collects: what was gathered, in the order it
    /// was copied, and the buttons that end the mode. On macOS the buttons
    /// are the window's two AppKit buttons.
    pub(super) fn collection_view(&mut self, ui: &mut egui::Ui, native_buttons: bool) {
        use super::{METRICS, typography};
        let quiet = super::quiet_color(ui);
        ui.add_space(12.0);
        ui.label(
            egui::RichText::new("Collecting Copied Files")
                .font(typography::semibold(METRICS.heading)),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(format!(
                "Copy files in {FILE_MANAGER} to add them, from as many folders as you like. \
                 Files dropped on this window are added too."
            ))
            .font(typography::regular(METRICS.small))
            .color(quiet),
        );
        ui.add_space(8.0);
        super::horizontal_hairline(ui);
        let list_height = (ui.available_height() - FOOTER).max(METRICS.list_row);
        let (list_rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), list_height),
            egui::Sense::hover(),
        );
        let mut list = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(list_rect)
                .id_salt("collection"),
        );
        self.collection_list(&mut list);
        super::horizontal_hairline(ui);
        let count = self
            .collection
            .as_ref()
            .map_or(0, |collection| collection.items.len());
        let footer = ui.available_rect_before_wrap();
        let footer =
            egui::Rect::from_min_size(footer.min, egui::vec2(footer.width(), FOOTER - 1.0));
        ui.allocate_rect(footer, egui::Sense::hover());
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer.shrink2(egui::vec2(4.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.label(
            egui::RichText::new(if count == 0 {
                "Nothing collected yet".to_owned()
            } else {
                items(count)
            })
            .font(typography::regular(METRICS.small))
            .color(quiet),
        );
        let button = egui::vec2(150.0, 32.0);
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |row| {
            if native_buttons {
                // AppKit's buttons, in the order the window reads them.
                let (_, create) = row.allocate_space(button);
                row.add_space(8.0);
                let (_, stop) = row.allocate_space(button);
                for (index, bounds) in [(0, stop), (1, create)] {
                    if row.clip_rect().contains_rect(bounds) {
                        self.native_startup_controls[index] = Some(bounds);
                    }
                }
            } else {
                if row
                    .add_enabled(
                        self.can_create_from_collection(),
                        egui::Button::new(super::new_archive::platform_case("Create Archive…"))
                            .min_size(button),
                    )
                    .clicked()
                {
                    self.dispatch_command(
                        super::WorkspaceCommand::NewArchiveFromCollection,
                        row.ctx(),
                    );
                }
                if row
                    .add(
                        egui::Button::new(super::new_archive::platform_case("Stop Collecting"))
                            .min_size(button),
                    )
                    .clicked()
                {
                    self.dispatch_command(super::WorkspaceCommand::ToggleCollectMode, row.ctx());
                }
            }
        });
    }

    fn collection_list(&mut self, ui: &mut egui::Ui) {
        use super::{METRICS, typography};
        let Some(collection) = &self.collection else {
            return;
        };
        if collection.items.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new("Copied files appear here.")
                        .font(typography::regular(METRICS.body))
                        .color(super::quiet_color(ui)),
                );
            });
            return;
        }
        let row_height = METRICS.list_row;
        let quiet = super::quiet_color(ui);
        let selection = super::workspace_selection_color(ui);
        let text = ui.visuals().text_color();
        let count = collection.items.len();
        let mut clicked = None;
        let mut menu_at = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("collection_rows")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, count, |ui, range| {
                for index in range {
                    let path = &collection.items[index];
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), row_height),
                        egui::Sense::click(),
                    );
                    let selected = collection.is_selected(index);
                    if selected {
                        ui.painter().rect_filled(rect, 4.0, selection);
                    }
                    let color = if selected { egui::Color32::WHITE } else { text };
                    let icon = egui::Rect::from_center_size(
                        egui::pos2(rect.left() + 6.0 + METRICS.list_icon / 2.0, rect.center().y),
                        egui::vec2(METRICS.list_icon, METRICS.list_icon),
                    );
                    let directory = path.is_dir();
                    super::paint_icon(
                        ui.painter(),
                        icon,
                        if directory {
                            super::LineIcon::Folder
                        } else {
                            super::LineIcon::File
                        },
                        color,
                    );
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    let text_rect = egui::Rect::from_min_max(
                        egui::pos2(icon.right() + 6.0, rect.top()),
                        egui::pos2(rect.right() - 6.0, rect.bottom()),
                    );
                    let mut cells = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(text_rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    cells.add(
                        egui::Label::new(
                            egui::RichText::new(name)
                                .font(typography::regular(METRICS.body))
                                .color(color),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    cells.add_space(12.0);
                    cells.add(
                        egui::Label::new(
                            egui::RichText::new(folder_of(path))
                                .font(typography::regular(METRICS.small))
                                .color(if selected { color } else { quiet }),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    if response.clicked() {
                        let toggle = ui.input(|input| input.modifiers.command);
                        clicked = Some((index, toggle));
                    }
                    if response.secondary_clicked() {
                        menu_at = Some((index, response.interact_pointer_pos()));
                    }
                }
            });
        if let Some(collection) = &mut self.collection {
            if let Some((index, toggle)) = clicked {
                collection.select(index, toggle);
            }
            if let Some((index, _)) = menu_at
                && !collection.is_selected(index)
            {
                collection.select(index, false);
            }
        }
        if let Some((_, Some(anchor))) = menu_at {
            self.collection_menu(anchor);
        }
    }

    /// The context menu of collected items.
    fn collection_menu(&mut self, anchor: egui::Pos2) {
        use super::WorkspaceCommand as C;
        use super::row_menu::{MenuCommand, MenuEntry, item};
        let entries = vec![
            item(
                "Remove from Collection",
                self.can_remove_from_collection(),
                None,
                MenuCommand::Workspace(C::DeleteSelected),
            ),
            MenuEntry::Separator,
            item(
                "New Archive from Collection…",
                self.can_create_from_collection(),
                None,
                MenuCommand::Workspace(C::NewArchiveFromCollection),
            ),
            item(
                "Clear Collection",
                self.can_clear_collection(),
                None,
                MenuCommand::Workspace(C::ClearCollection),
            ),
        ];
        self.open_menu(entries, anchor, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_takes_each_path_once_up_to_its_limit() {
        let mut collection = Collection::new(None);
        assert_eq!(
            collection.add([
                PathBuf::from("/a"),
                PathBuf::from("/b"),
                PathBuf::from("/a")
            ]),
            2
        );
        assert_eq!(collection.add([PathBuf::from("/b")]), 0);
        let many = (0..COLLECTION_LIMIT).map(|n| PathBuf::from(format!("/n{n}")));
        assert_eq!(collection.add(many), COLLECTION_LIMIT - 2);
        assert_eq!(collection.items().len(), COLLECTION_LIMIT);
        assert_eq!(collection.left_out, 2);

        collection.select(0, false);
        collection.select(1, true);
        assert_eq!(collection.remove_selected(), 2);
        assert_eq!(collection.items()[0], PathBuf::from("/n0"));
        // A removed path can be collected again.
        assert_eq!(collection.add([PathBuf::from("/a")]), 1);
    }

    #[test]
    fn the_status_gives_the_total_only_when_items_were_there_before() {
        assert_eq!(collected(2, 2), "Collected 2 items.");
        assert_eq!(collected(1, 1), "Collected 1 item.");
        assert_eq!(collected(1, 3), "Collected 1 item: 3 items in all.");
    }
}
