//! Export as EML… (#1043): messages of an Outlook file as mail files. The
//! worker finds the messages of the selection, a native panel asks where to
//! write them, and an alert names what could not be read.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{
    ArchiveError, CancellationToken, ChosenFile, EntryId, ExtractionLimits, ExtractionSelection,
    ExtractionStatus, MessageExportReport, MessageFiles, REBUILT, StreamLimits, WorkPhase,
    WorkProgress, message_files,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::{JobProgress, PreparedDocument, ReportProgress, Task, check_cancel};
use super::lifecycle::{AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, present_alert};
use super::{
    ArchiveWorkspace, NativePickerPurpose, PickerRepaint, counted, format_bytes, native_path,
};

/// How many problems the alert names. Activity has all of them.
const NAMED: usize = 8;

const ACTION: &str = "Exporting messages";

#[derive(Default)]
pub(super) struct State {
    pub(super) preparing: bool,
    /// The messages that the panel chooses a place for.
    prepared: Option<(Arc<PreparedDocument>, Arc<MessageFiles>)>,
    /// Whether Cancel was requested for the export that is running.
    pub(super) running: Option<bool>,
    alert: Option<AlertStage>,
}

type Answer = Pin<Box<dyn Future<Output = NativeAlertAnswer> + Send>>;

/// The alert about an export that has not everything.
enum AlertStage {
    Ask(Box<MessageExportReport>),
    Asking(Box<MessageExportReport>, Answer, Waker),
}

impl State {
    /// Forget messages that no panel was shown for, as when the document
    /// closes.
    pub(super) fn forget(&mut self) {
        self.preparing = false;
        self.prepared = None;
    }

    pub(super) fn alert_on_screen(&self) -> bool {
        matches!(self.alert, Some(AlertStage::Asking(..)))
    }

    /// Whether an export is running, or its report is to be shown.
    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn asked(&self) -> bool {
        self.running.is_some() || self.alert.is_some()
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn prepare(&mut self, document: Arc<PreparedDocument>, files: Arc<MessageFiles>) {
        self.prepared = Some((document, files));
    }

    /// The report whose alert is on screen.
    #[cfg(feature = "native-capture")]
    pub(super) fn shown_report(&self) -> Option<&MessageExportReport> {
        match &self.alert {
            Some(AlertStage::Asking(report, ..)) => Some(report),
            _ => None,
        }
    }

    /// How many files the panel asks a place for, and the name to propose
    /// when it is one.
    pub(super) fn requested(&self) -> Option<(usize, Option<String>)> {
        let (_, files) = self.prepared.as_ref()?;
        let name = files.name.as_deref();
        Some((
            files.count(),
            name.map(arcforge_core::archive::local_file_name),
        ))
    }
}

/// Where the messages go.
pub(super) enum Target {
    /// A file of the save panel. The job takes it, because Windows replaces
    /// no file that is open.
    File(PathBuf, Mutex<Option<ChosenFile>>),
    Folder(PathBuf),
}

impl Target {
    pub(super) fn path(&self) -> &PathBuf {
        match self {
            Self::File(path, _) | Self::Folder(path) => path,
        }
    }
}

/// The messages in the selected entries and folders. A message is a folder in
/// the list, and what counts is that itself is selected, not only its parts.
pub(super) fn prepare(
    document: &PreparedDocument,
    selected: std::collections::BTreeSet<EntryId>,
    folders: std::collections::BTreeSet<String>,
    cancel: &CancellationToken,
) -> Result<Arc<MessageFiles>, ArchiveError> {
    let mut selected = selected;
    for entry in document.snapshot.entries.iter().filter(|e| e.is_directory) {
        check_cancel(cancel)?;
        let path = entry.name.display.trim_end_matches('/');
        if folders.contains(&format!("{path}/")) {
            selected.insert(entry.id);
        }
    }
    let selected = document.expand_selection(selected, folders, cancel)?;
    let selection = ExtractionSelection::ExactEntries(selected.into_iter().collect());
    message_files(&document.snapshot, &selection, cancel).map(Arc::new)
}

pub(super) fn write(
    document: &PreparedDocument,
    files: &MessageFiles,
    target: &Target,
    cancel: &CancellationToken,
    progress: &ReportProgress,
) -> Result<MessageExportReport, ArchiveError> {
    let show = |done, total, bytes| {
        progress(JobProgress::Work {
            action: ACTION,
            progress: WorkProgress::step(WorkPhase::Writing, done, total, bytes),
        });
    };
    // The user asked for the export and can stop it.
    let stream = StreamLimits {
        decoder_memory: document.decoder_memory(),
        ..StreamLimits::user_started()
    };
    match target {
        Target::File(_, chosen) => {
            let chosen = chosen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .ok_or(ArchiveError::DestinationChanged)?;
            files.write_one(chosen, &stream, cancel, &mut |now| {
                show(0, 1, now.total_bytes_written);
            })
        }
        Target::Folder(folder) => {
            let limits = ExtractionLimits {
                stream,
                ..ExtractionLimits::default()
            };
            files.write_into(folder, &limits, cancel, &mut |now| {
                show(now.completed_entries, now.total_entries, now.bytes_written);
            })
        }
    }
}

/// What the files do not have, for Activity: a line for each thing.
pub(super) fn activity_lines(report: &MessageExportReport) -> Vec<String> {
    let mut lines = vec![REBUILT.to_owned()];
    for file in &report.files {
        lines.extend(
            file.notes()
                .into_iter()
                .map(|note| format!("{}: {note}", file.path)),
        );
    }
    lines.extend(problems(report));
    if report.parts_left_out > 0 {
        lines.push(format!(
            "Not exported: {} of a message without the message. Extract them instead.",
            counted(report.parts_left_out, "selected part", "selected parts")
        ));
    }
    lines
}

/// What could not be read, each with the file that lacks it.
fn problems(report: &MessageExportReport) -> impl Iterator<Item = String> + '_ {
    let parts = report.files.iter().flat_map(|file| {
        file.damaged
            .iter()
            .map(move |damaged| format!("{}: {damaged}", file.path))
    });
    let messages = report
        .unread
        .iter()
        .map(|message| format!("{}: {}", message.path, message.reason));
    parts.chain(messages)
}

