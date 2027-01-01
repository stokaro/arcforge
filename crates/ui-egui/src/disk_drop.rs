//! Choose how to handle an archive dropped into an editable document.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::Duration;

use arcforge_core::archive::source::{TraversalBudget, TraversalLimits};
use arcforge_core::archive::{ArchiveLimits, CancellationToken, builtin_registry, escape_display};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{ArchiveWorkspace, PickerRepaint, archive_label};

const DROP_INSTRUCTION: &str = "Choose how to handle the dropped archive.";

pub(super) struct DropChoice {
    path: PathBuf,
    generation: u64,
    alert: Option<(NativeAlertFuture, Waker)>,
}

/// Inspect a single drop on the worker. Extension hints also let a damaged
/// archive go through Open's recovery flow. Detect ordinary archives without
/// names using the providers' bounded read path.
pub(super) fn looks_like_archive(path: &Path, cancel: &CancellationToken) -> bool {
    if super::filesystem::archive_extension(path) {
        return std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file());
    }
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 1 << 20,
            max_decoded_bytes: 1 << 20,
            time_limit: Duration::from_secs(2),
            ..TraversalLimits::default()
        },
        cancel,
    );
    builtin_registry()
        .detect(path, &budget, &ArchiveLimits::default())
        .is_ok_and(|detection| {
            detection.default.is_some()
                || detection
                    .interpretations
                    .iter()
                    .any(|item| item.is_whole(detection.length))
        })
}

impl ArchiveWorkspace {
    pub(super) fn handle_disk_drop(&mut self, sources: Vec<PathBuf>, context: &egui::Context) {
        self.deferred_disk_drop = None;
        if sources.is_empty() {
            return;
        }
        if self.collect_dropped(sources.clone()) {
            self.forget_drop_bar_pointer();
            return;
        }
        if self.drop_on_drop_bar(&sources, context) {
            return;
        }
        if !self.workspace_idle() {
            // Nothing dims a drop target while an entry opens as an archive.
            self.refuse_during_nested_open();
            return;
        }
        // A sort or filter can temporarily disable Add in an editable
        // document. Wait for its reply before deciding what actions to show.
        if self.blocks_selection && self.document.is_some() {
            self.deferred_disk_drop = Some((self.generation, sources));
            return;
        }
        // Some window backends supply paths without coordinates. Use the
        // open folder wherever the drop lands, as in the existing Add flow.
        if self.can_add() {
            // A document is added as the file it is, without a question.
            let check = !matches!(sources.as_slice(), [path] if self.is_document(path));
            self.plan_dropped_inputs(sources, check, context);
        } else if let [path] = sources.as_slice() {
            self.open_from_outside(path.clone(), context);
        } else {
            self.error = Some("Drop one archive at a time.".into());
        }
    }

    pub(super) fn resume_disk_drop(&mut self, context: &egui::Context) {
        if self.deferred_disk_drop.is_some()
            && !self.blocks_selection
            && self.workspace_idle()
            && let Some((generation, sources)) = self.deferred_disk_drop.take()
            && generation == self.generation
        {
            self.handle_disk_drop(sources, context);
        }
    }

    pub(super) fn ask_disk_drop(&mut self, path: PathBuf) {
        self.status = DROP_INSTRUCTION.into();
        self.drop_choice = Some(DropChoice {
            path,
            generation: self.generation,
            alert: None,
        });
    }

    fn take_drop_choice(&mut self) -> Option<DropChoice> {
        // On Mac, opening the file can first prompt to save the current
        // document. Canceling that second sheet must not leave the first
        // question in the status bar or erase a newer message.
        #[cfg(target_os = "macos")]
        if self.status == DROP_INSTRUCTION {
            self.status.clear();
        }
        self.drop_choice.take()
    }

    pub(super) fn service_drop_choice<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(choice) = &mut self.drop_choice else {
            return;
        };
        let Some(document) = &self.document else {
            let _ = self.take_drop_choice();
            return;
        };
        if choice.alert.is_none() {
            let alert = NativeAlert {
                question: format!(
                    "What would you like to do with “{}”?",
                    archive_label(&choice.path)
                ),
                detail: format!(
                    "Open it in this window or add it as a file to “{}”.",
                    archive_label(document.snapshot.path())
                ),
                details: None,
                actions: vec![
                    AlertAction {
                        label: "Open Archive".into(),
                        access_key: 'O',
                    },
                    AlertAction {
                        label: "Add to Archive".into(),
                        access_key: 'A',
                    },
                ],
                loses_data: false,
                destructive: None,
                document_close: false,
                kind: AlertKind::Question,
                dismiss: Dismiss::Cancel,
                appearance: self.appearance,
                close_requested: None,
            };
            let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                let _ = self.take_drop_choice();
                self.error = Some("Could not ask how to handle the dropped archive.".into());
                return;
            };
            choice.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut choice.alert else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        let Some(choice) = self
            .take_drop_choice()
            .filter(|choice| choice.generation == self.generation)
        else {
            return;
        };
        // Open can queue the unsaved-changes alert after the host has
        // already serviced transitions in this frame.
        context.request_repaint();
        match answer {
            NativeAlertAnswer::Action(0) => self.open(choice.path, context),
            NativeAlertAnswer::Action(1) => self.add_dropped_inputs(vec![choice.path], context),
            NativeAlertAnswer::Unavailable(reason) => {
                self.error = Some(escape_display(&format!(
                    "Could not ask how to handle the dropped archive. {reason}"
                )));
            }
            NativeAlertAnswer::Action(_) | NativeAlertAnswer::Cancel => {
                self.status = "Drop canceled.".into();
            }
        }
    }
}
