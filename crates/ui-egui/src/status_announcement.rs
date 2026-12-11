//! Expose a stable live region independent of the status bar's layout.

use std::time::Duration;

use egui::accesskit::{Live, Role};

use crate::jobs::Ticket;

const PROGRESS_INTERVAL_SECONDS: f64 = 2.0;

#[derive(Default)]
pub(super) struct StatusAnnouncement {
    message: String,
    last_sample: f64,
    job: Option<Ticket>,
    error: bool,
    error_revision: u64,
}

impl StatusAnnouncement {
    pub(super) fn repeat_error(&mut self) {
        // Native adapters suppress an update with an unchanged label and priority.
        self.error_revision = self.error_revision.wrapping_add(1);
    }

    fn node_id(&self, ui: &egui::Ui, is_error: bool) -> egui::Id {
        let revision = if is_error { self.error_revision } else { 0 };
        ui.scope_id()
            .with(("archive-status-announcement", revision))
    }

    /// A `quiet` status is in the tree, but screen readers do not say it when
    /// it changes.
    pub(super) fn show(
        &mut self,
        ui: &egui::Ui,
        job: Option<Ticket>,
        status: &str,
        error: Option<&str>,
        quiet: bool,
    ) {
        let now = ui.input(|input| input.time);
        let id = self.node_id(ui, error.is_some());
        ui.interact(
            egui::Rect::from_min_size(ui.min_rect().min, egui::Vec2::ZERO),
            id,
            egui::Sense::hover(),
        );
        let next_sample = ui.ctx().accesskit_node_builder(id, |node| {
            let remaining = PROGRESS_INTERVAL_SECONDS - (now - self.last_sample);
            let mut next_sample = None;
            // Errors, transitions between jobs and completed work take effect
            // immediately. Only sample updates within the same running job.
            if error.is_some() || self.error || job.is_none() || job != self.job || remaining <= 0.0
            {
                self.message.clear();
                self.message.push_str(error.unwrap_or(status));
                self.last_sample = now;
                self.job = job;
                self.error = error.is_some();
            } else if self.message != status {
                // A worker can stop sending progress without finishing.
                next_sample = Some(Duration::from_secs_f64(remaining.max(0.001)));
            }
            if self.message.is_empty() {
                node.set_hidden();
            } else {
                node.set_label(&self.message);
                if self.error {
                    node.set_role(Role::Alert);
                    node.set_live(Live::Assertive);
                } else {
                    node.set_role(Role::Status);
                    if !quiet {
                        node.set_live(Live::Polite);
                    }
                }
            }
            next_sample
        });
        if let Some(Some(delay)) = next_sample {
            ui.ctx().request_repaint_after(delay);
        }
    }
}

pub(super) fn hide_duplicate(response: &egui::Response) {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_hidden());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_status_samples_running_progress_and_reports_errors_and_completion_immediately() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut announcement = StatusAnnouncement::default();
        let first = Ticket {
            generation: 1,
            request: 1,
        };
        let second = Ticket {
            generation: 1,
            request: 2,
        };
        let mut frame = |time, job, status, error: Option<&str>| {
            let mut id = egui::Id::NULL;
            let mut output = context.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    id = announcement.node_id(ui, error.is_some());
                    announcement.show(ui, job, status, error, false);
                },
            );
            output.textures_delta.clear();
            let updates = output.platform_output.accesskit_update.unwrap();
            let (_, node) = updates
                .nodes
                .into_iter()
                .find(|(node_id, _)| *node_id == id.accesskit_id())
                .unwrap();
            assert_ne!(updates.focus, id.accesskit_id());
            (node.role(), node.live(), node.label().map(str::to_owned))
        };
        assert_eq!(
            frame(0.0, Some(first), "Opening", None),
            (Role::Status, Some(Live::Polite), Some("Opening".into()))
        );
        assert_eq!(
            frame(0.1, Some(first), "Reading 10 entries", None)
                .2
                .as_deref(),
            Some("Opening")
        );
        assert_eq!(
            frame(2.0, Some(first), "Reading 30 entries", None)
                .2
                .as_deref(),
            Some("Reading 30 entries")
        );
        assert_eq!(
            frame(
                2.1,
                Some(first),
                "Reading 40 entries",
                Some("Cannot read the archive")
            ),
            (
                Role::Alert,
                Some(Live::Assertive),
                Some("Cannot read the archive".into())
            )
        );
        assert_eq!(
            frame(2.2, Some(second), "Checking", None).2.as_deref(),
            Some("Checking")
        );
        assert_eq!(
            frame(2.3, None, "Extraction complete", None),
            (
                Role::Status,
                Some(Live::Polite),
                Some("Extraction complete".into())
            )
        );
    }
}
