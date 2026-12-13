//! Bind an outbound drag to the selected rows of its current archive view.
//! The native host invokes one writer per accepted promise off the UI thread.

use std::collections::BTreeSet;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
use arcforge_core::archive::temporary::{CopyOrigin, Sensitivity, TemporaryCopy};
use arcforge_core::archive::{
    ArchiveCapability, CancellationToken, EntryId, EntryKind, ExtractionProgress, NameState,
};
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use arcforge_core::archive::{
    ArchiveError, ExtractionLimits, ExtractionStatus, PromisedExtraction, extract_promised,
};

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use super::folder_key;
use super::{MovePayload, inside_any, parent_folder};
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use crate::jobs::PreparedDocument;
use crate::{ArchiveWorkspace, RowKey, native_path};

#[cfg(target_os = "macos")]
type PromiseWriter = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

#[cfg(target_os = "macos")]
pub struct ArchiveDragRequest {
    pub name: String,
    pub directory: bool,
    pub write: PromiseWriter,
}

#[cfg(windows)]
pub struct WindowsArchiveDrop {
    pub paths: Vec<std::path::PathBuf>,
    pub staging: arcforge_core::archive::temporary::PrivateFolder,
}

#[cfg(windows)]
pub struct WindowsArchiveDragRequest {
    pub stage: Box<dyn FnOnce() -> Result<WindowsArchiveDrop, String> + Send>,
    pub cancel: Box<dyn Fn()>,
    pub complete: Box<dyn FnOnce(Result<bool, String>)>,
}

#[cfg(target_os = "linux")]
pub struct LinuxArchiveFiles {
    pub paths: Vec<std::path::PathBuf>,
    pub hand_off: Box<dyn FnOnce() -> Result<(), String> + Send>,
}

/// The paths a Linux drag hands over, named before anything is written,
/// and the work that writes them there.
#[cfg(target_os = "linux")]
pub struct LinuxPlannedFiles {
    pub paths: Vec<std::path::PathBuf>,
    /// Write the files at `paths`. Only a drop calls it.
    pub write: Box<dyn FnOnce() -> Result<LinuxArchiveFiles, String> + Send>,
}

/// A drag to another Linux client, over Wayland or X11.
#[cfg(target_os = "linux")]
pub struct LinuxArchiveDragRequest {
    /// Name the paths without writing: an X11 file manager such as Thunar
    /// asks for the list while the button is held, and refuses the drop
    /// until it has one.
    pub plan: Box<dyn FnOnce() -> Result<LinuxPlannedFiles, String> + Send>,
    pub canceled: Box<dyn Fn() -> bool + Send>,
    /// What the cursor shows. X11 has no drag image or cursor of its own,
    /// so the source sets the window's cursor; a Wayland compositor draws
    /// its own and never calls this.
    pub feedback: Box<dyn Fn(DropFeedback) + Send>,
    pub complete: Box<dyn FnOnce(Result<bool, String>) + Send>,
}

/// Whether the window under the pointer takes the dragged files.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DropFeedback {
    Copy,
    Refused,
    Ended,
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
    #[cfg(target_os = "linux")]
    handed_off: Vec<TemporaryCopy>,
    #[cfg(target_os = "linux")]
    handoff_warnings: Vec<String>,
    /// The cursor an X11 drag asks for while the button is held.
    #[cfg(target_os = "linux")]
    cursor: Option<egui::CursorIcon>,
}

struct PromiseOutcome {
    delivery: Result<(), String>,
    warning: Option<String>,
    #[cfg(windows)]
    mark: arcforge_core::archive::DownloadMarkOutcome,
}

struct Selection {
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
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
            && self.has(arcforge_core::EditionFeature::Editing)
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

    #[cfg(windows)]
    pub fn has_native_archive_drag_payload(&self, context: &egui::Context) -> bool {
        self.can_begin_archive_drag()
            && egui::DragAndDrop::has_payload_of_type::<MovePayload>(context)
    }

