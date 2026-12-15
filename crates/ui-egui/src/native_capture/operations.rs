//! Two operations that run at once beside the window (#46): an extraction
//! moved to the background and a test of the same archive. A gate holds
//! the extraction after its first write and the test before it reads. The
//! following scene stops both jobs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use arcforge_core::archive::{CancellationToken, ExtractionPhase, ExtractionProgress};
use arcforge_core::jobs::{JobId, JobKind, JobState};

use super::{ReadyExtractionProgress, ReadyScene, Scene};
use crate::jobs::{JobProgress, ReportProgress};
use crate::{ArchiveWorkspace, ExtractionScope, NativeAlertAnswer, Placement, WorkspaceCommand};

/// Holds each job that starts until the capture stops it.
#[derive(Default)]
pub(crate) struct CaptureGate {
    open: AtomicBool,
    held: AtomicUsize,
    writing: AtomicBool,
    near_completion: bool,
}

impl CaptureGate {
    /// Pause a developer replay in the last entry after at least seven
    /// eighths of the output has been written by the extraction worker.
    pub(crate) fn near_completion() -> Self {
        Self {
            near_completion: true,
            ..Self::default()
        }
    }

    /// Wait until `cancel` stops the job, the gate opens or 60 seconds
    /// pass, so that a capture that fails never keeps a job.
    pub(crate) fn hold(&self, cancel: &CancellationToken) {
        self.held.fetch_add(1, Ordering::AcqRel);
        let deadline = Instant::now() + Duration::from_secs(60);
        while !cancel.is_cancelled()
            && !self.open.load(Ordering::Acquire)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.held.fetch_sub(1, Ordering::AcqRel);
    }

    fn held(&self) -> usize {
        self.held.load(Ordering::Acquire)
    }

    /// Let the real extraction write some bytes before holding it for the
    /// progress capture. Send the original sample before waiting.
    pub(crate) fn extraction_report(
        self: Arc<Self>,
        report: ReportProgress,
        cancel: CancellationToken,
    ) -> ReportProgress {
        Arc::new(move |sample| {
            let writing = matches!(&sample, JobProgress::Extraction(progress)
                if is_partial_write(progress) && (!self.near_completion
                    || (progress.completed_entries == progress.total_entries.saturating_sub(1)
                        && progress.bytes_written >= progress.total_bytes - progress.total_bytes / 8)));
            report(sample);
            if writing && !self.writing.swap(true, Ordering::AcqRel) {
                self.hold(&cancel);
            }
        })
    }
}

fn is_partial_write(progress: &ExtractionProgress) -> bool {
    progress.phase == ExtractionPhase::Extracting
        && progress.bytes_written > 0
        && progress.bytes_written < progress.total_bytes
}

/// What the scene has done so far.
pub(crate) struct OperationsCapture {
    gate: Arc<CaptureGate>,
    extraction_job: JobId,
    test_started: bool,
    stopping: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyOperations {
    pub snapshot_id: String,
    pub archive_name: String,
    pub extraction_job: u64,
    /// The status bar's button for the operations.
    pub button: String,
    /// Each operation's line: what it does and its state.
    pub lines: Vec<String>,
    pub status: String,
    pub worker_idle: bool,
    pub archive_can_open: bool,
}

impl ArchiveWorkspace {
    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn capture_background_extraction_button(
        &self,
        context: &egui::Context,
    ) -> Option<egui::Pos2> {
        let progress = self.extraction_progress_view()?.can_background;
        let (serial, center) = context.data(|data| {
            data.get_temp::<(u64, egui::Pos2)>(egui::Id::unique("capture-extraction-background"))
        })?;
        (progress && serial == self.extraction_progress_serial).then_some(center)
    }

