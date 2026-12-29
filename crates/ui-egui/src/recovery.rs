//! RAR recovery data on the desktop (#83). Archive > Rebuild Volumes checks a
//! volume set against its recovery volumes (.rev) and rebuilds the missing
//! and damaged volumes from them; Archive > Repair Archive writes a repaired
//! copy of an archive from its recovery record. The alert about a file
//! that did not open offers the same two steps where they can help.
//!
//! The check, the rebuild and the repair run on the archive worker with
//! progress in the status line and Cancel, and none of them changes a file
//! it reads. Rebuilt volumes and repaired copies are new files, checked
//! before they get their names; a file is never replaced, so a damaged
//! volume, which stays in the set's folder, is rebuilt into another folder.
//! Every question and every result is a native alert, and the folder and
//! the repaired copy's name are chosen in the platform's panels.
//!
//! A repaired copy is suggested as "<name> repaired.rar" beside the
//! archive, as Save As suggests "<name> edited.zip": the copy sorts next to
//! the original and keeps the .rar extension. RAR's own "fixed.<name>"
//! would sort it away from the original.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::rar::{
    RebuildReport, RepairReport, VolumeCondition, VolumeSetCheck, repair_rar,
};
use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, CancellationToken, RecoveryData, WorkPhase, WorkProgress,
    WorkProgressSink, escape_display,
};
#[cfg(not(target_os = "macos"))]
use arcforge_core::archive::{
    ArchivePassword,
    rar::{check_rar_volume_set, rebuild_rar_volume_set},
};
#[cfg(target_os = "macos")]
use arcforge_core::archive::{
    ArchiveSnapshot,
    rar::{
        ReviewedRebuild, VolumeReview, rebuild_reviewed_set, repair_open_rar, review_rar_volume_set,
    },
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::file_access::Need;
use super::jobs::{JobProgress, ReportProgress, Task};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, present_alert,
};
use super::open_failure::reveal_label;
use super::{ArchiveWorkspace, NativePickerPurpose, PickerRepaint, archive_label, native_path};

/// The most volumes the alert's text names; the rest are counted.
const NAMED_VOLUMES: usize = 5;
/// The most lines the alert's details list.
const DETAIL_LINES: usize = 50;

/// The platform's capitalization: sentence case on Windows, title case on
/// macOS and GNOME.
fn label(title: &'static str, sentence: &'static str) -> &'static str {
    if cfg!(target_os = "windows") {
        sentence
    } else {
        title
    }
}

/// Archive > Repair Archive.
pub(super) fn repair_title() -> &'static str {
    label("Repair Archive…", "Repair archive…")
}

/// Archive > Rebuild Volumes.
pub(super) fn rebuild_title() -> &'static str {
    label("Rebuild Volumes…", "Rebuild volumes…")
}

/// Where Repair Archive is, for a sentence: "Archive > Repair Archive", in the
/// platform's capitalization and without the ellipsis.
pub(super) fn repair_menu_path() -> String {
    format!("Archive > {}", repair_title().trim_end_matches('…'))
}

/// Where Rebuild Volumes is, for a sentence, as [`repair_menu_path`].
pub(super) fn rebuild_menu_path() -> String {
    format!("Archive > {}", rebuild_title().trim_end_matches('…'))
}

/// The work a recovery task does on the worker.
pub(super) enum RecoveryTask {
    /// Check the set that `path`, a volume or a recovery volume, belongs
    /// to. Writes nothing.
    Check { path: PathBuf },
    /// Rebuild the set's missing and damaged volumes into `folder`.
    Rebuild {
        path: PathBuf,
        folder: PathBuf,
        #[cfg(target_os = "macos")]
        review: Arc<VolumeReview>,
    },
    /// Write a repaired copy of `source` as `destination`.
    Repair {
        source: PathBuf,
        destination: PathBuf,
        #[cfg(not(target_os = "macos"))]
        password: Option<ArchivePassword>,
        #[cfg(target_os = "macos")]
        snapshot: Option<Arc<ArchiveSnapshot>>,
    },
}

/// What a recovery task found or wrote.
pub(super) enum RecoveryCompleted {
    #[cfg(not(target_os = "macos"))]
    Checked(Box<VolumeSetCheck>),
    #[cfg(target_os = "macos")]
    Checked(Arc<VolumeReview>),
    Rebuilt(Box<RebuildReport>),
    Repaired(Box<RepairReport>),
}

impl RecoveryTask {
    /// The files and folders it reads and writes.
    pub(super) fn paths(&self) -> Vec<&Path> {
        match self {
            Self::Check { path } => vec![path],
            Self::Rebuild { path, folder, .. } => vec![path, folder],
            Self::Repair {
                source,
                destination,
                ..
            } => vec![source, destination],
        }
    }

    /// Run on the worker. Progress counts MiB read or written.
    pub(super) fn execute(
        &self,
        cancel: &CancellationToken,
        progress: &ReportProgress,
    ) -> Result<RecoveryCompleted, ArchiveError> {
        let sink = {
            let progress = Arc::clone(progress);
            WorkProgressSink::new(move |sample| progress(JobProgress::Recovery(sample)))
        };
        match self {
            #[cfg(target_os = "macos")]
            Self::Check { path } => review_rar_volume_set(path, cancel, &sink)
                .map(|review| RecoveryCompleted::Checked(Arc::new(review))),
            #[cfg(target_os = "macos")]
            Self::Rebuild { review, folder, .. } => {
                Ok(match rebuild_reviewed_set(review, folder, cancel, &sink)? {
                    ReviewedRebuild::Revised(review) => {
                        RecoveryCompleted::Checked(Arc::new(review))
                    }
                    ReviewedRebuild::Rebuilt(report) => {
                        RecoveryCompleted::Rebuilt(Box::new(report))
                    }
                })
            }
            #[cfg(target_os = "macos")]
            Self::Repair {
                source,
                destination,
                snapshot,
            } => {
                let report = match snapshot {
                    Some(snapshot) => repair_open_rar(snapshot, destination, cancel, &sink)?,
                    None => repair_rar(source, destination, None, cancel, &sink)?,
                };
                Ok(RecoveryCompleted::Repaired(Box::new(report)))
            }
            #[cfg(not(target_os = "macos"))]
            Self::Check { path } => check_rar_volume_set(path, cancel, &sink)
                .map(|check| RecoveryCompleted::Checked(Box::new(check))),
            #[cfg(not(target_os = "macos"))]
            Self::Rebuild { path, folder } => rebuild_rar_volume_set(path, folder, cancel, &sink)
                .map(|report| RecoveryCompleted::Rebuilt(Box::new(report))),
            #[cfg(not(target_os = "macos"))]
            Self::Repair {
                source,
                destination,
                password,
            } => repair_rar(source, destination, password.as_ref(), cancel, &sink)
                .map(|report| RecoveryCompleted::Repaired(Box::new(report))),
        }
    }
}

