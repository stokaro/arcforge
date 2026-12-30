//! Expose a stable live region independent of the status bar's layout.

use std::time::Duration;

use egui::accesskit::{Live, Role};

use crate::jobs::Ticket;

const PROGRESS_INTERVAL_SECONDS: f64 = 2.0;
const SEARCH_PAUSE_SECONDS: f64 = 0.35;

struct SearchAnnouncement {
    ticket: Ticket,
    deadline: f64,
    result: Option<String>,
}

// Leaving the inline extraction pane returns focus to the Inspector. Narrator
// can discard a live update during that change or when the native report
// takes focus. Keep the text readable while the focus event settles.
const REPORT_FOCUS_SECONDS: f64 = 0.15;
const REPORT_SPEECH_SECONDS: f64 = 0.35;

struct ReportAnnouncement {
    status: String,
    focus_until: Option<f64>,
    present_after: Option<f64>,
}

impl ReportAnnouncement {
    fn publish(&mut self, now: f64) -> bool {
        if now < *self.focus_until.get_or_insert(now + REPORT_FOCUS_SECONDS) {
            return false;
        }
        // A busy window may repaint late. Measure from the frame which
        // actually publishes the live status, not from job completion.
        self.present_after
            .get_or_insert(now + REPORT_SPEECH_SECONDS);
        true
    }
}

#[derive(Default)]
pub(super) struct StatusAnnouncement {
    message: String,
    last_sample: f64,
    report: Option<ReportAnnouncement>,
    job: Option<Ticket>,
    error: bool,
    error_revision: u64,
    status_revision: u64,
    search: Option<SearchAnnouncement>,
}

impl StatusAnnouncement {
    // A fast filter can change the live region twice per key. Narrator can
    // then read the same final count for every queued event. Keep the current
    // text available to UI Automation and wait for a pause to make it live.
    pub(super) fn search_edited(&mut self, ticket: Ticket, now: f64) {
        self.search = Some(SearchAnnouncement {
            ticket,
            deadline: now + SEARCH_PAUSE_SECONDS,
            result: None,
        });
    }

    pub(super) fn search_finished(&mut self, ticket: Ticket, status: &str) {
        if let Some(search) = &mut self.search
            && search.ticket == ticket
        {
            search.result = Some(status.to_owned());
        }
    }

    fn search_delay(&mut self, now: f64, job: Option<Ticket>, status: &str) -> Option<Duration> {
        let search = self.search.as_ref()?;
        let matches = match job {
            Some(ticket) => ticket == search.ticket,
            None => search.result.as_deref() == Some(status),
        };
        if matches && now < search.deadline {
            Some(Duration::from_secs_f64(search.deadline - now))
        } else {
            self.search = None;
            None
        }
    }

    // Narrator can resolve queued progress events after the job ends.
    // Give the result its own node so those events cannot read its text.
    pub(super) fn begin_report(&mut self, status: &str) {
        self.status_revision = self.status_revision.wrapping_add(1);
        self.report = Some(ReportAnnouncement {
            status: status.to_owned(),
            focus_until: None,
            present_after: None,
        });
    }

    pub(super) fn report_delay(&self, status: &str, now: f64) -> Option<Duration> {
        let report = self.report.as_ref().filter(|r| r.status == status)?;
        let deadline = report.present_after.or(report.focus_until)?;
        (now < deadline).then(|| Duration::from_secs_f64(deadline - now))
    }

    pub(super) fn repeat_error(&mut self) {
        // Native adapters suppress an update with an unchanged label and priority.
        self.error_revision = self.error_revision.wrapping_add(1);
    }

    fn node_id(&self, ui: &egui::Ui, is_error: bool) -> egui::Id {
        let revision = if is_error {
            self.error_revision
        } else {
            self.status_revision
        };
        ui.scope_id()
            .with(("archive-status-announcement", is_error, revision))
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
        if error.is_some() {
            self.search = None;
        }
        let delay = self.search_delay(now, job, status);
        if let Some(delay) = delay {
            ui.ctx().request_repaint_after(delay);
        }
        ui.interact(
            egui::Rect::from_min_size(ui.min_rect().min, egui::Vec2::ZERO),
            id,
            egui::Sense::hover(),
        );
        if error.is_some()
            || quiet
            || job.is_some()
            || self.report.as_ref().is_some_and(|r| r.status != status)
        {
            self.report = None;
        }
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
                    if !quiet
                        && delay.is_none()
                        && self
                            .report
                            .as_mut()
                            .is_none_or(|report| report.publish(now))
                    {
                        node.set_live(Live::Polite);
                    }
                }
            }
            next_sample
        });
        if next_sample.is_none() {
            self.report = None;
        }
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
    fn a_search_pause_only_applies_to_the_latest_filter_and_its_own_result() {
        let earlier = Ticket {
            generation: 1,
            request: 1,
        };
        let current = Ticket {
            generation: 1,
            request: 2,
        };
        let other_document = Ticket {
            generation: 2,
            request: 2,
        };
        let mut announcement = StatusAnnouncement::default();
        announcement.search_edited(earlier, 0.0);
        announcement.search_edited(current, 0.25);
        announcement.search_finished(current, "4 visible rows");
        announcement.search_finished(earlier, "0 visible rows");
        assert!(
            announcement
                .search_delay(0.4, None, "4 visible rows")
                .is_some()
        );
        assert_eq!(announcement.search_delay(0.41, None, "Saved"), None);
        assert_eq!(
            announcement.search_delay(0.42, None, "4 visible rows"),
            None
        );
        announcement.search_edited(current, 1.0);
        assert_eq!(
            announcement.search_delay(1.1, Some(other_document), "Opening"),
            None
        );
    }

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
