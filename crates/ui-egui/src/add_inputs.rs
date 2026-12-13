//! Preview disk input changes before putting them into the archive's edit history.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{
    ArchiveCapability, InputAction, InputPlan, InputSkip, PlanSummary, UpdateMode, escape_display,
};

use arcforge_core::settings::ZipWriteProfile;

use super::edits::EditAction;
use super::jobs::Task;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::preferences::write_profile_summary;
use super::{ArchiveWorkspace, NativePickerPurpose, PickerRepaint, bounded_display, native_path};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AddTarget {
    pub mode: UpdateMode,
    pub destination: String,
    pub folder_picker: bool,
}

pub(super) struct AddReview {
    generation: u64,
    plan: InputPlan,
    summary: PlanSummary,
    write_profile: ZipWriteProfile,
    sync_source: Option<PathBuf>,
    page: usize,
    alert: Option<(NativeAlertFuture, Waker)>,
    /// Items of other windows' transfers among the inputs (#55).
    transfer: Option<super::file_transfer::TransferIn>,
    nested: bool,
    copy_cut_items: bool,
}

impl ArchiveWorkspace {
    pub(super) fn can_add(&self) -> bool {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return false;
        }
        self.workspace_idle()
            && !self.blocks_selection
            && !self.source_changed
            && self.document.as_ref().is_some_and(|doc| {
                doc.snapshot
                    .capabilities()
                    .supports(ArchiveCapability::AddFiles)
            })
    }

    pub(super) fn add_target(&self, mode: UpdateMode, folder_picker: bool) -> Option<AddTarget> {
        if !self.can_add() {
            return None;
        }
        let document = self.document.as_ref()?;
        let destination = self
            .selected_folder_path(document)
            .or_else(|| self.folder.clone())
            .map(|path| path.trim_end_matches('/').to_owned())
            .unwrap_or_default();
        Some(AddTarget {
            mode,
            destination,
            folder_picker,
        })
    }

    pub(super) fn request_add(&mut self, mode: UpdateMode, folder_picker: bool) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if !folder_picker && mode == UpdateMode::Synchronize {
            return;
        }
        if let Some(target) = self.add_target(mode, folder_picker) {
            self.native_picker_request = Some(NativePickerPurpose::Add(target));
        }
    }

    pub(super) fn add_dropped_inputs(&mut self, sources: Vec<PathBuf>, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        self.plan_dropped_inputs(sources, false, context);
    }

    pub(super) fn plan_dropped_inputs(
        &mut self,
        sources: Vec<PathBuf>,
        check_archive_drop: bool,
        context: &egui::Context,
    ) {
        if let Some(mut target) = self.add_target(UpdateMode::AddReplace, false) {
            // The drop is into the open folder. A previously selected item
            // does not change where a filesystem drag lands.
            target.destination = self
                .folder
                .as_deref()
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_owned();
            self.plan_add_inputs(target, sources, check_archive_drop, context);
        }
    }

    pub(super) fn plan_add_inputs(
        &mut self,
        target: AddTarget,
        sources: Vec<PathBuf>,
        check_archive_drop: bool,
        context: &egui::Context,
    ) {
        if sources.is_empty() || !self.can_add() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        self.submit(
            Task::PlanInputs {
                document,
                target,
                sources,
                check_archive_drop,
                named: None,
            },
            true,
            "Checking files and folders…",
            context,
        );
        self.edit_pending = self.current.is_some();
    }

    pub(super) fn input_plan_ready(
        &mut self,
        plan: InputPlan,
        summary: PlanSummary,
        sync_source: Option<PathBuf>,
        write_profile: ZipWriteProfile,
        mut transfer: Option<super::file_transfer::TransferIn>,
    ) {
        let nested = self.levels.is_nested();
        let copy_cut_items = nested
            && transfer
                .as_ref()
                .is_some_and(|transfer| transfer.tickets.iter().any(|ticket| ticket.moving));
        if copy_cut_items && let Some(transfer) = &mut transfer {
            // The child Save writes an independent copy. Its original
            // enclosing entry may be saved later or never saved.
            transfer.tickets.retain(|ticket| !ticket.moving);
        }
        self.status = "Review the proposed changes.".into();
        self.add_review = Some(AddReview {
            generation: self.generation,
            plan,
            summary,
            write_profile,
            sync_source,
            page: 0,
            alert: None,
            transfer,
            nested,
            copy_cut_items,
        });
    }

    pub(super) fn add_confirmation_open(&self) -> bool {
        self.add_review
            .as_ref()
            .is_some_and(|review| review.alert.is_some())
    }

    pub(super) fn cancel_add_review(&mut self) {
        if !self.add_confirmation_open() && self.add_review.take().is_some() {
            self.status = format!("Add canceled. {}", self.unchanged_status());
        }
    }

    pub(super) fn service_add_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(review) = &mut self.add_review else {
            return;
        };
        if review.alert.is_none() {
            let has_scroll = self.native_input_review.is_some();
            let alert = review.native_alert(self.appearance, has_scroll);
            let future = if has_scroll {
                present_alert(&mut self.native_input_review, alert, parent)
            } else {
                present_alert(&mut self.native_alerts, alert, parent)
            };
            review.alert = future.map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
        }
        let answer = review.alert.as_mut().and_then(|(alert, waker)| {
            match alert.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                Poll::Ready(answer) => Some(answer),
                Poll::Pending => None,
            }
        });
        if let Some(answer) = answer {
            self.answer_add_alert(answer, context);
        }
    }

    pub(super) fn answer_add_alert(&mut self, answer: NativeAlertAnswer, context: &egui::Context) {
        let Some(mut review) = self.add_review.take() else {
            return;
        };
        if review.generation != self.generation {
            return;
        }
        match answer {
            NativeAlertAnswer::Unavailable(reason) => {
                self.error = Some(escape_display(&format!(
                    "Could not show the input review: {reason}"
                )));
                self.status = self.unchanged_status().into();
            }
            NativeAlertAnswer::Action(0) if review.can_stage() => {
                self.edit(EditAction::AddInputs(review.plan), context);
                self.adopt_transfer_in(review.transfer);
            }
            NativeAlertAnswer::Action(index)
                if review.next_action(self.native_input_review.is_some()) == Some(index) =>
            {
                review.page = (review.page + 1) % review.pages(self.native_input_review.is_some());
                review.alert = None;
                self.add_review = Some(review);
                context.request_repaint();
            }
            _ => {
                self.status = self.unchanged_status().into();
            }
        }
    }
}

