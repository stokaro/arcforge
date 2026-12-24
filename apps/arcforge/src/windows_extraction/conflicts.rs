//! Route the owned Windows conflict dialog to the current workspace review.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use arcforge_core::archive::ConflictChoice;
use arcforge_platform_windows as windows;
use arcforge_ui_egui::{
    ArchiveWorkspace, ExtractionConflictAction, ExtractionConflictReview, extraction_choice_label,
};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

const CHOICES: [ConflictChoice; 5] = [
    ConflictChoice::Skip,
    ConflictChoice::Replace,
    ConflictChoice::KeepBoth,
    ConflictChoice::KeepNewer,
    ConflictChoice::Merge,
];

enum Event {
    Review(windows::ExtractionConflictEvent),
    Finished(Result<windows::ExtractionConflictExit, String>),
}

struct Session {
    serial: u64,
    revision: u64,
    events: Receiver<Event>,
    updates: Option<Sender<windows::ExtractionConflictUpdate>>,
    sent: windows::ExtractionConflictUpdate,
    window: Option<(windows::OwnerWindow, windows::OwnerWindow)>,
}

#[derive(Default)]
pub(super) struct ConflictsWindow {
    session: Option<Session>,
    unavailable: bool,
}

impl ConflictsWindow {
    pub(super) fn attach(&self, workspace: &mut ArchiveWorkspace) {
        workspace.set_native_extraction_conflicts_attached(!self.unavailable);
    }

    pub(super) fn active(&self) -> bool {
        self.session.is_some()
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn window_ids(&self) -> Option<(u64, u64)> {
        let (window, owner) = self.session.as_ref()?.window?;
        Some((u64::try_from(window).ok()?, u64::try_from(owner).ok()?))
    }

    /// The options and conflict review share an owner. Give the next native
    /// presenter access only after the current modal loop has ended.
    pub(super) fn service(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &eframe::Frame,
    ) -> bool {
        if let Some(session) = &mut self.session {
            if let Some(answer) = session.poll(workspace, context) {
                let session = self.session.take().expect("polled a live dialog session");
                match answer {
                    Ok(exit) if session.updates.is_some() => {
                        let action = match exit {
                            windows::ExtractionConflictExit::Cancel => {
                                ExtractionConflictAction::Cancel
                            }
                            windows::ExtractionConflictExit::Back => ExtractionConflictAction::Back,
                            windows::ExtractionConflictExit::Continue => {
                                ExtractionConflictAction::Continue
                            }
                        };
                        workspace.answer_native_extraction_conflict(
                            session.serial,
                            action,
                            context,
                        );
                    }
                    Ok(_) => {}
                    Err(error) => self.fallback(workspace, context, &error),
                }
                return true;
            }
            session.refresh(workspace);
            return false;
        }

        let Some(view) = workspace.native_extraction_conflicts() else {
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
        self.unavailable = true;
        self.attach(workspace);
        eprintln!("arcforge: native Windows extraction conflict review unavailable: {error}");
        context.request_repaint();
    }
}

impl Session {
    fn start(
        repaint: egui::Context,
        owner: windows::OwnerWindow,
        view: ExtractionConflictReview,
    ) -> std::io::Result<Self> {
        let serial = view.rows.serial;
        let sent = update(&view, 0);
        let form = windows::ExtractionConflictForm {
            heading: view.heading,
            destination: view.destination,
            summary: view.summary,
            notice: view.notice,
            count: view.rows.count,
            row: Box::new(move |row| {
                let row = view.rows.row(row)?;
                let native_choice = |choice| native_choice(choice, row.new_name);
                Some(windows::ExtractionConflictRow {
                    path: row.path,
                    reason: row.reason,
                    allowed: row
                        .allowed
                        .iter()
                        .copied()
                        .filter_map(native_choice)
                        .collect(),
                    choice: row.choice.and_then(native_choice),
                })
            }),
            bulk_choices: view
                .apply_to_all
                .into_iter()
                .filter_map(|choice| native_choice(choice, view.new_names))
                .collect(),
            update: sent,
        };
        let (sender, events) = mpsc::channel();
        let (updates, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcforge-extraction-conflicts".into())
            .spawn(move || {
                let answer = windows::show_extraction_conflicts(owner, form, receiver, |event| {
                    let posted = sender.send(Event::Review(event)).is_ok();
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
            sent,
            window: None,
        })
    }

    fn poll(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) -> Option<Result<windows::ExtractionConflictExit, String>> {
        use windows::{ExtractionConflictChange as Change, ExtractionConflictEvent as Review};
        loop {
            match self.events.try_recv() {
                Ok(Event::Review(Review::Opened { window, owner })) => {
                    self.window = Some((window, owner))
                }
                Ok(Event::Review(Review::Edited { revision, change }))
                    if self.updates.is_some() =>
                {
                    self.revision = revision;
                    let action = match change {
                        Change::Choose { row, key } => CHOICES
                            .get(usize::from(key))
                            .map(|&choice| ExtractionConflictAction::Choose { row, choice }),
                        Change::ApplyToAll(key) => CHOICES
                            .get(usize::from(key))
                            .map(|&choice| ExtractionConflictAction::ApplyToAll(choice)),
                    };
                    if let Some(action) = action {
                        workspace.answer_native_extraction_conflict(self.serial, action, context);
                    }
                }
                Ok(Event::Review(Review::Edited { .. })) => {}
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
            .native_extraction_conflicts()
            .filter(|view| view.rows.serial == self.serial)
        else {
            self.updates = None;
            return;
        };
        let next = update(&view, self.revision);
        if self.sent != next {
            let _ = updates.send(next);
            self.sent = next;
        }
    }
}

fn update(view: &ExtractionConflictReview, revision: u64) -> windows::ExtractionConflictUpdate {
    windows::ExtractionConflictUpdate {
        revision,
        chosen: view.chosen,
        can_continue: view.can_continue,
        action: view.action,
    }
}

/// `new_name` is for a row whose Keep Both gives the name it shows.
fn native_choice(
    choice: ConflictChoice,
    new_name: bool,
) -> Option<windows::ExtractionConflictChoice> {
    let key = CHOICES.iter().position(|&candidate| candidate == choice)?;
    Some(windows::ExtractionConflictChoice {
        key: u8::try_from(key).ok()?,
        label: extraction_choice_label(choice, new_name),
    })
}
