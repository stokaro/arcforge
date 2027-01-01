//! Which rows the next save changes, for their markers and the Show Staged
//! Changes filter (#161).

use std::collections::{BTreeMap, BTreeSet};

use arcforge_core::archive::{
    ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId,
};

use super::appearance;
use super::edits::EditHistory;

/// A rename or move the user staged, as shown at the changed row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RowChange {
    /// The item kept its folder; `from` is its previous name.
    Renamed { from: String },
    /// The item left the folder `from` (ending in `/`, empty for the top
    /// level), or the previous path when its name changed too.
    Moved { from: String },
}

impl RowChange {
    pub fn describe(&self) -> String {
        match self {
            Self::Renamed { from } => format!("Renamed from {from}"),
            Self::Moved { from } if from.is_empty() => "Moved from the top level".into(),
            Self::Moved { from } => format!("Moved from {from}"),
        }
    }
}

/// The rows a staged rename or move changes. An item that only followed its
/// folder is not marked: the folder is.
#[derive(Clone, Debug, Default)]
pub(super) struct Changes {
    /// Archive entries the user renamed or moved.
    pub entries: BTreeMap<EntryId, RowChange>,
    /// Folders the user renamed or moved, by their new path ending in `/`.
    pub folders: BTreeMap<String, RowChange>,
    /// Folders with any staged change inside them, ending in `/`: a moved or
    /// renamed item, a copy or a new folder.
    pub containing: BTreeSet<String>,
    /// Prepared once for the virtual list of deletions, in archive ID order.
    deleted: Vec<EntryId>,
    pub converted: usize,
}

impl Changes {
    pub fn compute(
        source: &ArchiveSnapshot,
        snapshot: &ArchiveSnapshot,
        edits: &EditHistory,
        staged: &[ArchiveEntry],
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let mut changes = Self {
            deleted: edits.removed.iter().copied().collect(),
            converted: edits.converted_count(),
            ..Self::default()
        };
        let mut moves = Vec::new();
        for &id in edits.changes().renamed.keys() {
            check(cancel)?;
            if edits.removed.contains(&id) {
                continue;
            }
            let (Some(old), Some(new)) = (source.entry(id), snapshot.entry(id)) else {
                continue;
            };
            let old = old.name.display.trim_end_matches('/');
            let new = new.name.display.trim_end_matches('/');
            if old != new {
                moves.push((
                    id,
                    old,
                    new,
                    snapshot.entry(id).is_some_and(|entry| entry.is_directory),
                ));
            }
        }
        if !moves.is_empty() {
            let relocations = Relocations::new(source, snapshot, edits, &moves, cancel)?;
            for &(id, old, new, directory) in &moves {
                check(cancel)?;
                // Inside a moved folder, compare with where the item would be
                // had it only followed the folder. The moved folder's own
                // record is shown by the folder row.
                let old = match relocations.containing(old) {
                    Some((from, _)) if old == from => continue,
                    Some((from, to)) => {
                        let followed = format!("{to}{}", &old[from.len()..]);
                        if followed == new {
                            continue;
                        }
                        followed
                    }
                    None => old.to_owned(),
                };
                changes.add_containing(new);
                changes.entries.insert(id, change(&old, new, directory));
            }
            for (old, new) in relocations.top() {
                check(cancel)?;
                changes.add_containing(new);
                changes
                    .folders
                    .insert(format!("{new}/"), change(old, new, true));
            }
        }
        // A deleted item leaves no row, but a collapsed folder that held it
        // still shows that something inside changes.
        for &id in &edits.removed {
            check(cancel)?;
            if let Some(entry) = snapshot.entry(id).or_else(|| source.entry(id)) {
                changes.add_containing(&entry.name.display);
            }
        }
        for &id in edits.files().replaced.keys() {
            check(cancel)?;
            if let Some(entry) = snapshot.entry(id) {
                changes.add_containing(&entry.name.display);
            }
        }
        for entry in staged {
            check(cancel)?;
            changes.add_containing(&entry.name.display);
        }
        for path in edits
            .new_folders()
            .iter()
            .chain(edits.files().copied.keys())
            .chain(edits.files().added.keys())
        {
            check(cancel)?;
            changes.add_containing(path.trim_end_matches('/'));
        }
        Ok(changes)
    }