/// What runs on the worker, for the status line and for a failure.
#[derive(Clone, Debug)]
enum Running {
    Check { path: PathBuf },
    Rebuild { path: PathBuf, folder: PathBuf },
    Repair { source: PathBuf },
}

impl Running {
    /// The status line's action, as in "Checking the volumes of “a.rar”".
    fn action(&self) -> String {
        match self {
            Self::Check { path } => format!("Checking the volumes of “{}”", archive_label(path)),
            Self::Rebuild { path, .. } => {
                format!("Rebuilding the volumes of “{}”", archive_label(path))
            }
            Self::Repair { source } => format!("Repairing “{}”", archive_label(source)),
        }
    }
}

/// A step a recovery alert offers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum RecoveryAction {
    /// Rebuild the set of `path` into `folder`.
    Rebuild { path: PathBuf, folder: PathBuf },
    /// Choose a folder for the rebuilt volumes of the set of `path`.
    RebuildIntoFolder { path: PathBuf },
    /// Open `path`, with files chosen for names it needs beside it.
    Open {
        path: PathBuf,
        sidecars: Vec<(OsString, PathBuf)>,
    },
    /// Open the repaired copy at `path`.
    OpenRepaired(PathBuf),
    /// Show `path` in the file manager.
    Reveal(PathBuf),
}

impl RecoveryAction {
    fn alert_action(&self) -> AlertAction {
        let (label, access_key) = match self {
            Self::Rebuild { .. } => ("Rebuild", 'R'),
            Self::RebuildIntoFolder { .. } => {
                (label("Rebuild into Folder…", "Rebuild into folder…"), 'F')
            }
            Self::OpenRepaired(_) => (label("Open Repaired Archive", "Open repaired archive"), 'O'),
            Self::Open { .. } => (label("Open Archive", "Open archive"), 'O'),
            Self::Reveal(_) => (
                reveal_label(),
                if cfg!(target_os = "windows") {
                    'l'
                } else {
                    'F'
                },
            ),
        };
        AlertAction {
            label: label.into(),
            access_key,
        }
    }
}

/// A recovery alert and the steps behind its buttons.
#[derive(Clone, Debug)]
pub(super) struct Finding {
    pub alert: NativeAlert,
    pub actions: Vec<RecoveryAction>,
}

impl Finding {
    fn new(
        question: String,
        detail: String,
        details: Option<String>,
        kind: AlertKind,
        dismiss: Dismiss,
        actions: Vec<RecoveryAction>,
        appearance: arcforge_core::settings::Appearance,
    ) -> Self {
        Self {
            alert: NativeAlert {
                question,
                detail,
                details,
                actions: actions.iter().map(RecoveryAction::alert_action).collect(),
                close_requested: None,
                loses_data: false,
                destructive: None,
                document_close: false,
                kind,
                dismiss,
                appearance,
            },
            actions,
        }
    }
}

type Answer = Pin<Box<dyn Future<Output = NativeAlertAnswer> + Send>>;

enum AlertStage {
    Ask(Box<Finding>),
    Asking {
        finding: Box<Finding>,
        future: Answer,
        waker: Waker,
    },
}

/// Archive > Rebuild Volumes and Archive > Repair Archive.
#[derive(Default)]
pub(super) struct RecoveryState {
    /// What runs on the worker, and whether Cancel was requested.
    running: Option<(Running, bool)>,
    /// The set the folder panel chooses a folder for, by the file checked.
    pub(super) rebuild_into: Option<PathBuf>,
    /// The archive the save panel chooses a repaired copy's name for.
    pub(super) repair_source: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    repair_snapshot: Option<Arc<ArchiveSnapshot>>,
    /// Keep a review through the folder panel and an occupied-name retry.
    #[cfg(target_os = "macos")]
    review: Option<Arc<VolumeReview>>,
    alert: Option<AlertStage>,
    /// The capture scenes that started their step, and whether scene 92
    /// asked to open its archive.
    #[cfg(feature = "native-capture")]
    pub(super) capture_started: Vec<super::native_capture::Scene>,
    #[cfg(feature = "native-capture")]
    pub(super) capture_opened: bool,
}

impl RecoveryState {
    #[cfg(target_os = "macos")]
    pub(super) fn dismiss_picker(&mut self, purpose: &NativePickerPurpose) {
        match purpose {
            NativePickerPurpose::RebuildFolder => {
                self.review = None;
                self.rebuild_into = None;
            }
            NativePickerPurpose::RepairDestination => {
                self.repair_snapshot = None;
                self.repair_source = None;
            }
            _ => {}
        }
    }

    /// A check, rebuild or repair runs on the worker.
    pub(super) fn running(&self) -> bool {
        self.running.is_some()
    }

    pub(super) fn cancel_requested(&self) -> bool {
        matches!(self.running, Some((_, true)))
    }
}

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

