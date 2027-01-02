//! Moving files and folders between folders of the archive. BetterZip uses
//! the navigation bar and folders as drop targets, and has Cut and Paste in
//! the Edit menu. Both stage one undo step through the shared core plan.
//! Copy and Paste, and a drag with the platform's copy modifier held (Option
//! on macOS, Ctrl elsewhere, as in Finder, Explorer and GNOME Files), stage
//! copies instead (#160).
//!
//! In the outline every row is a drop target, as in Finder's list view: a
//! folder row takes the drop itself and a file row hands it to its folder.
//! The empty space below the rows takes it into the open folder. A collapsed
//! folder that a drag rests on opens (spring-loading), and a drag held at the
//! top or bottom edge scrolls the list. ArcForge sorts its rows by column, so
//! it outlines the destination folder instead of drawing an insertion line
//! between rows, which would suggest an order that does not exist.

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[path = "outbound_drag.rs"]
pub(super) mod outbound;

use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use arcforge_core::archive::{ArchiveCapability, ArchiveSnapshot};

use super::edits::EditAction;
use super::jobs::{PreparedDocument, ViewRow};
use super::{ArchiveWorkspace, RowKey};

/// What a row drag carries: the dragged rows of one document generation.
pub(super) struct MovePayload {
    owner: Arc<()>,
    generation: u64,
    keys: Vec<RowKey>,
    /// The dragged folders' paths, which cannot receive the drop.
    folders: BTreeSet<String>,
    /// The folders the dragged items are in, `""` for the root. A folder
    /// that already holds every dragged item is not a destination.
    parents: BTreeSet<String>,
}

/// How long a drag rests on a collapsed folder before it opens. macOS's
/// spring-loading delay setting ranges from about a quarter second to two
/// seconds; this is near its default.
pub(super) const SPRING_DELAY: f64 = 0.7;

/// A collapsed folder that a drag rests on, and since when.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spring {
    pub folder: String,
    pub since: f64,
}

/// What the spring-loading timer does in a frame where the drag rests on
/// the collapsed folder `hovered`, or on none.
#[derive(Debug, PartialEq)]
pub(super) struct SpringStep {
    pub next: Option<Spring>,
    /// The folder to open now.
    pub open: Option<String>,
    /// Seconds until the folder opens, for a repaint.
    pub wait: Option<f64>,
}

pub(super) fn spring_step(current: Option<&Spring>, hovered: Option<&str>, now: f64) -> SpringStep {
    let Some(hovered) = hovered else {
        return SpringStep {
            next: None,
            open: None,
            wait: None,
        };
    };
    match current {
        Some(spring) if spring.folder == hovered => {
            let rested = now - spring.since;
            if rested >= SPRING_DELAY {
                SpringStep {
                    next: None,
                    open: Some(hovered.to_owned()),
                    wait: None,
                }
            } else {
                SpringStep {
                    next: Some(spring.clone()),
                    open: None,
                    wait: Some(SPRING_DELAY - rested),
                }
            }
        }
        _ => SpringStep {
            next: Some(Spring {
                folder: hovered.to_owned(),
                since: now,
            }),
            open: None,
            wait: Some(SPRING_DELAY),
        },
    }
}

/// The band at the top and bottom of the list where a drag scrolls it. It
/// stays well inside one 25-point row, so the first and last visible rows
/// still take a drop and spring open; past the list, over the header or the
/// status bar, it reaches further.
const EDGE_INSIDE: f32 = 10.0;
const EDGE_OUTSIDE: f32 = 28.0;
/// Scrolling reaches full speed this far from the band's inner boundary.
const EDGE_RAMP: f32 = 24.0;
/// Full scrolling speed, in points per second.
const EDGE_SPEED: f32 = 600.0;
/// A drag that starts inside a band scrolls only after moving this far
/// toward that edge.
const EDGE_TOWARD: f32 = 4.0;

