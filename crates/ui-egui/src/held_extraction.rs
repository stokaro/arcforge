//! An extraction that holds its decoder open while the user reviews it.
//!
//! When an extraction reads the `._` members of a solid 7z or RAR first,
//! the core keeps the files it decoded on the way, and its stream, and asks
//! for the review on the job's thread (#578). The job sends the review here
//! and waits. The workspace shows it as any extraction review, and the
//! user's answer goes back to the waiting job instead of starting a new
//! one, which would decode the archive again. Closing the review without an
//! answer drops the channel: the job ends with nothing written.
//!
//! An extraction whose settings are Ask also waits here for the choice for
//! its macOS metadata, once it found some, in any format (#1108).

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

use arcforge_core::archive::{
    AppleDoubleChoice, ArchiveError, CancellationToken, ExtractionPreview, ReviewAnswer,
};

use super::jobs::{JobProgress, Ticket, check_cancel};
use super::{ArchiveWorkspace, ExtractionState};

/// A question a job waits on.
pub(super) struct Request {
    question: Question,
    answer: SyncSender<ReviewAnswer>,
}

enum Question {
    Review(Box<ExtractionPreview>),
    /// What to do with this many `._` files among the selected entries. The
    /// answer is in the options.
    MacMetadata(u64),
}

/// The review the workspace shows for a job that waits on it.
pub(super) struct Held {
    ticket: Ticket,
    /// `None` once the review was closed without an answer: the job is
    /// ending, and the workspace waits for its result before anything else.
    answer: Option<SyncSender<ReviewAnswer>>,
}

impl Held {
    /// Whether the job still waits for the answer.
    pub(super) fn waiting(&self) -> bool {
        self.answer.is_some()
    }
}

/// Send `preview` to the workspace and wait for the answer, on the job's
/// thread. Cancel, or a review closed without an answer, ends the job.
pub(super) fn review(
    preview: ExtractionPreview,
    cancel: &CancellationToken,
    progress: &(dyn Fn(JobProgress) + Send + Sync),
) -> Result<ReviewAnswer, ArchiveError> {
    ask(Question::Review(Box::new(preview)), cancel, progress)
}

/// Ask what to do with `count` `._` files, as [`review`] does.
pub(super) fn choose_mac_metadata(
    count: u64,
    cancel: &CancellationToken,
    progress: &(dyn Fn(JobProgress) + Send + Sync),
) -> Result<AppleDoubleChoice, ArchiveError> {
    match ask(Question::MacMetadata(count), cancel, progress)? {
        ReviewAnswer::Extract(options) | ReviewAnswer::Review(options) => Ok(options.apple_double),
    }
}

fn ask(
    question: Question,
    cancel: &CancellationToken,
    progress: &(dyn Fn(JobProgress) + Send + Sync),
) -> Result<ReviewAnswer, ArchiveError> {
    check_cancel(cancel)?;
    let (answer, incoming) = mpsc::sync_channel(1);
    progress(JobProgress::ExtractionReview(Box::new(Request {
        question,
        answer,
    })));
    wait(&incoming, cancel)
}

#[cfg(test)]
pub(super) fn pending_review(
    preview: ExtractionPreview,
    answer: SyncSender<ReviewAnswer>,
) -> JobProgress {
    JobProgress::ExtractionReview(Box::new(Request {
        question: Question::Review(Box::new(preview)),
        answer,
    }))
}