/// `“a.rar”, “b.rar” and “c.rar”`, naming at most [`NAMED_VOLUMES`].
fn names<'a>(paths: impl IntoIterator<Item = &'a Path>) -> String {
    let quoted: Vec<String> = paths
        .into_iter()
        .map(|path| format!("“{}”", archive_label(path)))
        .collect();
    let mut named: Vec<String> = quoted.iter().take(NAMED_VOLUMES).cloned().collect();
    if quoted.len() > NAMED_VOLUMES {
        named.push(format!("{} more", quoted.len() - NAMED_VOLUMES));
    }
    match named.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The folder a set's volumes are in, by its name.
fn folder_label(path: &Path) -> String {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| ".".into(), archive_label)
}

/// "Missing: “a.part2.rar”. Damaged: “a.part3.rar”."
fn problem_sentences(check: &VolumeSetCheck) -> String {
    let mut text = String::new();
    for (condition, title) in [
        (VolumeCondition::Missing, "Missing"),
        (VolumeCondition::Damaged, "Damaged"),
    ] {
        let paths: Vec<&Path> = check
            .volumes
            .iter()
            .filter(|volume| volume.condition == condition)
            .map(|volume| volume.path.as_path())
            .collect();
        if !paths.is_empty() {
            let _ = write!(text, "{title}: {}. ", names(paths));
        }
    }
    text
}

/// One line per volume and recovery volume, for the details.
fn check_lines(check: &VolumeSetCheck) -> String {
    let mut lines: Vec<String> = check
        .volumes
        .iter()
        .map(|volume| {
            format!(
                "{}: {}",
                archive_label(&volume.path),
                volume.condition.label()
            )
        })
        .collect();
    lines.extend(check.recovery_volumes.iter().map(|volume| {
        match (&volume.problem, volume.usable) {
            (_, true) => format!("{}: Usable recovery volume", archive_label(&volume.path)),
            (Some(problem), false) => format!(
                "{}: Not usable: {}",
                archive_label(&volume.path),
                escape_display(problem)
            ),
            (None, false) => format!("{}: Not usable", archive_label(&volume.path)),
        }
    }));
    let more = lines.len().saturating_sub(DETAIL_LINES);
    lines.truncate(DETAIL_LINES);
    if more > 0 {
        lines.push(format!("and {more} more"));
    }
    lines.join("\n")
}

/// The set's name for people: its first volume's, missing or not.
fn set_name(check: &VolumeSetCheck, fallback: &Path) -> String {
    archive_label(
        check
            .volumes
            .first()
            .map_or(fallback, |volume| volume.path.as_path()),
    )
}

/// The alert after a check of the set that `selected` belongs to.
pub(super) fn check_finding(
    check: &VolumeSetCheck,
    selected: &Path,
    appearance: arcforge_core::settings::Appearance,
) -> Finding {
    let set = set_name(check, selected);
    let summary = check.summary();
    let details = Some(check_lines(check));
    let to_rebuild: Vec<_> = check.to_rebuild().collect();
    if to_rebuild.is_empty() {
        return Finding::new(
            format!("Nothing in the set of “{set}” needs rebuilding."),
            summary,
            details,
            AlertKind::Question,
            Dismiss::Ok,
            Vec::new(),
            appearance,
        );
    }
    let problems = problem_sentences(check);
    if !check.can_rebuild {
        return Finding::new(
            format!("The volumes of “{set}” cannot be rebuilt."),
            format!("{problems}{summary} Nothing was written."),
            details,
            AlertKind::Error,
            Dismiss::Ok,
            Vec::new(),
            appearance,
        );
    }
    let missing = to_rebuild
        .iter()
        .filter(|volume| volume.condition == VolumeCondition::Missing)
        .count();
    let damaged = to_rebuild.len() - missing;
    let question = match (missing, damaged) {
        (1, 0) => format!("Rebuild the missing volume of “{set}”?"),
        (0, 1) => format!("Rebuild the damaged volume of “{set}”?"),
        (_, 0) => format!("Rebuild {missing} missing volumes of “{set}”?"),
        (0, _) => format!("Rebuild {damaged} damaged volumes of “{set}”?"),
        _ => format!("Rebuild {} volumes of “{set}”?", to_rebuild.len()),
    };
    let folder = check
        .volumes
        .first()
        .and_then(|volume| volume.path.parent())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let into_folder = RecoveryAction::RebuildIntoFolder {
        path: selected.to_owned(),
    };
    if damaged > 0 {
        return Finding::new(
            question,
            format!(
                "{problems}{summary} ArcForge never replaces a file, so a damaged volume stays as it is: choose another folder for the rebuilt volumes."
            ),
            details,
            AlertKind::Warning,
            Dismiss::Cancel,
            vec![into_folder],
            appearance,
        );
    }
    Finding::new(
        question,
        format!(
            "{problems}{summary} Rebuild writes {} into “{}”, beside the set, and changes no file of the set.",
            if missing == 1 { "it" } else { "them" },
            folder_label(&check.volumes[0].path),
        ),
        details,
        AlertKind::Question,
        Dismiss::Cancel,
        vec![
            RecoveryAction::Rebuild {
                path: selected.to_owned(),
                folder,
            },
            into_folder,
        ],
        appearance,
    )
}

/// The first volume to open after a rebuild, and the files to use for the
/// names it needs that are not beside it: rebuilt volumes in another
/// folder are used in place of the damaged ones.
pub(super) fn open_rebuilt(report: &RebuildReport) -> Option<RecoveryAction> {
    // A volume is rebuilt under the name it has in the set.
    let location = |index: usize| -> Option<PathBuf> {
        let volume = &report.check.volumes.get(index)?.path;
        Some(
            report
                .written
                .iter()
                .find(|written| written.file_name() == volume.file_name())
                .unwrap_or(volume)
                .clone(),
        )
    };
    let first = location(0)?;
    let folder = first.parent().map(Path::to_path_buf);
    let mut sidecars = Vec::new();
    for index in 1..report.check.volumes.len() {
        let Some(path) = location(index) else {
            continue;
        };
        if path.parent().map(Path::to_path_buf) != folder
            && let Some(name) = path.file_name()
        {
            sidecars.push((name.to_owned(), path));
        }
    }
    Some(RecoveryAction::Open {
        path: first,
        sidecars,
    })
}