/// How far to scroll the list in one frame of `dt` seconds while a drag is
/// at `pointer_y`: positive scrolls toward the top.
pub(super) fn edge_scroll(pointer_y: f32, top: f32, bottom: f32, dt: f32) -> f32 {
    let step = EDGE_SPEED * dt.clamp(0.0, 0.05);
    let ramp = |depth: f32| (depth / EDGE_RAMP).min(1.0);
    if (top - EDGE_OUTSIDE..top + EDGE_INSIDE).contains(&pointer_y) {
        step * ramp(top + EDGE_INSIDE - pointer_y)
    } else if pointer_y > bottom - EDGE_INSIDE && pointer_y <= bottom + EDGE_OUTSIDE {
        -step * ramp(pointer_y - (bottom - EDGE_INSIDE))
    } else {
        0.0
    }
}

/// [`edge_scroll`] for a drag pressed at `origin_y`. A drag that began
/// inside a band scrolls only once it has moved toward that edge, so one
/// that starts on the last row and moves up does not scroll down.
pub(super) fn edge_delta(
    pointer_y: f32,
    origin_y: Option<f32>,
    top: f32,
    bottom: f32,
    dt: f32,
) -> f32 {
    let delta = edge_scroll(pointer_y, top, bottom, dt);
    match origin_y {
        Some(origin) if delta != 0.0 && edge_scroll(origin, top, bottom, 0.05) != 0.0 => {
            let toward = if delta > 0.0 {
                origin - pointer_y
            } else {
                pointer_y - origin
            };
            if toward >= EDGE_TOWARD { delta } else { 0.0 }
        }
        _ => delta,
    }
}

impl MovePayload {
    pub(super) fn matches_selection(&self, workspace: &ArchiveWorkspace) -> bool {
        self.belongs_to(workspace) && self.keys == workspace.selected_keys()
    }

    fn belongs_to(&self, workspace: &ArchiveWorkspace) -> bool {
        self.generation == workspace.generation && Arc::ptr_eq(&self.owner, &workspace.drag_owner)
    }

    pub(super) fn len(&self) -> usize {
        self.keys.len()
    }
}

/// Rows chosen by Cut or Copy, waiting for Paste. They stay valid across
/// edits of the same opened file; entry IDs are stable and folder paths are
/// checked again when pasted.
pub(super) struct ClipboardItems {
    source: Weak<ArchiveSnapshot>,
    keys: Vec<RowKey>,
    /// Path text expected back from the system clipboard.
    text: String,
    /// Paste stages copies and keeps the items for another Paste; after Cut
    /// it moves them once.
    copy: bool,
    /// The destination of a Paste in progress.
    pasting: Option<String>,
    /// The copies the last Paste selected and its destination. Pasting again
    /// while they are still the selection copies next to them, as Finder
    /// does, rather than into a copied folder.
    pasted: Option<(Vec<RowKey>, String)>,
    /// The same rows for other windows and applications (#55).
    transfer: Option<super::file_transfer::Transfer>,
}

impl ClipboardItems {
    /// The text that names the rows on the clipboard.
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn transfer(&self) -> Option<&super::file_transfer::Transfer> {
        self.transfer.as_ref()
    }

    pub(super) fn transfer_mut(&mut self) -> Option<&mut super::file_transfer::Transfer> {
        self.transfer.as_mut()
    }

    /// The rows stay for Paste within the archive only.
    pub(super) fn forget_transfer(&mut self) {
        self.transfer = None;
    }
}

/// Whether Option on macOS or Ctrl on Windows and Linux was held at release,
/// or is held during the drag.
pub(super) fn copy_modifier(context: &egui::Context) -> bool {
    context.input(|input| {
        let modifiers = super::primary_pointer_release(input)
            .map_or(input.modifiers, |(_, modifiers)| modifiers);
        if cfg!(target_os = "macos") {
            modifiers.alt
        } else {
            modifiers.ctrl
        }
    })
}

impl ArchiveWorkspace {
    pub(super) fn can_move(&self) -> bool {
        self.toolbar_state().can_move
    }

    pub(super) fn can_copy(&self) -> bool {
        self.toolbar_state().can_copy
    }

    /// Something was cut or copied from the opened archive and can be pasted.
    pub(super) fn has_clipboard_items(&self) -> bool {
        self.clipboard.as_ref().is_some_and(|cut| {
            self.document.as_ref().is_some_and(|document| {
                cut.source
                    .upgrade()
                    .is_some_and(|source| Arc::ptr_eq(&source, &document.source))
            })
        })
    }

