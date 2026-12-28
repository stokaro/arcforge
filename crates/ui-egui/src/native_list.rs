//! An immutable view of the visible archive rows. A native list can realize
//! just its viewport while a worker is preparing a replacement.

use std::{ops::Range, sync::Arc};

use super::{
    ArchiveWorkspace, Column, PreparedDocument, RowKey, ViewMode, ViewRow, columns,
    row_display_name, row_key,
};

pub struct NativeArchiveList {
    revision: u64,
    document: Option<Arc<PreparedDocument>>,
    rows: Vec<ViewRow>,
    mode: ViewMode,
}

#[derive(Debug, Eq, PartialEq)]
pub struct NativeArchiveRow {
    pub name: String,
    pub folder: bool,
    pub size: String,
    pub kind: String,
    pub modified: String,
    pub depth: usize,
}

impl NativeArchiveList {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, index: usize) -> Option<NativeArchiveRow> {
        let document = self.document.as_ref()?;
        let row = *self.rows.get(index)?;
        Some(NativeArchiveRow {
            name: row_display_name(document, row, self.mode),
            folder: row.folder.is_some(),
            size: columns::cell(document, row, Column::Size),
            kind: columns::cell(document, row, Column::Kind),
            modified: columns::cell(document, row, Column::Modified),
            depth: row.depth,
        })
    }
}

impl ArchiveWorkspace {
    /// A filter or sort can replace all positions within the same document.
    pub(super) fn publish_rows(&mut self, rows: Vec<ViewRow>) {
        self.rows = rows;
        self.list_revision = self.list_revision.wrapping_add(1);
    }

    pub fn native_list_revision(&self) -> u64 {
        self.list_revision
    }

    pub fn native_list(&self) -> NativeArchiveList {
        NativeArchiveList {
            revision: self.list_revision,
            document: self.document.clone(),
            rows: self.rows.clone(),
            mode: self.applied_view_mode,
        }
    }

    pub fn native_list_status(&self) -> &str {
        self.error.as_deref().unwrap_or(&self.status)
    }

    pub fn native_selected_rows(&self) -> Vec<usize> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        if self.selection_count() == 0 {
            return Vec::new();
        }
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| self.row_selected(&row_key(document, *row)).then_some(index))
            .collect()
    }

    fn accepts_list_input(&self, revision: u64) -> bool {
        revision == self.list_revision && !self.blocks_selection && self.workspace_idle()
    }

    /// Map ranges from the list back to stable row identities. Reject the
    /// whole notification if any position is outside the displayed snapshot.
    pub fn select_native_rows(&mut self, revision: u64, ranges: &[Range<usize>]) {
        if !self.accepts_list_input(revision) {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let mut end = 0;
        for range in ranges {
            if range.is_empty() || range.start < end || range.end > self.rows.len() {
                return;
            }
            end = range.end;
        }
        let Some(first) = ranges.first() else {
            self.clear_selection();
            return;
        };
        self.select_row(first.start, egui::Modifiers::NONE);
        for index in ranges.iter().cloned().flatten().skip(1) {
            self.mark_row(&row_key(&document, self.rows[index]), true);
        }
    }

    /// Keep a group when the menu targets a selected row. A recycled list
    /// container must never apply a command to its successor.
    pub fn request_native_row_menu(&mut self, revision: u64, index: usize) {
        if !self.accepts_list_input(revision) || self.menu_open() {
            return;
        }
        let Some((document, row)) = self.document.clone().zip(self.rows.get(index).copied()) else {
            return;
        };
        let key = row_key(&document, row);
        if !self.row_selected(&key) {
            self.select_row(index, egui::Modifiers::NONE);
        }
        self.open_context_menu(self.row_menu(&document, &key), egui::Pos2::ZERO);
    }

    pub fn activate_native_row(&mut self, revision: u64, index: usize, context: &egui::Context) {
        if !self.accepts_list_input(revision) {
            return;
        }
        let Some((document, row)) = self.document.clone().zip(self.rows.get(index).copied()) else {
            return;
        };
        match row_key(&document, row) {
            RowKey::Folder(path) => self.navigate(Some(path), context),
            RowKey::Entry(id) => {
                self.select_row(index, egui::Modifiers::NONE);
                self.open_file(id, context);
            }
            RowKey::Staged(_) => self.select_row(index, egui::Modifiers::NONE),
        }
    }

    pub fn sort_native_list(&mut self, column: Column, context: &egui::Context) {
        if self.workspace_idle() && self.document.is_some() {
            self.sort_archive_rows(column, context);
        }
    }

    pub fn search_native_list(&mut self, query: String, context: &egui::Context) {
        if query != self.query && self.document.is_some() {
            self.query = query;
            self.filter(context);
        }
    }
}
