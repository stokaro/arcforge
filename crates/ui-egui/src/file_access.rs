//! Asking for the access a command needs, in an edition in the App Sandbox
//! of macOS.
//!
//! A file that the user opened or chose in a save panel needs no question.
//! What lies beside it does: the folder to extract into, the other volumes
//! of a set, a new name for the archive. Such a command passes through
//! [`ArchiveWorkspace::with_access`] before its job starts. What is allowed
//! already goes on at once, and so does everything in the other editions.
//! Otherwise one open panel shows the folder and says what it is for, and
//! the answer is kept for later runs.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::access::{Access, Use};
use arcforge_core::archive::CancellationToken;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::file_picker::{
    AccessQuestion, FilePickerFuture, FilePickerMode, FilePickerRequest, Picked,
};
use super::{AlertParent, ArchiveWorkspace, PickerRepaint, archive_label};

/// What a command does at a path, and how to ask for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Need {
    pub path: PathBuf,
    pub need: Use,
    /// The folder the panel asks for, or the file at `path` itself.
    folder: Option<PathBuf>,
    /// What it is for, after "Allow ArcForge to use “Downloads” to ".
    purpose: String,
}

impl Need {
    /// Read the file at `path`, which the user named without a panel.
    pub fn read_file(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            need: Use::Read,
            folder: None,
            purpose: String::new(),
        }
    }

    /// Read what is in `folder`.
    pub fn read_folder(folder: &Path, purpose: &str) -> Self {
        Self {
            path: folder.to_owned(),
            need: Use::Read,
            folder: Some(folder.to_owned()),
            purpose: purpose.to_owned(),
        }
    }

    /// Create, replace or remove files in `folder`.
    pub fn change_folder(folder: &Path, purpose: &str) -> Self {
        Self {
            need: Use::Change,
            ..Self::read_folder(folder, purpose)
        }
    }

    /// Create or replace the file at `path`. The folder is asked for, since
    /// a file that is not there cannot be chosen.
    pub fn save(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            need: Use::Save,
            folder: Some(path.parent().unwrap_or(path).to_owned()),
            purpose: format!("save “{}” there", archive_label(path)),
        }
    }

    /// Replace the open archive with a verified save. macOS can grant
    /// permission for this file on its own.
    pub fn replace_archive(path: &Path) -> Self {
        Self {
            need: Use::Save,
            ..Self::read_file(path)
        }
    }

    /// The file or folder the panel asks for.
    fn asked(&self) -> &Path {
        self.folder.as_deref().unwrap_or(&self.path)
    }

    fn name(&self) -> String {
        archive_label(self.asked())
    }

    fn question(&self) -> AccessQuestion {
        AccessQuestion {
            path: self.asked().to_owned(),
            folder: self.folder.is_some(),
            exact_file: self.folder.is_none() && self.need == Use::Save,
            message: match &self.folder {
                Some(_) => format!(
                    "Allow ArcForge to use “{}” to {}.",
                    self.name(),
                    self.purpose
                ),
                None if self.need == Use::Save => {
                    format!("Allow ArcForge to save changes to “{}”.", self.name())
                }
                None => format!("Allow ArcForge to open “{}”.", self.name()),
            },
            button: "Allow".into(),
            correction: format!(
                "This does not let ArcForge use “{0}”. Choose “{0}”.",
                self.name()
            ),
        }
    }
}

/// Goes on with the command: allowed, or stopped with the reason in the
/// window.
type Then = Box<dyn FnOnce(&mut ArchiveWorkspace, bool, &egui::Context)>;

/// A command that waits for access.
pub(super) struct Waiting {
    generation: u64,
    #[cfg(target_os = "macos")]
    pub opening: Option<super::Ticket>,
    /// The one in question is first.
    needs: VecDeque<Need>,
    then: Then,
    cancel: Option<CancellationToken>,
    step: Step,
}

enum Step {
    /// Look at the first need. `answered` once the user was asked for it.
    Look {
        answered: bool,
    },
    Looking {
        answered: bool,
        allowed: Receiver<bool>,
    },
    Ask,
    Asking {
        future: FilePickerFuture,
        waker: Waker,
    },
}

enum Outcome {
    Wait,
    Allowed,
    Canceled,
    Abandoned,
    Refused,
    Failed(String),
}

impl ArchiveWorkspace {
    /// Install the folders the user lets a sandboxed edition use. Called
    /// before the first archive opens.
    pub fn set_folder_access(&mut self, access: Access) {
        if let Some(browser) = &mut self.filesystem {
            browser.set_access(access.clone());
        }
        self.access = access;
        // The worker has its own clone.
        self.worker = None;
    }

    /// Run `then` with access to all of `needs`, asking for what is
    /// missing. It runs before this returns in the editions without a
    /// sandbox, and later, or not at all once another archive is open, in
    /// the others.
    pub(super) fn with_access(
        &mut self,
        needs: impl IntoIterator<Item = Need>,
        context: &egui::Context,
        then: impl FnOnce(&mut Self, bool, &egui::Context) + 'static,
    ) {
        if self.access.is_sandboxed() {
            self.ask_access(needs, None, then);
            context.request_repaint();
        } else {
            then(self, true, context);
        }
    }

    /// The part of [`Self::with_access`] for the App Sandbox. It starts with
    /// the next frame.
    pub(super) fn ask_access(
        &mut self,
        needs: impl IntoIterator<Item = Need>,
        cancel: Option<CancellationToken>,
        then: impl FnOnce(&mut Self, bool, &egui::Context) + 'static,
    ) {
        self.file_access = Some(Waiting {
            generation: self.generation,
            #[cfg(target_os = "macos")]
            opening: None,
            needs: needs.into_iter().collect(),
            then: Box::new(then),
            cancel,
            step: Step::Look { answered: false },
        });
        if let Some(context) = &self.repaint {
            context.request_repaint();
        }
    }