    /// Paste is available for the rows cut or copied in this archive.
    fn can_paste_own(&self) -> bool {
        self.has_clipboard_items()
            && self.clipboard.as_ref().is_some_and(|items| {
                if items.copy {
                    self.can_copy()
                } else {
                    self.can_move()
                }
            })
    }

    /// Paste is available: for the rows cut or copied in this archive, for
    /// files and other windows' rows in an archive that takes them, and for
    /// an archive to open in an empty window. What the clipboard holds is
    /// read when Paste is chosen.
    pub(super) fn can_paste(&self) -> bool {
        // Quitting removes every transfer folder; a paste may make one.
        !self.temporary.quitting()
            && (self.can_paste_own()
                || (self.transfers_enabled() && self.can_add())
                || (self.document.is_none()
                    && self.can_open_archive()
                    && self.has_file_clipboard()))
    }

    /// The selected rows as move or copy targets.
    pub(super) fn selected_keys(&self) -> Vec<RowKey> {
        self.selected_entries
            .iter()
            .map(|id| RowKey::Entry(*id))
            .chain(
                self.selected_folders
                    .iter()
                    .map(|path| RowKey::Folder(path.clone())),
            )
            .chain(
                self.selected_staged
                    .iter()
                    .map(|path| RowKey::Staged(path.clone())),
            )
            .collect()
    }

    /// Start a drag from a row: the selection if the row is selected,
    /// otherwise the row alone, which becomes the selection.
    pub(super) fn drag_payload(&mut self, key: &RowKey, index: usize) -> Option<MovePayload> {
        let external = self.can_begin_archive_drag();
        if !external && !self.can_move() && !self.can_copy() {
            return None;
        }
        if !self.row_selected(key) {
            self.select_row(index, egui::Modifiers::NONE);
        }
        let keys = self.selected_keys();
        let document = self.document.as_ref()?;
        let folders = dragged_folders(document, &keys);
        // An item inside a dragged folder moves with it, so its own parent
        // says nothing about where the drag can go.
        let parents = keys
            .iter()
            .filter_map(|key| key_path(document, key))
            .map(|path| parent_folder(&path).to_owned())
            .filter(|parent| !inside_any(&folders, parent))
            .collect();
        (!keys.is_empty()).then_some(MovePayload {
            owner: self.drag_owner.clone(),
            generation: self.generation,
            keys,
            folders,
            parents,
        })
    }

    /// Whether a drag hovering `response` can drop into `folder`. egui also
    /// reports a hover on a widget a few points away, so the pointer must be
    /// inside it: below the last row the empty space takes the drop.
    pub(super) fn drop_hovered(&self, response: &egui::Response, folder: &str) -> bool {
        let pointer = response.ctx.input(|input| {
            if input.pointer.any_released() {
                // A later cursor move or exit can update the pointer in this frame.
                super::primary_pointer_release(input).map(|(position, _)| position)
            } else {
                input.pointer.latest_pos()
            }
        });
        pointer.is_some_and(|pointer| response.interact_rect.contains(pointer))
            && response
                .dnd_hover_payload::<MovePayload>()
                .is_some_and(|payload| self.accepts(&payload, folder, copy_modifier(&response.ctx)))
    }

    /// A dragged folder and a folder inside one cannot take the drop. A
    /// folder that already holds every dragged item takes only copies.
    pub(super) fn accepts(&self, payload: &MovePayload, folder: &str, copy: bool) -> bool {
        let folder = folder_key(folder);
        payload.belongs_to(self)
            && !inside_any(&payload.folders, &folder)
            // The capability, not idleness: a drop while a folder is still
            // listing waits for the list (`finish_pending_drop`).
            && if copy {
                self.supports(ArchiveCapability::CopyEntries)
            } else {
                self.supports(ArchiveCapability::Rename)
                    && payload.parents.iter().any(|parent| *parent != folder)
            }
    }

    /// The drop onto `response` into `folder`, if the pointer was released
    /// there and `folder` can take it.
    pub(super) fn released_drop(
        &mut self,
        response: &egui::Response,
        folder: &str,
    ) -> Option<(Arc<MovePayload>, String)> {
        if !self.drop_hovered(response, folder) {
            return None;
        }
        #[cfg(feature = "native-capture")]
        {
            self.capture_drop_target = Some(folder.trim_end_matches('/').to_owned());
        }
        response
            .dnd_release_payload::<MovePayload>()
            .map(|payload| (payload, folder.trim_end_matches('/').to_owned()))
    }

