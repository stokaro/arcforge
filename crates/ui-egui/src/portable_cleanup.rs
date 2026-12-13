//! Native review of verified portable metadata removals.

use std::fmt::Write as _;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{PortableCleanupPlan, escape_display};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::edits::EditAction;
use super::jobs::Task;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{Appearance, ArchiveWorkspace, PickerRepaint};

pub(super) struct CleanupReview {
    generation: u64,
    pub(super) plan: PortableCleanupPlan,
    page: usize,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl CleanupReview {
    pub(super) fn alert_open(&self) -> bool {
        self.alert.is_some()
    }

    fn page_size(scroll: bool) -> usize {
        if scroll { 256 } else { 5 }
    }

    fn pages(&self, scroll: bool) -> usize {
        (self.plan.removals.len() + self.plan.retained_candidates.len())
            .div_ceil(Self::page_size(scroll))
            .max(1)
    }

    fn can_stage(&self) -> bool {
        !self.plan.removals.is_empty()
    }

    fn native_alert(&self, appearance: Appearance, scroll: bool) -> NativeAlert {
        let count = self.plan.removals.len() as u64;
        let mut detail = if count == 0 {
            "No verified metadata artifacts can be removed.".into()
        } else {
            format!(
                "Stage removal of {}. Save applies the removals to the archive.",
                super::counted(count, "archive entry", "archive entries")
            )
        };
        if !self.plan.retained_candidates.is_empty() {
            let _ = write!(
                detail,
                " Keep {}.",
                super::counted(
                    self.plan.retained_candidates.len() as u64,
                    "unverified candidate",
                    "unverified candidates"
                )
            );
        }
        let path_label = |path: &str| {
            if scroll {
                escape_display(path)
            } else {
                super::bounded_display(path)
            }
        };
        let size = Self::page_size(scroll);
        let mut rows = String::new();
        for (verb, path, reason) in self
            .plan
            .removals
            .iter()
            .map(|item| ("Remove", item.path.as_str(), item.metadata_loss.label()))
            .chain(
                self.plan
                    .retained_candidates
                    .iter()
                    .map(|item| ("Keep", item.path.as_str(), item.reason.label().into())),
            )
            .skip(self.page * size)
            .take(size)
        {
            let _ = writeln!(rows, "{verb} · {} · {reason}", path_label(path));
        }
        rows.pop();
        let details = if rows.is_empty() {
            None
        } else if scroll {
            Some(rows)
        } else {
            let _ = write!(detail, "\n\n{rows}");
            None
        };
        let mut actions = Vec::new();
        if self.can_stage() {
            actions.push(AlertAction {
                label: "Stage Removals".into(),
                access_key: 'S',
            });
        }
        let pages = self.pages(scroll);
        if pages > 1 {
            let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
            actions.push(if self.page + 1 == pages {
                AlertAction {
                    label: "First Page".into(),
                    access_key: 'F',
                }
            } else {
                AlertAction {
                    label: "Next Page".into(),
                    access_key: 'N',
                }
            });
        }
        let alert = NativeAlert {
            question: "Portable Cleanup".into(),
            detail,
            details,
            actions,
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: if self.can_stage() {
                AlertKind::Warning
            } else {
                AlertKind::Question
            },
            dismiss: if self.can_stage() {
                Dismiss::Cancel
            } else {
                Dismiss::Ok
            },
            appearance,
        };
        #[cfg(test)]
        super::alert_inventory::record_offered(&alert, scroll);
        alert
    }
}

impl ArchiveWorkspace {
    pub(super) fn request_cleanup(&mut self, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if !self.toolbar_state().can_cleanup {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        self.submit(
            Task::PlanCleanup { document },
            true,
            "Checking metadata artifacts…",
            context,
        );
        self.edit_pending = self.current.is_some();
    }

    pub(super) fn cleanup_ready(&mut self, plan: PortableCleanupPlan) {
        self.cleanup_review = Some(CleanupReview {
            generation: self.generation,
            plan,
            page: 0,
            alert: None,
        });
        self.status = "Review the portable cleanup plan.".into();
    }

    pub(super) fn cancel_cleanup_review(&mut self) {
        if self
            .cleanup_review
            .as_ref()
            .is_some_and(|review| !review.alert_open())
        {
            self.cleanup_review = None;
            self.status = "Portable cleanup canceled.".into();
        }
    }

    pub(super) fn service_cleanup_review<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(review) = &mut self.cleanup_review else {
            return;
        };
        if review.alert.is_none() {
            let scroll = self.native_input_review.is_some();
            let presenter = if scroll {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let alert = review.native_alert(self.appearance, scroll);
            let Some(future) = present_alert(presenter, alert, parent) else {
                self.cancel_cleanup_review();
                self.error = Some("The native portable cleanup review is unavailable.".into());
                return;
            };
            review.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let (future, waker) = review.alert.as_mut().expect("review is presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            self.answer_cleanup_review(answer, context);
        }
    }

    fn answer_cleanup_review(&mut self, answer: NativeAlertAnswer, context: &egui::Context) {
        let Some(mut review) = self.cleanup_review.take() else {
            return;
        };
        if review.generation != self.generation {
            return;
        }
        let pages = review.pages(self.native_input_review.is_some());
        match answer {
            NativeAlertAnswer::Action(0) if review.can_stage() => {
                self.edit(EditAction::PortableCleanup(review.plan.id), context);
            }
            NativeAlertAnswer::Action(index)
                if pages > 1 && index == usize::from(review.can_stage()) =>
            {
                review.page = (review.page + 1) % pages;
                review.alert = None;
                self.cleanup_review = Some(review);
                context.request_repaint();
            }
            NativeAlertAnswer::Unavailable(reason) => {
                self.error = Some(format!(
                    "Portable cleanup review is unavailable. {}",
                    escape_display(&reason)
                ));
                self.status = self.unchanged_status().into();
            }
            _ => self.status = self.unchanged_status().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkspaceCommand;
    use crate::tests::finish_job;
    use arcforge_core::archive::{
        CancellationToken, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };

    #[test]
    fn portable_cleanup_rechecks_the_plan_stages_once_and_can_be_undone() {
        let fixture = tempfile::tempdir().unwrap();
        let document = fixture.path().join("notes.txt");
        let sidecar = fixture.path().join("._notes.txt");
        let unrelated = fixture.path().join(".DS_Store");
        std::fs::write(&document, b"user content").unwrap();
        std::fs::write(&unrelated, b"user file with a similar name").unwrap();
        let mut bytes = vec![0; 26];
        bytes[..8].copy_from_slice(b"\0\x05\x16\x07\0\x02\0\0");
        bytes[24..26].copy_from_slice(&1_u16.to_be_bytes());
        for number in [2_u32, 38, 4] {
            bytes.extend_from_slice(&number.to_be_bytes());
        }
        bytes.extend_from_slice(b"fork");
        std::fs::write(&sidecar, bytes).unwrap();
        let path = fixture.path().join("Workshop.zip");
        let cancel = CancellationToken::new();
        let plan = plan_new_archive_inputs(
            &[document, sidecar, unrelated],
            &InputLimits::default(),
            &cancel,
        )
        .unwrap();
        create_archive(
            &plan,
            &path,
            &CreateOptions::default(),
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let original = std::fs::read(&path).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.open(path.clone(), &context);
        finish_job(&mut workspace);
        workspace.dispatch_command(WorkspaceCommand::PortableCleanup, &context);
        finish_job(&mut workspace);
        let review = workspace.cleanup_review.as_ref().unwrap();
        let dialog = review.native_alert(workspace.appearance, false);
        assert!(dialog.detail.contains("._notes.txt"), "{dialog:?}");
        let alert = review.native_alert(workspace.appearance, true);
        let details = alert.details.unwrap();
        assert!(details.contains("Remove · ._notes.txt · AppleDouble metadata (resource fork)"));
        assert!(details.contains("Keep · .DS_Store"));
        assert!(!workspace.has_unsaved_changes());
        workspace.answer_cleanup_review(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        let doc = workspace.document.as_ref().unwrap();
        assert_eq!(doc.edits.removed.len(), 1);
        let approved_proofs = doc.edits.files().cleanup_proofs.clone();
        assert_eq!(approved_proofs.len(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        workspace.dispatch_command(WorkspaceCommand::Undo, &context);
        finish_job(&mut workspace);
        assert!(!workspace.has_unsaved_changes());
        assert!(
            workspace
                .document
                .as_ref()
                .unwrap()
                .edits
                .files()
                .cleanup_proofs
                .is_empty()
        );
        workspace.dispatch_command(WorkspaceCommand::Redo, &context);
        finish_job(&mut workspace);
        assert!(workspace.has_unsaved_changes());
        let doc = workspace.document.as_ref().unwrap();
        assert_eq!(doc.edits.files().cleanup_proofs, approved_proofs);
    }
}