    pub(super) fn file_access_pending(&self) -> bool {
        self.file_access.is_some()
    }

    /// Move the waiting command on. One panel is on screen at a time.
    pub(super) fn service_file_access<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        loop {
            let Some(mut waiting) = self.file_access.take() else {
                return;
            };
            // An archive that was opened or closed since takes precedence,
            // as over an older file panel.
            if waiting.generation != self.generation {
                return;
            }
            let outcome = self.advance_access(&mut waiting, parent, context);
            let name = waiting.needs.front().map(Need::name).unwrap_or_default();
            match outcome {
                Outcome::Wait => {
                    self.file_access = Some(waiting);
                    return;
                }
                Outcome::Allowed if waiting.needs.len() > 1 => {
                    waiting.needs.pop_front();
                    waiting.step = Step::Look { answered: false };
                    self.file_access = Some(waiting);
                    continue;
                }
                Outcome::Allowed => {
                    (waiting.then)(self, true, context);
                    continue;
                }
                Outcome::Canceled => {
                    self.status = format!("Canceled. ArcForge was not allowed to use “{name}”.");
                }
                Outcome::Abandoned => {}
                Outcome::Refused => {
                    self.error = Some(format!(
                        "ArcForge still cannot use “{name}”. Try again and choose it in the panel, or check its permissions in Finder."
                    ));
                }
                Outcome::Failed(reason) => self.report_native_picker_failure(&reason),
            }
            (waiting.then)(self, false, context);
        }
    }

    fn advance_access<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        waiting: &mut Waiting,
        parent: &W,
        context: &egui::Context,
    ) -> Outcome {
        let Some(need) = waiting.needs.front() else {
            return Outcome::Allowed;
        };
        let repaint = || Waker::from(Arc::new(PickerRepaint(context.clone())));
        loop {
            let canceled = || {
                waiting
                    .cancel
                    .as_ref()
                    .is_some_and(CancellationToken::is_cancelled)
            };
            // A visible system sheet can finish through its normal Cancel
            // action. A queued request must never open after its job stopped.
            if canceled() && !matches!(waiting.step, Step::Asking { .. }) {
                return Outcome::Abandoned;
            }
            match &mut waiting.step {
                &mut Step::Look { answered } => {
                    let (sender, allowed) = mpsc::sync_channel(1);
                    let (access, need, waker) = (self.access.clone(), need.clone(), repaint());
                    let started = std::thread::Builder::new()
                        .name("arcforge-access".into())
                        .spawn(move || {
                            let held = access.hold([need.path.as_path()]);
                            let _ = sender.send(access.allows(&need.path, need.need));
                            drop(held);
                            waker.wake();
                        });
                    if let Err(error) = started {
                        return Outcome::Failed(error.to_string());
                    }
                    waiting.step = Step::Looking { answered, allowed };
                }
                Step::Looking { answered, allowed } => match allowed.try_recv() {
                    Ok(true) => return Outcome::Allowed,
                    Ok(false) if *answered => return Outcome::Refused,
                    Ok(false) => waiting.step = Step::Ask,
                    Err(TryRecvError::Empty) => return Outcome::Wait,
                    Err(TryRecvError::Disconnected) => {
                        return Outcome::Failed("the access check stopped".into());
                    }
                },
                Step::Ask => {
                    if self.native_picker.is_some() || self.modal_archive_alert_pending() {
                        return Outcome::Wait;
                    }
                    let question = need.question();
                    let request = FilePickerRequest {
                        title: question.message.clone(),
                        directory: Some(question.path.clone()),
                        mode: if question.folder {
                            FilePickerMode::Folders { multiple: false }
                        } else {
                            FilePickerMode::Files { multiple: false }
                        },
                        filter: None,
                        formats: None,
                        access: Some(question),
                    };
                    let future = self
                        .native_picker_presenter
                        .and_then(|present| present(&request, AlertParent::of(parent)))
                        .unwrap_or_else(|| request.present(parent));
                    waiting.step = Step::Asking {
                        future,
                        waker: repaint(),
                    };
                }
                Step::Asking { future, waker } => {
                    match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                        Poll::Pending => return Outcome::Wait,
                        Poll::Ready(_) if canceled() => return Outcome::Abandoned,
                        Poll::Ready(Err(reason)) => return Outcome::Failed(reason),
                        Poll::Ready(Ok(picked)) => {
                            let Some(chosen) =
                                picked.and_then(|Picked { paths, .. }| paths.into_iter().next())
                            else {
                                return Outcome::Canceled;
                            };
                            // A file is not kept: opening it again asks
                            // again, and no list of opened files is stored.
                            if need.folder.is_some() {
                                self.keep_folder(chosen);
                            }
                            waiting.step = Step::Look { answered: true };
                        }
                    }
                }
            }
        }
    }

    /// Keep `folder`, which the user chose in a panel, for later runs.
    pub(super) fn keep_folder(&self, folder: PathBuf) {
        if !self.access.is_sandboxed() {
            return;
        }
        let access = self.access.clone();
        // Without a bookmark the folder works until ArcForge quits, and the
        // next run asks again.
        let _ = std::thread::Builder::new()
            .name("arcforge-access".into())
            .spawn(move || access.keep(&folder));
    }

    /// Keep `folder` no longer. What uses it now goes on.
    pub(super) fn forget_folder(&self, folder: PathBuf) {
        if !self.access.is_sandboxed() {
            return;
        }
        let access = self.access.clone();
        let _ = std::thread::Builder::new()
            .name("arcforge-access".into())
            .spawn(move || access.forget(&folder));
    }
}
