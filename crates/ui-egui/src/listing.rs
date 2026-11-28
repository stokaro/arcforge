//! Explicit property inspection and listing export over the shared core.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, ArchiveProperties, CancellationToken, EntryId, ListingFormat, ListingReport,
    ListingRequest, ListingScope, archive_properties,
};

use super::jobs::{PreparedDocument, Task, ViewRow};
use super::{ArchiveWorkspace, NativePickerPurpose, detailed_size, inspector_property};

#[derive(Default)]
pub(super) struct ListingDialog {
    pub open: bool,
    pub scope: ListingScope,
    pub format: ListingFormat,
    pub prepared: Option<Box<PreparedListing>>,
    pub report: Option<ListingReport>,
}

pub(super) struct PreparedListing {
    pub document: Arc<PreparedDocument>,
    pub properties: ArchiveProperties,
    all: Vec<EntryId>,
    current: Vec<EntryId>,
    selected: Vec<EntryId>,
    filter: String,
    folder: Option<String>,
}

impl PreparedListing {
    pub fn new(
        document: Arc<PreparedDocument>,
        rows: &[ViewRow],
        selected: BTreeSet<EntryId>,
        folders: BTreeSet<String>,
        filter: String,
        folder: Option<String>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let selected = document.expand_selection(selected, folders, cancel)?;
        let properties = archive_properties(
            &document.snapshot,
            &document.edits.removed,
            &selected,
            cancel,
        )?;
        let mut all = Vec::new();
        for entry in &document.snapshot.entries {
            if cancel.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            if !document.edits.removed.contains(&entry.id) {
                all.push(entry.id);
            }
        }
        let mut current = Vec::new();
        for row in rows {
            if cancel.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            if let Some(index) = row.entry {
                current.push(document.snapshot.entries[index].id);
            }
        }
        Ok(Self {
            document,
            properties,
            all,
            current,
            selected: selected.into_iter().collect(),
            filter,
            folder,
        })
    }

    pub fn request(&self, scope: ListingScope) -> ListingRequest {
        let ids = match scope {
            ListingScope::Archive => &self.all,
            ListingScope::CurrentView => &self.current,
            ListingScope::Selection => &self.selected,
        };
        ListingRequest {
            scope,
            entry_ids: ids.clone(),
            excluded_entries: self.document.edits.removed.clone(),
            filter: if scope == ListingScope::Archive {
                String::new()
            } else {
                self.filter.clone()
            },
            folder: if scope == ListingScope::Archive {
                None
            } else {
                self.folder.clone()
            },
            staged_changes: self.document.edits.is_dirty(),
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn open_listing(&mut self, context: &egui::Context) {
        if !self.workspace_idle() || self.blocks_selection || self.source_changed {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        self.listing = ListingDialog::default();
        self.submit(
            Task::ListingDetails {
                document,
                rows: self.rows.clone(),
                selected: self.selected_entries.clone(),
                folders: self.selected_folders.clone(),
                filter: self.applied_query.clone(),
                folder: self.applied_folder.clone(),
            },
            true,
            "Preparing archive properties…",
            context,
        );
        self.listing.open = self.current.is_some();
    }

    pub(super) fn listing_window(&mut self, context: &egui::Context) {
        if !self.listing.open {
            return;
        }
        let mut choose = false;
        let mut close = false;
        egui::Modal::new(egui::Id::unique("export-archive-listing")).show(context, |ui| {
            ui.set_width(430.0);
            ui.heading("Export archive listing");
            ui.add_space(12.0);
            if let Some(prepared) = &self.listing.prepared {
                let props = &prepared.properties;
                inspector_property(ui, "Archive records", &props.archive.records.to_string());
                inspector_property(ui, "Archive size", &detailed_size(props.archive.original_bytes));
                inspector_property(ui, "Selected records", &props.selection.records.to_string());
                inspector_property(ui, "Selected size", &detailed_size(props.selection.original_bytes));
                inspector_property(ui, "Provider", &format!("{} {}", props.provider, props.provider_version));
                inspector_property(ui, "Volumes", &props.volume_count.map_or_else(|| "Unknown".into(), |count| count.to_string()));
                inspector_property(ui, "Encrypted entries", &props.archive.encrypted_entries.to_string());
                ui.collapsing("Additional archive properties", |ui| {
                    inspector_property(ui, "Header encryption", props.header_encrypted.map_or("Unknown", |value| if value { "Declared" } else { "No" }));
                    inspector_property(ui, "Save copy", if props.save_copy_supported { "Supported" } else { "Unavailable" });
                    inspector_property(ui, "Provider writing", if props.provider_write_supported { "Supported" } else { "Unavailable" });
                    if let Some(comment) = &props.comment.text { ui.label(format!("Comment: {}", super::bounded_display(comment))); }
                    else if props.comment.byte_length != 0 { ui.weak("Archive comment encoding is unknown."); }
                });
                ui.small("Listing metadata does not verify payload checksums or passwords.");
                if prepared.document.edits.is_dirty() { ui.weak("Includes staged names and excludes staged deletions."); }
                ui.separator();
                ui.label("Records to include");
                ui.radio_value(&mut self.listing.scope, ListingScope::Archive, format!("Full archive — {} records", prepared.all.len()));
                ui.radio_value(&mut self.listing.scope, ListingScope::CurrentView, format!("Current visible records — {}", prepared.current.len()));
                ui.add_enabled_ui(!prepared.selected.is_empty(), |ui| {
                    ui.radio_value(&mut self.listing.scope, ListingScope::Selection, format!("Selection and folder descendants — {} records", prepared.selected.len()));
                });
                ui.small("Full archive ignores search and collapsed folders. Inferred folders have no stored record.");
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label("Format");
                    ui.radio_value(&mut self.listing.format, ListingFormat::Csv, "CSV");
                    ui.radio_value(&mut self.listing.format, ListingFormat::Text, "Escaped text");
                });
                ui.small("UTF-8. Duplicate names keep their entry IDs. Choose a new file; existing files are preserved.");
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    choose = ui.button("Choose destination…").clicked();
                    close = ui.button("Cancel").clicked();
                });
            } else {
                ui.spinner(); ui.label("Reading document properties…");
                close = ui.button("Cancel").clicked();
            }
        });
        if close {
            self.listing.open = false;
            if self.current.is_some() {
                self.cancel();
            }
        }
        if choose {
            self.listing.open = false;
            self.native_picker_request = Some(NativePickerPurpose::ExportListing);
        }
    }

    pub(super) fn start_listing_export(&mut self, destination: PathBuf, context: &egui::Context) {
        if self.file_job_active() || self.source_changed {
            return;
        }
        let Some(prepared) = self.listing.prepared.take() else {
            return;
        };
        if self
            .document
            .as_ref()
            .is_none_or(|current| !Arc::ptr_eq(current, &prepared.document))
        {
            self.error = Some("The document changed; prepare the listing again.".into());
            return;
        }
        let request = prepared.request(self.listing.scope);
        self.listing.open = false;
        self.submit(
            Task::ExportListing {
                document: prepared.document,
                request,
                format: self.listing.format,
                destination,
            },
            true,
            "Exporting archive listing…",
            context,
        );
        if self.current.is_some() {
            self.exporting_listing = Some(false);
        }
    }
}