    /// Paint drop feedback on a path bar item and return a drop onto it.
    pub(super) fn folder_drop(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        folder: &str,
    ) -> Option<(Arc<MovePayload>, String)> {
        if !self.drop_hovered(response, folder) {
            return None;
        }
        ui.painter().rect_stroke(
            response.rect.shrink(1.0),
            4,
            egui::Stroke::new(2.0, super::selection_color()),
            egui::StrokeKind::Inside,
        );
        self.released_drop(response, folder)
    }

    /// Show what is being dragged next to the pointer.
    pub(super) fn drag_badge(&self, context: &egui::Context) {
        let Some(payload) = egui::DragAndDrop::payload::<MovePayload>(context) else {
            return;
        };
        let Some(pointer) = context.pointer_interact_pos() else {
            return;
        };
        let verb = if copy_modifier(context) {
            "Copy"
        } else if self.can_move() {
            "Move"
        } else {
            "Drag"
        };
        let text = match payload.len() {
            1 => format!("{verb} 1 item"),
            count => format!("{verb} {count} items"),
        };
        egui::Area::new(egui::Id::unique("archive_move_badge"))
            .order(egui::Order::Tooltip)
            .fade_in(false)
            .fixed_pos(pointer + egui::vec2(14.0, 10.0))
            .interactable(false)
            .show(context, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(text);
                });
            });
    }

    /// Move a dropped payload into `destination`, or copy it when `copy`
    /// (the copy modifier was held at the drop). A folder that opened under
    /// the drag may still be listing its rows; the edit waits for that.
    pub(super) fn drop_payload(
        &mut self,
        payload: Arc<MovePayload>,
        destination: String,
        copy: bool,
        context: &egui::Context,
    ) {
        if !payload.belongs_to(self) {
            self.status = "The archive changed during the drag. Nothing was moved.".into();
        } else if copy && self.can_copy() {
            self.copy_items(payload.keys.clone(), destination, context);
        } else if !copy && self.can_move() {
            self.move_items(payload.keys.clone(), destination, context);
        } else {
            self.pending_drop = Some((payload, destination, copy));
        }
    }

    /// Apply a drop that waited for the list.
    pub(super) fn finish_pending_drop(&mut self, context: &egui::Context) {
        let ready = match &self.pending_drop {
            Some((_, _, true)) => self.can_copy(),
            Some((_, _, false)) => self.can_move(),
            None => false,
        };
        if ready && let Some((payload, destination, copy)) = self.pending_drop.take() {
            self.drop_payload(payload, destination, copy, context);
        }
    }

    pub(super) fn copy_items(
        &mut self,
        keys: Vec<RowKey>,
        destination: String,
        context: &egui::Context,
    ) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if self.can_copy() && !keys.is_empty() {
            self.edit(EditAction::Copy { keys, destination }, context);
        }
    }

    pub(super) fn move_items(
        &mut self,
        keys: Vec<RowKey>,
        destination: String,
        context: &egui::Context,
    ) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if self.can_move() && !keys.is_empty() {
            self.edit(EditAction::Move { keys, destination }, context);
        }
    }

    /// Edit > Cut outside a text field: remember the selection for Paste.
    /// The paths also go to the clipboard, as file managers do, so the
    /// platform's Paste shortcut reaches the archive.
    pub(super) fn cut_selection(&mut self, context: &egui::Context) {
        if self.can_move() {
            self.remember_selection(false, context);
        }
    }

    /// Edit > Copy outside a text field: remember the selection for Paste,
    /// which stages copies of it, and for other windows and applications.
    /// Whether the kept rows were copied and not cut, and their paths.
    #[cfg(test)]
    pub(super) fn clipboard_for_tests(&self) -> Option<(bool, &str)> {
        let items = self.clipboard.as_ref()?;
        Some((items.copy, &items.text))
    }

    pub(super) fn copy_selection(&mut self, context: &egui::Context) {
        if self.can_copy_selection() {
            self.remember_selection(true, context);
        }
    }

    fn remember_selection(&mut self, copy: bool, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let document = &document;
        if self.selection_count() == 0 {
            return;
        }
        let keys = self.selected_keys();
        // An archive with encrypted names, or one inside an encrypted
        // archive, keeps them off the clipboard, where clipboard histories
        // would record them (#55).
        let text =
            if document.snapshot.names_encrypted() || document.snapshot.inside_encrypted_layer() {
                format!(
                    "{} from “{}”",
                    super::counted(keys.len() as u64, "item", "items"),
                    super::archive_label(document.snapshot.path())
                )
            } else {
                keys.iter()
                    .filter_map(|key| key_path(document, key))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
        // The window integration normalizes pasted line endings.
        let paste_text = text.replace("\r\n", "\n");
        context.copy_text(text);
        let (verb, action) = if copy {
            ("Copied", "copy")
        } else {
            ("Cut", "move")
        };
        // Within the archive Paste needs Copy or Move; elsewhere it is only
        // for other windows and applications.
        let within = if copy {
            self.can_copy()
        } else {
            self.can_move()
        };
        let transfer = self.begin_transfer(&keys, &paste_text, !copy, context);
        let note = self.transfer_note(transfer.as_ref());
        let count = keys.len();
        let them = if count == 1 { "it" } else { "them" };
        let items = super::counted(count as u64, "item", "items");
        self.status = if within {
            format!("{verb} {items}. Select a folder and choose Paste to {action} {them}.{note}")
        } else {
            let elsewhere = if self.file_clipboard_missing().is_some() {
                "another archive"
            } else {
                "another archive or app"
            };
            format!("{verb} {items}. Paste {them} in {elsewhere}.{note}")
        };
        let locked = transfer.as_ref().is_some_and(|transfer| transfer.locked());
        self.clipboard = Some(ClipboardItems {
            source: Arc::downgrade(&document.source),
            keys,
            text: paste_text,
            copy,
            pasting: None,
            pasted: None,
            transfer,
        });
        if locked {
            self.unlock_transfer();
        }
    }

    /// Forget the cut or copied items whose paths, `text`, did not reach the
    /// system clipboard. Returns whether there were any.
    pub(super) fn forget_clipboard_items(&mut self, text: &str) -> bool {
        let text = text.replace("\r\n", "\n");
        self.clipboard.take_if(|items| items.text == text).is_some()
    }

    /// Stage a move or copy if the current system clipboard still holds the
    /// paths cut or copied from this archive.
    pub(super) fn paste_items(&mut self, text: Option<&str>, context: &egui::Context) -> bool {
        if !self.has_clipboard_items() {
            if self.clipboard.take().is_some() && self.document.is_some() {
                self.status = "This archive was opened after the items were cut or copied. \
                    Cut or copy them again to paste them."
                    .into();
            }
            return false;
        }
        if self
            .clipboard
            .as_ref()
            .is_some_and(|items| Some(items.text.as_str()) != text)
        {
            self.clipboard = None;
            self.status = "Clipboard changed. Cut or copy archive items to paste them.".into();
            return false;
        }
        // Keep the items for a later Paste while the archive is busy or
        // changed on disk.
        if !self.can_paste_own() {
            self.status = if self.workspace_idle() && !self.source_changed && !self.blocks_selection
            {
                "Paste is not available: this archive cannot be changed.".into()
            } else {
                "Paste is not available while the archive is busy or changed on disk.".into()
            };
            return true;
        }
        let Some(document) = self.document.clone() else {
            return false;
        };
        let mut selection = self.selected_keys();
        selection.sort();
        let Some(items) = self.clipboard.as_ref() else {
            return false;
        };
        // A cut or copied folder that is still selected is not its own
        // destination.
        let folders = dragged_folders(&document, &items.keys);
        let repeated = items
            .pasted
            .as_ref()
            .filter(|(copies, _)| *copies == selection)
            .map(|(_, destination)| destination.clone());
        let destination = repeated.unwrap_or_else(|| {
            self.selected_folder_path(&document)
                .filter(|path| !inside_any(&folders, path))
                .or_else(|| self.folder.clone())
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_owned()
        });
        if items.copy {
            // Copied items stay on the clipboard for another Paste.
            let keys = items.keys.clone();
            if let Some(items) = &mut self.clipboard {
                items.pasting = Some(destination.clone());
            }
            self.copy_items(keys, destination, context);
        } else if let Some(items) = self.clipboard.take() {
            self.move_items(items.keys, destination, context);
        }
        true
    }

    /// Remember the copies a Paste selected, for the next Paste.
    pub(super) fn remember_pasted(&mut self, copies: &[RowKey]) {
        if let Some(items) = &mut self.clipboard
            && let Some(destination) = items.pasting.take()
        {
            let mut copies = copies.to_vec();
            copies.sort();
            items.pasted = Some((copies, destination));
        }
    }

    /// Keep remembered staged rows pointing at the same items after a
    /// rename or move of a staged item.
    pub(super) fn relocate_staged_clipboard(&mut self, from: &str, to: &str) {
        if let Some(items) = &mut self.clipboard {
            for key in &mut items.keys {
                if let RowKey::Staged(path) = key
                    && path == from
                {
                    *path = to.to_owned();
                }
            }
            items.pasted = None;
        }
    }

    /// Keep remembered folders and staged rows pointing at the same items
    /// after a rename, move, Undo or Redo changed their paths.
    pub(super) fn relocate_cut_items(&mut self, relocation: &super::edits::FolderRelocation) {
        if let Some(items) = &mut self.clipboard {
            for key in &mut items.keys {
                if let RowKey::Folder(path) | RowKey::Staged(path) = key {
                    *path = relocation.remap(path);
                }
            }
        }
    }

    /// The one selected folder, as a folder row or a directory entry.
    pub(super) fn selected_folder_path(&self, document: &PreparedDocument) -> Option<String> {
        if self.selection_count() != 1 {
            return None;
        }
        if let Some(folder) = self.selected_folders.first() {
            return Some(folder.clone());
        }
        let entry = document.entry(*self.selected_entries.first()?)?;
        entry.is_directory.then(|| entry.name.display.clone())
    }
}

