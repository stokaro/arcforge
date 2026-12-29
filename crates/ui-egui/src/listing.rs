//! Listing export prepared in the worker and saved through the native OS picker.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, ArchiveProperties, CancellationToken, EntryId, ListingFormat, ListingReport,
    ListingRequest, ListingScope, archive_properties,
};

use super::jobs::{PreparedDocument, Task, ViewRow};
use super::{ArchiveWorkspace, NativePickerPurpose};

#[derive(Default)]
pub(super) struct ListingExportState {
    pub preparing: bool,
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
            // A staged copy has no entry in the archive until it is saved,
            // so the listing, which reads archive entries, leaves it out.
            if let Some(index) = row.entry
                && document.staged_path(index).is_none()
            {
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

    pub fn record_count(&self, scope: ListingScope) -> u64 {
        match scope {
            ListingScope::Archive => self.properties.archive.records,
            ListingScope::CurrentView => self.current.len() as u64,
            ListingScope::Selection => self.properties.selection.records,
        }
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
    pub(super) fn listing_picker_title(&self) -> String {
        let title = format!(
            "Export {} — {} ({})",
            self.document.as_ref().map_or_else(
                || "archive".into(),
                |document| super::level_label(&document.snapshot),
            ),
            match self.listing.scope {
                ListingScope::Archive => "full archive",
                ListingScope::CurrentView => "current view",
                ListingScope::Selection => "selection",
            },
            match self.listing.format {
                ListingFormat::Csv => "CSV",
                ListingFormat::Text => "Text",
            },
        );
        // The native Mac Save panel shows this text above the filename.
        // Use the frozen export, including the expanded selection, rather
        // than counting visible rows or querying the document again.
        #[cfg(target_os = "macos")]
        if let Some(prepared) = &self.listing.prepared {
            let count = prepared.record_count(self.listing.scope);
            let records = super::counted(count, "record", "records");
            let scope = match self.listing.scope {
                ListingScope::Archive => format!("{records} in archive order."),
                ListingScope::CurrentView => format!("{records} in display order."),
                ListingScope::Selection => {
                    format!("{records}. Includes selected folder contents once.")
                }
            };
            let edits = if prepared.document.edits.is_dirty() {
                " Includes staged names and omits staged deletions."
            } else {
                ""
            };
            return format!("{title}\n{scope}{edits}");
        }
        title
    }

    pub(super) fn open_listing(
        &mut self,
        scope: ListingScope,
        format: ListingFormat,
        context: &egui::Context,
    ) {
        let state = self.toolbar_state();
        if !state.can_export_listing
            || (scope == ListingScope::Selection && !state.can_export_listing_selection)
        {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        self.listing = ListingExportState {
            scope,
            format,
            ..Default::default()
        };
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
            "Preparing archive listing…",
            context,
        );
        self.listing.preparing = self.current.is_some();
    }

    pub(super) fn start_listing_export(&mut self, destination: PathBuf, context: &egui::Context) {
        if self.file_job_active()
            || self.source_changed
            || self.current.is_some()
            || self.native_picker.is_some()
            || self.listing.preparing
        {
            return;
        }
        if self.native_picker_request == Some(NativePickerPurpose::ExportListing) {
            self.native_picker_request = None;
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
