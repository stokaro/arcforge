//! A question that a thread of its own answers, beside the work of the
//! worker: a folder can be on a slow share, and the store for passwords can
//! ask the user.

use std::sync::{Arc, mpsc};

use arcforge_core::archive::{ArchiveError, CancellationToken};

/// Stop between two files.
pub(super) fn check(cancel: &CancellationToken) -> Result<(), ArchiveError> {
    if cancel.is_cancelled() {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) trait Question: Send + Sync + 'static {
    type Answer: Send + 'static;
    const THREAD: &'static str;

    fn answer(&self, cancel: &CancellationToken) -> Self::Answer;
}

/// A question and its answer. Dropping it stops the thread.
pub(crate) struct Aside<Q: Question> {
    question: Arc<Q>,
    cancel: CancellationToken,
    waiting: Option<mpsc::Receiver<Q::Answer>>,
    answer: Option<Q::Answer>,
}

impl<Q: Question> Drop for Aside<Q> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl<Q: Question> Aside<Q> {
    pub(super) fn ask(question: Q, context: &egui::Context) -> Self {
        let question = Arc::new(question);
        let cancel = CancellationToken::new();
        let (reply, answer) = mpsc::channel();
        let (asked, stop, repaint) = (question.clone(), cancel.clone(), context.clone());
        // Without a thread there is no answer, and nothing waits for it.
        let _ = std::thread::Builder::new()
            .name(Q::THREAD.into())
            .spawn(move || {
                if reply.send(asked.answer(&stop)).is_ok() {
                    repaint.request_repaint();
                }
            });
        Self {
            question,
            cancel,
            waiting: Some(answer),
            answer: None,
        }
    }

    pub(super) fn question(&self) -> &Q {
        &self.question
    }

    pub(super) fn poll(&mut self) {
        let Some(answer) = &self.waiting else { return };
        match answer.try_recv() {
            Ok(answer) => self.answer = Some(answer),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.waiting = None;
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub(super) fn answer(&self) -> Option<&Q::Answer> {
        self.answer.as_ref()
    }

    pub(super) fn take(&mut self) -> Option<Q::Answer> {
        self.answer.take()
    }

    /// A question that a test answers.
    #[cfg(test)]
    pub(super) fn held(question: Q) -> (Self, mpsc::Sender<Q::Answer>) {
        let (reply, answer) = mpsc::channel();
        let held = Self {
            question: Arc::new(question),
            cancel: CancellationToken::new(),
            waiting: Some(answer),
            answer: None,
        };
        (held, reply)
    }

    /// Wait for the answer, in a test that steps the workspace.
    #[cfg(test)]
    pub(super) fn wait(&mut self) {
        if let Some(answer) = self.waiting.take() {
            self.answer = answer.recv_timeout(std::time::Duration::from_secs(60)).ok();
        }
    }
}