/// The alert after a rebuild.
pub(super) fn rebuild_finding(
    report: &RebuildReport,
    selected: &Path,
    appearance: arcforge_core::settings::Appearance,
) -> Finding {
    let set = set_name(&report.check, selected);
    let mut actions: Vec<RecoveryAction> = open_rebuilt(report).into_iter().collect();
    if report.written.is_empty() {
        if let Some(first) = report.check.volumes.first() {
            actions.push(RecoveryAction::Reveal(first.path.clone()));
        }
        return Finding::new(
            format!("Nothing in the set of “{set}” needed rebuilding."),
            report.check.summary(),
            Some(check_lines(&report.check)),
            AlertKind::Question,
            Dismiss::Ok,
            actions,
            appearance,
        );
    }
    let written = report.written.len();
    let mut detail = format!(
        "ArcForge wrote {} into “{}” and checked {} against the recovery volumes. No file of the set was changed.",
        names(report.written.iter().map(PathBuf::as_path)),
        folder_label(&report.written[0]),
        if written == 1 { "it" } else { "them" },
    );
    let damaged = report
        .check
        .volumes
        .iter()
        .filter(|volume| volume.condition == VolumeCondition::Damaged)
        .count();
    if damaged > 0 {
        let _ = write!(
            detail,
            " The damaged {} in “{}” {} not replaced; Open Archive opens the set with the rebuilt {} in {} place.",
            if damaged == 1 { "volume" } else { "volumes" },
            folder_label(&report.check.volumes[0].path),
            if damaged == 1 { "was" } else { "were" },
            if damaged == 1 { "volume" } else { "volumes" },
            if damaged == 1 { "its" } else { "their" },
        );
    }
    for warning in &report.post_commit_warnings {
        let _ = write!(
            detail,
            " {}",
            super::sentences(std::slice::from_ref(warning))
        );
    }
    actions.push(RecoveryAction::Reveal(report.written[0].clone()));
    Finding::new(
        format!(
            "Rebuilt {} of “{set}”.",
            count(written, "volume", "volumes")
        ),
        detail,
        Some(
            report
                .written
                .iter()
                .map(|path| native_path::display(path))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        if report.post_commit_warnings.is_empty() {
            AlertKind::Question
        } else {
            AlertKind::Warning
        },
        Dismiss::Ok,
        actions,
        appearance,
    )
}

/// The alert after a repair.
pub(super) fn repair_finding(
    report: &RepairReport,
    appearance: arcforge_core::settings::Appearance,
) -> Finding {
    let name = archive_label(&report.source);
    let repaired =
        report.data_repaired || report.recovery_record_rebuilt || report.end_record_rebuilt;
    let mut detail = format!(
        "{} The copy is “{}” in “{}”; “{name}” was not changed.",
        report.summary(),
        archive_label(&report.destination),
        folder_label(&report.destination),
    );
    for warning in &report.post_commit_warnings {
        let _ = write!(
            detail,
            " {}",
            super::sentences(std::slice::from_ref(warning))
        );
    }
    Finding::new(
        if repaired {
            format!("Repaired “{name}”.")
        } else {
            format!("“{name}” needed no repair.")
        },
        detail,
        Some(native_path::display(&report.destination)),
        if report.post_commit_warnings.is_empty() {
            AlertKind::Question
        } else {
            AlertKind::Warning
        },
        Dismiss::Ok,
        vec![
            RecoveryAction::OpenRepaired(report.destination.clone()),
            RecoveryAction::Reveal(report.destination.clone()),
        ],
        appearance,
    )
}

/// `text` with its first letter in upper case and a period at its end.
fn sentence(text: &str) -> String {
    super::sentences(&[text.to_owned()])
}

/// Why the work stopped, as a sentence: the core's own words for what the
/// recovery data cannot do, without the kind of error before them.
fn reason(error: &ArchiveError) -> String {
    sentence(&match error {
        ArchiveError::Unsupported(message) | ArchiveError::InvalidArchive(message) => {
            escape_display(message)
        }
        _ => native_path::archive_error(error),
    })
}

/// The alert after a check, rebuild or repair that failed.
fn failure_finding(
    running: &Running,
    error: &ArchiveError,
    appearance: arcforge_core::settings::Appearance,
) -> Finding {
    let (question, detail, actions) = match (running, error) {
        (Running::Check { path }, _) => (
            format!(
                "The volumes of “{}” could not be checked.",
                archive_label(path)
            ),
            reason(error),
            Vec::new(),
        ),
        (Running::Rebuild { path, folder }, ArchiveError::DestinationExists(existing)) => (
            format!("The volumes of “{}” were not rebuilt.", archive_label(path)),
            format!(
                "“{}” is already in “{}”. ArcForge never replaces a file: rebuild into another folder. Nothing was written.",
                archive_label(Path::new(existing)),
                archive_label(folder),
            ),
            vec![RecoveryAction::RebuildIntoFolder { path: path.clone() }],
        ),
        (Running::Rebuild { path, .. }, _) => (
            format!("The volumes of “{}” were not rebuilt.", archive_label(path)),
            format!("{} Nothing was written.", reason(error)),
            Vec::new(),
        ),
        (Running::Repair { source }, ArchiveError::DestinationExists(existing)) => (
            format!("“{}” was not repaired.", archive_label(source)),
            format!(
                "A file named “{}” is already there, and ArcForge never replaces a file. Repair again and give the copy another name. Nothing was written.",
                archive_label(Path::new(existing)),
            ),
            Vec::new(),
        ),
        (
            Running::Repair { source },
            ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. },
        ) => (
            format!("“{}” was not repaired.", archive_label(source)),
            format!(
                "Its list of entries is encrypted, and ArcForge has no password for it that works. Open “{}” with its password, then choose {}. Nothing was written.",
                archive_label(source),
                repair_title().trim_end_matches('…'),
            ),
            Vec::new(),
        ),
        (Running::Repair { source }, _) => (
            format!("“{}” was not repaired.", archive_label(source)),
            format!("{} Nothing was written.", reason(error)),
            Vec::new(),
        ),
    };
    Finding::new(
        question,
        detail,
        None,
        AlertKind::Error,
        Dismiss::Ok,
        actions,
        appearance,
    )
}

