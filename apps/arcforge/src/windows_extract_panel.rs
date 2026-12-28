//! Translate the existing extraction snapshots to the Windows assistant.
//! Keep the serial that was on screen for every answer. Only the workspace
//! decides when a write may begin, or which conflict choices are valid.

use std::sync::Arc;

use arcforge_core::archive::ConflictChoice;
use arcforge_form::{Assistant, Brief, Control, Form, FormEvent, Page, Row};
use arcforge_ui_egui::{
    ArchiveWorkspace, ExtractionConflictAction, ExtractionConflictReview, ExtractionFormAction,
    ExtractionFormView, ExtractionPolicy, ExtractionProgressView, extraction_choice_label,
};
use eframe::egui;

const DESTINATION: u16 = 1;
const SCOPE: u16 = 2;
const FOLDER: u16 = 3;
const NAME: u16 = 4;
const FLATTEN: u16 = 5;
const SKIP_EMPTY: u16 = 6;
const FILE: u16 = 7;
const DIRECTORY: u16 = 8;
const DUPLICATE: u16 = 9;
const LIMITS: u16 = 10;
const BACK: u16 = 11;
const PREVIOUS: u16 = 12;
const NEXT: u16 = 13;
const BULK: u16 = 20;
const FIRST: u16 = 32;
const PAGE: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Options(u64),
    Review(u64),
    Progress(u64),
}

#[derive(Default)]
pub(crate) struct Presentation {
    stage: Option<Stage>,
    form: Option<Arc<Form>>,
    at: usize,
    limits: bool,
    rows: Vec<(usize, &'static [ConflictChoice])>,
    bulk: Vec<ConflictChoice>,
    pub(crate) progress: Option<ExtractionProgressView>,
}

impl Presentation {
    pub(crate) fn form(&self) -> Option<Arc<Form>> {
        self.form.clone()
    }

    fn show(&mut self, stage: Stage, form: Form) {
        if self.stage != Some(stage) {
            self.at = 0;
            self.limits = false;
            self.rows.clear();
            self.bulk.clear();
            self.stage = Some(stage);
        }
        if self.form.as_deref() != Some(&form) {
            self.form = Some(Arc::new(form));
        }
    }

    pub(crate) fn refresh(&mut self, workspace: &ArchiveWorkspace) {
        self.progress = workspace.native_extraction_progress();
        if let Some(view) = &self.progress {
            self.show(Stage::Progress(view.serial), progress(view));
        } else if let Some(view) = workspace.native_extraction_conflicts() {
            self.review(view);
        } else if let Some(view) = workspace.native_extraction_form() {
            let stage = Stage::Options(view.serial);
            let limits = self.stage == Some(stage) && self.limits;
            self.show(stage, options(&view, limits));
        } else if self.stage.is_some() {
            *self = Self::default();
        }
    }

    pub(crate) fn answer(
        &mut self,
        event: FormEvent,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) {
        match self.stage {
            Some(Stage::Options(serial)) => {
                if event == (FormEvent::Press { row: LIMITS }) {
                    self.limits = !self.limits;
                } else if let Some(action) = option_action(event) {
                    workspace.answer_native_extraction_form(serial, action, context);
                }
            }
            Some(Stage::Progress(serial)) => match event {
                FormEvent::Closed => workspace.cancel_native_extraction_progress(serial, context),
                FormEvent::Finish => {
                    workspace.background_native_extraction_progress(serial, context)
                }
                _ => {}
            },
            Some(Stage::Review(serial)) => {
                if let Some(action) = self.review_action(event) {
                    workspace.answer_native_extraction_conflict(serial, action, context);
                }
            }
            None => {}
        }
    }