    /// Record the folders above `path` as containing a change.
    fn add_containing(&mut self, path: &str) {
        let path = path.trim_end_matches('/');
        for (offset, _) in path.match_indices('/') {
            self.containing.insert(path[..=offset].to_owned());
        }
    }
}

fn check(cancel: &CancellationToken) -> Result<(), ArchiveError> {
    if cancel.is_cancelled() {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}

/// A path's parent folder without its slash ("" at the top level) and name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn change(old: &str, new: &str, directory: bool) -> RowChange {
    let (old_parent, old_name) = split(old);
    let (new_parent, new_name) = split(new);
    if old_parent == new_parent {
        let slash = if directory { "/" } else { "" };
        RowChange::Renamed {
            from: format!("{old_name}{slash}"),
        }
    } else if old_name == new_name {
        RowChange::Moved {
            from: if old_parent.is_empty() {
                String::new()
            } else {
                format!("{old_parent}/")
            },
        }
    } else {
        let slash = if directory { "/" } else { "" };
        RowChange::Moved {
            from: format!("{old}{slash}"),
        }
    }
}

/// Folders the user moved or renamed. Entries only say where each item went,
/// so a folder counts as moved when every remaining item under its old path
/// is now under one new path that did not exist before: not a folder the
/// archive already had, a staged new folder or a copy. Items inside it may
/// have been renamed or moved again afterwards.
struct Relocations<'a> {
    /// Every moved folder, by old path, with its new path; no slashes.
    whole: BTreeMap<&'a str, &'a str>,
}

impl<'a> Relocations<'a> {
    fn new(
        source: &'a ArchiveSnapshot,
        snapshot: &'a ArchiveSnapshot,
        edits: &EditHistory,
        moves: &[(EntryId, &'a str, &'a str, bool)],
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        // Candidate folder pairs: each move's parent folders, then the
        // parents above them while the names agree, so
        // Docs/Images/logo.png -> Manual/Images/logo.png proposes
        // Docs/Images -> Manual/Images and Docs -> Manual. A folder's own
        // record proposes the folder.
        let mut candidates = BTreeSet::new();
        for &(_, old, new, directory) in moves {
            let (mut old, mut new) = if directory {
                (old, new)
            } else {
                (split(old).0, split(new).0)
            };
            while !old.is_empty() && !new.is_empty() && old != new {
                candidates.insert((old, new));
                let (old_parent, old_name) = split(old);
                let (new_parent, new_name) = split(new);
                if old_name != new_name {
                    break;
                }
                (old, new) = (old_parent, new_parent);
            }
        }
        let mut whole = BTreeMap::new();
        if candidates.is_empty() {
            return Ok(Self { whole });
        }
        // Every source path, deleted or not, to tell which folders existed.
        let mut existing: Vec<&str> = Vec::with_capacity(source.entries.len());
        let mut remaining: Vec<(&str, EntryId)> = Vec::with_capacity(source.entries.len());
        for entry in &source.entries {
            check(cancel)?;
            existing.push(entry.name.display.as_str());
            if !edits.removed.contains(&entry.id) {
                remaining.push((entry.name.display.as_str(), entry.id));
            }
        }
        existing.sort_unstable();
        remaining.sort_unstable();
        let staged_folder = |path: &str| {
            edits.new_folders().contains(path) || edits.files().copied.contains_key(path)
        };
        for (old, new) in candidates {
            check(cancel)?;
            if whole.contains_key(old) {
                continue;
            }
            let (from, to) = (format!("{old}/"), format!("{new}/"));
            let start = existing.partition_point(|path| *path < to.as_str());
            if existing
                .get(start)
                .is_some_and(|path| path.starts_with(&to))
                || staged_folder(&to)
                || staged_folder(new)
            {
                continue;
            }
            let start = remaining.partition_point(|(path, _)| *path < from.as_str());
            let mut any = false;
            let all = remaining[start..]
                .iter()
                .take_while(|(path, _)| path.starts_with(&from))
                .all(|(_, id)| {
                    any = true;
                    snapshot.entry(*id).is_some_and(|entry| {
                        format!("{}/", entry.name.display.trim_end_matches('/')).starts_with(&to)
                    })
                });
            if any && all {
                whole.insert(old, new);
            }
        }
        Ok(Self { whole })
    }

