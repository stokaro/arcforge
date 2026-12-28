//! Connect Windows dialog threads to ArcForge's current extraction.

mod conflicts;
mod progress;

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use arcforge_platform_windows as windows;
use arcforge_ui_egui::{
    ArchiveWorkspace, ExtractionFormAction, ExtractionFormView, ExtractionPolicy,
};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

enum Event {
    Form(windows::ExtractionFormEvent),
    Finished(Result<windows::ExtractionFormExit, String>),
}

struct Session {
    serial: u64,
    revision: u64,
    events: Receiver<Event>,
    updates: Option<Sender<windows::ExtractionForm>>,
    last_view: windows::ExtractionForm,
    window: Option<(windows::OwnerWindow, windows::OwnerWindow)>,
}

#[derive(Default)]
pub(crate) struct ExtractionWindow {
    conflicts: conflicts::ConflictsWindow,
    progress: progress::ProgressWindow,
    session: Option<Session>,
    unavailable: bool,
}

impl ExtractionWindow {
    pub(crate) fn attach(&self, workspace: &mut ArchiveWorkspace) {
        workspace.set_native_extraction_form_attached(!self.unavailable);
        self.conflicts.attach(workspace);
        self.progress.attach(workspace);
    }

    pub(crate) fn poll_progress(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) {
        self.progress.poll(workspace, context);
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn window_ids(&self) -> Option<(u64, u64)> {
        let (window, owner) = self.session.as_ref()?.window?;
        Some((u64::try_from(window).ok()?, u64::try_from(owner).ok()?))
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn conflict_window_ids(&self) -> Option<(u64, u64)> {
        self.conflicts.window_ids()
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn progress_window_ids(&self) -> Option<(u64, u64)> {
        self.progress.window_ids()
    }

    /// Returns whether another native presenter may use the owner now.
    pub(crate) fn service(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &impl HasWindowHandle,
    ) -> bool {
        if self.progress.active() {
            return self.progress.service(workspace, context, frame);
        }
        (self.conflicts.active() || self.service_options(workspace, context, frame))
            && self.conflicts.service(workspace, context, frame)
            && self.progress.service(workspace, context, frame)
    }

    fn service_options(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &impl HasWindowHandle,
    ) -> bool {
        if let Some(session) = &mut self.session {
            if let Some(answer) = session.poll(workspace, context) {
                let session = self.session.take().expect("polled a live dialog session");
                match answer {
                    Ok(exit) if session.updates.is_some() => {
                        let action = match exit {
                            windows::ExtractionFormExit::Cancel => ExtractionFormAction::Cancel,
                            windows::ExtractionFormExit::ChooseDestination => {
                                ExtractionFormAction::ChooseParent
                            }
                            windows::ExtractionFormExit::Continue => ExtractionFormAction::Continue,
                        };
                        workspace.answer_native_extraction_form(session.serial, action, context);
                    }
                    Ok(_) => {}
                    Err(error) => self.fallback(workspace, context, &error),
                }
                return true;
            }
            session.refresh(workspace);
            return false;
        }

        let Some(view) = workspace.native_extraction_form() else {
            return true;
        };
        let Some(RawWindowHandle::Win32(owner)) =
            frame.window_handle().ok().map(|handle| handle.as_raw())
        else {
            self.fallback(workspace, context, "the archive window is unavailable");
            return true;
        };
        match Session::start(context.clone(), owner.hwnd.get(), view) {
            Ok(session) => {
                self.session = Some(session);
                false
            }
            Err(error) => {
                self.fallback(workspace, context, &error.to_string());
                true
            }
        }
    }

    fn fallback(&mut self, workspace: &mut ArchiveWorkspace, context: &egui::Context, error: &str) {
        eprintln!("arcforge: native Windows extraction options unavailable: {error}");
        self.unavailable = true;
        self.attach(workspace);
        context.request_repaint();
    }
}

impl Session {
    fn start(
        repaint: egui::Context,
        owner: windows::OwnerWindow,
        view: ExtractionFormView,
    ) -> std::io::Result<Self> {
        let serial = view.serial;
        let last_view = native_form(view, 0);
        let initial = last_view.clone();
        let (sender, events) = mpsc::channel();
        let (updates, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcforge-extraction-form".into())
            .spawn(move || {
                let answer = windows::show_extraction_form(owner, initial, receiver, |event| {
                    let posted = sender.send(Event::Form(event)).is_ok();
                    repaint.request_repaint();
                    posted
                });
                let _ = sender.send(Event::Finished(answer));
                repaint.request_repaint();
            })?;
        Ok(Self {
            serial,
            revision: 0,
            events,
            updates: Some(updates),
            last_view,
            window: None,
        })
    }

    fn poll(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) -> Option<Result<windows::ExtractionFormExit, String>> {
        loop {
            match self.events.try_recv() {
                Ok(Event::Form(windows::ExtractionFormEvent::Opened { window, owner })) => {
                    self.window = Some((window, owner));
                }
                Ok(Event::Form(windows::ExtractionFormEvent::Edited { revision, change })) => {
                    if self.updates.is_some() {
                        self.revision = revision;
                        if let Some(action) = shared_action(change) {
                            workspace.answer_native_extraction_form(self.serial, action, context);
                        }
                    }
                }
                Ok(Event::Finished(answer)) => return Some(answer),
                Err(TryRecvError::Disconnected) => {
                    return Some(Err("the dialog thread stopped".into()));
                }
                Err(TryRecvError::Empty) => return None,
            }
        }
    }

    fn refresh(&mut self, workspace: &ArchiveWorkspace) {
        let Some(updates) = &self.updates else { return };
        let Some(view) = workspace
            .native_extraction_form()
            .filter(|view| view.serial == self.serial)
        else {
            // The dialog's timer detects the disconnected channel and closes
            // before a new dialog or picker can use the same owner.
            self.updates = None;
            return;
        };
        let next = native_form(view, self.revision);
        if self.last_view != next {
            // A disconnected receiver may already have posted its answer.
            // Preserve the live serial so the next service call can apply it.
            let _ = updates.send(next.clone());
            self.last_view = next;
        }
    }
}

const POLICIES: [ExtractionPolicy; 3] = [
    ExtractionPolicy::ExistingFile,
    ExtractionPolicy::ExistingFolder,
    ExtractionPolicy::DuplicateName,
];

fn native_form(view: ExtractionFormView, revision: u64) -> windows::ExtractionForm {
    let heading = match (view.all, view.selected) {
        (true, _) => "Extract archive".into(),
        (false, 1) => "Extract 1 selected item".into(),
        (false, count) => format!("Extract {count} selected items"),
    };
    windows::ExtractionForm {
        expanded: view.expanded,
        revision,
        heading,
        destination: view.parent,
        destination_name: view.parent_name,
        all: view.all,
        selected: view.selected,
        total: view.total,
        new_folder: view.new_folder,
        folder_name: view.folder_name,
        flatten: view.flatten,
        skip_empty: view.skip_empty_folders,
        policies: view
            .policies
            .into_iter()
            .map(|policy| {
                let (key, label) = match policy.policy {
                    ExtractionPolicy::ExistingFile => (0, "If a f&ile exists"),
                    ExtractionPolicy::ExistingFolder => (1, "If a folder e&xists"),
                    ExtractionPolicy::DuplicateName => (2, "If names &repeat"),
                };
                windows::ExtractionPolicyControl {
                    key,
                    label,
                    choices: policy.choices,
                    selected: policy.selected,
                }
            })
            .collect(),
        note: match view.folder_error {
            Some(error) => format!("{error}\r\n{note}", note = view.note),
            None => view.note,
        },
        limits: view.limits.replace('\n', "\r\n"),
        action: view.action,
        can_continue: view.can_continue,
    }
}

fn shared_action(change: windows::ExtractionFormChange) -> Option<ExtractionFormAction> {
    use ExtractionFormAction as Action;
    use windows::ExtractionFormChange as Edit;
    Some(match change {
        Edit::Options(value) => Action::Options(value),
        Edit::All(all) => Action::ScopeAll(all),
        Edit::NewFolder(new) => Action::NewFolder(new),
        Edit::FolderName(name) => Action::FolderName(name),
        Edit::Flatten(flatten) => Action::Flatten(flatten),
        Edit::SkipEmpty(skip) => Action::SkipEmptyFolders(skip),
        Edit::Policy { key, choice } => Action::ConflictChoice {
            policy: *POLICIES.get(key)?,
            choice,
        },
    })
}
