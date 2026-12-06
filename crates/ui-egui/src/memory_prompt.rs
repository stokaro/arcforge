//! Ask before a decoder takes more memory than is available
//! ([decision](../../../docs/decisions/decoder-memory.md)).
//!
//! Work the user starts has no fixed memory bound: a decoder takes what the
//! data needs, its dictionary, window or decoded header. When that is more
//! than the physical memory available, the work stops before it decodes or
//! writes anything, and the desktop asks once, in the platform's alert,
//! naming the amount. A RAR dictionary over 4 GiB is asked about the same
//! way even when the memory is there, as RAR reads one only when allowed.
//! Continue lets decoders take that much for the rest of the run and
//! repeats the work; a later need of as much or less is not asked about
//! again. Opening an archive asks in its own open-failure alert with Open
//! Anyway.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::memory::{confirm, memory_label};
use arcforge_core::archive::{ArchiveError, MemoryLimit, escape_display};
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
}

/// The memory a job's result says it needs and the bound it passed, when
/// the job stopped for it before writing anything and the user can allow
/// it: an error, or an extraction that created and wrote nothing, past the
/// memory available or past what RAR reads without asking.
pub(super) fn needed(result: &Result<Completed, ArchiveError>) -> Option<(u64, MemoryLimit)> {
    let error = match result {
        Err(error) => error,
        Ok(Completed::Extraction(report))
            if !report.destination_created && report.files_written == 0 =>
        {
            report.error.as_ref()?
        }
        Ok(_) => return None,
    };
    match error {
        ArchiveError::MemoryNeeded {
            needed,
            limit: limit @ (MemoryLimit::Available { .. } | MemoryLimit::Unasked { .. }),
        } => Some((*needed, *limit)),
        _ => None,
    }
}

/// What the alert says and its one action, in the platform's
/// capitalization: title case on macOS and GNOME, sentence case on Windows.
fn alert(
    needed: u64,
    limit: MemoryLimit,
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    let detail = match limit {
        MemoryLimit::Unasked { bytes } => format!(
            "Decoding this archive needs {} of memory for its dictionary. Like RAR, ArcForge takes more than {} for a dictionary only when you allow it. Nothing has been decoded or written yet.",
            memory_label(needed),
            memory_label(bytes)
        ),
        MemoryLimit::Available { bytes }
        | MemoryLimit::Allowed { bytes }
        | MemoryLimit::Background { bytes } => format!(
            "Decoding this archive needs {} of memory for its dictionary, window or header, and {} is available now. ArcForge can go on; the computer may then move memory to disk and slow down. Nothing has been decoded or written yet.",
            memory_label(needed),
            memory_label(bytes)
        ),
    };
    NativeAlert {
        question: format!("Allow ArcForge to use {} of memory?", memory_label(needed)),
        detail,
        details: None,
        actions: vec![AlertAction {
            label: "Continue".into(),
            access_key: 'C',
        }],
        loses_data: false,
        destructive: None,
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

impl ArchiveWorkspace {
    /// Ask whether the work that stopped for `needed` bytes of memory, past
    /// `limit`, may take them, then repeat it with `resume`.
    pub(super) fn ask_memory(&mut self, needed: u64, limit: MemoryLimit, resume: Resume) {
        let Some(document) = self.document.clone() else {
            return;
        };
        self.status = format!("Decoding needs {} of memory.", memory_label(needed));
        self.memory_prompt = Some(MemoryPrompt {
            needed,
            limit,
            document,
            resume,
            alert: None,
        });
    }

    /// Whether the memory alert is waiting or on screen.
    pub(super) fn memory_prompt_on_screen(&self) -> bool {
        self.memory_prompt.is_some()
    }

    pub(super) fn service_memory_prompt<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(prompt) = &mut self.memory_prompt else {
            return;
        };
        // The work belongs to the document that was open; closing it or
        // opening another drops the question.
        if !self
            .document
            .as_ref()
            .is_some_and(|document| Arc::ptr_eq(document, &prompt.document))
        {
            self.memory_prompt = None;
            return;
        }
        if prompt.alert.is_none() {
            let alert = alert(prompt.needed, prompt.limit, self.appearance);
            let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                self.memory_prompt = None;
                self.error = Some("Could not ask whether ArcForge may use more memory.".into());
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
        match answer {
            NativeAlertAnswer::Action(0) => {
                confirm(prompt.needed);
                self.error = None;
                self.resume(&prompt.document, prompt.resume, context);
            }
            NativeAlertAnswer::Unavailable(reason) => {
                self.error = Some(escape_display(&format!(
                    "Could not ask whether ArcForge may use more memory. {reason}"
                )));
            }
            NativeAlertAnswer::Action(_) | NativeAlertAnswer::Cancel => {
                self.status = format!(
                    "Nothing was decoded: it needs {} of memory.",
                    memory_label(prompt.needed)
                );
            }
        }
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
