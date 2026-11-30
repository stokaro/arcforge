//! Native selection, review, and publication of a new ZIP document.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{
    ArchiveError, CreateCompression, CreateOptions, CreatePhase, CreateProgress, CreateReport,
    InputAction, NewArchiveInputs, PlanSummary, ZipSizeMode, escape_display,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::{PreparedDocument, Task, ViewMode, ViewRow};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{Appearance, ArchiveWorkspace, NativePickerPurpose, PickerRepaint, native_path};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Step {
    #[default]
    Sources,
    PickingSources,
    Planning,
    Checking,
    Review,
    Compression,
    Level(usize),
    Size(CreateCompression),
    Destination,
    Writing,
}

#[derive(Default)]
pub(super) struct NewArchive {
    step: Step,
    sources: Vec<PathBuf>,
    inputs: Option<Arc<NewArchiveInputs>>,
    summary: PlanSummary,
    problem: Option<String>,
    options: CreateOptions,
    page: usize,
    alert: Option<(NativeAlertFuture, Waker, Vec<Choice>)>,
    pub cancel_requested: bool,
}

impl NewArchive {
    pub(super) fn planning(&self) -> bool {
        self.step == Step::Planning
    }

    pub(super) fn checking(&self) -> bool {
        self.step == Step::Checking
    }

    pub(super) fn writing(&self) -> bool {
        self.step == Step::Writing
    }

    pub(super) fn alert_open(&self) -> bool {
        self.alert.is_some()
    }

    fn offer(&self, appearance: Appearance, scroll: bool) -> Option<(NativeAlert, Vec<Choice>)> {
        let mut details = None;
        let mut warning = false;
        let levels = [
            "Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7", "Level 8",
            "Level 9",
        ];
        let (question, detail, actions) = match self.step {
            Step::Sources => (
                "New Archive",
                format!("{} selected. Add files or folders, then review the archive contents.",
                    super::counted(self.sources.len() as u64, "item", "items")),
                vec![
                    ("Add Files…", 'F', Choice::Pick(false)),
                    ("Add Folders…", 'o', Choice::Pick(true)),
                    ("Review Contents…", 'R', Choice::Plan),
                ],
            ),
            Step::Review => {
                let plan = self.inputs.as_ref()?.preview();
                let summary = self.summary;
                warning = summary.skipped > 0 || self.problem.is_some();
                let compression = match self.options.compression {
                    CreateCompression::Stored => "Store".to_owned(),
                    CreateCompression::Deflate { level } => format!("Deflate level {level}"),
                };
                let size = match self.options.size_mode {
                    ZipSizeMode::Classic => "Classic ZIP",
                    ZipSizeMode::AllowZip64 => "ZIP64 when needed",
                };
                let mut detail = format!(
                    "{} · {} · {compression} · {size}\nEncryption is unavailable.\n{}",
                    super::counted(summary.added as u64, "entry", "entries"),
                    super::format_bytes(summary.bytes),
                    if summary.skipped == 0 { String::new() } else {
                        format!("{} will be skipped.", super::counted(summary.skipped as u64, "item", "items"))
                    },
                );
                detail.truncate(detail.trim_end().len());
                if let Some(problem) = &self.problem {
                    let _ = write!(detail, "\n\n{problem}");
                }
                let page_size = if scroll { 256 } else { 5 };
                let pages = plan.items.len().div_ceil(page_size).max(1);
                if pages > 1 {
                    let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
                }
                let mut rows = String::new();
                for item in plan.items.iter().skip(self.page * page_size).take(page_size) {
                    let path = if item.path.is_empty() {
                        item.source.as_deref().map_or_else(String::new, native_path::bounded)
                    } else if scroll {
                        escape_display(&item.path)
                    } else {
                        super::bounded_display(&item.path)
                    };
                    let _ = write!(rows, "{path}");
                    if let InputAction::Skip { reason } = &item.action {
                        let _ = write!(rows, " · Skip · {reason}");
                    }
                    rows.push('\n');
                }
                rows.pop();
                if scroll {
                    details = (!rows.is_empty()).then_some(rows);
                } else if !rows.is_empty() {
                    let _ = write!(detail, "\n\n{rows}");
                }
                let mut actions = Vec::new();
                if summary.added != 0 || summary.skipped == 0 {
                    actions.push((
                        if summary.problems == 0 { "Choose Destination…" } else { "Use Eligible Items…" },
                        if summary.problems == 0 { 'D' } else { 'E' },
                        Choice::Destination,
                    ));
                    actions.push(("Compression Options…", 'O', Choice::Options));
                }
                if pages > 1 {
                    let (label, key) = if self.page + 1 == pages { ("First Page", 'F') } else { ("Next Page", 'N') };
                    actions.push((label, key, Choice::Page((self.page + 1) % pages)));
                }
                actions.push(("Add More Inputs…", 'M', Choice::More));
                ("Review New ZIP Archive", detail, actions)
            }
            Step::Compression => (
                "Compression Method",
                "Store copies files at their original size. Deflate compresses files using ZIP's standard method.".into(),
                vec![("Deflate…", 'D', Choice::Levels(0)), ("Store", 'S', Choice::Store)],
            ),
            Step::Level(first) => {
                let mut actions: Vec<_> = levels[first..first + 3]
                    .iter().enumerate().map(|(offset, &label)| {
                        let level = (first + offset + 1) as u8;
                        (label, char::from(b'0' + level), Choice::Level(level))
                    }).collect();
                let next = (first + 3) % levels.len();
                actions.push(("Other Levels…", 'O', Choice::Levels(next)));
                ("Deflate Level", "Level 1 is fastest. Level 6 is the default. Level 9 favors smaller archives.".into(), actions)
            }
            Step::Size(compression) => (
                "ZIP Compatibility",
                "Use ZIP64 when classic ZIP fields are too small, or require classic ZIP for older tools.".into(),
                vec![("Automatic", 'A', Choice::Size(compression, ZipSizeMode::AllowZip64)),
                    ("Classic ZIP", 'C', Choice::Size(compression, ZipSizeMode::Classic))],
            ),
            _ => return None,
        };
        Some((
            NativeAlert {
                question: question.into(),
                detail,
                details,
                actions: actions
                    .iter()
                    .map(|(label, access_key, _)| AlertAction {
                        label,
                        access_key: *access_key,
                    })
                    .collect(),
                loses_data: false,
                destructive: None,
                kind: if warning {
                    AlertKind::Warning
                } else {
                    AlertKind::Question
                },
                dismiss: Dismiss::Cancel,
                appearance,
            },
            actions.into_iter().map(|(_, _, choice)| choice).collect(),
        ))
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Pick(bool),
    Plan,
    More,
    Page(usize),
    Options,
    Store,
    Levels(usize),
    Level(u8),
    Size(CreateCompression, ZipSizeMode),
    Destination,
}

impl ArchiveWorkspace {
    pub(super) fn begin_new_archive(&mut self) {
        self.cancel_worker();
        self.new_archive = Some(NewArchive::default());
    }

