//! Whether the place can take a new archive in parts. A WIM is one file
//! before it is cut, so its disk needs room for that file and one part, and
//! has to allow a file of that size. The core knows this before anything is
//! written, and the page Save says it as soon as there is a place. The
//! question runs on a thread of its own: a folder can be on a slow share.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use arcforge_core::archive::{
    ArchiveError, CancellationToken, CreateOptions, NewArchiveInputs, StreamLimits, check_creation,
};

use crate::native_path;

/// What the answer depends on.
pub(super) struct Question {
    pub inputs: Arc<NewArchiveInputs>,
    pub folder: PathBuf,
    pub extension: String,
    pub options: CreateOptions,
    pub encrypted: bool,
}

impl PartialEq for Question {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inputs, &other.inputs)
            && self.folder == other.folder
            && self.extension == other.extension
            && self.options == other.options
            && self.encrypted == other.encrypted
    }
}

impl Question {
    fn answer(&self, cancel: &CancellationToken) -> Option<String> {
        // Whether the real name is taken is another question.
        let name = format!("Room for parts {}.{}", std::process::id(), self.extension);
        let found = check_creation(
            &self.inputs,
            &self.folder.join(name),
            &self.options,
            self.encrypted,
            &StreamLimits::user_started(),
            cancel,
        );
        match found {
            Err(
                error @ (ArchiveError::InsufficientSpace { .. }
                | ArchiveError::InvalidDestination(_)),
            ) => Some(native_path::archive_error(&error)),
            // Create says the rest. A folder may still need access.
            _ => None,
        }
    }
}

/// A question and its answer. Dropping it stops the thread.
pub(super) struct Room {
    question: Arc<Question>,
    cancel: CancellationToken,
    waiting: Option<mpsc::Receiver<Option<String>>>,
    reason: Option<String>,
}

impl Drop for Room {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Room {
    pub(super) fn ask(question: Question, context: &egui::Context) -> Self {
        let question = Arc::new(question);
        let cancel = CancellationToken::new();
        let (reply, answer) = mpsc::channel();
        let (asked, stop, repaint) = (question.clone(), cancel.clone(), context.clone());
        // Without a thread Create still gives the reason.
        let _ = std::thread::Builder::new()
            .name("arcforge-room".into())
            .spawn(move || {
                if reply.send(asked.answer(&stop)).is_ok() {
                    repaint.request_repaint();
                }
            });
        Self {
            question,
            cancel,
            waiting: Some(answer),
            reason: None,
        }
    }

    pub(super) fn answers(&self, question: &Question) -> bool {
        *self.question == *question
    }

    pub(super) fn poll(&mut self) {
        let Some(answer) = &self.waiting else { return };
        match answer.try_recv() {
            Ok(reason) => self.reason = reason,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.waiting = None;
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Why the place cannot take it.
    pub(super) fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    /// Wait for the answer, in a test that steps the workspace.
    #[cfg(test)]
    pub(super) fn wait(&mut self) {
        if let Some(answer) = self.waiting.take() {
            self.reason = answer
                .recv_timeout(std::time::Duration::from_secs(60))
                .expect("the place is looked at");
        }
    }
}