    pub(crate) fn prepare_operations_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        let document = self
            .document
            .clone()
            .ok_or("the operations scene has no archive")?;
        let Some(capture) = &self.capture_operations else {
            if scene != Scene::ExtractWritingProgress {
                return Err("the extraction writing progress was not captured".into());
            }
            if self.current.is_some() || self.extraction_active() || !self.operations.is_idle() {
                return Ok(None);
            }
            let parent = document
                .source
                .path()
                .parent()
                .ok_or("the operations fixture has no folder")?
                .join("operations");
            std::fs::create_dir_all(&parent).map_err(|error| error.to_string())?;
            let gate = Arc::new(CaptureGate::default());
            // A hosted Mac has three processor threads, which gives one
            // operation at a time. The scene shows two, so its idle queue
            // is replaced by one that runs two.
            let mut queue = crate::queue::JobQueue::new(
                context.clone(),
                arcforge_core::jobs::JobLimits {
                    running: 2,
                    queued: 64,
                },
                self.access.clone(),
            );
            queue.capture_gate = Some(Arc::clone(&gate));
            self.operations.queue = Some(queue);
            // Write the fixture through the ordinary extraction sheet. The
            // desktop's progress button, rather than the driver, detaches it.
            self.close_extraction_sheet();
            self.review_extraction_parent(ExtractionScope::All, parent, false);
            self.extraction.placement = Placement::NewDirectory;
            self.extraction.placement_chosen = true;
            self.start_extraction(context);
            self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
            let Some((extraction_job, _)) = self.extraction.job else {
                return Err(format!(
                    "the extraction did not start: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            };
            self.capture_operations = Some(OperationsCapture {
                gate,
                extraction_job,
                test_started: false,
                stopping: false,
            });
            return Ok(None);
        };

        if scene == Scene::ExtractWritingProgress {
            let Some(view) = self.extraction_progress_view() else {
                return if self.operations.state(capture.extraction_job) == Some(JobState::Running) {
                    Ok(None)
                } else {
                    Err("the writing extraction did not show progress".into())
                };
            };
            if !capture.gate.writing.load(Ordering::Acquire)
                || capture.gate.held() != 1
                || !view.can_background
                || (!self.native_extraction_progress_attached
                    && !self.extraction_sheet_settled(context))
            {
                return Ok(None);
            }
            let crate::ExtractionState::Running {
                progress: Some(progress),
                ..
            } = &self.extraction.state
            else {
                return Ok(None);
            };
            // The worker can reach the gate between the UI's poll and this check.
            // Wait until the sheet is showing the writing sample too.
            if !is_partial_write(progress) {
                return Ok(None);
            }
            return Ok(Some(ReadyScene::ExtractionProgress(
                ReadyExtractionProgress {
                    snapshot_id: document.snapshot.id.clone(),
                    archive_name: crate::archive_label(document.snapshot.path()),
                    serial: view.serial,
                    canceled: false,
                    status: self.status.clone(),
                    extraction_job: Some(capture.extraction_job.get()),
                    bytes_written: progress.bytes_written,
                },
            )));
        }

        if !capture.test_started {
            if self.extraction.open || self.extraction.job.is_some() {
                return Ok(None);
            }
            if self.operations.state(capture.extraction_job) != Some(JobState::Running) {
                return Err("Continue in Background lost the running extraction".into());
            }
            self.dispatch_command(WorkspaceCommand::TestArchive, context);
            self.capture_operations
                .as_mut()
                .expect("operations capture exists")
                .test_started = true;
            return Ok(None);
        }
        let rows = self.operations.rows();
        let running = rows
            .iter()
            .filter(|row| row.state == JobState::Running)
            .count();
        if capture.gate.held() < 2 || running < 2 {
            if rows.len() < 2 {
                return Err(format!(
                    "two operations did not start: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            return Ok(None);
        }
        let extraction = rows
            .iter()
            .find(|row| row.kind == JobKind::Extract && row.state == JobState::Running)
            .filter(|row| row.id == capture.extraction_job)
            .ok_or("Activity lost the original running extraction")?;
        let lines = rows
            .iter()
            .map(|row| format!("{} · {}", row.title, row.progress))
            .collect();
        Ok(Some(ReadyScene::Operations(ReadyOperations {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(document.snapshot.path()),
            extraction_job: extraction.id.get(),
            button: format!("{} Operations…", rows.len()),
            lines,
            status: self.status.clone(),
            worker_idle: self.current.is_none(),
            archive_can_open: self.toolbar_state().can_open,
        })))
    }

    /// Stop the operations of the scene before another scene starts.
    /// `true` once they have ended.
    pub(crate) fn capture_operations_stopped(&mut self, scene: Scene) -> bool {
        if matches!(scene, Scene::ExtractWritingProgress | Scene::Operations) {
            return true;
        }
        let Some(capture) = &mut self.capture_operations else {
            return true;
        };
        if !capture.stopping {
            capture.stopping = true;
            if let Some(queue) = &mut self.operations.queue {
                queue.cancel_all();
            }
            return false;
        }
        if !self.operations.is_idle() {
            return false;
        }
        // The next operation gets a queue with the usual limits.
        self.operations.queue = None;
        self.capture_operations = None;
        true
    }
}
