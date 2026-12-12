//! Bind an outbound drag to the selected rows of its current archive view.
//! The native host invokes one writer per accepted promise off the UI thread.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, CancellationToken, EntryId, EntryKind, ExtractionLimits,
    ExtractionProgress, ExtractionStatus, NameState, PromisedExtraction, extract_promised,
};

use super::{MovePayload, folder_key, inside_any, parent_folder};
use crate::{ArchiveWorkspace, RowKey, jobs::PreparedDocument, native_path};

type PromiseWriter = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

pub struct ArchiveDragRequest {
    pub name: String,
    pub directory: bool,
    pub write: PromiseWriter,
}

pub struct ArchiveDragWork {
    cancel: CancellationToken,
    state: Arc<Mutex<Progress>>,
}

#[derive(Default)]
struct Progress {
    writing: bool,
    current: Option<ExtractionProgress>,
    failed: bool,
    results: Vec<PromiseOutcome>,
}

struct PromiseOutcome {
    delivery: Result<(), String>,
    warning: Option<String>,
}

struct Selection {
    path: String,
    directory: bool,
    entry: Option<EntryId>,
}

impl ArchiveWorkspace {
    pub fn set_native_archive_drag_attached(&mut self, attached: bool) {
        self.native_archive_drag_attached = attached;
    }

    pub(crate) fn can_begin_archive_drag(&self) -> bool {
        self.native_archive_drag_attached
            && self.workspace_idle()
            && !self.source_changed
            && !self.blocks_selection
            && self.document.as_ref().is_some_and(|document| {
                !document.edits.is_dirty()
                    && document
                        .snapshot
                        .capabilities()
                        .supports(ArchiveCapability::Extract)
            })
    }

    pub fn prepare_native_archive_drag(
        &self,
        context: &egui::Context,
    ) -> Option<(Vec<ArchiveDragRequest>, ArchiveDragWork)> {
        let payload = egui::DragAndDrop::payload::<MovePayload>(context);
        let allowed = self.can_begin_archive_drag();
        if cfg!(debug_assertions) && std::env::var_os("ARCFORGE_TRACE_FINDER_DROP").is_some() {
            eprintln!(
                "finder-drop: outside handoff allowed={allowed} payload={}",
                payload.is_some()
            );
        }
        if !allowed {
            return None;
        }
        let payload = payload?;
        if payload.generation != self.generation {
            return None;
        }
        let document = self.document.as_ref()?;
        let work = ArchiveDragWork {
            cancel: CancellationToken::new(),
            state: Arc::new(Mutex::new(Progress::default())),
        };
        let mut promises = Vec::new();
        let mut folders = BTreeSet::new();
        for key in &payload.keys {
            let (path, directory, entry) = match key {
                RowKey::Folder(path) => (path.as_str(), true, None),
                RowKey::Entry(id) => {
                    let entry = document.entry(*id)?;
                    if entry.name.state != NameState::Resolved
                        || !matches!(entry.kind, EntryKind::File | EntryKind::Directory)
                    {
                        return None;
                    }
                    (entry.name.display.as_str(), entry.is_directory, Some(*id))
                }
                RowKey::Staged(_) => return None,
            };
            let path = path.trim_end_matches('/');
            if inside_any(&payload.folders, parent_folder(path)) {
                continue;
            }
            if directory && !folders.insert(path) {
                continue;
            }
            let name = path.rsplit('/').next().filter(|name| !name.is_empty())?;
            if matches!(name, "." | "..") || name.contains(['\\', '\0']) {
                return None;
            }
            let selection = Selection {
                path: path.to_owned(),
                directory,
                entry,
            };
            let document = Arc::clone(document);
            let repaint = context.clone();
            let cancel = work.cancel.clone();
            let state = work.state.clone();
            promises.push(ArchiveDragRequest {
                name: name.to_owned(),
                directory,
                write: Arc::new(move |destination| {
                    let update = |change: &mut dyn FnMut(&mut Progress)| {
                        if let Ok(mut state) = state.lock() {
                            change(&mut state);
                        }
                        repaint.request_repaint();
                    };
                    if cancel.is_cancelled() {
                        return Err(native_path::archive_error(&ArchiveError::Cancelled));
                    }
                    update(&mut |progress| {
                        progress.writing = true;
                        progress.current = None;
                    });
                    let result = write_promise(
                        &document,
                        &selection,
                        destination,
                        &cancel,
                        &mut |current| {
                            update(&mut |progress| progress.current = Some(current.clone()));
                        },
                    );
                    let outcome = match result {
                        Ok(outcome) => outcome,
                        Err(error) => PromiseOutcome {
                            delivery: Err(error),
                            warning: None,
                        },
                    };
                    let delivery = outcome.delivery.clone();
                    if let Ok(mut progress) = state.lock() {
                        progress.writing = false;
                        progress.current = None;
                        progress.results.push(outcome);
                    }
                    repaint.request_repaint();
                    delivery
                }),
            });
        }
        (!promises.is_empty()).then_some((promises, work))
    }

    pub fn native_archive_drag_started(&mut self, work: ArchiveDragWork, context: &egui::Context) {
        egui::DragAndDrop::clear_payload(context);
        context.stop_dragging();
        self.archive_drags.push(work);
    }