/// What the status line says after an export.
fn status(report: &MessageExportReport) -> String {
    let files = report.files.len() as u64;
    let of = counted(report.planned, "message", "messages");
    match report.status {
        ExtractionStatus::Cancelled => {
            return format!("Export canceled. Written: {files} of {of}.");
        }
        ExtractionStatus::Failed => {
            return format!("Export stopped. Written: {files} of {of}.");
        }
        ExtractionStatus::Completed => {}
    }
    let mut text = format!(
        "Exported {} · {} · Rebuilt from the Outlook file, not as received",
        counted(files, "message", "messages"),
        format_bytes(report.bytes_written)
    );
    if report.incomplete() {
        text.push_str(" · Activity lists what could not be read");
    } else if report.files.iter().any(|file| !file.notes().is_empty()) {
        text.push_str(" · Activity lists what is not in them");
    }
    text
}

impl ArchiveWorkspace {
    /// Whether Export as EML… belongs in the menu of a row.
    pub(super) fn document_exports_messages(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|document| document.snapshot.exports_messages())
    }

    /// Whether a message, or a folder that can have messages, is selected.
    pub(super) fn selection_exports_messages(&self) -> bool {
        self.document_exports_messages()
            && (!self.selected_folders.is_empty()
                || self.document.as_ref().is_some_and(|document| {
                    self.selected_entries
                        .iter()
                        .any(|&id| document.snapshot.has_messages(id))
                }))
    }

    pub(super) fn open_message_export(&mut self, context: &egui::Context) {
        if !self.toolbar_state().can_export_messages {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        self.message_export.forget();
        self.submit(
            Task::PrepareMessages {
                document,
                selected: self.selected_entries.clone(),
                folders: self.selected_folders.clone(),
            },
            true,
            "Finding the messages to export…",
            context,
        );
        self.message_export.preparing = self.current.is_some();
    }

    pub(super) fn messages_prepared(&mut self, files: Arc<MessageFiles>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        self.status = if files.count() == 1 {
            "Choose a file for the message.".into()
        } else {
            format!(
                "Choose a folder for {}.",
                counted(files.count() as u64, "message", "messages")
            )
        };
        self.message_export.prepared = Some((document, files));
        self.native_picker_request = Some(NativePickerPurpose::ExportMessages);
    }

    /// The panel closed: write the messages, or forget them.
    pub(super) fn message_destination_picked(
        &mut self,
        path: Option<PathBuf>,
        context: &egui::Context,
    ) {
        let Some((document, files)) = self.message_export.prepared.take() else {
            return;
        };
        let Some(path) = path else {
            self.status = "Export canceled.".into();
            return;
        };
        if self.source_changed
            || self
                .document
                .as_ref()
                .is_none_or(|current| !Arc::ptr_eq(current, &document))
        {
            self.error = Some("The document changed. Export the messages again.".into());
            return;
        }
        let target = if files.count() == 1 {
            // The panel asked about a file that is there now, and about no
            // other.
            match ChosenFile::after_panel(path.clone()) {
                Ok(chosen) => Target::File(path, Mutex::new(Some(chosen))),
                Err(error) => {
                    self.error = Some(native_path::archive_error(&error));
                    return;
                }
            }
        } else {
            Target::Folder(path)
        };
        self.submit(
            Task::ExportMessages {
                document,
                files,
                target,
            },
            true,
            "Exporting messages…",
            context,
        );
        if self.current.is_some() {
            self.message_export.running = Some(false);
        }
    }

    pub(super) fn messages_exported(&mut self, report: MessageExportReport) {
        self.status = status(&report);
        self.error = report.error.as_ref().and_then(|error| {
            (*error != ArchiveError::Cancelled).then(|| native_path::archive_error(error))
        });
        if report.incomplete() {
            self.message_export.alert = Some(AlertStage::Ask(Box::new(report)));
        }
    }

    pub(super) fn incomplete_alert(&self, report: &MessageExportReport) -> NativeAlert {
        let mut lines = problems(report);
        let mut detail = lines.by_ref().take(NAMED).collect::<Vec<_>>().join("\n");
        let more = lines.count() as u64;
        if more > 0 {
            detail.push_str(&format!("\nAnd {} more. Activity lists all of them.", more));
        }
        let written = report.files.len() as u64;
        // A canceled export can already have an incomplete message
        // on disk. Keep the end of the job separate from the missing
        // attachment in that particular message.
        #[cfg(target_os = "macos")]
        let stopped = match report.status {
            ExtractionStatus::Cancelled => Some("Export canceled."),
            ExtractionStatus::Failed => Some("Export stopped."),
            ExtractionStatus::Completed => None,
        };
        #[cfg(target_os = "macos")]
        if let Some(reason) = stopped {
            let total = counted(report.planned, "message", "messages");
            return self.message_export_warning(
                format!("{reason} Saved {written} of {total}."),
                format!("ArcForge could not read these items:\n{detail}"),
            );
        }
        let question = if report.planned == 1 {
            "The message was exported without the parts that ArcForge could not read.".into()
        } else {
            format!(
                "{written} of {} were exported, without what ArcForge could not read.",
                counted(report.planned, "message", "messages")
            )
        };
        self.message_export_warning(
            question,
            format!("The Outlook file is damaged. Not in the new files:\n{detail}"),
        )
    }

    fn message_export_warning(&self, question: String, detail: String) -> NativeAlert {
        NativeAlert {
            question,
            detail,
            details: None,
            actions: Vec::new(),
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Ok,
            appearance: self.appearance,
        }
    }

    pub(super) fn service_message_export<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        match self.message_export.alert.take() {
            Some(AlertStage::Ask(report)) if self.native_picker.is_none() => {
                let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
                let alert = self.incomplete_alert(&report);
                if let Some(future) = present_alert(&mut self.native_alerts, alert, parent) {
                    self.message_export.alert = Some(AlertStage::Asking(report, future, waker));
                }
            }
            Some(AlertStage::Asking(report, mut future, waker)) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(&waker)) {
                    Poll::Ready(NativeAlertAnswer::Unavailable(reason)) => {
                        eprintln!("arcforge: the native alert could not be shown: {reason}");
                    }
                    Poll::Ready(_) => {}
                    Poll::Pending => {
                        self.message_export.alert = Some(AlertStage::Asking(report, future, waker));
                    }
                }
            }
            waiting => self.message_export.alert = waiting,
        }
    }
}
