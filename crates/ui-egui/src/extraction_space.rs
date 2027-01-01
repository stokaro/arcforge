//! A measurement belongs to a single disclosure of the current draft.
//! Disk access can stall on a disconnected destination. Leave room for
//! one replacement query without holding the UI or the archive.

use super::{ArchiveWorkspace, ExtractionScope, ExtractionState, format_bytes};
use arcforge_core::archive::{ExtractionLimits, ExtractionSpace, extraction_space};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) enum Disclosure {
    #[default]
    Closed,
    Requested,
    Reading {
        response: mpsc::Receiver<Option<ExtractionSpace>>,
        deadline: Instant,
    },
    Finished(Option<ExtractionSpace>),
}

impl Disclosure {
    pub fn visible(&self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn new(show: bool) -> Self {
        if show { Self::Requested } else { Self::Closed }
    }
}

impl ArchiveWorkspace {
    pub(super) fn poll_extraction_space(&mut self, context: &egui::Context) {
        if let Disclosure::Reading { response, deadline } = &self.extraction.space {
            let result = match response.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => None,
                Err(mpsc::TryRecvError::Empty) if Instant::now() >= *deadline => None,
                Err(mpsc::TryRecvError::Empty) => return,
            };
            self.extraction.space = Disclosure::Finished(result);
            return;
        }
        if !self.extraction.open
            || !matches!(self.extraction.state, ExtractionState::Editing)
            || !matches!(self.extraction.space, Disclosure::Requested)
        {
            return;
        }
        self.extraction_space_workers
            .retain(|worker| !worker.is_finished());
        if self.extraction_space_workers.len() >= 2 {
            self.extraction.space = Disclosure::Finished(None);
            return;
        }
        let parent = self.extraction.parent();
        let (send, response) = mpsc::channel();
        let repaint = context.clone();
        let worker = std::thread::Builder::new()
            .name("arcforge-extraction-space".into())
            .spawn(move || {
                if send.send(extraction_space(&parent)).is_ok() {
                    repaint.request_repaint();
                }
            });
        let Ok(worker) = worker else {
            self.extraction.space = Disclosure::Finished(None);
            return;
        };
        self.extraction_space_workers.push(worker);
        self.extraction.space = Disclosure::Reading {
            response,
            deadline: Instant::now() + WAIT,
        };
        context.request_repaint_after(WAIT);
    }

    // Recorded sizes precede conflicts, skips and metadata choices. They
    // are not a prediction of the final allocation on this volume.
    fn extraction_recorded_size(&self) -> Option<u64> {
        let doc = self.document.as_ref()?;
        if self.extraction.filters.active() {
            return self.extraction.filters.recorded_size(self);
        }
        if self.has_unsaved_changes() {
            return None;
        }
        match self.extraction.scope {
            ExtractionScope::All => doc.totals.known_size(),
            ExtractionScope::Selected if self.selection_count() <= Self::MAX_SELECTION_SUMMARY => {
                let mut folders: Vec<_> =
                    self.selected_folders.iter().map(String::as_str).collect();
                for &id in &self.selected_entries {
                    if doc.entry(id)?.is_directory {
                        folders.push(doc.extraction_folder(id)?);
                    }
                }
                folders.sort_unstable();
                doc.selected_bytes_in(
                    &self.selected_entries,
                    folders.into_iter(),
                    &Default::default(),
                )
            }
            ExtractionScope::Selected | ExtractionScope::Results => None,
        }
    }

    pub(super) fn extraction_limit_text(&self, limits: &ExtractionLimits) -> String {
        let paths = format!(
            "Path depth: {}   Path bytes: {}",
            limits.max_path_depth, limits.max_path_bytes
        );
        let policy = "Entries, file size and time: No limit";
        let space = match self.extraction.space {
            Disclosure::Closed => return format!("{policy}\n{paths}"),
            Disclosure::Requested | Disclosure::Reading { .. } => "Checking free space…".into(),
            Disclosure::Finished(None) => "Free space and reserve unavailable".into(),
            Disclosure::Finished(Some(space)) => format!(
                "Free space: {}   Reserve: {}",
                format_bytes(space.available),
                format_bytes(space.reserve)
            ),
        };
        let size = self
            .extraction_recorded_size()
            .map(format_bytes)
            .unwrap_or_else(|| "Unknown".into());
        format!("{space}\nRecorded size: {size}   {policy}\n{paths}")
    }
}
