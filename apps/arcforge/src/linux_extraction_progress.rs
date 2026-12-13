//! The native Linux progress window belongs to a single extraction stage.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use arcforge_ui_egui::gtk_alert::{Parent, extraction_progress};
use arcforge_ui_egui::{AlertParent, ArchiveWorkspace};
use eframe::egui;

type Export = Pin<Box<dyn Future<Output = Option<Parent>>>>;

#[derive(Default)]
pub(crate) struct ProgressWindow {
    helper: Option<PathBuf>,
    attempted: bool,
    exporting: Option<(Export, Instant)>,
    owner: Option<Parent>,
    window: Option<extraction_progress::Window>,
    failed_serial: Option<u64>,
    pid: Option<u32>,
    closing: bool,
}

impl ProgressWindow {
    pub(crate) fn poll(&mut self, workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        use extraction_progress::Event;

        if let Some(window) = &self.window
            && workspace
                .extraction_progress_request()
                .is_none_or(|sample| sample.serial != window.serial())
        {
            self.withdraw(workspace);
        }
        let Some(window) = self.window.take() else {
            return;
        };
        let serial = window.serial();
        for event in window.events() {
            match event {
                Event::Closed => {
                    if !self.closing {
                        self.failed_serial = Some(serial);
                    }
                    self.closing = false;
                    self.pid = None;
                    workspace.set_native_extraction_progress_attached(false);
                    return;
                }
                _ if self.closing => {}
                Event::Ready(pid) => {
                    self.pid = Some(pid);
                    workspace.set_native_extraction_progress_attached(true);
                }
                Event::Cancel => workspace.cancel_native_extraction_progress(serial, context),
                Event::Background => {
                    workspace.background_native_extraction_progress(serial, context);
                }
            }
        }
        self.window = Some(window);
    }

    pub(crate) fn active(&self) -> bool {
        self.window.is_some()
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn capture_pid(&self) -> Option<u32> {
        self.pid
    }

    pub(crate) fn update(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &eframe::Frame,
    ) {
        let Some(sample) = workspace.extraction_progress_request() else {
            self.withdraw(workspace);
            return;
        };
        if let Some(window) = &self.window {
            if window.serial() == sample.serial && !self.closing {
                window.update(sample);
            } else {
                self.withdraw(workspace);
            }
            return;
        }
        if self.failed_serial == Some(sample.serial) || !self.find_owner(context, frame) {
            return;
        }
        let (Some(helper), Some(owner)) = (&self.helper, &self.owner) else {
            return;
        };
        let serial = sample.serial;
        match extraction_progress::Window::start(
            helper,
            &owner.identifier,
            workspace.appearance(),
            sample,
            context,
        ) {
            Ok(window) => self.window = Some(window),
            Err(error) => {
                self.failed_serial = Some(serial);
                eprintln!("arcforge: could not start extraction progress: {error}");
            }
        }
    }

    fn withdraw(&mut self, workspace: &mut ArchiveWorkspace) {
        self.pid = None;
        if let Some(window) = &self.window {
            window.withdraw();
            self.closing = true;
            workspace.set_native_extraction_progress_attached(false);
        }
    }

    fn find_owner(&mut self, context: &egui::Context, frame: &eframe::Frame) -> bool {
        if self.owner.is_some() {
            return true;
        }
        if !self.attempted {
            self.attempted = true;
            self.helper = arcforge_ui_egui::gtk_alert::helper();
            if self.helper.is_some() {
                let parent = AlertParent::of(frame);
                let export = async move {
                    let owner = arcforge_platform_linux::export_window_async(
                        &parent.window?,
                        parent.display.as_ref(),
                    )
                    .await?;
                    Some(Parent {
                        identifier: owner.identifier(),
                        keep: Some(Box::new(owner)),
                    })
                };
                self.exporting = Some((Box::pin(export), Instant::now()));
            }
        }
        if let Some((export, started)) = &mut self.exporting {
            let mut cx = Context::from_waker(Waker::noop());
            match export.as_mut().poll(&mut cx) {
                Poll::Ready(owner) => {
                    self.owner = owner;
                    self.exporting = None;
                }
                Poll::Pending if started.elapsed() < Duration::from_secs(2) => {
                    context.request_repaint_after(Duration::from_millis(40));
                }
                Poll::Pending => self.exporting = None,
            }
        }
        self.owner.is_some()
    }
}
