//! The Activity window (#147): the operations of this session and the ones
//! before it, with their reports. Operations that have not ended (#46) come
//! first, with their progress, and Stop ends the selected one.

use std::path::Path;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::activity::{ActivityEntry, ActivityKind, ActivityOutcome};
use arcforge_core::archive::{escape_display, local_zone};
use arcforge_core::jobs::{JobKind, JobState};
use arcforge_core::settings::Appearance;
use arcforge_form::{Control, Form, FormEvent, Page, Row, Table, TableRow};
use jiff::tz::TimeZone;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::settings::{column, table_button};
use crate::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use crate::new_archive::platform_case;
use crate::{ArchiveWorkspace, PickerRepaint, native_path, open_failure};

mod button {
    pub const COPY: u16 = 1;
    pub const COPY_ALL: u16 = 2;
    pub const REVEAL: u16 = 3;
    pub const CLEAR: u16 = 4;
    pub const STOP: u16 = 5;
    pub const REVIEW: u16 = 6;
}

/// The keys of operations that have not ended, apart from the log's own.
const RUNNING: u32 = 1 << 31;

fn running_key(id: arcforge_core::jobs::JobId) -> u32 {
    RUNNING | (id.get() as u32 & !RUNNING)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Filter {
    All,
    Problems,
    Extract,
    Write,
    Test,
}

impl Filter {
    const ALL: [(Self, &'static str); 5] = [
        (Self::All, "All"),
        (Self::Problems, "Problems"),
        (Self::Extract, "Extract"),
        (Self::Write, "Create and save"),
        (Self::Test, "Test and repair"),
    ];

    fn passes_running(self, kind: JobKind) -> bool {
        match self {
            Self::All => true,
            Self::Problems => false,
            Self::Extract => kind == JobKind::Extract,
            Self::Write => matches!(kind, JobKind::Create | JobKind::Convert),
            Self::Test => kind == JobKind::Test,
        }
    }

    fn passes(self, entry: &ActivityEntry) -> bool {
        match self {
            Self::All => true,
            Self::Problems => entry.outcome != ActivityOutcome::Completed,
            Self::Extract => entry.kind == ActivityKind::Extract,
            Self::Write => matches!(
                entry.kind,
                ActivityKind::Create
                    | ActivityKind::Save
                    | ActivityKind::ExportListing
                    | ActivityKind::ExportMessages
            ),
            Self::Test => matches!(
                entry.kind,
                ActivityKind::Test | ActivityKind::Repair | ActivityKind::RebuildVolumes
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    selected: Option<u32>,
    filter: usize,
    /// The rows of the list, and what they were made from. A log has up to
    /// a thousand entries, and a frame rarely changes one.
    rows: Option<(RowsOf, Vec<TableRow>)>,
}

#[derive(Eq, PartialEq)]
struct RowsOf {
    revision: u64,
    filter: usize,
    relative_dates: bool,
    /// Today becomes Yesterday at midnight.
    day: jiff::civil::Date,
}

impl State {
    /// Select `entry`, whatever the list is narrowed to.
    pub(super) fn show(&mut self, entry: Option<u32>) {
        self.selected = entry;
        self.filter = 0;
    }
}

/// When `entry` started, with the seconds in its report. `list` writes it as
/// the archive list does, with Today and Yesterday where the user wants them.
fn started(entry: &ActivityEntry, zone: &TimeZone, list: bool) -> String {
    let moment = i64::try_from(entry.started / 1000).unwrap_or(i64::MAX);
    let format = if list {
        "%Y-%m-%d %H:%M"
    } else {
        "%Y-%m-%d %H:%M:%S"
    };
    list.then(|| crate::display::relative_time(moment, zone))
        .flatten()
        .or_else(|| {
            let moment = jiff::Timestamp::from_second(moment).ok()?;
            Some(zone.to_datetime(moment).strftime(format).to_string())
        })
        .unwrap_or_else(|| "Unknown".into())
}

/// The archive an operation is about, by name.
fn archive_name(entry: &ActivityEntry) -> String {
    entry
        .source
        .as_ref()
        .or(entry.destination.as_ref())
        .and_then(|path| path.file_name())
        .map(|name| native_path::display(std::path::Path::new(name)))
        .unwrap_or_default()
}

/// What Show in Finder shows for `entry`: its output, else its source.
fn revealed(entry: &ActivityEntry) -> Option<&Path> {
    entry
        .destination
        .as_deref()
        .filter(|path| path.symlink_metadata().is_ok())
        .or(entry.source.as_deref())
}

/// When an operation that has not ended was queued.
fn queued_at(moment: std::time::SystemTime, zone: &TimeZone) -> String {
    let seconds = moment
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        });
    crate::display::relative_time(seconds, zone)
        .or_else(|| {
            let moment = jiff::Timestamp::from_second(seconds).ok()?;
            Some(
                zone.to_datetime(moment)
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string(),
            )
        })
        .unwrap_or_default()
}

fn entry_text(entry: &ActivityEntry) -> String {
    entry.text(&started(entry, &local_zone(), false), native_path::display)
}

pub(crate) fn clear_alert(appearance: Appearance) -> NativeAlert {
    NativeAlert {
        question: "Clear the activity log?".into(),
        #[cfg(target_os = "macos")]
        detail: "This removes past reports and saved copies of damaged logs. Running jobs continue. Archives and extracted files stay as they are.".into(),
        #[cfg(not(target_os = "macos"))]
        detail: "This removes the list of past operations and their reports. Archives and extracted files stay as they are.".into(),
        details: None,
        actions: vec![AlertAction {
            label: platform_case("Clear Log").into(),
            access_key: 'C',
        }],
        close_requested: None,
        loses_data: true,
        destructive: Some(0),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
    }
}

/// The question before the log is cleared.
#[derive(Default)]
pub(crate) struct ClearLog {
    alert: Option<(NativeAlertFuture, Waker)>,
    #[cfg(target_os = "macos")]
    revision: u64,
}

impl ArchiveWorkspace {
    pub(super) fn activity_form(&mut self) -> Option<Form> {
        #[cfg(target_os = "macos")]
        if self.forms.activity.is_some() {
            self.activity.refresh_rows();
        }
        let relative_dates = self.relative_dates;
        let revision = self.activity.revision();
        let can_review = self.can_present_background_extraction_review();
        let state = self.forms.activity.as_mut()?;
        let zone = local_zone();
        let made_from = RowsOf {
            revision,
            filter: state.filter,
            relative_dates,
            day: zone.to_datetime(jiff::Timestamp::now()).date(),
        };
        if state.rows.as_ref().is_none_or(|(of, _)| *of != made_from) {
            let filter = Filter::ALL[state.filter].0;
            let rows = self
                .activity
                .entries()
                .iter()
                .rev()
                .filter(|(_, entry)| filter.passes(entry))
                .map(|(key, entry)| TableRow {
                    key: *key,
                    cells: vec![
                        started(entry, &zone, true),
                        entry.kind.label().into(),
                        archive_name(entry),
                        entry.summary.clone(),
                    ],
                    keywords: [&entry.source, &entry.destination]
                        .into_iter()
                        .flatten()
                        .map(|path| native_path::display(path))
                        .chain([entry.outcome.label().to_owned()])
                        .collect::<Vec<_>>()
                        .join(" "),
                    enabled: true,
                    ..TableRow::default()
                })
                .collect();
            state.rows = Some((made_from, rows));
        }
        let filter = Filter::ALL[state.filter].0;
        let running = self.operations.rows();
        let mut rows: Vec<TableRow> = running
            .iter()
            .filter(|row| filter.passes_running(row.kind))
            .map(|row| TableRow {
                key: running_key(row.id),
                cells: vec![
                    queued_at(row.queued, &zone),
                    row.kind.label().into(),
                    row.archive.clone(),
                    row.progress.clone(),
                ],
                keywords: row.state.label().into(),
                enabled: true,
                ..TableRow::default()
            })
            .collect();
        rows.extend(state.rows.as_ref()?.1.iter().cloned());
        let selected = state
            .selected
            .and_then(|selected| rows.iter().position(|row| row.key == selected));
        let selected_job = selected.and_then(|index| {
            running
                .iter()
                .find(|row| running_key(row.id) == rows[index].key)
        });
        let entry = selected
            .filter(|_| selected_job.is_none())
            .and_then(|index| self.activity.entry(rows[index].key));
        if let (Some(index), Some(entry)) = (selected, entry) {
            rows[index].detail = entry_text(entry);
        }
        if let (Some(index), Some(job)) = (selected, selected_job) {
            rows[index].detail = format!("{}\n{}", job.title, job.progress);
        }
        // Only what is there now can be shown: a failed or stopped
        // operation may have produced nothing.
        #[cfg(not(target_os = "macos"))]
        let reveals = self.help.desktop.is_some()
            && entry
                .and_then(|entry| revealed(entry))
                .is_some_and(|path| path.symlink_metadata().is_ok());
        #[cfg(target_os = "macos")]
        let reveals = self.help.desktop.is_some()
            && entry.is_some_and(|entry| entry.destination.is_some() || entry.source.is_some());
        let stops = selected_job
            .is_some_and(|job| !matches!(job.state, JobState::Cancelling | JobState::Finished(_)));
        let any = !self.activity.entries().is_empty();
        #[cfg(target_os = "macos")]
        let can_clear = self.activity.can_clear();
        #[cfg(not(target_os = "macos"))]
        let can_clear = any;
        let mut buttons = vec![table_button(button::STOP, "Stop", stops)];
        if self.operations.has_extraction_questions() {
            let reviews = can_review
                && selected_job.is_some_and(|job| self.operations.has_extraction_question(job.id));
            buttons.insert(0, table_button(button::REVIEW, "Review…", reviews));
        }
        buttons.extend([
            table_button(button::COPY, "Copy", selected.is_some()),
            table_button(button::COPY_ALL, "Copy All", any),
            table_button(button::REVEAL, open_failure::reveal_label(), reveals),
            table_button(button::CLEAR, "Clear Log…", can_clear),
        ]);
        Some(Form {
            title: "Activity".into(),
            pages: vec![Page {
                title: "Activity".into(),
                symbol: "list.bullet.rectangle",
                rows: vec![Row {
                    key: 1,
                    label: "Activity".into(),
                    #[cfg(target_os = "macos")]
                    detail: self.activity.history_notice(),
                    #[cfg(not(target_os = "macos"))]
                    detail: String::new(),
                    keywords: &[],
                    icon_choices: None,
                    enabled: true,
                    control: Control::Table(Table {
                        columns: vec![
                            column("Started", 21),
                            column("Operation", 15),
                            column("Archive", 24),
                            column("Result", 40),
                        ],
                        rows,
                        selected,
                        filters: Filter::ALL.map(|(_, title)| title.into()).into(),
                        filter: state.filter,
                        buttons,
                        empty: if any || !running.is_empty() {
                            "No operation matches.".into()
                        } else {
                            "Nothing has run yet.".into()
                        },
                        shows_detail: true,
                        ..Table::default()
                    }),
                }],
                ..Page::default()
            }],
            page: 0,
            search_hint: "Search".into(),
            accept: None,
            ..Form::default()
        })
    }

    pub(super) fn apply_activity_event(&mut self, event: FormEvent, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.activity.refresh_rows();
        let Some(state) = &mut self.forms.activity else {
            return;
        };
        match event {
            FormEvent::Select { item, .. } => state.selected = item,
            FormEvent::Filter { filter, .. } if filter < Filter::ALL.len() => {
                state.filter = filter;
            }
            FormEvent::TableButton { button, item, .. } => {
                state.selected = item;
                let job = item.and_then(|item| {
                    self.operations
                        .rows()
                        .into_iter()
                        .find(|row| running_key(row.id) == item)
                });
                let entry = item
                    .filter(|_| job.is_none())
                    .and_then(|item| self.activity.entry(item))
                    .cloned();
                match button {
                    button::REVIEW => {
                        if let Some(job) = job {
                            self.review_background_extraction(job.id, context);
                        }
                    }
                    button::STOP => {
                        if let Some(job) = job {
                            self.stop_operation(job.id);
                        }
                    }
                    button::COPY if job.is_some() => {
                        if let Some(job) = job {
                            context.copy_text(format!("{} · {}", job.title, job.progress));
                        }
                    }
                    button::COPY => {
                        if let Some(entry) = entry {
                            context.copy_text(entry_text(&entry));
                        }
                    }
                    button::COPY_ALL => {
                        #[cfg(target_os = "macos")]
                        if self.activity.entries().is_empty() {
                            return;
                        }
                        let log: Vec<String> = self
                            .activity
                            .entries()
                            .iter()
                            .map(|(_, entry)| entry_text(entry))
                            .collect();
                        context.copy_text(log.join("\n"));
                    }
                    button::REVEAL => {
                        #[cfg(target_os = "macos")]
                        if let Some(entry) = entry {
                            self.show_activity_output(entry, context);
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            let path = entry.as_deref().and_then(revealed).map(Path::to_owned);
                            if let Some(path) = path {
                                self.reveal_path(path, "The output", context);
                            }
                        }
                    }
                    button::CLEAR if self.clear_log.is_none() => {
                        #[cfg(target_os = "macos")]
                        if !self.activity.can_clear() {
                            return;
                        }
                        self.clear_log = Some(ClearLog {
                            alert: None,
                            #[cfg(target_os = "macos")]
                            revision: self.activity.revision(),
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Resolve the selected report on the worker, including on slow or
    /// disconnected volumes. Never switch to the archive for a stale selection.
    #[cfg(target_os = "macos")]
    fn show_activity_output(
        &mut self,
        entry: std::sync::Arc<ActivityEntry>,
        context: &egui::Context,
    ) {
        if entry.kind == ActivityKind::Extract
            && let Some(outputs) = &entry.retained
        {
            self.show_retained_output(entry.destination.clone(), outputs.clone(), context);
        } else {
            self.show_output(context, move |desktop| {
                revealed(&entry)
                    .ok_or_else(|| "The file is unavailable.".to_owned())
                    .and_then(|path| desktop.reveal(path))
            });
        }
    }

    /// The report and its Activity entry must reveal the same files,
    /// even if the user opens a different archive before Finder responds.
    #[cfg(target_os = "macos")]
    pub(crate) fn show_retained_output(
        &mut self,
        folder: Option<std::path::PathBuf>,
        outputs: arcforge_core::archive::RetainedOutputs,
        context: &egui::Context,
    ) {
        self.show_output(context, move |desktop| {
            let files = folder
                .as_deref()
                .and_then(|folder| outputs.files(folder))
                .ok_or_else(|| "The extracted files have changed or are unavailable.".to_owned())?;
            desktop.reveal_files(&files)
        });
    }

    #[cfg(target_os = "macos")]
    fn show_output(
        &mut self,
        context: &egui::Context,
        reveal: impl FnOnce(&dyn crate::Desktop) -> Result<(), String> + Send + 'static,
    ) {
        let Some(desktop) = self.help.desktop.clone() else {
            return;
        };
        let sender = self.help.sender.clone();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-show-activity".into())
            .spawn(move || {
                let result = reveal(desktop.as_ref());
                if let Err(error) = result {
                    let _ = sender.send(format!("The output could not be shown: {error}"));
                    context.request_repaint();
                }
            });
        if let Err(error) = spawned {
            self.status = format!("The output could not be shown: {error}");
        }
    }

    /// Ask before the log is cleared.
    pub(crate) fn service_clear_log<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(dialog) = &mut self.clear_log else {
            return;
        };
        if dialog.alert.is_none() {
            let alert = clear_alert(self.appearance);
            #[cfg(target_os = "macos")]
            let alert = if self.activity.session_only() {
                NativeAlert {
                    question: "Clear reports from this session?".into(),
                    detail: "Only reports from this session will be removed. Saved history is unchanged. Running jobs continue.".into(),
                    ..alert
                }
            } else {
                alert
            };
            dialog.alert = present_alert(&mut self.native_alerts, alert, parent).map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
            if dialog.alert.is_none() {
                self.clear_log = None;
                self.error = Some("Could not show the question about the activity log.".into());
                return;
            }
        }
        let (future, waker) = dialog.alert.as_mut().expect("alert was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            #[cfg(target_os = "macos")]
            let revision = dialog.revision;
            self.clear_log = None;
            match answer {
                NativeAlertAnswer::Action(0) => {
                    #[cfg(target_os = "macos")]
                    {
                        self.status = if self.activity.clear_reviewed(revision) {
                            self.activity.clear_status()
                        } else {
                            "Activity changed. Review the current reports before clearing the log."
                        }
                        .into();
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        self.activity.clear();
                        self.status = "The activity log was cleared.".into();
                    }
                }
                NativeAlertAnswer::Unavailable(reason) => {
                    self.error = Some(escape_display(&format!(
                        "Could not clear the activity log: {reason}"
                    )));
                }
                _ => {}
            }
            context.request_repaint();
        }
    }
}
