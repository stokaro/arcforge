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
        if self.preview_window.is_some() {
            if let [range] = ranges
                && range.len() == 1
                && self.row_selected(&row_key(&document, self.rows[range.start]))
            {
                return;
            }
            self.close_preview_window();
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

/// Only the document worker reads the entry, checks it and decodes images.
/// Bound the text run handed to the native control independently of the
/// worker's byte limit. A binary file may also be valid UTF-8.
pub struct NativePreview {
    pub title: String,
    pub status: String,
    pub text: Option<String>,
    pub image: Option<Arc<egui::ColorImage>>,
}

impl NativePreview {
    fn show_bytes(&mut self, bytes: &[u8], offset: u64, utf8: bool) {
        const TEXT_BYTES: usize = 64 * 1024;
        const HEX_BYTES: usize = 4096;
        if utf8 {
            let prefix = &bytes[..bytes.len().min(TEXT_BYTES)];
            // The input was already validated by the worker. A bounded
            // prefix may end in the middle of a character.
            let text = std::str::from_utf8(prefix).unwrap_or_else(|e| {
                std::str::from_utf8(&prefix[..e.valid_up_to()]).unwrap_or_default()
            });
            if !text.contains('\0') {
                self.text = Some(text.to_owned());
                if bytes.len() > prefix.len() {
                    self.status.push_str(" · Showing the first 64 KiB");
                }
                return;
            }
        }
        let mut output = String::new();
        for (index, line) in bytes[..bytes.len().min(HEX_BYTES)].chunks(16).enumerate() {
            if index != 0 {
                output.push('\n');
            }
            super::jobs::write_hex_row_at(
                &mut output,
                offset.saturating_add(index as u64 * 16),
                line,
            );
        }
        self.text = Some(output);
        self.status.push_str(if bytes.len() > HEX_BYTES {
            " · Hex · Showing the first 4 KiB"
        } else {
            " · Hex"
        });
    }

    fn note(&mut self, note: Option<&str>) {
        if let Some(note) = note {
            self.status.push_str(" · ");
            self.status.push_str(note);
        }
    }
}

impl ArchiveWorkspace {
    pub fn native_preview(&self) -> Option<NativePreview> {
        let (generation, id) = self.preview_window?;
        if self.generation != generation || self.selected != Some(id) || self.selection_count() != 1
        {
            return None;
        }
        let mut result = NativePreview {
            title: self.preview_window_title()?,
            status: String::new(),
            image: None,
            text: None,
        };
        if let Some(page) = self
            .range_preview
            .as_ref()
            .filter(|p| p.source.entry_id() == id)
        {
            let window = &page.content.window;
            result.status = format!(
                "{} · {} of {} bytes",
                page.integrity_label(),
                window.bytes.len(),
                page.source.size()
            );
            result.note(page.error.as_deref());
            if let Some(Ok(image)) = &page.image {
                result.image = Some(Arc::clone(&image.image));
                result.note(image.note.as_deref());
            } else {
                if let Some(Err(message)) = &page.image {
                    result.note(Some(message));
                }
                result.show_bytes(&window.bytes, window.offset, !page.content.text_lossy);
            }
        } else if let Some(prepared) = self.preview.as_ref().filter(|p| p.preview.entry_id == id) {
            result.status = super::preview_status(&prepared.preview);
            result.image.clone_from(&prepared.image);
            result.note(
                prepared
                    .image_note
                    .as_deref()
                    .or(prepared.image_error.as_deref()),
            );
            if result.image.is_none() {
                result.show_bytes(&prepared.preview.bytes, 0, prepared.text_rows.is_some());
            }
        } else {
            result.status = self
                .preview_status_line()
                .unwrap_or_else(|| self.native_list_status().into());
        }
        Some(result)
    }

    pub fn dismiss_native_preview(&mut self) {
        self.close_preview_window();
    }
}