    fn drag_selection(&self, context: &egui::Context) -> Option<Vec<(String, Selection)>> {
        if !self.can_begin_archive_drag() {
            return None;
        }
        let payload = egui::DragAndDrop::payload::<MovePayload>(context)?;
        if payload.generation != self.generation {
            return None;
        }
        let document = self.document.as_ref()?;
        let mut selections = Vec::new();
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
                #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
                path: path.to_owned(),
                directory,
                entry,
            };
            selections.push((name.to_owned(), selection));
        }
        (!selections.is_empty()).then_some(selections)
    }

    #[cfg(target_os = "macos")]
    pub fn prepare_native_archive_drag(
        &self,
        context: &egui::Context,
    ) -> Option<(Vec<ArchiveDragRequest>, ArchiveDragWork)> {
        let selections = self.drag_selection(context)?;
        let document = self.document.as_ref()?;
        let work = ArchiveDragWork::new();
        let mut promises = Vec::with_capacity(selections.len());
        for (name, selection) in selections {
            let directory = selection.directory;
            let document = Arc::clone(document);
            let repaint = context.clone();
            let cancel = work.cancel.clone();
            let state = work.state.clone();
            promises.push(ArchiveDragRequest {
                name,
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
        Some((promises, work))
    }

    #[cfg(windows)]
    pub fn prepare_windows_archive_drag(
        &self,
        context: &egui::Context,
    ) -> Option<(WindowsArchiveDragRequest, ArchiveDragWork)> {
        let selections = self.drag_selection(context)?;
        let document = Arc::clone(self.document.as_ref()?);
        let work = ArchiveDragWork::new();
        let stop = work.cancel.clone();
        let cancel = work.cancel.clone();
        let stopped = work.cancel.clone();
        let progress = work.state.clone();
        let finish = work.state.clone();
        let repaint = context.clone();
        let finished = context.clone();
        let notices = Arc::new(Mutex::new(Vec::new()));
        let warnings = notices.clone();
        let stage = move || {
            if let Ok(mut state) = progress.lock() {
                state.writing = true;
            }
            repaint.request_repaint();
            stage_for_explorer(
                &document,
                &selections,
                &cancel,
                &mut |current| {
                    if let Ok(mut state) = progress.lock() {
                        state.current = Some(current);
                    }
                    repaint.request_repaint();
                },
                &warnings,
            )
        };
        let complete = move |result: Result<bool, String>| {
            if let Ok(mut state) = finish.lock() {
                state.writing = false;
                state.current = None;
                if !matches!(result, Ok(false)) && !stopped.is_cancelled() {
                    let warning = notices
                        .lock()
                        .ok()
                        .filter(|items| !items.is_empty())
                        .map(|items| items.join("\n"));
                    state.results.push(PromiseOutcome {
                        delivery: result.map(|_| ()),
                        warning,
                        mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
                    });
                }
            }
            finished.request_repaint();
        };
        Some((
            WindowsArchiveDragRequest {
                stage: Box::new(stage),
                cancel: Box::new(move || stop.cancel()),
                complete: Box::new(complete),
            },
            work,
        ))
    }

    #[cfg(target_os = "linux")]
    pub fn prepare_linux_archive_drag(
        &mut self,
        context: &egui::Context,
    ) -> Option<(LinuxArchiveDragRequest, ArchiveDragWork)> {
        let selections = self.drag_selection(context)?;
        let document = Arc::clone(self.document.as_ref()?);
        let session = self.temporary.session().ok()?;
        let origin = CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        let work = ArchiveDragWork::new();
        let cancel_write = work.cancel.clone();
        let checks = work.cancel.clone();
        let progress = work.state.clone();
        let results = work.state.clone();
        let pointing = work.state.clone();
        let repaint = context.clone();
        let finished = context.clone();
        let cursor_repaint = context.clone();
        let feedback = move |feedback: DropFeedback| {
            if let Ok(mut state) = pointing.lock() {
                state.cursor = match feedback {
                    DropFeedback::Copy => Some(egui::CursorIcon::Copy),
                    DropFeedback::Refused => Some(egui::CursorIcon::NoDrop),
                    DropFeedback::Ended => None,
                };
            }
            cursor_repaint.request_repaint();
        };
        let plan = move || {
            // Folders go to one private folder, each in a numbered slot;
            // files to copies of their own.
            let staging = selections
                .iter()
                .any(|(_, selection)| selection.directory)
                .then(|| session.reserve());
            let mut paths = Vec::with_capacity(selections.len());
            let mut files = Vec::new();
            for (index, (name, selection)) in selections.iter().enumerate() {
                if selection.directory {
                    let staging = staging
                        .as_ref()
                        .expect("directory selections have a staging folder");
                    paths.push(
                        session
                            .planned_folder(staging)
                            .join(index.to_string())
                            .join(name),
                    );
                } else {
                    let entry = selection
                        .entry
                        .ok_or("A selected file has no archive entry.")?;
                    let reserved = session.reserve();
                    paths.push(
                        crate::open_file::planned(
                            &session,
                            &reserved,
                            &document.snapshot,
                            entry,
                            &cancel_write,
                        )
                        .map_err(|error| drop_error(&error))?,
                    );
                    files.push((reserved, entry));
                }
            }
            let planned = paths.clone();
            let write = move || {
                if let Ok(mut state) = progress.lock() {
                    state.writing = true;
                }
                repaint.request_repaint();
                let staging = staging
                    .map(|reserved| {
                        session.private_folder_in(reserved, "archive-drop", Sensitivity::Sensitive)
                    })
                    .transpose()
                    .map_err(|error| error.to_string())?;
                let mut files = files.into_iter();
                let mut paths = Vec::with_capacity(selections.len());
                let mut copies = Vec::new();
                let mut warnings = Vec::new();
                for (index, (name, selection)) in selections.iter().enumerate() {
                    if cancel_write.is_cancelled() {
                        return Err(native_path::archive_error(&ArchiveError::Cancelled));
                    }
                    if selection.directory {
                        let staging = staging
                            .as_ref()
                            .expect("directory selections have a staging folder");
                        let slot = index.to_string();
                        staging
                            .dir()
                            .create_dir(&slot)
                            .map_err(|error| error.to_string())?;
                        let path = staging.path().join(slot).join(name);
                        let outcome = write_promise(
                            &document,
                            selection,
                            &path,
                            &cancel_write,
                            &mut |current| {
                                if let Ok(mut state) = progress.lock() {
                                    state.current = Some(current);
                                }
                                repaint.request_repaint();
                            },
                        )?;
                        outcome.delivery?;
                        warnings.extend(outcome.warning);
                        paths.push(path);
                    } else {
                        let (reserved, entry) = files
                            .next()
                            .expect("every selected file has a reserved copy");
                        let copy = crate::open_file::prepare_in(
                            &session,
                            reserved,
                            &document.snapshot,
                            entry,
                            origin,
                            &cancel_write,
                        )
                        .map_err(|error| drop_error(&error))?;
                        paths.push(copy.path().to_owned());
                        copies.push(copy);
                    }
                }
                // A receiver may already hold the planned list.
                if paths != planned {
                    for copy in copies {
                        let _ = copy.remove();
                    }
                    return Err(
                        "The dropped files were not written where they were promised.".into(),
                    );
                }
                Ok(LinuxArchiveFiles {
                    paths,
                    hand_off: Box::new(move || {
                        let mut copies = copies;
                        let recorded = copies
                            .iter_mut()
                            .try_for_each(|copy| copy.mark_dragged_out(&document.snapshot));
                        let retained = match (recorded, staging) {
                            (Ok(()), Some(staging)) => staging.keep_after_handoff(),
                            (result, _) => result,
                        };
                        if let Err(error) = retained {
                            for copy in copies {
                                let _ = copy.remove();
                            }
                            return Err(format!(
                                "The temporary copy could not be recorded: {error}"
                            ));
                        }
                        let mut state = progress.lock().map_err(|_| {
                            "The workspace could not register the dropped files".to_owned()
                        })?;
                        state.handed_off.extend(copies);
                        state.handoff_warnings = warnings;
                        repaint.request_repaint();
                        Ok(())
                    }),
                })
            };
            Ok(LinuxPlannedFiles {
                paths,
                write: Box::new(write),
            })
        };
        let complete = move |result: Result<bool, String>| {
            if let Ok(mut state) = results.lock() {
                state.writing = false;
                state.current = None;
                if !matches!(result, Ok(false)) {
                    let warnings = std::mem::take(&mut state.handoff_warnings);
                    state.results.push(PromiseOutcome {
                        delivery: result.map(|_| ()),
                        warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
                    });
                }
            }
            finished.request_repaint();
        };
        Some((
            LinuxArchiveDragRequest {
                plan: Box::new(plan),
                canceled: Box::new(move || checks.is_cancelled()),
                feedback: Box::new(feedback),
                complete: Box::new(complete),
            },
            work,
        ))
    }

    pub fn native_archive_drag_started(&mut self, work: ArchiveDragWork, context: &egui::Context) {
        egui::DragAndDrop::clear_payload(context);
        context.stop_dragging();
        self.archive_drags.push(work);
    }

    /// The cursor an X11 drag asks for, while the button is held.
    #[cfg(target_os = "linux")]
    pub(crate) fn archive_drag_cursor(&self) -> Option<egui::CursorIcon> {
        self.archive_drags
            .iter()
            .find_map(|work| work.state.lock().ok().and_then(|state| state.cursor))
    }

    pub(crate) fn archive_drag_writing(&self) -> bool {
        self.archive_drags.iter().any(ArchiveDragWork::writing)
    }

    pub(crate) fn can_stop_archive_drag(&self) -> bool {
        self.archive_drags
            .iter()
            .any(|work| work.writing() && !work.cancel.is_cancelled())
    }

    pub(crate) fn stop_archive_drag(&self) -> bool {
        if self.can_stop_archive_drag() {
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
            #[cfg(target_os = "linux")]
            for copy in std::mem::take(&mut progress.handed_off) {
                self.temporary.adopt(copy, true);
            }
            for outcome in std::mem::take(&mut progress.results) {
                let error = outcome.delivery.err();
                progress.failed |= error.is_some();
                self.status = if progress.failed {
                    "One or more dropped items could not be extracted".into()
                } else {
                    if cfg!(windows) {
                        "Copied to File Explorer"
                    } else {
                        "Extracted to the drop destination"
                    }
                    .into()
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
        #[cfg(windows)]
        ui.small("Esc to stop");
        #[cfg(any(target_os = "macos", target_os = "linux"))]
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
    fn new() -> Self {
        Self {
            cancel: CancellationToken::new(),
            state: Arc::new(Mutex::new(Progress::default())),
        }
    }

    fn writing(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.writing)
    }
}

#[cfg(windows)]
fn stage_for_explorer(
    document: &PreparedDocument,
    selections: &[(String, Selection)],
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
    warnings: &Mutex<Vec<String>>,
) -> Result<WindowsArchiveDrop, String> {
    use arcforge_core::archive::DownloadMarkOutcome;
    use arcforge_core::archive::temporary::{Sensitivity, process_session};

    if cancel.is_cancelled() {
        return Err(native_path::archive_error(&ArchiveError::Cancelled));
    }
    let session = process_session().map_err(|error| error.to_string())?;
    let staging = session
        .private_folder("archive-drop", Sensitivity::Sensitive)
        .map_err(|error| error.to_string())?;
    let mut paths = Vec::with_capacity(selections.len());
    for (index, (name, selection)) in selections.iter().enumerate() {
        // A colon can turn a leaf into a drive prefix or an alternate stream.
        // Keep the destination under the opened private root before handing
        // the name to the extraction engine's remaining portable checks.
        if name.contains(':') {
            return Err("The selected name cannot be copied to File Explorer".into());
        }
        // Independent source folders may contain the same basename. Keep
        // that name for Explorer and let it decide destination conflicts.
        let slot = index.to_string();
        staging
            .dir()
            .create_dir(&slot)
            .map_err(|error| error.to_string())?;
        let path = staging.path().join(slot).join(name);
        let outcome = write_promise(document, selection, &path, cancel, progress)?;
        outcome.delivery?;
        if outcome.mark == DownloadMarkOutcome::NotStored {
            return Err("The temporary volume could not keep the archive's download mark".into());
        }
        if let Some(notice) = outcome.warning
            && let Ok(mut warnings) = warnings.lock()
        {
            warnings.push(notice);
        }
        paths.push(path);
    }
    if cancel.is_cancelled() {
        return Err(native_path::archive_error(&ArchiveError::Cancelled));
    }
    Ok(WindowsArchiveDrop { paths, staging })
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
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
    if cfg!(target_os = "macos")
        && delivery.is_err()
        && (report.directories_created > 0
            || !report.outputs.is_empty()
            || report.incomplete.is_some())
    {
        warnings.push("Some output remains in the drop destination.".into());
    }
    Ok(PromiseOutcome {
        delivery,
        warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
        #[cfg(windows)]
        mark: report.download_mark,
    })
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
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
    fn the_stop_command_cancels_the_native_archive_drag() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let work = ArchiveDragWork::new();
        let cancel = work.cancel.clone();
        work.state.lock().unwrap().writing = true;
        workspace.native_archive_drag_started(work, &context);

        assert!(workspace.toolbar_state().can_cancel);
        workspace.dispatch_command(crate::WorkspaceCommand::CancelOperation, &context);
        assert!(cancel.is_cancelled());
        assert!(!workspace.toolbar_state().can_cancel);
    }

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
        assert!(workspace.hold_window_close());

        {
            let mut progress = state.lock().unwrap();
            progress.writing = false;
            progress.results.push(PromiseOutcome {
                delivery: Err("Folder could not be copied".into()),
                warning: Some("Some output remains in the drop destination.".into()),
                #[cfg(windows)]
                mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
            });
        }
        workspace.update_archive_drag();
        assert_eq!(workspace.archive_drags.len(), 1);
        state.lock().unwrap().results.push(PromiseOutcome {
            delivery: Ok(()),
            warning: None,
            #[cfg(windows)]
            mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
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