/// The folder a row stands for, as a drop target.
pub(super) fn row_folder(document: &PreparedDocument, row: ViewRow) -> Option<&str> {
    if let Some(folder) = row.folder {
        return Some(&document.folders[folder]);
    }
    let entry = document.row_entry(row.entry?);
    entry.is_directory.then_some(entry.name.display.as_str())
}

/// The folder a drop on `row` goes into in the outline: a folder row itself,
/// or the folder that holds a file row, `""` for the root.
pub(super) fn row_drop_folder(document: &PreparedDocument, row: ViewRow) -> String {
    if let Some(folder) = row_folder(document, row) {
        return folder_key(folder);
    }
    row.entry
        .map(|entry| parent_folder(&document.row_entry(entry).name.display).to_owned())
        .unwrap_or_default()
}

/// The folder that holds `path`, ending in a slash, or `""` for the root.
fn parent_folder(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rfind('/').map_or("", |slash| &path[..=slash])
}

/// A folder path in the form the drop checks compare: ending in a slash, or
/// `""` for the root.
pub(super) fn folder_key(folder: &str) -> String {
    let folder = folder.trim_end_matches('/');
    if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    }
}

/// The folder paths among `keys`, each ending in a slash.
fn dragged_folders(document: &PreparedDocument, keys: &[RowKey]) -> BTreeSet<String> {
    keys.iter()
        .filter_map(|key| match key {
            RowKey::Folder(path) => Some(path.clone()),
            RowKey::Entry(id) => document
                .entry(*id)
                .filter(|entry| entry.is_directory)
                .map(|entry| entry.name.display.clone()),
            RowKey::Staged(_) => None,
        })
        .map(|path| format!("{}/", path.trim_end_matches('/')))
        .collect()
}