    pub(crate) fn archive_drag_writing(&self) -> bool {
        self.archive_drags.iter().any(ArchiveDragWork::writing)
    }

    pub(crate) fn stop_archive_drag(&self) -> bool {
        if self.archive_drag_writing() {
            self.cancel_pending_archive_drags();
            true
        } else {
            false
        }
    }

    pub(crate) fn cancel_pending_archive_drags(&self) {
        for work in &self.archive_drags {
            work.cancel.cancel();
        }
    }

    pub(crate) fn update_archive_drag(&mut self) {
        for work in &self.archive_drags {
            let Ok(mut progress) = work.state.lock() else {
                continue;
            };
            for outcome in std::mem::take(&mut progress.results) {
                let error = outcome.delivery.err();
                progress.failed |= error.is_some();
                self.status = if progress.failed {
                    "One or more dropped items could not be extracted".into()
                } else {
                    "Extracted to the drop destination".into()
                };
                for notice in [error, outcome.warning].into_iter().flatten() {
                    if let Some(message) = &mut self.error {
                        message.push('\n');
                        message.push_str(&notice);
                    } else {
                        self.error = Some(notice);
                    }
                }
            }
        }
        self.archive_drags
            .retain(|work| Arc::strong_count(&work.state) > 1 || work.writing());
    }

    pub(crate) fn archive_drag_progress(&self, ui: &mut egui::Ui) {
        let Some(work) = self.archive_drags.iter().find(|work| work.writing()) else {
            return;
        };
        let progress = work
            .state
            .lock()
            .ok()
            .and_then(|state| state.current.clone());
        ui.spinner();
        if ui
            .add_enabled(
                !work.cancel.is_cancelled(),
                egui::Button::new("Stop").small(),
            )
            .clicked()
        {
            work.cancel.cancel();
        }
        if let Some(progress) = progress {
            ui.small(format!(
                "Extracting dropped items · {} of {}",
                progress.completed_entries, progress.total_entries
            ));
        }
    }
}

impl ArchiveDragWork {
    fn writing(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.writing)
    }
}

fn write_promise(
    document: &PreparedDocument,
    selection: &Selection,
    destination: &Path,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<PromiseOutcome, String> {
    let folders = selection
        .directory
        .then(|| folder_key(&selection.path))
        .into_iter()
        .collect();
    let entries = document
        .expand_selection(selection.entry.into_iter().collect(), folders, cancel)
        .map_err(|error| native_path::archive_error(&error))?
        .into_iter()
        .collect::<Vec<_>>();
    let mut limits = ExtractionLimits::default();
    limits.stream.decoder_memory = document.decoder_memory();
    let report = extract_promised(
        &document.snapshot,
        PromisedExtraction {
            archive_path: &selection.path,
            directory: selection.directory,
            entries: &entries,
            destination,
        },
        &limits,
        cancel,
        progress,
    )
    .map_err(|error| drop_error(&error))?;
    let delivery = if report.status == ExtractionStatus::Completed {
        if report
            .skipped
            .iter()
            .all(|item| item.reason == arcforge_core::archive::SkipReason::MacMetadataFolder)
        {
            Ok(())
        } else {
            Err("The drop left out an item. Use Extract to review the omissions.".into())
        }
    } else {
        let error = report.error.unwrap_or(ArchiveError::Cancelled);
        Err(drop_error(&error))
    };
    let mut warnings = report.warnings;
    if delivery.is_err()
        && (report.directories_created > 0
            || !report.outputs.is_empty()
            || report.incomplete.is_some())
    {
        warnings.push("Some output remains in the drop destination.".into());
    }
    Ok(PromiseOutcome {
        delivery,
        warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
    })
}

fn drop_error(error: &ArchiveError) -> String {
    match error {
        ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. } => {
            "Use Extract to enter the archive password.".into()
        }
        _ => native_path::archive_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_item_archive_drag_retains_failures_and_waits_for_a_writer_on_close() {
        let mut workspace = ArchiveWorkspace::default();
        let cancel = CancellationToken::new();
        let state = Arc::new(Mutex::new(Progress {
            writing: true,
            ..Progress::default()
        }));
        workspace.archive_drags.push(ArchiveDragWork {
            cancel: cancel.clone(),
            state: Arc::clone(&state),
        });
        assert!(workspace.hold_window_close());
        assert!(cancel.is_cancelled());

        {
            let mut progress = state.lock().unwrap();
            progress.writing = false;
            progress.results.push(PromiseOutcome {
                delivery: Err("Folder could not be copied".into()),
                warning: Some("Some output remains in the drop destination.".into()),
            });
        }
        workspace.update_archive_drag();
        assert_eq!(workspace.archive_drags.len(), 1);
        state.lock().unwrap().results.push(PromiseOutcome {
            delivery: Ok(()),
            warning: None,
        });
        drop(state);
        workspace.update_archive_drag();
        assert!(workspace.archive_drags.is_empty());
        assert_eq!(
            workspace.status,
            "One or more dropped items could not be extracted"
        );
        assert_eq!(
            workspace.error.as_deref(),
            Some("Folder could not be copied\nSome output remains in the drop destination.")
        );
    }
}