fn wait(
    incoming: &Receiver<ReviewAnswer>,
    cancel: &CancellationToken,
) -> Result<ReviewAnswer, ArchiveError> {
    const POLL: Duration = Duration::from_millis(100);
    loop {
        check_cancel(cancel)?;
        match incoming.recv_timeout(POLL) {
            Ok(answer) => {
                check_cancel(cancel)?;
                return Ok(answer);
            }
            Err(RecvTimeoutError::Disconnected) => return Err(ArchiveError::Cancelled),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

impl ArchiveWorkspace {
    /// Show the review a job waits on, as the review of a finished check.
    pub(super) fn receive_extraction_review(&mut self, ticket: Ticket, request: Request) {
        // Anything else drops the request, and the job ends: a Cancel
        // requested before the review came is answered as a cancel.
        if self.extraction_ticket() != Some(ticket)
            || !matches!(
                self.extraction.state,
                ExtractionState::Running {
                    cancel_requested: false,
                    ..
                }
            )
            || self.extraction.request.is_none()
            || self.extraction.held.is_some()
        {
            return;
        }
        self.extraction.held = Some(Held {
            ticket,
            answer: Some(request.answer),
        });
        match request.question {
            Question::Review(preview) => self.apply_extraction_preview(*preview),
            Question::MacMetadata(count) => self.ask_mac_metadata(count),
        }
    }

    /// Give the waiting job the kept request's options: extract with them,
    /// or check again when `check`. Returns whether the job took them.
    pub(super) fn answer_held_extraction(&mut self, check: bool) -> bool {
        let Some(held) = &self.extraction.held else {
            return false;
        };
        let (Some(request), Some(answer)) = (&self.extraction.request, &held.answer) else {
            return false;
        };
        if self.extraction_ticket() != Some(held.ticket)
            || (!self.extraction.background_review
                && self
                    .document
                    .as_ref()
                    .is_none_or(|document| !Arc::ptr_eq(document, &request.document)))
        {
            self.release_held_extraction();
            return false;
        }
        let options = request.options.clone();
        let checking_metadata = check && options.preserve_metadata;
        let response = if check {
            ReviewAnswer::Review(options)
        } else {
            ReviewAnswer::Extract(options)
        };
        let accepted = match self.extraction.job {
            Some((id, _)) => self
                .operations
                .queue
                .as_mut()
                .is_some_and(|queue| queue.answer_review(id, answer.clone(), response)),
            None => answer.send(response).is_ok(),
        };
        if !accepted {
            self.release_held_extraction();
            return false;
        }
        self.extraction.held = None;
        self.extraction_answered(check);
        self.status = if checking_metadata {
            "Preparing the extraction review…"
        } else if check {
            "Checking which items already exist…"
        } else {
            "Checking extraction names and destination…"
        }
        .into();
        self.error = None;
        self.begin_extraction_progress(check);
        true
    }

    /// Close the held review without an answer: the job ends, canceled,
    /// with nothing written and its stage removed. The workspace waits for
    /// its result, as for any canceled file operation.
    pub(super) fn release_held_extraction(&mut self) {
        let Some(held) = &mut self.extraction.held else {
            return;
        };
        if held.answer.take().is_none() {
            return;
        }
        match self.extraction.job {
            Some((id, ticket)) if ticket == held.ticket => self.cancel_operation(id),
            _ => self.extraction.held = None,
        }
    }

    /// Whether `ticket`'s result is that of a job whose review was closed,
    /// which has nothing more to show. Its review is gone in any case.
    pub(super) fn end_held_extraction(&mut self, ticket: Ticket) -> bool {
        match &self.extraction.held {
            Some(held) if held.ticket == ticket => {
                let released = !held.waiting();
                self.extraction.held = None;
                released
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_job_waits_for_the_answer_and_ends_when_the_review_closes() {
        let cancel = CancellationToken::new();
        let (answer, incoming) = mpsc::sync_channel(1);
        let options = arcforge_core::archive::ExtractionOptions::default();
        answer.send(ReviewAnswer::Extract(options.clone())).unwrap();
        assert_eq!(
            wait(&incoming, &cancel).unwrap(),
            ReviewAnswer::Extract(options)
        );
        drop(answer);
        assert_eq!(wait(&incoming, &cancel), Err(ArchiveError::Cancelled));
        let (_answer, incoming) = mpsc::sync_channel(1);
        cancel.cancel();
        assert_eq!(wait(&incoming, &cancel), Err(ArchiveError::Cancelled));
    }
}