impl AddReview {
    #[cfg(test)]
    pub(super) fn plan(&self) -> &InputPlan {
        &self.plan
    }

    fn can_stage(&self) -> bool {
        self.summary.added != 0 || self.summary.replaced != 0 || self.summary.deleted != 0
    }

    fn title(&self) -> &'static str {
        match self.plan.mode {
            UpdateMode::AddReplace => "Add and Replace",
            UpdateMode::UpdateNewer => "Update from Disk",
            UpdateMode::Freshen => "Freshen Existing Entries",
            UpdateMode::Synchronize => "Synchronize Folder",
        }
    }

    fn destination(&self) -> String {
        if self.plan.destination.is_empty() {
            "Archive root".into()
        } else {
            bounded_display(&self.plan.destination)
        }
    }

    fn page_size(scroll: bool) -> usize {
        if scroll { 256 } else { 5 }
    }

    fn pages(&self, scroll: bool) -> usize {
        self.plan
            .items
            .len()
            .div_ceil(Self::page_size(scroll))
            .max(1)
    }

    fn next_action(&self, scroll: bool) -> Option<usize> {
        (self.pages(scroll) > 1).then_some(usize::from(self.can_stage()))
    }

    pub(super) fn native_alert(&self, appearance: super::Appearance, scroll: bool) -> NativeAlert {
        let summary = &self.summary;
        let pages = self.pages(scroll);
        let scope = self.destination();
        let mut detail = format!(
            "Archive folder · {scope}\n{} added, {} replaced, {} kept, {} removed, {} skipped.",
            summary.added,
            summary.replaced,
            summary.kept + summary.merged,
            summary.deleted,
            summary.skipped,
        );
        let _ = write!(
            detail,
            "\nZIP write limits · {}",
            write_profile_summary(self.write_profile)
        );
        if self.write_profile != ZipWriteProfile::NoLimits
            && self.plan.items.iter().any(|item| {
                matches!(
                    item.action,
                    InputAction::Skip {
                        reason: InputSkip::TooLarge { .. }
                    }
                )
            })
        {
            let _ = write!(
                detail,
                "\nFor larger files, open {} and review the inputs again.",
                super::preferences::zip_write_limits_command()
            );
        }
        if let Some(source) = &self.sync_source {
            let _ = write!(detail, "\nDisk folder · {}", native_path::bounded(source));
        }
        if self.can_stage() {
            if self.copy_cut_items {
                detail.push_str(
                    "\nThe cut items will be copied here and kept in the source archive.",
                );
            }
            detail.push_str(if self.nested {
                "\nSave creates an edited child copy. Save each enclosing archive to publish its replacement."
            } else {
                "\nSave writes the staged changes to the archive."
            });
        }
        if let Some(policy) = self.plan.metadata_policy
            && (summary.added > 0 || summary.replaced > 0)
        {
            let _ = write!(detail, "\n\n{}", policy.summary);
        }
        if pages > 1 {
            let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
        }
        let mut rows = String::new();
        let size = Self::page_size(scroll);
        for item in self.plan.items.iter().skip(self.page * size).take(size) {
            let (verb, reason) = match &item.action {
                InputAction::Add => ("Add", None),
                InputAction::Replace { .. } => ("Replace", None),
                InputAction::Merge => ("Keep folder", None),
                InputAction::Keep { reason } => ("Keep", Some(reason.to_string())),
                InputAction::Delete { .. } => ("Remove", None),
                InputAction::Skip { reason } => ("Skip", Some(reason.to_string())),
            };
            let path = if item.path.is_empty() {
                item.source
                    .as_deref()
                    .map_or_else(|| "Archive root".into(), native_path::bounded)
            } else if scroll {
                escape_display(&item.path)
            } else {
                bounded_display(&item.path)
            };
            if !rows.is_empty() {
                rows.push('\n');
            }
            let _ = write!(rows, "{verb} · {path}");
            if let Some(reason) = reason {
                let _ = write!(rows, " · {}", bounded_display(&reason));
            }
            if let Some(metadata) = item.metadata_description() {
                let _ = write!(rows, " · {metadata}");
            }
        }
        let details = if scroll && !rows.is_empty() {
            Some(rows)
        } else {
            if !rows.is_empty() {
                let _ = write!(detail, "\n\n{rows}");
            }
            None
        };
        let mut actions = Vec::new();
        if self.can_stage() {
            actions.push(AlertAction {
                label: if summary.problems == 0 {
                    "Stage Changes".into()
                } else {
                    "Stage Eligible Changes".into()
                },
                access_key: 'S',
            });
        }
        if self.next_action(scroll).is_some() {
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
        NativeAlert {
            question: self.title().into(),
            detail,
            details,
            actions,
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: if summary.deleted != 0 || summary.problems != 0 {
                AlertKind::Warning
            } else {
                AlertKind::Question
            },
            dismiss: if !self.can_stage() && pages == 1 {
                Dismiss::Ok
            } else {
                Dismiss::Cancel
            },
            appearance,
        }
    }
}