    pub(super) fn service_creation_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let scroll = self.native_input_review.is_some();
        if creation.alert.is_none() {
            let Some((alert, choices)) = creation.offer(self.appearance, scroll) else {
                return;
            };
            let presenter = if scroll {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let Some(future) = present_alert(presenter, alert, parent) else {
                self.cancel_new_archive();
                self.error = Some("The native New Archive dialog is unavailable.".into());
                return;
            };
            creation.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
                choices,
            ));
        }
        let (future, waker, choices) = creation.alert.as_mut().expect("alert was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            let choice = match answer {
                NativeAlertAnswer::Action(index) => choices.get(index).copied(),
                _ => None,
            };
            self.answer_creation_alert(answer, choice, context);
            context.request_repaint();
        }
    }

    fn answer_creation_alert(
        &mut self,
        answer: NativeAlertAnswer,
        choice: Option<Choice>,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.alert = None;
        let Some(choice) = choice else {
            let to_review = matches!(
                creation.step,
                Step::Compression | Step::Level(_) | Step::Size(_)
            );
            if to_review && answer == NativeAlertAnswer::Cancel {
                creation.step = Step::Review;
            } else {
                self.cancel_new_archive();
                if let NativeAlertAnswer::Unavailable(reason) = answer {
                    self.error = Some(escape_display(&format!(
                        "Could not show New Archive: {reason}"
                    )));
                }
            }
            return;
        };
        match choice {
            Choice::Pick(folders) => {
                creation.step = Step::PickingSources;
                self.native_picker_request = Some(NativePickerPurpose::CreateSources { folders });
            }
            Choice::Plan => {
                creation.step = Step::Planning;
                let sources = creation.sources.clone();
                let previous = self.current;
                self.submit(
                    Task::PlanCreation(sources),
                    true,
                    "Checking archive inputs…",
                    context,
                );
                if self.current.is_none() || self.current == previous {
                    self.cancel_new_archive();
                }
            }
            Choice::More => creation.step = Step::Sources,
            Choice::Page(page) => creation.page = page,
            Choice::Options => creation.step = Step::Compression,
            Choice::Levels(first) => creation.step = Step::Level(first),
            Choice::Store => creation.step = Step::Size(CreateCompression::Stored),
            Choice::Level(level) => {
                creation.step = Step::Size(CreateCompression::Deflate { level })
            }
            Choice::Size(compression, mode) => {
                creation.options.compression = compression;
                creation.options.size_mode = mode;
                creation.problem = None;
                creation.step = Step::Review;
            }
            Choice::Destination => {
                let Some(inputs) = &creation.inputs else {
                    return;
                };
                creation.options.skip_problems = creation.summary.problems != 0;
                let task = Task::CheckCreation {
                    inputs: inputs.clone(),
                    options: creation.options.clone(),
                };
                creation.step = Step::Checking;
                let previous = self.current;
                self.submit(task, true, "Checking ZIP settings…", context);
                if self.current.is_none() || self.current == previous {
                    self.cancel_new_archive();
                }
            }
        }
    }

    pub(super) fn creation_sources_picked(&mut self, paths: Option<Vec<PathBuf>>) {
        if let Some(creation) = &mut self.new_archive {
            if let Some(paths) = paths {
                creation.sources.extend(paths);
                creation.sources.sort();
                creation.sources.dedup();
            }
            creation.step = Step::Sources;
        }
    }

    pub(super) fn creation_plan_ready(&mut self, inputs: NewArchiveInputs, summary: PlanSummary) {
        if let Some(creation) = &mut self.new_archive {
            creation.inputs = Some(Arc::new(inputs));
            creation.summary = summary;
            creation.problem = None;
            creation.page = 0;
            creation.step = Step::Review;
            self.status = "Review the contents of the new archive.".into();
        }
    }

    pub(super) fn creation_checked(&mut self) {
        if let Some(creation) = &mut self.new_archive {
            creation.step = Step::Destination;
            creation.problem = None;
            self.native_picker_request = Some(NativePickerPurpose::CreateDestination);
        }
    }

    pub(super) fn review_creation_problem(&mut self, error: &ArchiveError) {
        if let Some(creation) = &mut self.new_archive {
            let problem = native_path::archive_error(error);
            creation.step = Step::Review;
            creation.problem = Some(problem.clone());
            self.error = Some(problem);
            self.status = "Review the new archive settings or choose another filename.".into();
        }
    }

    pub(super) fn creation_destination_picked(
        &mut self,
        destination: Option<PathBuf>,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let Some(destination) = destination else {
            creation.step = Step::Review;
            return;
        };
        let Some(inputs) = creation.inputs.clone() else {
            self.cancel_new_archive();
            return;
        };
        let options = creation.options.clone();
        let previous = self.current;
        self.submit(
            Task::Create {
                inputs,
                destination,
                options,
                mode: self.preferred_view,
            },
            true,
            "Creating ZIP archive…",
            context,
        );
        if self.current.is_none() || self.current == previous {
            self.cancel_new_archive();
        } else if let Some(creation) = &mut self.new_archive {
            creation.step = Step::Writing;
        }
    }

    pub(super) fn cancel_new_archive(&mut self) {
        self.new_archive = None;
        self.status = "New Archive canceled.".into();
    }

    pub(super) fn show_creation_progress(&mut self, sample: CreateProgress) {
        if self
            .new_archive
            .as_ref()
            .is_none_or(|creation| creation.cancel_requested)
        {
            return;
        }
        let phase = match sample.phase {
            CreatePhase::Writing => "Writing",
            CreatePhase::Verifying => "Verifying",
            CreatePhase::Publishing => "Saving",
        };
        self.status = format!(
            "{phase} ZIP · {} of {} entries · {} of {}",
            sample.entries_done,
            sample.entries_total,
            super::format_bytes(sample.bytes_done),
            super::format_bytes(sample.bytes_total)
        );
    }

    pub(super) fn creation_finished(
        &mut self,
        report: CreateReport,
        path: &std::path::Path,
        mode: ViewMode,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), ArchiveError>,
    ) {
        self.new_archive = None;
        match view {
            Ok((document, rows)) if self.next_generation() => {
                self.reset_document_view();
                self.comment_draft = None;
                self.forget_open_failure();
                self.path_input = path.to_str().unwrap_or_default().to_owned();
                self.install_document(document, rows, String::new(), mode);
                self.error = (!report.post_commit_warnings.is_empty())
                    .then(|| super::sentences(&report.post_commit_warnings));
            }
            Err(error) => {
                self.error = Some(format!(
                    "The new archive could not be shown. {}",
                    native_path::archive_error(&error)
                ));
            }
            Ok(_) => {}
        }
        self.status = format!(
            "Created {} · {} · {}",
            super::archive_label(path),
            super::counted((report.files + report.folders) as u64, "entry", "entries"),
            super::format_bytes(report.bytes_written)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorkspaceCommand, lifecycle::Decision, tests::finish_job};

    fn choose(workspace: &mut ArchiveWorkspace, context: &egui::Context, label: &str) {
        let (alert, choices) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        let index = alert
            .actions
            .iter()
            .position(|action| action.label == label)
            .unwrap_or_else(|| panic!("missing {label} in {alert:?}"));
        workspace.answer_creation_alert(
            NativeAlertAnswer::Action(index),
            Some(choices[index]),
            context,
        );
    }

    fn choose_destination(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        choose(workspace, context, "Choose Destination…");
        finish_job(workspace);
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateDestination)
        );
    }

    #[test]
    fn native_creation_plans_files_and_folders_before_opening_a_clean_archive() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("notes.txt");
        let empty = folder.path().join("Empty");
        let destination = folder.path().join("Workshop.zip");
        std::fs::write(&source, b"meeting notes").unwrap();
        std::fs::create_dir(&empty).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        choose(&mut workspace, &context, "Add Files…");
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateSources { folders: false })
        );
        workspace.creation_sources_picked(Some(vec![source.clone()]));
        choose(&mut workspace, &context, "Add Folders…");
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateSources { folders: true })
        );
        workspace.creation_sources_picked(Some(vec![empty.clone()]));
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        let (review, _) = workspace
            .new_archive
            .as_ref()
            .unwrap()
            .offer(workspace.appearance, true)
            .unwrap();
        assert_eq!(review.details.as_deref(), Some("Empty/\nnotes.txt"));
        assert!(!destination.exists());
        choose(&mut workspace, &context, "Compression Options…");
        choose(&mut workspace, &context, "Store");
        choose(&mut workspace, &context, "Classic ZIP");
        choose_destination(&mut workspace, &context);
        workspace.creation_destination_picked(None, &context);
        assert!(!destination.exists());
        choose_destination(&mut workspace, &context);
        workspace.creation_destination_picked(Some(destination.clone()), &context);
        assert!(workspace.file_job_active(), "{:?}", workspace.error);
        finish_job(&mut workspace);
        assert!(workspace.new_archive.is_none());
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(!workspace.has_unsaved_changes());
        let snapshot = &workspace.document.unwrap().snapshot;
        assert_eq!(snapshot.path(), destination);
        assert_eq!(snapshot.capabilities().format.id, "zip");
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(std::fs::read(&source).unwrap(), b"meeting notes");
        assert!(empty.is_dir());
    }

    #[test]
    fn canceling_or_failing_creation_preserves_the_dirty_document_and_destination() {
        let folder = tempfile::tempdir().unwrap();
        let existing = folder.path().join("Existing.zip");
        let occupied = folder.path().join("Occupied.zip");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
        choose(&mut workspace, &context, "Review Contents…");
        finish_job(&mut workspace);
        choose_destination(&mut workspace, &context);
        workspace.creation_destination_picked(Some(existing.clone()), &context);
        finish_job(&mut workspace);
        let original = std::fs::read(&existing).unwrap();
        workspace.dispatch_command(WorkspaceCommand::NewFolder, &context);
        finish_job(&mut workspace);
        assert!(workspace.has_unsaved_changes());

        for fail in [false, true] {
            workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
            assert!(workspace.transition.is_some());
            workspace.answer_transition(Decision::Proceed, &context);
            choose(&mut workspace, &context, "Review Contents…");
            finish_job(&mut workspace);
            if fail {
                choose_destination(&mut workspace, &context);
                std::fs::write(&occupied, b"existing output").unwrap();
                workspace.creation_destination_picked(Some(occupied.clone()), &context);
                finish_job(&mut workspace);
                assert!(workspace.error.is_some());
                assert_eq!(std::fs::read(&occupied).unwrap(), b"existing output");
                choose_destination(&mut workspace, &context);
                workspace.creation_destination_picked(None, &context);
            }
            workspace.answer_creation_alert(NativeAlertAnswer::Cancel, None, &context);
            assert!(workspace.new_archive.is_none());
            assert!(workspace.has_unsaved_changes());
            assert_eq!(
                workspace.document.as_ref().unwrap().snapshot.path(),
                existing
            );
            assert_eq!(std::fs::read(&existing).unwrap(), original);
        }
    }
}
