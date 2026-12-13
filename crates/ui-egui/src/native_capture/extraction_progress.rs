//! Observe a real destination check before allowing its cancellation to finish.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;

use super::{
    ReadyExtractionProgress, ReadyScene, Scene, extraction_capture_path,
    extraction_capture_untouched,
};
use crate::{ArchiveWorkspace, ExtractionScope, NativeAlertAnswer, Placement};

#[derive(Default)]
pub(crate) struct ProgressCapture {
    pub(crate) checkpoint: Arc<DestinationCheck>,
    submitted: bool,
}

#[derive(Default)]
pub(crate) struct DestinationCheck {
    reached: AtomicBool,
    canceled: AtomicBool,
}

impl DestinationCheck {
    pub(crate) fn pending(&self) -> bool {
        !self.reached.load(Ordering::Acquire)
    }

    /// This native-capture-only hook runs after the real worker reports its
    /// checking phase. The worker's own cancellation token releases it.
    pub(crate) fn wait_for_cancel(&self, cancel: &CancellationToken) {
        if self.reached.swap(true, Ordering::AcqRel) {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(40);
        while !cancel.is_cancelled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub(crate) fn record_worker_cancellation(&self) {
        self.canceled.store(true, Ordering::Release);
    }
}

impl ArchiveWorkspace {
    pub(crate) fn prepare_progress_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if self.capture_extraction_progress.is_none() {
            if scene != Scene::ExtractProgress {
                return Err("the destination check did not run".into());
            }
            self.close_extraction_sheet();
            self.capture_extraction_progress = Some(ProgressCapture::default());
            return Ok(None);
        }
        let document = self
            .document
            .as_ref()
            .ok_or("lost the destination check archive")?;
        let folder = extraction_capture_path(document.source.path())?;
        let snapshot_id = document.snapshot.id.clone();
        let archive_name = crate::archive_label(document.snapshot.path());
        let probe = self
            .capture_extraction_progress
            .as_ref()
            .expect("started the capture");
        if !probe.submitted {
            if self.current.is_some() {
                return Ok(None);
            }
            if !extraction_capture_untouched(&folder) {
                return Err("the check starts with a changed destination fixture".into());
            }
            self.review_extraction_parent(ExtractionScope::Selected, folder, false);
            self.extraction.placement = Placement::ExistingDirectory;
            self.start_extraction(context);
            self.capture_extraction_progress
                .as_mut()
                .expect("started the capture")
                .submitted = true;
            self.answer_extraction_metadata(NativeAlertAnswer::Action(1), context);
            if !self.extraction_active() || !self.extraction.checking {
                return Err("could not start the real extraction destination check".into());
            }
            return Ok(None);
        }

        let canceled = scene == Scene::ExtractProgressCanceled;
        let checkpoint = &probe.checkpoint;
        if canceled {
            if self.extraction_active() || self.current.is_some() {
                return Ok(None);
            }
            if !checkpoint.reached.load(Ordering::Acquire)
                || !checkpoint.canceled.load(Ordering::Acquire)
                || self.status != "Extraction canceled."
                || self.error.is_some()
            {
                return Err(
                    "the worker did not report cancellation of its destination check".into(),
                );
            }
            // Cancel returns to options. Dismiss them to show the resumed archive.
            self.close_extraction_sheet();
        } else if !checkpoint.reached.load(Ordering::Acquire)
            || !self.extraction.checking
            || (!self.native_extraction_progress_attached
                && !self.extraction_sheet_settled(context))
            || self
                .extraction_progress_view()
                .is_none_or(|view| view.fraction.is_some() || !view.can_cancel)
        {
            return Ok(None);
        }
        if !extraction_capture_untouched(&folder) {
            return Err("the destination check wrote into its fixture".into());
        }

        Ok(Some(ReadyScene::ExtractionProgress(
            ReadyExtractionProgress {
                snapshot_id,
                archive_name,
                serial: self.extraction_progress_serial,
                canceled,
                status: self.status.clone(),
                extraction_job: None,
                bytes_written: 0,
            },
        )))
    }

    /// The portable Linux replay uses the same workspace action as its Cancel button.
    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn capture_cancel_destination_check(&mut self, context: &egui::Context) {
        if !self.cancel_extraction_job() {
            self.cancel();
        }
        context.request_repaint();
    }
}
