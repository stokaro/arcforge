//! Shared progress and cancellation state for an extraction destination.

use super::{ArchiveWorkspace, ExtractionPhase, ExtractionState, native_path};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionProgressView {
    pub serial: u64,
    pub heading: &'static str,
    pub destination: String,
    pub phase: &'static str,
    /// Thousandths of the reported total, or None while it is unknown.
    pub fraction: Option<u16>,
    pub counts: Option<String>,
    pub item: Option<String>,
    pub notice: &'static str,
    pub can_cancel: bool,
    pub can_background: bool,
}

impl ArchiveWorkspace {
    /// A check, write, or resume from review gets its own progress identity.
    /// The worker can keep the same ticket while it waits on a held review.
    pub(super) fn begin_extraction_progress(&mut self, checking: bool) {
        self.extraction_progress_serial = self.extraction_progress_serial.wrapping_add(1);
        self.extraction.checking = checking;
        self.extraction.state = ExtractionState::Running {
            progress: None,
            cancel_requested: false,
        };
    }

    pub fn set_native_extraction_progress_attached(&mut self, attached: bool) {
        self.native_extraction_progress_attached = attached;
    }

    pub fn native_extraction_progress(&self) -> Option<ExtractionProgressView> {
        self.native_extraction_progress_attached
            .then(|| self.extraction_progress_request())
            .flatten()
    }

    /// The work for which a native progress presenter can open a window.
    /// The workspace keeps its progress controls until the window is ready.
    pub fn extraction_progress_request(&self) -> Option<ExtractionProgressView> {
        if !self.extraction.open
            || self.native_picker_pending()
            || self.password_pending()
            || self.modal_archive_alert_pending()
        {
            return None;
        }
        self.extraction_progress_view()
    }

    pub fn cancel_native_extraction_progress(&mut self, serial: u64, context: &egui::Context) {
        if serial == self.extraction_progress_serial
            && self
                .native_extraction_progress()
                .is_some_and(|view| view.can_cancel)
        {
            self.cancel_extraction_job();
            context.request_repaint();
        }
    }

    pub fn background_native_extraction_progress(&mut self, serial: u64, context: &egui::Context) {
        if self
            .native_extraction_progress()
            .is_some_and(|view| view.can_background)
        {
            self.background_extraction_progress(serial, context);
        }
    }

    pub(super) fn background_extraction_progress(&mut self, serial: u64, context: &egui::Context) {
        if serial == self.extraction_progress_serial
            && self.extraction.open
            && self.can_detach_extraction()
        {
            self.detach_extraction();
            context.request_repaint();
        }
    }

    pub(super) fn extraction_progress_view(&self) -> Option<ExtractionProgressView> {
        let ExtractionState::Running {
            progress,
            cancel_requested,
        } = &self.extraction.state
        else {
            return None;
        };
        let checking = self.extraction.checking;
        let cancel_requested = *cancel_requested;
        let heading = if cancel_requested {
            "Canceling extraction…"
        } else if checking {
            "Checking the destination…"
        } else {
            "Extracting…"
        };
        let notice = if checking {
            "Nothing is written while the folder is checked."
        } else if cancel_requested {
            "Waiting for the worker to report what was written. Completed and partial output will be retained."
        } else {
            "Canceling retains output already written to this folder."
        };
        let phase = match progress.as_ref().map(|sample| sample.phase) {
            None | Some(ExtractionPhase::Checking) => "Checking filenames and destination",
            Some(ExtractionPhase::ReadingMetadata) => "Reading macOS metadata",
            Some(ExtractionPhase::Extracting) => "Writing and checking files",
            Some(ExtractionPhase::Finalizing) => "Finalizing output",
        };
        Some(ExtractionProgressView {
            serial: self.extraction_progress_serial,
            heading,
            destination: native_path::bounded(&self.extraction.target()),
            phase,
            fraction: progress.as_ref().and_then(|sample| {
                (sample.total_bytes != 0).then(|| {
                    let written = sample.bytes_written.min(sample.total_bytes);
                    // The value is 0..=1000, even when the totals use all 64 bits.
                    (u128::from(written) * 1000 / u128::from(sample.total_bytes)) as u16
                })
            }),
            counts: progress.as_ref().and_then(|sample| {
                if sample.total_entries > 0 {
                    Some(format!(
                        "{} of {} entries · {}",
                        sample.completed_entries,
                        sample.total_entries,
                        super::bytes_progress(sample.bytes_written, sample.total_bytes),
                    ))
                } else if sample.total_bytes > 0 || sample.bytes_written > 0 {
                    Some(super::bytes_progress(
                        sample.bytes_written,
                        sample.total_bytes,
                    ))
                } else {
                    None
                }
            }),
            item: progress
                .as_ref()
                .and_then(|sample| sample.current_entry)
                .and_then(|id| self.document.as_ref()?.entry(id))
                .map(super::display_name),
            notice,
            can_cancel: !cancel_requested,
            can_background: self.can_detach_extraction(),
        })
    }
}
