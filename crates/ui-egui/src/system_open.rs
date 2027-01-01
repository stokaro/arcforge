//! Files the operating system asks this window to open, such as a macOS
//! open-documents event from Finder, the Dock or a Quick Look extension.
//!
//! The window holds one archive. A request for its path keeps the document
//! in place. Other files open as they do through the Open panel: staged edits
//! are asked about first, and a failure is reported as Open reports it. While Open is unavailable (a job,
//! an alert or a sheet, an Open panel, a password prompt), the request
//! waits, and the newest request replaces one that is still waiting, as
//! does a file the user opens meanwhile. Of several files, the first opens,
//! and the others are named in the window's message line once it has,
//! with the number of files the system could not find. A request of
//! files that were all not found reports them at once and opens nothing.
//!
//! macOS records each open it sends in an attribute of the file, which
//! moves the file's change time. A request that names the archive the
//! window shows tells its snapshot when it came, so that record is no
//! change of the archive when the existing document stays open.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::escape_display;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{Appearance, ArchiveWorkspace, PickerRepaint, archive_label};

/// How many of the files that were not opened the message names.
const NAMED_FILES: usize = 3;

/// A request the window has not acted on yet.
pub(super) struct SystemOpen {
    paths: Vec<PathBuf>,
    unresolved: usize,
    action: Option<ArchiveFileAction>,
}

/// Work the user explicitly requested for an archive in a file manager.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveFileAction {
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    OpenAsFolder,
    /// The setting asks for a folder, and the user has only opened the file.
    /// An archive that cannot be one is no error.
    #[cfg(target_os = "macos")]
    AlsoAsFolder,
    /// The archive changed. Its old view may still be in the window.
    #[cfg(target_os = "macos")]
    NewVersionAsFolder,
    Extract,
    Test,
    /// Extract everything with a preset: an archive dropped on a preset in
    /// the Drop Bar (#103).
    ExtractWith(super::PresetChoice),
}

pub(super) enum PendingFileAction {
    Opening(PathBuf, ArchiveFileAction),
    Ready(ArchiveFileAction),
    /// The window reads the archive again.
    #[cfg(target_os = "macos")]
    Reloading(ArchiveFileAction),
}

/// The files of a request that were left out, shown once its first opens.
pub(super) struct NotOpened {
    opened: PathBuf,
    message: String,
}

/// The question before a file that Settings lists as a document opens.
pub(super) struct DocumentChoice {
    path: PathBuf,
    routed: bool,
    action: Option<ArchiveFileAction>,
    alert: Option<(NativeAlertFuture, Waker)>,
}