    /// The innermost moved folder that held `path` (or is `path`), as its
    /// old and new paths without slashes.
    fn containing(&self, path: &str) -> Option<(&'a str, &'a str)> {
        let mut folder = path;
        loop {
            if let Some((old, new)) = self.whole.get_key_value(folder) {
                return Some((old, new));
            }
            folder = folder.rsplit_once('/')?.0;
        }
    }

    /// Moved folders that did not just follow a moved folder above them.
    fn top(&self) -> impl Iterator<Item = (&'a str, &'a str)> + '_ {
        self.whole
            .iter()
            .map(|(old, new)| (*old, *new))
            .filter(|(old, new)| {
                let Some((parent, _)) = old.rsplit_once('/') else {
                    return true;
                };
                self.containing(parent)
                    .is_none_or(|(from, to)| format!("{to}{}", &old[from.len()..]) != *new)
            })
    }
}

impl super::ArchiveWorkspace {
    pub(super) fn pending_changes_bar(&mut self, ui: &mut egui::Ui) {
        use super::WorkspaceCommand as Command;
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        if !self.direct_mode && !self.has_unsaved_changes() {
            return;
        }
        let changes = &doc.changes;
        let files = doc.edits.files();
        let count = changes.entries.len()
            + changes.folders.len()
            + changes.deleted.len()
            + doc.edits.new_folders().len()
            + changes.converted
            + files.added.len()
            + files.replaced.len()
            + files.copied.len()
            + usize::from(files.password.is_some())
            + usize::from(
                doc.edits.archive_comment().is_some() || self.pending_comment_draft().is_some(),
            );
        let state = self.toolbar_state();
        let mut action = None;
        // Reserve a full button row on the first frame. The default panel
        // height uses interact_size alone and grows after measuring the text.
        let button = (ui.text_style_height(&egui::TextStyle::Button)
            + 2.0 * ui.spacing().button_padding.y)
            .max(ui.spacing().interact_size.y);
        let margin = egui::Frame::side_top_panel(ui.style())
            .total_margin()
            .sum()
            .y;
        egui::Panel::bottom("windows-pending")
            .min_size(button + margin + 1.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.direct_mode {
                        ui.label(appearance::strong(
                            ui,
                            "Direct Mode · Changes save immediately. Undo is unavailable.",
                        ));
                        return;
                    }
                    ui.label(appearance::strong(
                        ui,
                        super::counted(count as u64, "pending change", "pending changes"),
                    ));
                    if ui
                        .add_enabled(state.can_undo, egui::Button::new("Undo"))
                        .clicked()
                    {
                        action = Some(Command::Undo);
                    }
                    let save = if state.can_save { "Save" } else { "Save As…" };
                    if ui
                        .add_enabled(state.can_save || state.can_save_as, egui::Button::new(save))
                        .clicked()
                    {
                        action = Some(if state.can_save {
                            Command::Save
                        } else {
                            Command::SaveAs
                        });
                    }
                    if state.can_show_changes
                        && ui
                            .selectable_label(self.show_changes, "Only staged changes")
                            .clicked()
                    {
                        action = Some(Command::ToggleStagedChanges);
                    }
                });
                if !changes.deleted.is_empty() {
                    ui.collapsing(
                        format!("Review deletions ({})", changes.deleted.len()),
                        |ui| {
                            let height = ui.text_style_height(&egui::TextStyle::Body);
                            egui::ScrollArea::vertical()
                                .max_height(height * 4.0)
                                .show_rows(ui, height, changes.deleted.len(), |ui, range| {
                                    for &id in &changes.deleted[range] {
                                        if let Some(entry) = doc.source.entry(id) {
                                            let path = &entry.name.display;
                                            ui.add(
                                                egui::Label::new(path.as_str())
                                                    .truncate()
                                                    .selectable(true),
                                            )
                                            .on_hover_text(path);
                                        }
                                    }
                                });
                        },
                    );
                }
            });
        if let Some(command) = action {
            self.dispatch_command(command, ui.ctx());
        }
    }
}
