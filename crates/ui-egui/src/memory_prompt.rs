//! Ask before a decoder takes more memory than is available
//! ([decision](../../../docs/decisions/decoder-memory.md)).
//!
//! Work the user starts has no fixed memory bound: a decoder takes what the
//! data needs, its dictionary, window or decoded header. When that is more
//! than the physical memory available, or more than 256 MiB when the memory
//! available cannot be measured, the work stops before it writes anything
//! and the desktop asks, in the platform's alert, naming the amount. A RAR
//! dictionary over 4 GiB is asked about the same way even when the memory
//! is there, as RAR reads one only when allowed. Continue lets the
//! document's decoders take that much while it stays open and repeats the
//! work; a later need of as much or less in the same document is not asked
//! about again, and no other document has the agreement. Opening an
//! archive asks in its own open-failure alert with Open Anyway, and the
//! document that opens keeps that agreement.
//!
//! An extraction that stops for memory before writing anything shows no
//! report while the alert asks: Continue extracts again, and Cancel closes
//! the extraction sheet with the amount on the status line. Work that
//! stops for memory after it wrote something, as when a later part of a
//! stream needs more than the walk before it could see, reports the
//! refusal with the amount in the extraction report and keeps what it
//! wrote, as any failed extraction does, rather than asking: the alert's
//! promise that nothing was written would not hold.
//!
//! A drag out of the window cannot wait for an answer (#1065). A file that
//! needs more fails, and the alert asks once the drag has ended: Allow keeps
//! the agreement with the document, and the user drags the file again.
//!
//! One alert asks at a time. Operations run beside the window (#46), so a
//! second question can come while one is on screen: it waits for its turn
//! rather than replacing it, and its work waits with it.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::memory::{memory_label, memory_labels};
use arcforge_core::archive::{ArchiveError, ExtractionReport, MemoryLimit, escape_display};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::{Completed, PreparedDocument};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::password_prompt::Resume;
use super::{ArchiveWorkspace, PickerRepaint};

/// Work that stopped for memory, waiting for the user's answer.
pub(super) struct MemoryPrompt {
    needed: u64,
    limit: MemoryLimit,
    document: Arc<PreparedDocument>,
    resume: Resume,
    alert: Option<(NativeAlertFuture, Waker)>,
    /// The job that asked ended while its alert was on screen. The alert
    /// stays until the user answers it, so that no second one opens over
    /// it, and the answer then changes nothing.
    ended: bool,
}

/// The memory a job's result says it needs and the bound it passed, when
/// the job stopped for it before writing anything and the user can allow
/// it: an error, or an extraction that created and wrote nothing, not even
/// part of a file, past the memory available, past what ArcForge takes
/// without measuring, or past what RAR reads without asking.
pub(super) fn needed(result: &Result<Completed, ArchiveError>) -> Option<(u64, MemoryLimit)> {
    let error = match result {
        Err(error) => error,
        Ok(Completed::Extraction(report)) if wrote_nothing(report) => report.error.as_ref()?,
        Ok(_) => return None,
    };
    match *error {
        ArchiveError::MemoryNeeded { needed, limit } if limit.asks() => Some((needed, limit)),
        _ => None,
    }
}

/// The extraction left the destination as it was.
fn wrote_nothing(report: &ExtractionReport) -> bool {
    !report.destination_created
        && report.files_written == 0
        && report.links_created == 0
        && report.directories_created == 0
        && report.bytes_written == 0
        && report.incomplete.is_none()
}

/// What the alert says and its one action, in the platform's
/// capitalization: title case on macOS and GNOME, sentence case on Windows.
pub(super) fn alert(
    needed: u64,
    limit: MemoryLimit,
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    question(
        needed,
        format!("{} Nothing has been written yet.", reason(needed, limit)),
        AlertAction {
            label: "Continue".into(),
            access_key: 'C',
        },
        appearance,
    )
}

/// The question about the item `name`, which was dragged out.
fn drop_alert(
    name: &str,
    needed: u64,
    limit: MemoryLimit,
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    question(
        needed,
        format!(
            "{} was not copied. {} After you allow it, drag again what was not copied.",
            item_label(name),
            reason(needed, limit)
        ),
        AlertAction {
            label: "Allow".into(),
            access_key: 'A',
        },
        appearance,
    )
}

/// Why the item `name` was not copied, and how to allow the memory where
/// nothing asks.
pub(super) fn drop_message(name: &str, needed: u64, limit: MemoryLimit) -> String {
    format!(
        "{} was not copied: {}. Use Extract to allow it, then drag the item again.",
        item_label(name),
        ArchiveError::MemoryNeeded { needed, limit }
    )
}