fn document_alert(path: &Path, appearance: Appearance) -> NativeAlert {
    NativeAlert {
        question: format!(
            "Do you want to open “{}” as an archive?",
            archive_label(path)
        ),
        detail: "Files of this type are documents with an archive inside. ArcForge shows the \
                 files in it, not the document. You can change the list under Not archives in \
                 Settings."
            .into(),
        details: None,
        actions: vec![AlertAction {
            label: "Open as Archive".into(),
            access_key: 'O',
        }],
        loses_data: false,
        destructive: None,
        document_close: false,
        kind: AlertKind::Question,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

impl ArchiveWorkspace {
    /// Sources owned or being opened by this workspace, for desktop routing.
    pub fn archive_window_paths(&self) -> impl Iterator<Item = &Path> {
        let shown = self
            .outermost_document()
            .map(|document| document.source.path());
        let waiting = self
            .system_open
            .as_ref()
            .and_then(|open| open.paths.first())
            .map(PathBuf::as_path);
        let choosing = self
            .document_choice
            .as_ref()
            .map(|choice| choice.path.as_path());
        let starting = self.initial_path.as_deref();
        let reading = self.opening_document.as_ref().and_then(|(ticket, path)| {
            #[cfg(not(target_os = "macos"))]
            let waiting = self.can_resume_open(ticket.generation, path) && (self.password_pending() || self.open_failure.is_some() || self.sidecar_choice.is_some());
        #[cfg(target_os = "macos")]
            let waiting = self.can_resume_open(ticket.generation, path)
                && (self.password_prompt.as_ref().is_some_and(|prompt| matches!(
                    prompt.purpose(), super::password_prompt::Purpose::Open { path: asked, .. } if asked == path
                )) || self.open_failure.as_ref().is_some_and(|prompt| match prompt {
                    super::open_failure::Pending::Ask(failed) | super::open_failure::Pending::Asking { failed, .. } => failed.path == *path,
                }) || self.file_access.as_ref().is_some_and(|request| request.opening == Some(*ticket))
                   || self.sidecar_choice.as_ref().is_some_and(|choice| choice.path == *path));
            (self.current == Some(*ticket) || waiting).then_some(path.as_path())
        });
        let replacing = self
            .transition
            .as_ref()
            .and_then(|pending| match &pending.transition {
                super::lifecycle::Transition::Open(path) => Some(path.as_path()),
                _ => None,
            });
        [shown, waiting, choosing, starting, reading, replacing]
            .into_iter()
            .flatten()
    }

    /// Open files the operating system asked for, in this window, as if the
    /// first had been chosen in the Open panel. See the module documentation
    /// for the policy. `unresolved` counts the request's files that the
    /// system could not find, such as a bookmark to a file deleted since;
    /// the message line reports them. It draws nothing, so it may be called
    /// while the window is hidden; an alert it needs waits for the next
    /// `show`.
    pub fn open_files_from_system(
        &mut self,
        mut paths: Vec<PathBuf>,
        unresolved: usize,
        context: &egui::Context,
    ) {
        if let Some(document) = self.outermost_document() {
            let shown = document.source.path();
            // A request for the shown archive leaves selection and edits
            // intact.
            paths.retain(|path| path != shown);
        }
        if paths.is_empty() {
            // Nothing to open: a request that is waiting keeps waiting.
            if unresolved > 0 {
                eprintln!("arcforge: open request served: none of its files was found");
                self.error = Some(not_found_message(unresolved));
                context.request_repaint();
            }
            return;
        }
        self.queue_system_open(
            SystemOpen {
                paths,
                unresolved,
                action: None,
            },
            context,
        );
    }

    /// Open an archive in a blank document window before offering its requested action.
    pub fn open_for_file_manager(
        &mut self,
        path: PathBuf,
        action: ArchiveFileAction,
        context: &egui::Context,
    ) {
        self.queue_system_open(
            SystemOpen {
                paths: vec![path],
                unresolved: 0,
                action: Some(action),
            },
            context,
        );
    }

    fn queue_system_open(&mut self, request: SystemOpen, context: &egui::Context) {
        self.system_open = Some(request);
        self.not_opened = None;
        // Now, also for a window that is minimized or covered: the desktop
        // calls this from eframe's logic pass, which runs without `show`.
        self.service_system_open(context);
        if self.system_open.is_some() {
            eprintln!("arcforge: open request waits for the current task");
        }
        context.request_repaint();
    }

    /// Act on a waiting request once Open is available.
    pub(super) fn service_system_open(&mut self, context: &egui::Context) {
        if self.system_open.is_none()
            // Also waits for an open extraction form, whose options would be lost.
            || !self.can_open_archive()
            // A transition that is saving leaves the workspace idle, but its
            // own Open or Close comes next.
            || self.transition.is_some()
            || self.password_pending()
        {
            return;
        }
        let Some(SystemOpen {
            mut paths,
            unresolved,
            action,
        }) = self.system_open.take()
        else {
            return;
        };
        let first = paths.remove(0);
        let message: Vec<String> = [
            (!paths.is_empty()).then(|| not_opened_message(&paths)),
            (unresolved > 0).then(|| not_found_message(unresolved)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !message.is_empty() {
            self.not_opened = Some(NotOpened {
                opened: first.clone(),
                message: message.join(" "),
            });
        }
        self.show_open_path = false;
        eprintln!(
            "arcforge: open request served: opening the first of {} file(s)",
            paths.len() + 1
        );
        self.open_from_outside_with_route(first, true, action, context);
    }

    /// Open a file the system or a drop handed over. One that Settings
    /// lists as a document, such as a word processor's, opens only after a
    /// question; the Open panel and Open as Archive name an archive
    /// themselves and do not ask.
    pub(super) fn open_from_outside(&mut self, path: PathBuf, context: &egui::Context) {
        self.open_from_outside_with_route(path, false, None, context);
    }

    pub(super) fn open_routed_from_outside(&mut self, path: PathBuf, context: &egui::Context) {
        self.open_from_outside_with_route(path, true, None, context);
    }

    fn open_from_outside_with_route(
        &mut self,
        path: PathBuf,
        routed: bool,
        action: Option<ArchiveFileAction>,
        context: &egui::Context,
    ) {
        if self.is_document(&path) {
            self.document_choice = Some(DocumentChoice {
                path,
                routed,
                action,
                alert: None,
            });
            context.request_repaint();
        } else if routed {
            self.open_routed_for_action(path, action, context);
        } else {
            self.open(path, context);
        }
    }

    pub(super) fn service_document_choice<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(choice) = &mut self.document_choice else {
            return;
        };
        if choice.alert.is_none() {
            let alert = document_alert(&choice.path, self.appearance);
            choice.alert = present_alert(&mut self.native_alerts, alert, parent).map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
        }
        let Some((future, waker)) = &mut choice.alert else {
            self.document_choice = None;
            self.not_opened = None;
            self.error = Some("Could not ask whether to open the document as an archive.".into());
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        let Some(choice) = self.document_choice.take() else {
            return;
        };
        context.request_repaint();
        match answer {
            NativeAlertAnswer::Action(0) if choice.routed => {
                self.open_routed_for_action(choice.path, choice.action, context)
            }
            NativeAlertAnswer::Action(0) => self.open(choice.path, context),
            NativeAlertAnswer::Unavailable(reason) => {
                self.forget_not_opened(Some(&choice.path));
                self.error = Some(escape_display(&format!(
                    "Could not ask whether to open the document as an archive. {reason}"
                )));
            }
            NativeAlertAnswer::Action(_) | NativeAlertAnswer::Cancel => {
                self.forget_not_opened(Some(&choice.path));
                self.status = format!("“{}” was not opened.", archive_label(&choice.path));
            }
        }
    }

    fn open_routed_for_action(
        &mut self,
        path: PathBuf,
        action: Option<ArchiveFileAction>,
        context: &egui::Context,
    ) {
        let Some(action) = action else {
            self.open_routed_archive(path, context);
            return;
        };
        #[cfg(target_os = "macos")]
        let action = match action {
            // It is read now.
            ArchiveFileAction::NewVersionAsFolder => ArchiveFileAction::OpenAsFolder,
            action => action,
        };
        self.open_routed_archive(path.clone(), context);
        if self
            .opening_document
            .as_ref()
            .is_some_and(|(ticket, opening)| self.current == Some(*ticket) && *opening == path)
        {
            self.file_manager_action = Some(PendingFileAction::Opening(path, action));
        }
    }

    pub(super) fn opened_for_file_manager(&mut self, ticket: super::jobs::Ticket) {
        if let Some(PendingFileAction::Opening(path, action)) = &self.file_manager_action
            && self
                .opening_document
                .as_ref()
                .is_some_and(|(opening, source)| *opening == ticket && source == path)
        {
            self.file_manager_action = Some(PendingFileAction::Ready(*action));
        }
    }

    pub(super) fn service_file_manager_action(&mut self, context: &egui::Context) {
        match &self.file_manager_action {
            Some(PendingFileAction::Opening(path, _))
                if !self.archive_window_paths().any(|source| source == path) =>
            {
                self.file_manager_action = None;
            }
            #[cfg(target_os = "macos")]
            Some(PendingFileAction::Reloading(_))
                if self.reloading.is_some() || !self.workspace_idle() => {}
            #[cfg(target_os = "macos")]
            Some(PendingFileAction::Reloading(action)) => {
                let action = *action;
                self.file_manager_action = None;
                // Canceled or failed, which the window has said already.
                if !self.source_changed {
                    self.run_file_manager_action(action, context);
                }
            }
            Some(PendingFileAction::Ready(action)) => {
                let action = *action;
                self.file_manager_action = None;
                self.run_file_manager_action(action, context);
            }
            _ => {}
        }
    }

    /// Perform an action in the window that holds or is opening the selected archive.
    pub fn file_manager_action_on_owned_archive(
        &mut self,
        source: &Path,
        action: ArchiveFileAction,
        context: &egui::Context,
    ) {
        let open = self
            .document
            .as_ref()
            .is_some_and(|document| document.source.path() == source);
        // The user has only opened the file again.
        #[cfg(target_os = "macos")]
        let quiet = action == ArchiveFileAction::AlsoAsFolder;
        #[cfg(not(target_os = "macos"))]
        let quiet = false;
        if self.file_manager_action.is_some() {
            if !quiet {
                self.error = Some(
                    "A file manager action is already waiting for this archive to open.".into(),
                );
            }
        } else if open && !self.levels.is_nested() {
            self.run_file_manager_action(action, context);
        } else if let Some(request) = self.system_open.as_mut().filter(|request| {
            request.paths.first().is_some_and(|first| first == source) && request.action.is_none()
        }) {
            request.action = Some(action);
        } else if let Some(choice) = self
            .document_choice
            .as_mut()
            .filter(|choice| choice.routed && choice.path == source && choice.action.is_none())
        {
            choice.action = Some(action);
        } else if self.can_resume_open(self.generation, source)
            && self
                .opening_document
                .as_ref()
                .is_some_and(|(_, path)| path == source)
            && self.archive_window_paths().any(|path| path == source)
        {
            self.file_manager_action =
                Some(PendingFileAction::Opening(source.to_path_buf(), action));
        } else if !quiet {
            self.error = Some("Finish the current task or return to the outermost archive, then try the file manager action again.".into());
        }
        context.request_repaint();
    }

    fn run_file_manager_action(&mut self, action: ArchiveFileAction, context: &egui::Context) {
        let state = self.toolbar_state();
        let command = match action {
            #[cfg(target_os = "macos")]
            ArchiveFileAction::AlsoAsFolder => {
                // Its folder would be empty.
                let locked = self.document.as_ref().is_some_and(|document| {
                    let totals = &document.properties.archive;
                    totals.files > 0 && totals.encrypted_entries >= totals.files
                });
                if locked || !self.can_open_as_folder() {
                    return;
                }
                super::WorkspaceCommand::OpenAsFolder
            }
            #[cfg(target_os = "macos")]
            ArchiveFileAction::NewVersionAsFolder => {
                let known = std::mem::replace(&mut self.source_changed, true);
                if !self.reopen(context) {
                    self.source_changed = known;
                    return;
                }
                self.file_manager_action = Some(PendingFileAction::Reloading(
                    ArchiveFileAction::OpenAsFolder,
                ));
                return;
            }
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            ArchiveFileAction::OpenAsFolder => {
                if let Some(reason) = self.archive_folders.restriction() {
                    self.error = Some(reason.explanation().into());
                    return;
                }
                if self.has_unsaved_changes() {
                    self.error = Some(
                        "Save or discard your staged changes before opening the archive as a folder."
                            .into(),
                    );
                    return;
                }
                if !self.can_open_as_folder() {
                    self.error = Some(
                        "This archive cannot be opened as a folder right now. You can still browse it in ArcForge."
                            .into(),
                    );
                    return;
                }
                super::WorkspaceCommand::OpenAsFolder
            }
            ArchiveFileAction::Extract | ArchiveFileAction::ExtractWith(_)
                if self.has_unsaved_changes() =>
            {
                self.error = Some("Save or discard your staged changes before extracting the archive selected in the file manager.".into());
                return;
            }
            ArchiveFileAction::Extract if state.can_extract_all => {
                super::WorkspaceCommand::ExtractAll
            }
            ArchiveFileAction::Test if state.can_test => super::WorkspaceCommand::TestArchive,
            ArchiveFileAction::ExtractWith(choice) if state.can_extract_all => {
                super::WorkspaceCommand::ExtractWith(choice)
            }
            _ => {
                self.error = Some("The file manager action is unavailable for this archive right now. Finish any open dialog or running operation and try the command in the File menu.".into());
                return;
            }
        };
        self.dispatch_command_from(command, super::CommandSource::FileManager, context);
    }

    /// The status bar's line while a request waits.
    pub(super) fn system_open_waiting(&self) -> Option<String> {
        let first = self.system_open.as_ref()?.paths.first()?;
        let after = if self.extraction.open {
            "you finish or cancel the extraction"
        } else {
            "the current task ends"
        };
        Some(format!("“{}” opens when {after}.", archive_label(first)))
    }

    /// The document at `path` has opened; name the files its request left
    /// out.
    pub(super) fn report_not_opened(&mut self, path: &Path) {
        if let Some(note) = self.not_opened.take()
            && note.opened == path
        {
            self.error = Some(note.message);
        }
    }

    /// The open of `path` was refused or failed; its request is over.
    pub(super) fn forget_not_opened(&mut self, path: Option<&Path>) {
        if path.is_none_or(|path| {
            self.not_opened
                .as_ref()
                .is_some_and(|note| note.opened == path)
        }) {
            self.not_opened = None;
        }
    }
}

fn not_found_message(unresolved: usize) -> String {
    match unresolved {
        1 => "1 file could not be found.".into(),
        count => format!("{count} files could not be found."),
    }
}

fn not_opened_message(paths: &[PathBuf]) -> String {
    let mut names: Vec<String> = paths
        .iter()
        .take(NAMED_FILES)
        .map(|path| format!("“{}”", archive_label(path)))
        .collect();
    let more = paths.len().saturating_sub(NAMED_FILES);
    if more > 0 {
        names.push(format!("and {more} more"));
    }
    match paths {
        [_] => format!(
            "Did not open {}. This window shows one archive at a time.",
            names.join("")
        ),
        _ => format!(
            "Did not open {} more files: {}. This window shows one archive at a time.",
            paths.len(),
            names.join(", ")
        ),
    }
}