/// True when `folder` is one of `folders` or lies inside one.
fn inside_any(folders: &BTreeSet<String>, folder: &str) -> bool {
    let folder = format!("{}/", folder.trim_end_matches('/'));
    folder
        .match_indices('/')
        .any(|(offset, _)| folders.contains(&folder[..=offset]))
}

fn key_path(document: &PreparedDocument, key: &RowKey) -> Option<String> {
    match key {
        RowKey::Entry(id) => document.entry(*id).map(|entry| entry.name.display.clone()),
        RowKey::Folder(path) | RowKey::Staged(path) => Some(path.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_opens_after_the_drag_rests_on_it() {
        let first = spring_step(None, Some("Docs/"), 1.0);
        assert_eq!(first.open, None);
        assert_eq!(first.wait, Some(SPRING_DELAY));
        let spring = first.next.expect("timer started");
        assert_eq!(spring.since, 1.0);
        let waiting = spring_step(Some(&spring), Some("Docs/"), 1.5);
        assert_eq!(waiting.open, None);
        assert!((waiting.wait.unwrap() - 0.2).abs() < 1e-9);
        assert_eq!(waiting.next.as_ref(), Some(&spring));
        let opened = spring_step(Some(&spring), Some("Docs/"), 1.0 + SPRING_DELAY);
        assert_eq!(opened.open.as_deref(), Some("Docs/"));
        assert_eq!(opened.next, None);
        // Moving to another folder restarts the timer; leaving cancels it.
        let moved = spring_step(Some(&spring), Some("Images/"), 1.6);
        assert_eq!(moved.open, None);
        assert_eq!(moved.next.unwrap().since, 1.6);
        assert_eq!(spring_step(Some(&spring), None, 1.6).next, None);
    }

    #[test]
    fn a_drag_at_the_edge_scrolls_faster_closer_to_it() {
        let dt = 1.0 / 60.0;
        assert_eq!(edge_scroll(300.0, 100.0, 500.0, dt), 0.0);
        // The middle of the first and last rows is outside the band.
        assert_eq!(edge_scroll(112.5, 100.0, 500.0, dt), 0.0);
        assert_eq!(edge_scroll(487.5, 100.0, 500.0, dt), 0.0);
        let near_top = edge_scroll(108.0, 100.0, 500.0, dt);
        let at_top = edge_scroll(100.0, 100.0, 500.0, dt);
        assert!(near_top > 0.0 && at_top > near_top, "{near_top} {at_top}");
        // Over the header, above the list, it speeds up to full speed.
        let header = edge_scroll(80.0, 100.0, 500.0, dt);
        assert!(header > at_top);
        assert_eq!(edge_scroll(75.0, 100.0, 500.0, dt), header);
        assert_eq!(edge_scroll(70.0, 100.0, 500.0, dt), 0.0);
        let near_bottom = edge_scroll(495.0, 100.0, 500.0, dt);
        assert!(near_bottom < 0.0);
        assert_eq!(edge_scroll(600.0, 100.0, 500.0, dt), 0.0);
        // A long frame does not jump.
        assert_eq!(
            edge_scroll(100.0, 100.0, 500.0, 2.0),
            edge_scroll(100.0, 100.0, 500.0, 0.05)
        );
    }

    #[test]
    fn a_drag_from_inside_a_band_scrolls_only_toward_its_edge() {
        let dt = 1.0 / 60.0;
        // Pressed 4 points above the bottom and moved up within the band.
        assert_eq!(edge_delta(494.0, Some(496.0), 100.0, 500.0, dt), 0.0);
        // Moved on toward the bottom.
        assert!(edge_delta(501.0, Some(496.0), 100.0, 500.0, dt) < 0.0);
        // From the bottom band to the top band, the top edge scrolls.
        assert!(edge_delta(101.0, Some(496.0), 100.0, 500.0, dt) > 0.0);
        // A drag that began outside the bands scrolls at once.
        assert!(edge_delta(495.0, Some(300.0), 100.0, 500.0, dt) < 0.0);
        assert!(edge_delta(495.0, None, 100.0, 500.0, dt) < 0.0);
    }

    #[test]
    fn a_file_row_drops_into_its_folder() {
        assert_eq!(parent_folder("Docs/guide.txt"), "Docs/");
        assert_eq!(parent_folder("Docs/Images/"), "Docs/");
        assert_eq!(parent_folder("notes.txt"), "");
        assert_eq!(folder_key("Docs"), "Docs/");
        assert_eq!(folder_key("Docs/"), "Docs/");
        assert_eq!(folder_key(""), "");
    }

    #[test]
    fn a_folder_inside_a_dragged_folder_is_covered() {
        let folders = BTreeSet::from(["Docs/".to_owned(), "a/b/".to_owned()]);
        for folder in ["Docs", "Docs/", "Docs/Images/", "a/b", "a/b/c/d/"] {
            assert!(inside_any(&folders, folder), "{folder}");
        }
        for folder in ["", "Doc", "Docs2/", "a/", "a/bc/"] {
            assert!(!inside_any(&folders, folder), "{folder}");
        }
    }
}