fn item_label(name: &str) -> String {
    format!(
        "“{}”",
        super::native_path::bounded_label(&escape_display(name))
    )
}

/// Why decoding needs the user's word.
fn reason(needed: u64, limit: MemoryLimit) -> String {
    let (need, bound) = memory_labels(needed, limit.bytes());
    match limit {
        MemoryLimit::Unasked { .. } => format!(
            "Decoding this archive needs {need} of memory for its dictionary. Like RAR, ArcForge takes more than {bound} for a dictionary only when you allow it."
        ),
        MemoryLimit::Unmeasured { .. } => format!(
            "Decoding this archive needs {} of memory for its dictionary, window or header, and ArcForge could not measure the memory available. ArcForge can go on; the computer may then move memory to disk and slow down.",
            memory_label(needed)
        ),
        MemoryLimit::Available { .. }
        | MemoryLimit::Allowed { .. }
        | MemoryLimit::Background { .. } => format!(
            "Decoding this archive needs {need} of memory for its dictionary, window or header, and {bound} is available now. ArcForge can go on; the computer may then move memory to disk and slow down."
        ),
    }
}

fn question(
    needed: u64,
    detail: String,
    action: AlertAction,
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    NativeAlert {
        question: format!("Allow ArcForge to use {} of memory?", memory_label(needed)),
        detail,
        details: None,
        actions: vec![action],
        loses_data: false,
        destructive: None,
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

impl MemoryPrompt {
    fn alert(&self, appearance: arcforge_core::settings::Appearance) -> NativeAlert {
        match &self.resume {
            Resume::Drag(name) => drop_alert(name, self.needed, self.limit, appearance),
            _ => alert(self.needed, self.limit, appearance),
        }
    }
}

impl ArchiveWorkspace {
    /// Ask about a dropped item that was not copied for want of memory, or
    /// report it. A question that is still open covers a smaller need, and
    /// only the `first` refusal of a drag asks.
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    pub(super) fn ask_memory_for_drop(
        &mut self,
        refusal: super::moving::outbound::MemoryRefusal,
        first: bool,
    ) {
        let covered = self
            .memory_prompt
            .iter()
            .chain(&self.memory_questions)
            .any(|prompt| {
                matches!(prompt.resume, Resume::Drag(_))
                    && Arc::ptr_eq(&prompt.document, &refusal.document)
                    && prompt.needed >= refusal.needed
            });
        if covered {
            return;
        }
        let open = self
            .document
            .as_ref()
            .is_some_and(|document| Arc::ptr_eq(document, &refusal.document));
        let agreed = refusal
            .document
            .agreed_memory()
            .is_some_and(|agreed| agreed >= refusal.needed);
        if first && open && !agreed && refusal.limit.asks() {
            self.ask_memory_for(
                refusal.document,
                refusal.needed,
                refusal.limit,
                Resume::Drag(refusal.name),
            );
        } else {
            self.add_error(&refusal.message);
        }
    }

    /// Show `message` after an error that is already shown.
    fn add_error(&mut self, message: &str) {
        match &mut self.error {
            Some(error) => {
                error.push('\n');
                error.push_str(message);
            }
            None => self.error = Some(message.to_owned()),
        }
    }

    /// Ask whether the work that stopped for `needed` bytes of memory, past
    /// `limit`, may take them, then repeat it with `resume`.
    pub(super) fn ask_memory(&mut self, needed: u64, limit: MemoryLimit, resume: Resume) {
        let Some(document) = self.document.clone() else {
            return;
        };
        self.ask_memory_for(document, needed, limit, resume);
    }

    /// Ask for `document`, which a queued operation reads (#46). The
    /// question is dropped with the document, as the open one's is. It
    /// waits for the question before it, if one is asked.
    pub(super) fn ask_memory_for(
        &mut self,
        document: Arc<PreparedDocument>,
        needed: u64,
        limit: MemoryLimit,
        resume: Resume,
    ) {
        let prompt = MemoryPrompt {
            needed,
            limit,
            document,
            resume,
            alert: None,
            ended: false,
        };
        if self.memory_prompt.is_some() {
            self.memory_questions.push_back(prompt);
            return;
        }
        self.status = format!("Decoding needs {} of memory.", memory_label(needed));
        self.memory_prompt = Some(prompt);
    }

    /// Whether a memory alert is waiting or on screen.
    pub(super) fn memory_prompt_on_screen(&self) -> bool {
        self.memory_prompt.is_some() || !self.memory_questions.is_empty()
    }

    /// Job `id` ended or stopped: its waiting question goes. One on screen
    /// stays until it is answered, as a native alert cannot be taken back,
    /// and its answer is then ignored.
    pub(super) fn forget_memory_question(&mut self, id: arcforge_core::jobs::JobId) {
        let of_job = |prompt: &MemoryPrompt| matches!(prompt.resume, Resume::Job(job) if job == id);
        if let Some(prompt) = self.memory_prompt.as_mut().filter(|prompt| of_job(prompt)) {
            if prompt.alert.is_some() {
                prompt.ended = true;
            } else {
                self.memory_prompt = None;
            }
        }
        self.memory_questions.retain(|prompt| !of_job(prompt));
    }

    /// The memory alert once it is on screen, for the capture's observers.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_memory_alert(&self) -> Option<NativeAlert> {
        let prompt = self
            .memory_prompt
            .as_ref()
            .filter(|prompt| prompt.alert.is_some())?;
        Some(prompt.alert(self.appearance))
    }

    /// A lost document or a failed alert gives us no user decision. Record
    /// the decoder's original refusal in Activity. Only Cancel means canceled.
    fn fail_unanswered_memory_job(&mut self, prompt: &MemoryPrompt) {
        if let Resume::Drag(name) = &prompt.resume {
            self.add_error(&drop_message(name, prompt.needed, prompt.limit));
        }
        if !prompt.ended
            && let Resume::Job(id) = prompt.resume
        {
            self.end_waiting_operation(
                id,
                ArchiveError::MemoryNeeded {
                    needed: prompt.needed,
                    limit: prompt.limit,
                },
            );
            self.status = format!(
                "Nothing was written: decoding needs {} of memory.",
                memory_label(prompt.needed)
            );
        }
    }

    pub(super) fn service_memory_prompt<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        // The next question takes its turn once the one before it ended.
        if self.memory_prompt.is_none()
            && let Some(next) = self.memory_questions.pop_front()
        {
            self.status = format!("Decoding needs {} of memory.", memory_label(next.needed));
            self.memory_prompt = Some(next);
        }
        let Some(prompt) = &mut self.memory_prompt else {
            return;
        };
        // The work belongs to the document that was open; closing it or
        // opening another drops the question. An operation that waited on
        // it ends with the reason: the user did not cancel it.
        if !self
            .document
            .as_ref()
            .is_some_and(|document| Arc::ptr_eq(document, &prompt.document))
        {
            if let Some(prompt) = self.memory_prompt.take() {
                self.fail_unanswered_memory_job(&prompt);
            }
            context.request_repaint();
            return;
        }
        if prompt.alert.is_none() {
            let alert = prompt.alert(self.appearance);
            let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                let dragged = matches!(prompt.resume, Resume::Drag(_));
                if let Some(prompt) = self.memory_prompt.take() {
                    self.fail_unanswered_memory_job(&prompt);
                }
                self.could_not_ask_memory(dragged, "");
                return;
            };
            prompt.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut prompt.alert else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        let Some(prompt) = self.memory_prompt.take() else {
            return;
        };
        context.request_repaint();
        if prompt.ended {
            return;
        }
        match answer {
            NativeAlertAnswer::Action(0) => {
                // The agreement belongs to this document: its edits keep
                // it, and the next file opened starts without it.
                prompt.document.agree_memory(Some(prompt.needed));
                // Other items of a drag can have failed for other reasons.
                if !matches!(prompt.resume, Resume::Drag(_)) {
                    self.error = None;
                }
                self.resume(&prompt.document, prompt.resume, context);
            }
            NativeAlertAnswer::Unavailable(reason) => {
                self.fail_unanswered_memory_job(&prompt);
                let dragged = matches!(prompt.resume, Resume::Drag(_));
                self.could_not_ask_memory(dragged, &reason);
            }
            NativeAlertAnswer::Action(_) | NativeAlertAnswer::Cancel => {
                if let Resume::Job(id) = prompt.resume {
                    self.drop_operation(id);
                }
                let what = match &prompt.resume {
                    Resume::Drag(name) => format!("{} was not copied", item_label(name)),
                    _ => "Nothing was written".into(),
                };
                self.status = format!(
                    "{what}: decoding needs {} of memory.",
                    memory_label(prompt.needed)
                );
            }
        }
    }

    /// After a drag the messages about its other items stay.
    fn could_not_ask_memory(&mut self, dragged: bool, reason: &str) {
        let message = format!("Could not ask whether ArcForge may use more memory. {reason}");
        if !dragged {
            self.error = None;
        }
        self.add_error(escape_display(&message).trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn only_work_that_stopped_for_available_memory_asks() {
        let available = |needed, bytes| {
            Err(ArchiveError::MemoryNeeded {
                needed,
                limit: MemoryLimit::Available { bytes },
            })
        };
        assert_eq!(
            needed(&available(2 * GIB, GIB)),
            Some((2 * GIB, MemoryLimit::Available { bytes: GIB }))
        );
        // RAR's dictionary past what it reads without asking asks too.
        let unasked = MemoryLimit::Unasked { bytes: 4 * GIB };
        assert_eq!(
            needed(&Err(ArchiveError::MemoryNeeded {
                needed: 5 * GIB,
                limit: unasked,
            })),
            Some((5 * GIB, unasked))
        );
        // Memory that could not be measured asks too.
        assert_eq!(
            needed(&Err(ArchiveError::MemoryNeeded {
                needed: 2 * GIB,
                limit: MemoryLimit::Unmeasured { bytes: GIB / 4 },
            })),
            Some((2 * GIB, MemoryLimit::Unmeasured { bytes: GIB / 4 }))
        );
        // The user's own bound and background work do not ask.
        assert_eq!(
            needed(&Err(ArchiveError::MemoryNeeded {
                needed: 2 * GIB,
                limit: MemoryLimit::Background { bytes: GIB },
            })),
            None
        );
        assert_eq!(needed(&Err(ArchiveError::Cancelled)), None);
    }

    #[test]
    fn the_alert_names_the_amount_needed_and_available() {
        let alert = alert(
            3 * GIB / 2,
            MemoryLimit::Available { bytes: GIB },
            arcforge_core::settings::Appearance::default(),
        );
        assert_eq!(alert.question, "Allow ArcForge to use 1.5 GiB of memory?");
        assert!(
            alert.detail.contains("needs 1.5 GiB of memory"),
            "{}",
            alert.detail
        );
        assert!(
            alert.detail.contains("1 GiB is available now"),
            "{}",
            alert.detail
        );
        assert_eq!(alert.actions.len(), 1);
        assert_eq!(alert.dismiss, Dismiss::Cancel);
        let unmeasured = super::alert(
            3 * GIB / 2,
            MemoryLimit::Unmeasured { bytes: GIB / 4 },
            arcforge_core::settings::Appearance::default(),
        );
        assert!(
            unmeasured
                .detail
                .contains("could not measure the memory available"),
            "{}",
            unmeasured.detail
        );
    }

    /// An extraction that stopped for memory after it wrote part of a
    /// file, as when a later part of a stream needs more, does not ask:
    /// the alert says nothing has been written.
    #[test]
    fn an_extraction_that_wrote_anything_does_not_ask() {
        let report = |bytes_written, incomplete: bool| {
            Ok(Completed::Extraction(Box::new(ExtractionReport {
                destination: "existing".into(),
                destination_created: false,
                status: arcforge_core::archive::ExtractionStatus::Failed,
                entries_planned: 1,
                completed_entries: Vec::new(),
                files_written: 0,
                links_created: 0,
                directories_created: 0,
                directories_merged: 0,
                replaced: Vec::new(),
                kept_both: Vec::new(),
                changed_names: Vec::new(),
                guessed_names: Vec::new(),
                relative_paths: 0,
                relative_links: 0,
                outputs: Vec::new(),
                #[cfg(target_os = "macos")]
                retained: None,
                skipped: Vec::new(),
                damage: None,
                archive_damage: None,
                contents_in_doubt: false,
                bytes_written,
                crc32_verified: false,
                incomplete: incomplete.then(|| arcforge_core::archive::IncompleteExtractionEntry {
                    entry_id: 0,
                    path: "long.txt".into(),
                    bytes_written,
                    replacing: false,
                }),
                error: Some(ArchiveError::MemoryNeeded {
                    needed: 2 * GIB,
                    limit: MemoryLimit::Available { bytes: GIB },
                }),
                download_mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
                metadata: None,
                metadata_policy: None,
                warnings: Vec::new(),
                apple_double: Vec::new(),
            })))
        };
        assert_eq!(
            needed(&report(0, false)),
            Some((2 * GIB, MemoryLimit::Available { bytes: GIB }))
        );
        assert_eq!(needed(&report(4096, false)), None);
        assert_eq!(needed(&report(0, true)), None);
    }

    #[test]
    fn the_alert_for_a_large_rar_dictionary_names_what_rar_reads_unasked() {
        let alert = alert(
            5 * GIB,
            MemoryLimit::Unasked { bytes: 4 * GIB },
            arcforge_core::settings::Appearance::default(),
        );
        assert_eq!(alert.question, "Allow ArcForge to use 5 GiB of memory?");
        assert!(
            alert
                .detail
                .contains("needs 5 GiB of memory for its dictionary"),
            "{}",
            alert.detail
        );
        assert!(
            alert
                .detail
                .contains("takes more than 4 GiB for a dictionary only when you allow it"),
            "{}",
            alert.detail
        );
        assert!(!alert.detail.contains("available now"), "{}", alert.detail);
    }
}
