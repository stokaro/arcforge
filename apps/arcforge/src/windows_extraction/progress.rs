//! Keep the Windows progress dialog bound to one extraction stage.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use arcforge_platform_windows as windows;
use arcforge_ui_egui::{ArchiveWorkspace, ExtractionProgressView};
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

enum Event {
    Native(windows::ExtractionProgressEvent),
    Finished(Result<(), String>),
}

struct Session {
    serial: u64,
    events: Receiver<Event>,
    updates: Option<Sender<windows::ExtractionProgressForm>>,
    shown: windows::ExtractionProgressForm,
    #[cfg(feature = "native-capture")]
    window: Option<(windows::OwnerWindow, windows::OwnerWindow)>,
}

#[derive(Default)]
pub(super) struct ProgressWindow {
    session: Option<Session>,
    unavailable: bool,
}

impl ProgressWindow {
    pub(super) fn attach(&self, workspace: &mut ArchiveWorkspace) {
        workspace.set_native_extraction_progress_attached(!self.unavailable);
    }

    pub(super) fn active(&self) -> bool {
        self.session.is_some()
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn window_ids(&self) -> Option<(u64, u64)> {
        let (window, owner) = self.session.as_ref()?.window?;
        Some((u64::try_from(window).ok()?, u64::try_from(owner).ok()?))
    }

    pub(super) fn poll(&mut self, workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        if let Some(session) = &mut self.session {
            loop {
                match session.events.try_recv() {
                    Ok(Event::Native(windows::ExtractionProgressEvent::Cancel))
                        if session.updates.is_some() =>
                    {
                        workspace.cancel_native_extraction_progress(session.serial, context);
                    }
                    Ok(Event::Native(windows::ExtractionProgressEvent::Cancel)) => {}
                    Ok(Event::Native(windows::ExtractionProgressEvent::Background)) => {
                        if session.updates.is_some() {
                            workspace
                                .background_native_extraction_progress(session.serial, context);
                        }
                    }
                    #[cfg(feature = "native-capture")]
                    Ok(Event::Native(windows::ExtractionProgressEvent::Opened {
                        window,
                        owner,
                    })) => {
                        session.window = Some((window, owner));
                    }
                    Ok(Event::Finished(result)) => {
                        self.session = None;
                        if let Err(error) = result {
                            self.fallback(workspace, context, &error);
                        }
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.session = None;
                        self.fallback(workspace, context, "the dialog thread stopped");
                        return;
                    }
                    Err(TryRecvError::Empty) => return,
                }
            }
        }
    }

    pub(super) fn service(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &impl HasWindowHandle,
    ) -> bool {
        if let Some(session) = &mut self.session {
            session.refresh(workspace);
            return false;
        }

        let Some(view) = workspace.native_extraction_progress() else {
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
        eprintln!("arcforge: native Windows extraction progress unavailable: {error}");
        context.request_repaint();
    }
}

impl Session {
    fn start(
        repaint: egui::Context,
        owner: windows::OwnerWindow,
        view: ExtractionProgressView,
    ) -> std::io::Result<Self> {
        let serial = view.serial;
        let shown = native_form(view);
        let initial = shown.clone();
        let (sender, events) = mpsc::channel();
        let (updates, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcforge-extraction-progress".into())
            .spawn(move || {
                let result = windows::show_extraction_progress(owner, initial, receiver, |event| {
                    let posted = sender.send(Event::Native(event)).is_ok();
                    repaint.request_repaint();
                    posted
                });
                let _ = sender.send(Event::Finished(result));
                repaint.request_repaint();
            })?;
        Ok(Self {
            serial,
            events,
            updates: Some(updates),
            shown,
            #[cfg(feature = "native-capture")]
            window: None,
        })
    }

    fn refresh(&mut self, workspace: &ArchiveWorkspace) {
        let Some(updates) = &self.updates else { return };
        let Some(view) = workspace
            .native_extraction_progress()
            .filter(|view| view.serial == self.serial)
        else {
            // Let the modal loop finish before a report or chooser takes the owner.
            self.updates = None;
            return;
        };
        let next = native_form(view);
        if next != self.shown {
            let _ = updates.send(next.clone());
            self.shown = next;
        }
    }
}

fn native_form(view: ExtractionProgressView) -> windows::ExtractionProgressForm {
    windows::ExtractionProgressForm {
        heading: view.heading,
        destination: view.destination,
        phase: view.phase,
        fraction: view.fraction,
        counts: view.counts,
        item: view.item,
        notice: view.notice,
        can_cancel: view.can_cancel,
        can_background: view.can_background,
    }
}