    fn review_action(&mut self, event: FormEvent) -> Option<ExtractionConflictAction> {
        use ExtractionConflictAction as Action;
        match event {
            FormEvent::Closed => Some(Action::Cancel),
            FormEvent::Finish => Some(Action::Continue),
            FormEvent::Press { row: BACK } => Some(Action::Back),
            FormEvent::Press { row: PREVIOUS } => {
                self.at = self.at.saturating_sub(PAGE);
                None
            }
            FormEvent::Press { row: NEXT } => {
                self.at = self.at.saturating_add(PAGE);
                None
            }
            FormEvent::Press { row } if (BULK..FIRST).contains(&row) => self
                .bulk
                .get(usize::from(row - BULK))
                .copied()
                .map(Action::ApplyToAll),
            FormEvent::Choose { row, option } if row >= FIRST => {
                let (index, allowed) = self.rows.get(usize::from(row - FIRST))?;
                let choice = *allowed.get(option.checked_sub(1)?)?;
                Some(Action::Choose {
                    row: *index,
                    choice,
                })
            }
            _ => None,
        }
    }

    // Only materialize the current group. The shared conflict index can
    // represent millions of paths, including rows with different choices.
    fn review(&mut self, view: ExtractionConflictReview) {
        let stage = Stage::Review(view.rows.serial);
        let count = view.rows.count;
        let first = if self.stage == Some(stage) && self.at < count {
            self.at
        } else {
            0
        };
        let end = first.saturating_add(PAGE).min(count);
        let mut rows = vec![Row::heading(&view.destination), Row::heading(&view.notice)];
        rows.push(button(BACK, "Back to options"));
        for (i, &choice) in view.apply_to_all.iter().enumerate() {
            rows.push(button(
                BULK + i as u16,
                &format!(
                    "{} for all applicable items",
                    extraction_choice_label(choice)
                ),
            ));
        }
        rows.push(Row::heading(&format!(
            "Items {}–{end} of {count}",
            first + 1
        )));
        if first > 0 {
            rows.push(button(PREVIOUS, "Previous items"));
        }
        let mut visible = Vec::new();
        for index in first..end {
            let Some(entry) = view.rows.row(index) else {
                continue;
            };
            let selected = entry
                .allowed
                .iter()
                .position(|choice| Some(*choice) == entry.choice)
                .map_or(0, |i| i + 1);
            let options = std::iter::once("Choose an action".into())
                .chain(
                    entry
                        .allowed
                        .iter()
                        .map(|&choice| extraction_choice_label(choice).to_owned()),
                )
                .collect();
            let key = FIRST + visible.len() as u16;
            let mut item = row(key, &entry.path, Control::Choice { options, selected });
            item.detail = entry.reason.to_owned();
            rows.push(item);
            visible.push((index, entry.allowed));
        }
        if end < count {
            rows.push(button(NEXT, "Next items"));
        }
        let form = sheet(
            "Review existing items",
            &view.heading,
            rows,
            Assistant {
                status: view.summary,
                finish: view.action.into(),
                can_finish: view.can_continue,
                ..Default::default()
            },
        );
        self.show(stage, form);
        self.rows = visible;
        self.bulk = view.apply_to_all;
    }
}

fn sheet(title: &str, question: &str, rows: Vec<Row>, assistant: Assistant) -> Form {
    Form {
        title: title.into(),
        pages: vec![Page {
            title: title.into(),
            question: question.into(),
            rows,
            ..Default::default()
        }],
        assistant: Some(assistant),
        ..Default::default()
    }
}

fn row(key: u16, title: &str, control: Control) -> Row {
    Row {
        key,
        control,
        ..Row::heading(title)
    }
}

fn button(key: u16, title: &str) -> Row {
    row(
        key,
        "",
        Control::Button {
            title: title.into(),
        },
    )
}

fn options(view: &ExtractionFormView, limits: bool) -> Form {
    let mut destination = button(DESTINATION, "Choose another folder…");
    destination.label = view.parent_name.clone();
    destination.detail = view.parent.clone();
    let mut rows = vec![destination];
    if view.selected > 0 {
        rows.push(row(
            SCOPE,
            "Extract",
            Control::Choice {
                options: vec![
                    format!("Selected items ({})", view.selected),
                    format!("All items ({})", view.total),
                ],
                selected: usize::from(view.all),
            },
        ));
    }
    rows.push(row(
        FOLDER,
        "Create a new folder",
        Control::Toggle(view.new_folder),
    ));
    if view.new_folder {
        rows.push(row(
            NAME,
            "Folder name",
            Control::Text {
                value: view.folder_name.clone(),
                hint: "Folder name".into(),
                live: false,
            },
        ));
    }
    if view.expanded {
        let mut control = button(
            LIMITS,
            if limits {
                "Hide extraction limits"
            } else {
                "Show extraction limits"
            },
        );
        if limits {
            control.detail = view.limits.clone();
        }
        rows.push(control);
        rows.push(row(
            FLATTEN,
            "Leave out folders",
            Control::Toggle(view.flatten),
        ));
        let mut empty = row(
            SKIP_EMPTY,
            "Skip empty folders",
            Control::Toggle(view.skip_empty_folders),
        );
        empty.enabled = !view.flatten;
        rows.push(empty);
        for policy in &view.policies {
            let key = match policy.policy {
                ExtractionPolicy::ExistingFile => FILE,
                ExtractionPolicy::ExistingFolder => DIRECTORY,
                ExtractionPolicy::DuplicateName => DUPLICATE,
            };
            rows.push(row(
                key,
                policy.title,
                Control::Choice {
                    options: policy
                        .choices
                        .iter()
                        .map(|choice| (*choice).to_owned())
                        .collect(),
                    selected: policy.selected,
                },
            ));
        }
    }
    let status = match view.folder_error {
        Some(error) => format!("{error} {}", view.note),
        None => view.note.clone(),
    };
    sheet(
        "Extract",
        &view.title,
        rows,
        Assistant {
            status,
            finish: view.action.into(),
            can_finish: view.can_continue,
            brief: Some(Brief {
                shown: !view.expanded,
                focus: NAME,
                more: "More options".into(),
                fewer: "Fewer options".into(),
                notice: String::new(),
            }),
            ..Default::default()
        },
    )
}

fn option_action(event: FormEvent) -> Option<ExtractionFormAction> {
    use ExtractionFormAction as Action;
    Some(match event {
        FormEvent::Detail(expanded) => Action::Options(expanded),
        FormEvent::Press { row: DESTINATION } => Action::ChooseParent,
        FormEvent::Choose { row: SCOPE, option } if option < 2 => Action::ScopeAll(option == 1),
        FormEvent::Toggle { row: FOLDER, on } => Action::NewFolder(on),
        FormEvent::Edit { row: NAME, text } => Action::FolderName(text),
        FormEvent::Toggle { row: FLATTEN, on } => Action::Flatten(on),
        FormEvent::Toggle {
            row: SKIP_EMPTY,
            on,
        } => Action::SkipEmptyFolders(on),
        FormEvent::Choose { row, option } => Action::ConflictChoice {
            policy: match row {
                FILE => ExtractionPolicy::ExistingFile,
                DIRECTORY => ExtractionPolicy::ExistingFolder,
                DUPLICATE => ExtractionPolicy::DuplicateName,
                _ => return None,
            },
            choice: option,
        },
        FormEvent::Closed => Action::Cancel,
        FormEvent::Finish => Action::Continue,
        _ => return None,
    })
}

fn progress(view: &ExtractionProgressView) -> Form {
    let mut rows = vec![Row::heading(view.phase), Row::heading(&view.destination)];
    for line in [&view.counts, &view.item].into_iter().flatten() {
        rows.push(Row::heading(line));
    }
    sheet(
        "Extraction progress",
        view.heading,
        rows,
        Assistant {
            status: view.notice.into(),
            finish: "Run in background".into(),
            can_finish: view.can_background,
            ..Default::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_ui_egui::ExtractionFormPolicy;

    #[test]
    fn short_extraction_retains_the_effective_warning_and_defers_limits_and_policies() {
        let mut view = ExtractionFormView {
            serial: 13,
            expanded: false,
            title: "Extract archive".into(),
            parent: "Destination".into(),
            parent_name: "Destination".into(),
            all: true,
            selected: 0,
            total: 3,
            new_folder: true,
            folder_name: "Folder".into(),
            flatten: true,
            skip_empty_folders: false,
            policies: vec![ExtractionFormPolicy {
                policy: ExtractionPolicy::DuplicateName,
                title: "Duplicates",
                choices: vec!["Ask", "Skip"],
                selected: 1,
            }],
            note: "Replace existing files".into(),
            folder_error: None,
            limits: "Keep enough space".into(),
            action: "Extract",
            can_continue: true,
        };
        let short = options(&view, false);
        assert!(short.spoken_status().contains("Replace existing files"));
        assert_eq!(short.detail_button(), Some(("More options", true)));
        assert!(short.row(LIMITS).is_none());
        assert!(short.row(DUPLICATE).is_none());
        assert_eq!(short.return_in_field(NAME), Some(FormEvent::Finish));
        view.expanded = true;
        view.can_continue = false;
        view.folder_error = Some("Invalid name");
        let full = options(&view, true);
        assert_eq!(full.detail_button(), Some(("Fewer options", false)));
        assert_eq!(full.return_in_field(NAME), None);
        assert!(full.spoken_status().contains("Invalid name"));
        assert_eq!(full.row(LIMITS).unwrap().detail, view.limits);
        assert!(matches!(
            full.row(DUPLICATE).unwrap().control,
            Control::Choice { selected: 1, .. }
        ));
        assert!(!full.row(SKIP_EMPTY).unwrap().enabled);
        assert_eq!(
            option_action(FormEvent::Choose {
                row: DUPLICATE,
                option: 0
            }),
            Some(ExtractionFormAction::ConflictChoice {
                policy: ExtractionPolicy::DuplicateName,
                choice: 0
            })
        );
        assert_eq!(
            option_action(FormEvent::Choose {
                row: 127,
                option: 0
            }),
            None
        );
    }

    #[test]
    fn only_a_displayed_choice_can_change_the_displayed_conflict() {
        let mut state = Presentation::default();
        state.show(Stage::Review(2), Form::default());
        state
            .rows
            .push((35, &[ConflictChoice::Skip, ConflictChoice::KeepBoth]));
        state.bulk.push(ConflictChoice::Skip);
        assert!(
            state
                .review_action(FormEvent::Choose {
                    row: FIRST,
                    option: 0
                })
                .is_none()
        );
        assert!(
            state
                .review_action(FormEvent::Choose {
                    row: FIRST,
                    option: 3
                })
                .is_none()
        );
        assert_eq!(
            state.review_action(FormEvent::Choose {
                row: FIRST,
                option: 2
            }),
            Some(ExtractionConflictAction::Choose {
                row: 35,
                choice: ConflictChoice::KeepBoth
            })
        );
        assert_eq!(
            state.review_action(FormEvent::Press { row: BULK }),
            Some(ExtractionConflictAction::ApplyToAll(ConflictChoice::Skip))
        );
        state.show(Stage::Review(3), Form::default());
        assert!(
            state
                .review_action(FormEvent::Choose {
                    row: FIRST,
                    option: 1
                })
                .is_none()
        );
        assert!(
            state
                .review_action(FormEvent::Press { row: BULK })
                .is_none()
        );
        let mut workspace = ArchiveWorkspace::default();
        state.answer(FormEvent::Finish, &mut workspace, &egui::Context::default());
        state.refresh(&workspace);
        assert!(state.form().is_none());
        assert!(state.progress.is_none());
    }

    #[test]
    fn switching_between_review_and_progress_cannot_replay_an_old_answer() {
        let mut state = Presentation::default();
        state.show(Stage::Review(2), Form::default());
        state.at = 42;
        state.show(Stage::Review(2), Form::default());
        assert_eq!(state.at, 42);
        state.show(Stage::Progress(2), Form::default());
        assert_eq!(state.at, 0);
        assert_eq!(option_action(FormEvent::Press { row: BACK }), None);
        assert_eq!(
            option_action(FormEvent::Closed),
            Some(ExtractionFormAction::Cancel)
        );
        assert_eq!(
            option_action(FormEvent::Detail(true)),
            Some(ExtractionFormAction::Options(true))
        );
    }
}
