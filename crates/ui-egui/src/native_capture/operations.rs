//! Two operations that run at once beside the window (#46): an extraction
//! moved to the background and a test of the same archive. A gate holds
//! both jobs before they read anything, so the picture shows them running;
//! the next scene stops them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use arcforge_core::jobs::JobState;

use super::{ReadyScene, Scene};
use crate::{ArchiveWorkspace, ExtractionScope, NativeAlertAnswer, Placement, WorkspaceCommand};

/// Holds each job that starts until the capture stops it.
#[derive(Default)]
pub(crate) struct CaptureGate {
    open: AtomicBool,
    held: AtomicUsize,
}

impl CaptureGate {
    /// Wait until `cancel` stops the job, the gate opens or 40 seconds
    /// pass, so that a capture that fails never keeps a job.
    pub(crate) fn hold(&self, cancel: &CancellationToken) {
        self.held.fetch_add(1, Ordering::AcqRel);
        let deadline = Instant::now() + Duration::from_secs(40);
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
}

/// What the scene has done so far.
pub(crate) struct OperationsCapture {
    gate: Arc<CaptureGate>,
    stopping: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyOperations {
    pub snapshot_id: String,
    pub archive_name: String,
    /// The status bar's button for the operations.
    pub button: String,
    /// Each operation's line: what it does and its state.
    pub lines: Vec<String>,
    pub status: String,
    pub worker_idle: bool,
}

impl ArchiveWorkspace {
    pub(crate) fn prepare_operations_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        let document = self
            .document
            .clone()
            .ok_or("the operations scene has no archive")?;
        let Some(capture) = &self.capture_operations else {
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
            self.capture_operations = Some(OperationsCapture {
                gate,
                stopping: false,
            });
            // Extract everything into a new folder, as the sheet does, and
            // move the extraction to the background as extracting again
            // does. Then test the archive beside it.
            self.close_extraction_sheet();
            self.review_extraction_parent(ExtractionScope::All, parent, false);
            self.extraction.placement = Placement::NewDirectory;
            self.extraction.placement_chosen = true;
            self.start_extraction(context);
            self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
            if self.extraction.job.is_none() || !self.detach_extraction() {
                return Err(format!(
                    "the extraction did not start: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            self.dispatch_command(WorkspaceCommand::TestArchive, context);
            return Ok(None);
        };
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
        let lines = rows
            .iter()
            .map(|row| format!("{} · {}", row.title, row.progress))
            .collect();
        Ok(Some(ReadyScene::Operations(ReadyOperations {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(document.snapshot.path()),
            button: format!("{} Operations…", rows.len()),
            lines,
            status: self.status.clone(),
            worker_idle: self.current.is_none(),
        })))
    }

    /// Stop the operations of the scene before another scene starts.
    /// `true` once they have ended.
    pub(crate) fn capture_operations_stopped(&mut self, scene: Scene) -> bool {
        if scene == Scene::Operations {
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