/// The status line for a progress report of `action`, in MiB.
fn progress_status(action: &str, sample: &WorkProgress) -> String {
    let phase = match sample.phase {
        WorkPhase::Checking => "checking",
        WorkPhase::Writing => "writing",
        WorkPhase::CheckingWritten => "verifying",
        WorkPhase::Verifying | WorkPhase::Entries => "",
    };
    if sample.total == 0 {
        return format!("{action}…");
    }
    let space = if phase.is_empty() { "" } else { " " };
    format!(
        "{action}… {phase}{space}{} of {} MiB",
        sample.done.min(sample.total),
        sample.total
    )
}

/// The suggested name of the repaired copy of `source`.
pub(super) fn repaired_name(source: &Path) -> String {
    let stem = source
        .file_stem()
        .map_or_else(|| "Archive".into(), |stem| stem.to_string_lossy());
    format!("{stem} repaired.rar")
}

pub(super) fn repair_destination_mode(source: &Path) -> super::FilePickerMode {
    let name = repaired_name(source);
    #[cfg(target_os = "macos")]
    {
        super::FilePickerMode::SaveCopy {
            name,
            prompt: "Repair Copy",
            message: "Choose a new file. ArcForge will verify the repaired copy before saving it. The original will stay unchanged.",
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        super::FilePickerMode::Save { name }
    }
}

impl ArchiveWorkspace {
    /// Archive > Repair Archive and Archive > Rebuild Volumes: the open archive's
    /// provider repairs its format, as RAR does, the archive has the
    /// recovery data the step needs, a recovery record to repair from or a
    /// volume set to rebuild, and no alert of an earlier check or repair is
    /// still open.
    pub(super) fn can_use_recovery(&self, ready: bool, needs: fn(RecoveryData) -> bool) -> bool {
        if !self.has(arcforge_core::EditionFeature::Repair) {
            return false;
        }
        // Repair and Rebuild Volumes write files beside the archive, which
        // an archive inside another is not (#54).
        ready
            && !self.levels.is_nested()
            && self.recovery.alert.is_none()
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .capabilities()
                    .supports(ArchiveCapability::Repair)
                    && needs(document.snapshot.recovery_data())
            })
    }

    /// Why a recovery step cannot start now, or None when it can.
    fn recovery_blocked(&self) -> Option<&'static str> {
        if self.recovery.alert.is_some() {
            Some("Close the alert about the last check or repair first.")
        } else if !self.workspace_idle() {
            Some("Wait for the current task to finish, then try again.")
        } else {
            None
        }
    }

    /// Archive > Rebuild Volumes, or Rebuild Volumes… in the alert about a
    /// file that did not open: check the set of `path` on the worker.
    pub(super) fn start_rebuild(&mut self, path: PathBuf, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Repair) {
            return;
        }
        if let Some(reason) = self.recovery_blocked() {
            self.status = reason.into();
            return;
        }
        let folder = path.parent().unwrap_or(&path);
        let need = Need::read_folder(folder, "check the volumes in it");
        self.with_access([need], context, |workspace, allowed, context| {
            if !allowed {
                return;
            }
            let running = Running::Check { path: path.clone() };
            let status = format!("{}…", running.action());
            workspace.submit_recovery(RecoveryTask::Check { path }, running, &status, context);
        });
    }

    /// Archive > Repair Archive, or Repair… in the alert about a file that did
    /// not open: choose the repaired copy's name in the save panel.
    pub(super) fn start_repair(&mut self, source: PathBuf) {
        if !self.has(arcforge_core::EditionFeature::Repair) {
            return;
        }
        if let Some(reason) = self.recovery_blocked() {
            self.status = reason.into();
            return;
        }
        self.status = format!(
            "Choose a name for the repaired copy of “{}”.",
            archive_label(&source)
        );
        #[cfg(target_os = "macos")]
        {
            self.recovery.repair_snapshot = self
                .document
                .as_ref()
                .filter(|document| document.snapshot.path() == source)
                .map(|document| Arc::clone(&document.snapshot));
        }
        self.recovery.repair_source = Some(source);
        self.native_picker_request = Some(NativePickerPurpose::RepairDestination);
    }

    /// The save panel of Repair Archive closed.
    pub(super) fn repair_destination_chosen(
        &mut self,
        destination: Option<PathBuf>,
        context: &egui::Context,
    ) {
        let Some(source) = self.recovery.repair_source.take() else {
            return;
        };
        #[cfg(target_os = "macos")]
        let snapshot = self.recovery.repair_snapshot.take();
        let name = archive_label(&source);
        let Some(destination) = destination else {
            self.status = format!("“{name}” was not repaired: no name was chosen for the copy.");
            return;
        };
        // The session's password reads an archive whose list of entries is
        // encrypted; another file has none.
        #[cfg(not(target_os = "macos"))]
        let password = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == source)
            .and_then(|document| document.snapshot.password_for_reopen());
        let running = Running::Repair {
            source: source.clone(),
        };
        let status = format!("{}…", running.action());
        self.submit_recovery(
            RecoveryTask::Repair {
                source,
                destination,
                #[cfg(not(target_os = "macos"))]
                password,
                #[cfg(target_os = "macos")]
                snapshot,
            },
            running,
            &status,
            context,
        );
    }

    /// The folder panel of Rebuild into Folder… closed.
    pub(super) fn rebuild_folder_chosen(
        &mut self,
        folder: Option<PathBuf>,
        context: &egui::Context,
    ) {
        let Some(path) = self.recovery.rebuild_into.take() else {
            return;
        };
        let Some(folder) = folder else {
            #[cfg(target_os = "macos")]
            self.recovery.review.take();
            self.status = format!(
                "The volumes of “{}” were not rebuilt: no folder was chosen.",
                archive_label(&path)
            );
            return;
        };
        self.rebuild_into(path, folder, context);
    }

    fn rebuild_into(&mut self, path: PathBuf, folder: PathBuf, context: &egui::Context) {
        let need = Need::change_folder(&folder, "put the rebuilt volumes there");
        self.with_access([need], context, |workspace, allowed, context| {
            if allowed {
                workspace.rebuild_into_allowed(path, folder, context);
            } else {
                #[cfg(target_os = "macos")]
                workspace.recovery.review.take();
            }
        });
    }

    fn rebuild_into_allowed(&mut self, path: PathBuf, folder: PathBuf, context: &egui::Context) {
        if let Some(reason) = self.recovery_blocked() {
            self.status = reason.into();
            return;
        }
        #[cfg(target_os = "macos")]
        let Some(review) = self
            .recovery
            .review
            .as_ref()
            .filter(|review| review.source() == path)
            .cloned()
        else {
            self.start_rebuild(path, context);
            return;
        };
        let running = Running::Rebuild {
            path: path.clone(),
            folder: folder.clone(),
        };
        let status = format!("{}…", running.action());
        self.submit_recovery(
            RecoveryTask::Rebuild {
                path,
                folder,
                #[cfg(target_os = "macos")]
                review,
            },
            running,
            &status,
            context,
        );
    }

    fn submit_recovery(
        &mut self,
        task: RecoveryTask,
        running: Running,
        status: &str,
        context: &egui::Context,
    ) {
        let before = self.current;
        self.submit(Task::Recovery(task), false, status, context);
        // Only a new ticket means the worker took this request.
        if self.current.is_some() && self.current != before {
            self.recovery.running = Some((running, false));
            self.error = None;
        }
    }

    pub(super) fn show_recovery_progress(&mut self, sample: &WorkProgress) {
        if let Some((running, false)) = &self.recovery.running {
            self.status = progress_status(&running.action(), sample);
        }
    }

    pub(super) fn request_recovery_cancel(&mut self) -> bool {
        let Some((running, requested)) = &mut self.recovery.running else {
            return false;
        };
        if let Some(worker) = &mut self.worker {
            worker.cancel();
        }
        *requested = true;
        self.status = match running {
            Running::Check { .. } => "Cancellation requested; waiting for the check to stop…",
            Running::Rebuild { .. } => "Cancellation requested; waiting for the rebuild to stop…",
            Running::Repair { .. } => "Cancellation requested; waiting for the repair to stop…",
        }
        .into();
        true
    }

    /// The worker answered a recovery task.
    pub(super) fn finish_recovery(&mut self, result: Result<RecoveryCompleted, ArchiveError>) {
        let Some((running, _)) = self.recovery.running.take() else {
            return;
        };
        self.error = None;
        let finding = match (&running, result) {
            #[cfg(target_os = "macos")]
            (
                Running::Check { path } | Running::Rebuild { path, .. },
                Ok(RecoveryCompleted::Checked(review)),
            ) => {
                let check = review.check();
                self.status = check.summary();
                let mut finding = check_finding(check, path, self.appearance);
                if matches!(running, Running::Rebuild { .. }) {
                    finding.alert.detail.insert_str(
                        0,
                        "The volume set changed. Nothing was written. Review the current set. ",
                    );
                    finding.alert.loses_data = true;
                }
                self.recovery.review = (!finding.actions.is_empty()).then_some(review);
                finding
            }
            #[cfg(not(target_os = "macos"))]
            (Running::Check { path }, Ok(RecoveryCompleted::Checked(check))) => {
                self.status = check.summary();
                check_finding(&check, path, self.appearance)
            }
            (Running::Rebuild { path, .. }, Ok(RecoveryCompleted::Rebuilt(report))) => {
                self.status = if report.written.is_empty() {
                    format!(
                        "Nothing in the set of “{}” needed rebuilding.",
                        set_name(&report.check, path)
                    )
                } else {
                    format!(
                        "Rebuilt {} of “{}” · {}",
                        count(report.written.len(), "volume", "volumes"),
                        set_name(&report.check, path),
                        super::format_bytes(report.bytes)
                    )
                };
                rebuild_finding(&report, path, self.appearance)
            }
            (Running::Repair { source }, Ok(RecoveryCompleted::Repaired(report))) => {
                self.status = format!(
                    "Wrote the repaired copy “{}” · “{}” unchanged",
                    archive_label(&report.destination),
                    archive_label(source)
                );
                repair_finding(&report, self.appearance)
            }
            (_, Ok(_)) => return,
            (running, Err(ArchiveError::Cancelled)) => {
                #[cfg(target_os = "macos")]
                self.recovery.review.take();
                self.status = match running {
                    Running::Check { .. } => "The check of the volumes was canceled.".into(),
                    Running::Rebuild { .. } => {
                        "The rebuild was canceled; nothing was written.".into()
                    }
                    Running::Repair { .. } => {
                        "The repair was canceled; nothing was written.".into()
                    }
                };
                return;
            }
            (running, Err(error)) => {
                let finding = failure_finding(running, &error, self.appearance);
                self.status = finding.alert.question.clone();
                finding
            }
        };
        #[cfg(target_os = "macos")]
        if !finding
            .actions
            .iter()
            .any(|action| matches!(action, RecoveryAction::RebuildIntoFolder { .. }))
        {
            self.recovery.review = None;
        }
        self.recovery.alert = Some(AlertStage::Ask(Box::new(finding)));
    }

    /// The recovery alert waiting or on screen.
    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn recovery_alert(&self) -> Option<NativeAlert> {
        match self.recovery.alert.as_ref()? {
            AlertStage::Ask(finding) | AlertStage::Asking { finding, .. } => {
                Some(finding.alert.clone())
            }
        }
    }

    /// The steps behind the recovery alert's buttons.
    #[cfg(test)]
    pub(super) fn recovery_actions(&self) -> Vec<RecoveryAction> {
        match self.recovery.alert.as_ref() {
            Some(AlertStage::Ask(finding) | AlertStage::Asking { finding, .. }) => {
                finding.actions.clone()
            }
            None => Vec::new(),
        }
    }

    /// Answer the recovery alert as its presenter would.
    #[cfg(test)]
    pub(super) fn answer_recovery_alert(
        &mut self,
        answer: NativeAlertAnswer,
        context: &egui::Context,
    ) {
        if let Some(AlertStage::Ask(finding) | AlertStage::Asking { finding, .. }) =
            self.recovery.alert.take()
        {
            self.act_on_recovery(&finding, &answer, context);
        }
    }

    pub(super) fn recovery_alert_on_screen(&self) -> bool {
        matches!(self.recovery.alert, Some(AlertStage::Asking { .. }))
    }

    pub(super) fn service_recovery_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if self.native_picker.is_none()
            && matches!(self.recovery.alert, Some(AlertStage::Ask(_)))
            && let Some(AlertStage::Ask(finding)) = self.recovery.alert.take()
        {
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            let Some(future) =
                present_alert(&mut self.native_alerts, finding.alert.clone(), parent)
            else {
                return;
            };
            self.recovery.alert = Some(AlertStage::Asking {
                finding,
                future,
                waker,
            });
        }
        let answered = match &mut self.recovery.alert {
            Some(AlertStage::Asking { future, waker, .. }) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Ready(answer) => Some(answer),
                    Poll::Pending => None,
                }
            }
            _ => None,
        };
        if let Some(answer) = answered
            && let Some(AlertStage::Asking { finding, .. }) = self.recovery.alert.take()
        {
            self.act_on_recovery(&finding, &answer, context);
        }
    }

    fn act_on_recovery(
        &mut self,
        finding: &Finding,
        answer: &NativeAlertAnswer,
        context: &egui::Context,
    ) {
        let action = match answer {
            NativeAlertAnswer::Action(index) => finding.actions.get(*index).cloned(),
            NativeAlertAnswer::Cancel => None,
            NativeAlertAnswer::Unavailable(reason) => {
                eprintln!("arcforge: the native alert could not be shown: {reason}");
                None
            }
        };
        match action {
            None if finding.alert.dismiss == Dismiss::Cancel => {
                #[cfg(target_os = "macos")]
                self.recovery.review.take();
                self.status = "No volumes were rebuilt.".into();
            }
            None => {}
            Some(RecoveryAction::Rebuild { path, folder }) => {
                self.rebuild_into(path, folder, context);
            }
            Some(RecoveryAction::RebuildIntoFolder { path }) => {
                if let Some(reason) = self.recovery_blocked() {
                    self.status = reason.into();
                    return;
                }
                self.status = format!(
                    "Choose a folder for the rebuilt volumes of “{}”.",
                    archive_label(&path)
                );
                self.recovery.rebuild_into = Some(path);
                self.native_picker_request = Some(NativePickerPurpose::RebuildFolder);
            }
            Some(RecoveryAction::Open { path, sidecars }) => {
                if !sidecars.is_empty() {
                    *self.sidecars_for_open(&path) = Some((path.clone(), sidecars));
                }
                // Open asks about unsaved changes first, as any open does.
                self.open(path, context);
            }
            Some(RecoveryAction::OpenRepaired(path)) => self.open(path, context),
            Some(RecoveryAction::Reveal(path)) => {
                let Some(desktop) = self.help.desktop.clone() else {
                    return;
                };
                let name = archive_label(&path);
                self.on_helper_thread("arcforge-reveal", context, move || {
                    desktop
                        .reveal(&path)
                        .map_err(|error| format!("“{name}” could not be shown: {error}"))
                });
            }
        }
    }

    /// The panel's title and the folder it opens in, for Rebuild into
    /// Folder… and Repair Archive.
    pub(super) fn recovery_panel(
        &self,
        purpose: &NativePickerPurpose,
    ) -> (String, Option<PathBuf>) {
        match purpose {
            NativePickerPurpose::RepairDestination => {
                let source = self.recovery.repair_source.as_deref();
                (
                    source.map_or_else(
                        || "Save Repaired Archive".into(),
                        |source| format!("Save Repaired Copy of “{}”", archive_label(source)),
                    ),
                    source.and_then(Path::parent).map(Path::to_path_buf),
                )
            }
            _ => {
                let path = self.recovery.rebuild_into.as_deref();
                (
                    path.map_or_else(
                        || "Choose Folder for Rebuilt Volumes".into(),
                        |path| {
                            format!(
                                "Choose Folder for Rebuilt Volumes of “{}”",
                                archive_label(path)
                            )
                        },
                    ),
                    path.and_then(Path::parent).map(Path::to_path_buf),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::rar::{CheckedRecoveryVolume, CheckedVolume};

    fn set(conditions: &[VolumeCondition], usable: usize) -> VolumeSetCheck {
        let volumes: Vec<CheckedVolume> = conditions
            .iter()
            .enumerate()
            .map(|(index, &condition)| CheckedVolume {
                path: PathBuf::from(format!("set/Notes.part{}.rar", index + 1)),
                condition,
            })
            .collect();
        let rebuild = conditions
            .iter()
            .filter(|&&condition| condition != VolumeCondition::Intact)
            .count();
        VolumeSetCheck {
            format: "rar5",
            volumes,
            recovery_volumes: (0..2)
                .map(|index| CheckedRecoveryVolume {
                    path: PathBuf::from(format!("set/Notes.part{}.rev", index + 1)),
                    usable: index < usable,
                    problem: (index >= usable)
                        .then(|| "damaged: its checksum does not match".into()),
                })
                .collect(),
            can_rebuild: rebuild <= usable,
        }
    }

    #[test]
    fn a_missing_volume_offers_rebuild_beside_the_set_or_into_another_folder() {
        use VolumeCondition::{Intact, Missing};
        let check = set(&[Intact, Missing, Intact], 2);
        let selected = Path::new("set/Notes.part1.rar");
        let finding = check_finding(&check, selected, Default::default());
        assert_eq!(
            finding.alert.question,
            "Rebuild the missing volume of “Notes.part1.rar”?"
        );
        assert!(
            finding
                .alert
                .detail
                .starts_with("Missing: “Notes.part2.rar”. Of 3 volumes, 1 missing"),
            "{}",
            finding.alert.detail
        );
        assert!(finding.alert.detail.contains("into “set”"));
        assert_eq!(
            finding.actions,
            [
                RecoveryAction::Rebuild {
                    path: selected.into(),
                    folder: "set".into()
                },
                RecoveryAction::RebuildIntoFolder {
                    path: selected.into()
                }
            ]
        );
        assert_eq!(finding.alert.dismiss, Dismiss::Cancel);
        assert_eq!(finding.alert.default_action(), Some(0));
        let details = finding.alert.details.unwrap();
        assert!(details.contains("Notes.part2.rar: Missing"), "{details}");
        assert!(details.contains("Notes.part2.rev: Usable recovery volume"));
    }

    #[test]
    fn a_damaged_volume_is_rebuilt_only_into_another_folder() {
        use VolumeCondition::{Damaged, Intact, Missing};
        let check = set(&[Intact, Missing, Damaged], 2);
        let finding = check_finding(&check, Path::new("set/Notes.part2.rev"), Default::default());
        assert_eq!(
            finding.alert.question,
            "Rebuild 2 volumes of “Notes.part1.rar”?"
        );
        assert!(
            finding
                .alert
                .detail
                .starts_with("Missing: “Notes.part2.rar”. Damaged: “Notes.part3.rar”."),
            "{}",
            finding.alert.detail
        );
        assert!(finding.alert.detail.contains("never replaces a file"));
        assert_eq!(finding.actions.len(), 1);
        assert!(matches!(
            finding.actions[0],
            RecoveryAction::RebuildIntoFolder { .. }
        ));
    }

    #[test]
    fn too_few_recovery_volumes_and_an_intact_set_are_reports() {
        use VolumeCondition::{Intact, Missing};
        let check = set(&[Missing, Missing, Intact], 1);
        let finding = check_finding(&check, Path::new("set/Notes.part3.rar"), Default::default());
        assert_eq!(
            finding.alert.question,
            "The volumes of “Notes.part1.rar” cannot be rebuilt."
        );
        assert!(
            finding
                .alert
                .detail
                .contains("“Notes.part1.rar” and “Notes.part2.rar”")
        );
        assert!(finding.alert.detail.ends_with("Nothing was written."));
        assert_eq!(finding.alert.kind, AlertKind::Error);
        assert!(finding.actions.is_empty());
        assert_eq!(finding.alert.dismiss, Dismiss::Ok);

        let intact = check_finding(
            &set(&[Intact, Intact], 2),
            Path::new("set/Notes.part1.rar"),
            Default::default(),
        );
        assert_eq!(
            intact.alert.question,
            "Nothing in the set of “Notes.part1.rar” needs rebuilding."
        );
        assert!(intact.actions.is_empty());
        assert_eq!(intact.alert.dismiss, Dismiss::Ok);
    }

    #[test]
    fn many_volumes_are_counted_after_the_first_few() {
        let paths: Vec<PathBuf> = (1..=8)
            .map(|index| PathBuf::from(format!("Notes.part{index}.rar")))
            .collect();
        assert_eq!(
            names(paths.iter().map(PathBuf::as_path)),
            "“Notes.part1.rar”, “Notes.part2.rar”, “Notes.part3.rar”, “Notes.part4.rar”, “Notes.part5.rar” and 3 more"
        );
        assert_eq!(
            names(paths[..1].iter().map(PathBuf::as_path)),
            "“Notes.part1.rar”"
        );
    }

    #[test]
    fn a_rebuild_into_another_folder_opens_the_set_with_the_rebuilt_volumes() {
        use VolumeCondition::{Damaged, Intact, Missing};
        let mut check = set(&[Damaged, Missing, Intact], 2);
        check.can_rebuild = true;
        let report = RebuildReport {
            check,
            written: vec![
                PathBuf::from("other/Notes.part1.rar"),
                PathBuf::from("other/Notes.part2.rar"),
            ],
            bytes: 10,
            post_commit_warnings: Vec::new(),
        };
        assert_eq!(
            open_rebuilt(&report),
            Some(RecoveryAction::Open {
                path: "other/Notes.part1.rar".into(),
                sidecars: vec![("Notes.part3.rar".into(), "set/Notes.part3.rar".into())],
            })
        );
        let finding = rebuild_finding(
            &report,
            Path::new("set/Notes.part3.rar"),
            Default::default(),
        );
        assert_eq!(
            finding.alert.question,
            "Rebuilt 2 volumes of “Notes.part1.rar”."
        );
        assert!(
            finding
                .alert
                .detail
                .contains("The damaged volume in “set” was not replaced"),
            "{}",
            finding.alert.detail
        );
        assert_eq!(
            finding.actions[1],
            RecoveryAction::Reveal("other/Notes.part1.rar".into())
        );
        let labels: Vec<_> = finding
            .alert
            .actions
            .iter()
            .map(|action| action.label.to_string())
            .collect();
        assert_eq!(
            labels,
            [label("Open Archive", "Open archive"), reveal_label()]
        );
    }

    #[test]
    fn progress_counts_mebibytes_in_each_phase() {
        let sample = WorkProgress::step(WorkPhase::Writing, 3, 10, 3 << 20);
        assert_eq!(
            progress_status("Repairing “a.rar”", &sample),
            "Repairing “a.rar”… writing 3 of 10 MiB"
        );
        let sample = WorkProgress::step(WorkPhase::Checking, 0, 0, 0);
        assert_eq!(progress_status("Checking", &sample), "Checking…");
    }

    #[test]
    fn the_repaired_copy_is_named_after_the_archive() {
        assert_eq!(
            repaired_name(Path::new("dir/Notes.rar")),
            "Notes repaired.rar"
        );
        assert_eq!(
            repaired_name(Path::new("Notes.part1.rar")),
            "Notes.part1 repaired.rar"
        );
    }
}
