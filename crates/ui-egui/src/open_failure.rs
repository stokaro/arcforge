//! Say why a file did not open, from its content, and offer only the next
//! steps that can work for it (#150): Scan for Entries for a ZIP without a
//! usable end or directory, Open in Default App for a file that is not an
//! archive ArcForge reads, and showing the file in the file manager. A file
//! with an archive that does not start it, or with more than one, is opened
//! as the one the user chooses (#53), with one button per interpretation;
//! the same alert offers the other interpretations of a file that opened.
//! A missing or refused part of an archive, such as a volume of a set, is
//! chosen in the platform's open panel and the archive opened again with
//! it (#84). A RAR recovery volume, and a RAR set missing a volume with
//! recovery volumes beside it, offer Rebuild Volumes…; a damaged RAR offers
//! Repair… from its recovery record (#83). A file whose decoder needs more
//! memory than is available names the amount and offers Open Anyway,
//! which lets decoders take it for the rest of the run.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::Level;
use arcforge_core::access::{Access, Use};
use arcforge_core::archive::source::{Interpretation, SidecarKind};
use arcforge_core::archive::{
    ArchiveError, ArchivePassword, ArchiveSnapshot, OpenDiagnosis, OpenFailure, RECOVERED_FORMAT,
    UnsupportedLayout, diagnose_open, diagnose_opened,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::file_access::Need;
use super::jobs::Task;
use super::levels::Offer;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, present_alert,
};
use super::open_with::Applications;
use super::{ArchiveWorkspace, PickerRepaint, archive_label};

/// A file that did not open, and why.
#[derive(Debug)]
pub(super) struct OpenFailed {
    pub path: PathBuf,
    pub diagnosis: OpenDiagnosis,
    /// The document generation the failure belongs to. Opening or
    /// reverting anything since makes the alert's Scan for Entries stale.
    pub generation: u64,
    /// The interpretation the failed open was asked for, which a password
    /// retry keeps.
    pub open_as: Option<String>,
    /// The file opened, and the alert offers the other ways to read it
    /// (File > Open As) instead of reporting a failure.
    pub reopen: bool,
    /// A RAR volume is missing and files named as recovery volumes (.rev)
    /// of its set are beside it, so Rebuild Volumes… may rebuild it.
    pub recovery_volumes_beside: bool,
    /// The password the open was given, which Open Anyway opens with
    /// again, and where it came from, to remember it once the file opens.
    pub password: Option<ArchivePassword>,
    pub password_source: Option<super::password_prompt::Source>,
    /// An entry that did not open as an archive in its parent's window
    /// (#54), rather than a file.
    pub nested: Option<NestedTarget>,
    /// The App Sandbox refuses the file, or the folder with a file the
    /// archive needs: what to ask for before the archive opens again.
    pub refused: Option<Need>,
    /// A previous choice for this reference was rejected. Show the
    /// specific reason when asking again.
    pub rejected_choice: bool,
    /// The archive opened, and the data of this many files is in another file,
    /// which the alert offers to choose (#1139).
    pub without_data: Option<u64>,
    /// What the app can offer for a file above the level.
    pub offer: Offer,
}

/// The archives that the user wanted open without the file that has the rest of
/// their data. They are not asked about it again in this run.
static LEFT_WITHOUT: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

fn left_without() -> MutexGuard<'static, HashSet<PathBuf>> {
    LEFT_WITHOUT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The entry a nested open was for, and the level it was opened from.
pub(super) struct NestedTarget {
    pub parent: Arc<super::jobs::PreparedDocument>,
    pub entry: arcforge_core::archive::nesting::NestedEntry,
    /// The entry could not be copied from its parent, so nothing was
    /// detected: a damaged or encrypted entry, or a cycle.
    pub from_copy: bool,
}

impl std::fmt::Debug for NestedTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NestedTarget")
            .field("entry", &self.entry)
            .field("from_copy", &self.from_copy)
            .finish_non_exhaustive()
    }
}

impl NestedTarget {
    /// How messages name the entry: “inner.zip” in “outer.zip”. Every
    /// summary quotes the name once, so the parent goes inside the quotes'
    /// pair, as in `“{name}” is empty.`
    pub(super) fn quoted_name(&self) -> String {
        format!(
            "{}” in “{}",
            super::bounded_display(self.entry.file_name()),
            super::nested::level_label(&self.parent.snapshot)
        )
    }
}

impl OpenFailed {
    /// Read the file's start and end to say why it did not open. Blocking;
    /// called on the worker.
    pub(super) fn new(path: &Path, error: &ArchiveError) -> Self {
        let diagnosis = diagnose_open(path, error);
        let recovery_volumes_beside =
            matches!(
                &diagnosis.failure,
                OpenFailure::MissingSidecar { kind, .. } if kind.starts_with("volume")
            ) && arcforge_core::archive::rar::recovery_volumes_beside(path);
        Self {
            path: path.to_owned(),
            diagnosis,
            generation: 0,
            open_as: None,
            reopen: false,
            recovery_volumes_beside,
            password: None,
            password_source: None,
            nested: None,
            refused: None,
            rejected_choice: false,
            without_data: None,
            offer: Offer::default(),
        }
    }

    /// Find out whether the App Sandbox is why the file did not open.
    /// Blocking; called on the worker.
    pub(super) fn find_refused(&mut self, access: &Access) {
        if self.nested.is_some() {
            return;
        }
        self.refused = if !access.allows(&self.path, Use::Read) {
            Some(Need::read_file(&self.path))
        } else if self.sidecar().is_some()
            && self.diagnosis.failure.requested_dictionary().is_none()
            && let Some(folder) = self.path.parent()
            && !access.allows(folder, Use::Read)
        {
            Some(Need::read_folder(
                folder,
                &format!("open the other files of “{}”", archive_label(&self.path)),
            ))
        } else {
            None
        };
    }

    /// An entry of `parent` that did not open as an archive (#54): why,
    /// from its private copy when the copy was made, and otherwise the
    /// reason the copy failed, such as a damaged entry or a cycle.
    pub(super) fn nested(
        parent: &Arc<super::jobs::PreparedDocument>,
        entry: arcforge_core::archive::nesting::NestedEntry,
        failure: arcforge_core::archive::source::NestedOpenFailure,
        password: Option<ArchivePassword>,
    ) -> Self {
        let from_copy = failure.diagnosis.is_none();
        let diagnosis = failure.diagnosis.unwrap_or_else(|| {
            let technical = failure.error.to_string();
            let failure = match &failure.error {
                ArchiveError::PasswordRequired { .. } => {
                    OpenFailure::PasswordRequired { format: None }
                }
                ArchiveError::WrongPassword { evidence, .. } => OpenFailure::WrongPassword {
                    evidence: *evidence,
                },
                ArchiveError::Io(reason) => OpenFailure::Unreadable {
                    reason: reason.clone(),
                },
                // The parent's decoder needs it to copy the entry: Open
                // Anyway agrees to it for the parent, as for a file.
                ArchiveError::MemoryNeeded { needed, limit } => OpenFailure::MemoryNeeded {
                    needed: *needed,
                    limit: *limit,
                },
                _ => OpenFailure::Other {
                    reason: technical.clone(),
                },
            };
            OpenDiagnosis {
                failure,
                technical,
                hint: None,
            }
        });
        Self {
            path: parent.snapshot.path().to_owned(),
            diagnosis,
            generation: 0,
            open_as: entry.open_as.clone(),
            reopen: false,
            recovery_volumes_beside: false,
            password,
            password_source: None,
            nested: Some(NestedTarget {
                parent: Arc::clone(parent),
                entry,
                from_copy,
            }),
            refused: None,
            rejected_choice: false,
            without_data: None,
            offer: Offer::default(),
        }
    }

    /// The file that has the data which files of the open `snapshot` lack. `refused`
    /// says why the one that was chosen for it is not that file.
    fn missing_source(
        snapshot: &ArchiveSnapshot,
        generation: u64,
        refused: Option<&ArchiveError>,
    ) -> Option<Self> {
        let missing = snapshot.missing_source()?;
        Some(Self {
            path: snapshot.path().to_owned(),
            diagnosis: diagnose_opened(refused.unwrap_or(&missing.error)),
            generation,
            open_as: None,
            reopen: false,
            recovery_volumes_beside: false,
            password: None,
            password_source: None,
            nested: None,
            refused: None,
            rejected_choice: refused.is_some(),
            without_data: Some(missing.files),
            offer: Offer::default(),
        })
    }

    /// The other ways to read the open document `snapshot`, offered with the
    /// same buttons as a file that needs a choice. `nested` names the entry
    /// it is, when it is inside another archive.
    pub(super) fn other_interpretations(
        snapshot: &arcforge_core::archive::ArchiveSnapshot,
        level: Level,
        generation: u64,
        nested: Option<NestedTarget>,
    ) -> Option<Self> {
        let location = snapshot.location.as_ref()?;
        let layer = location.current()?;
        let others = location.alternatives(level);
        if others.is_empty() {
            return None;
        }
        Some(Self {
            path: snapshot.path().to_owned(),
            diagnosis: arcforge_core::archive::OpenDiagnosis {
                failure: OpenFailure::InterpretationRequired {
                    interpretations: others.into_iter().cloned().collect(),
                    content: None,
                },
                technical: format!("opened as {}", layer.interpretation.id),
                hint: None,
            },
            generation,
            open_as: None,
            reopen: true,
            recovery_volumes_beside: false,
            password: None,
            password_source: None,
            nested,
            refused: None,
            rejected_choice: false,
            without_data: None,
            offer: Offer::default(),
        })
    }

    fn name(&self) -> String {
        match &self.nested {
            Some(nested) => nested.quoted_name(),
            None => archive_label(&self.path),
        }
    }

    /// The way to ArcForge, when it opens what ArcForge Unpacker does not.
    fn points_to_arcforge(&self) -> Option<FailureAction> {
        (self.diagnosis.failure.opens_in_arcforge()).then_some(FailureAction::ShowArcForge)
    }

    /// The steps that can work for this file, the most useful first.
    /// Open in Default App needs the platform's application lists, since it
    /// goes by what the file contains, not by its name.
    pub(super) fn actions(&self, can_reveal: bool, can_list: bool) -> Vec<FailureAction> {
        if self.without_data.is_some() {
            return vec![FailureAction::ChooseFile];
        }
        let failure = &self.diagnosis.failure;
        let mut actions = Vec::new();
        if self.memory_needed().is_some() {
            actions.push(FailureAction::OpenAnyway);
        }
        if self.sidecar().is_some() {
            actions.push(FailureAction::ChooseFile);
        }
        // The store, or the page about the levels where the app has no store.
        if let Some(level) = self.needed_level() {
            let label = self.offer.label(level);
            return vec![FailureAction::ShowLevel { level, label }];
        }
        if self.rebuilds() {
            actions.push(FailureAction::RebuildVolumes);
        }
        if self.repairs() {
            actions.push(FailureAction::Repair);
        }
        // One button per way to read the file, in detection order. The
        // Windows task dialog, the GTK helper, zenity and the macOS NSAlert
        // sheet show any number of buttons.
        if let OpenFailure::InterpretationRequired {
            interpretations, ..
        } = failure
        {
            let places: Vec<_> = interpretations
                .iter()
                .map(|item| (item.label.as_str(), item.offset))
                .collect();
            let labels = open_as_labels(&places, cfg!(target_os = "windows"));
            for (index, (interpretation, label)) in interpretations.iter().zip(labels).enumerate() {
                actions.push(FailureAction::OpenAs {
                    index,
                    label,
                    access_key: interpretation.label.chars().next().unwrap_or('O'),
                });
            }
        }
        if self.reopen {
            return actions;
        }
        // An entry is not a file of its own: it cannot be scanned, shown
        // in the file manager or completed with a chosen part, and the
        // default app gets the entry itself.
        if self.nested.is_some() {
            actions.retain(|action| {
                matches!(
                    action,
                    FailureAction::OpenAs { .. } | FailureAction::OpenAnyway
                )
            });
            actions.extend(self.look_inside());
            if failure.type_example().is_some() {
                actions.push(FailureAction::OpenInDefaultApp);
            }
            // Without another step the status line says it, and no alert comes.
            if !actions.is_empty() {
                actions.extend(self.points_to_arcforge());
            }
            return actions;
        }
        if failure.can_scan() {
            actions.push(FailureAction::ScanEntries);
        }
        actions.extend(self.look_inside());
        if can_list && failure.type_example().is_some() {
            actions.push(FailureAction::OpenInDefaultApp);
        }
        actions.extend(self.points_to_arcforge());
        // Showing the file is offered beside at most one other step, so
        // the alert stays short.
        if can_reveal && actions.len() < 2 {
            actions.push(FailureAction::Reveal);
        }
        actions
    }

    /// List the files inside a document that is no archive. The alert says
    /// that ArcForge can do it, so this is its first button.
    fn look_inside(&self) -> Option<FailureAction> {
        self.diagnosis.failure.contents_format()?;
        let windows = cfg!(target_os = "windows");
        Some(FailureAction::OpenAs {
            index: 0,
            label: if windows {
                "Look inside"
            } else {
                "Look Inside"
            }
            .into(),
            access_key: 'I',
        })
    }

    /// The memory the open needs, when it is more than is available now,
    /// or than ArcForge takes without measuring it: Open Anyway lets this
    /// file's decoders take it.
    pub(super) fn memory_needed(&self) -> Option<u64> {
        match self.diagnosis.failure {
            OpenFailure::MemoryNeeded { needed, limit } if limit.asks() => Some(needed),
            _ => None,
        }
    }

    /// A RAR recovery volume, or a RAR set missing a volume with recovery
    /// volumes beside it: Rebuild Volumes… checks the set and rebuilds it.
    fn rebuilds(&self) -> bool {
        self.recovery_volumes_beside
            || matches!(
                self.diagnosis.failure,
                OpenFailure::UnsupportedLayout {
                    layout: UnsupportedLayout::RarRecoveryVolume
                }
            )
    }

    /// A RAR whose headers cannot be read: Repair… writes a repaired copy
    /// from its recovery record, if it has one.
    fn repairs(&self) -> bool {
        // A repaired copy is written beside a file, which an entry is not.
        self.nested.is_none()
            && matches!(
                self.diagnosis.failure,
                OpenFailure::BrokenArchive { format: "RAR", .. }
            )
    }

    /// What the failure means and what can be done, with the desktop's own
    /// steps for RAR recovery data named.
    pub(super) fn explanation(&self) -> String {
        if matches!(
            self.diagnosis.failure,
            OpenFailure::UnsupportedLayout {
                layout: UnsupportedLayout::RarRecoveryVolume
            }
        ) {
            return format!(
                "RAR uses a recovery volume to rebuild a missing or damaged volume of its set; it holds no files of its own. Open the set from one of its volumes, or choose {} to check the set and rebuild the volumes it lacks into new files.",
                super::recovery::rebuild_title()
            );
        }
        let mut explanation = self.diagnosis.explanation();
        if self.recovery_volumes_beside {
            let _ = write!(
                explanation,
                " Recovery volumes of the set are beside it: {} checks the set and can rebuild the missing volume from them.",
                super::recovery::rebuild_title()
            );
        }
        if self.repairs() {
            explanation.push_str(
                " If it has a recovery record, Repair… writes a repaired copy and leaves this file as it is.",
            );
        }
        explanation
    }

    /// What the window of the store has to know about this file.
    pub(super) fn wanted(&self) -> Option<super::Wanted> {
        match &self.diagnosis.failure {
            OpenFailure::NeedsLevel { label, level } => Some(super::Wanted {
                level: *level,
                format: label.clone(),
            }),
            _ => None,
        }
    }

    /// The level that opens the file, when the user has a lower one (#1161).
    fn needed_level(&self) -> Option<Level> {
        match self.diagnosis.failure {
            OpenFailure::NeedsLevel { level, .. } => Some(level),
            _ => None,
        }
    }

    /// The part a Choose File… button chooses a file for, a missing one or
    /// one refused in a way that choosing it answers: what it is, its name
    /// for people and its name as the file system has it.
    fn sidecar(&self) -> Option<(&str, &str, &std::ffi::OsStr)> {
        match &self.diagnosis.failure {
            OpenFailure::MissingSidecar {
                kind,
                reference,
                native,
                ..
            }
            | OpenFailure::SidecarDenied {
                kind,
                reference,
                native,
                selectable: true,
                ..
            } if !native.is_empty() => Some((kind, reference, native)),
            _ => None,
        }
    }

    /// The interpretation an Open As button stands for.
    pub(super) fn interpretation(&self, index: usize) -> Option<&Interpretation> {
        match &self.diagnosis.failure {
            OpenFailure::InterpretationRequired {
                interpretations, ..
            } => interpretations.get(index),
            _ => None,
        }
    }

    /// What Open As button `index` opens the file as.
    pub(super) fn open_as_id(&self, index: usize) -> Option<String> {
        self.interpretation(index)
            .map(|interpretation| interpretation.id.clone())
            .or_else(|| self.diagnosis.failure.contents_format().map(str::to_owned))
    }

    /// The explanation and the technical reason, as the error bar shows
    /// them when no alert does.
    pub(super) fn error_text(&self) -> String {
        format!(
            "{} Technical detail: {}",
            self.explanation(),
            self.diagnosis.technical
        )
    }

    fn dictionary_prompt(&self) -> Option<(String, &str)> {
        if self.nested.is_some() || self.rejected_choice {
            return None;
        }
        let reference = self.diagnosis.failure.requested_dictionary()?;
        Some((
            format!("“{}” needs a Zstandard dictionary.", self.name()),
            reference,
        ))
    }

    /// The question, the explanation and the details of the alert about an open
    /// archive whose data is partly in another file.
    fn missing_data_text(&self, files: u64) -> (String, String, Option<String>) {
        let name = self.name();
        if self.rejected_choice {
            let why = match &self.diagnosis.failure {
                OpenFailure::SidecarDenied { reason, .. } => {
                    super::sentences(std::slice::from_ref(reason))
                }
                _ => self.explanation(),
            };
            return (
                format!("The chosen file is not the one that “{name}” is based on."),
                format!("{why} Choose another file, or cancel to go on without it."),
                Some(self.diagnosis.technical.clone()),
            );
        }
        let (whose, them) = match files {
            1 => ("1 file".into(), "it"),
            files => (format!("{} files", group_digits(files)), "them"),
        };
        (
            format!("The data of {whose} is not in “{name}”."),
            format!(
                "It was made against another WIM and has only what is new. It does not name that WIM. Choose it to preview and extract {them}. If you cancel, the archive stays open without {them}, and you can choose the WIM later in Info."
            ),
            None,
        )
    }

    pub(super) fn native_alert(
        &self,
        actions: &[FailureAction],
        appearance: arcforge_core::settings::Appearance,
    ) -> NativeAlert {
        let dictionary = self.dictionary_prompt();
        let (question, detail, details) = if let Some((question, reference)) = &dictionary {
            (
                question.clone(),
                format!("Choose the file for {reference}. ArcForge uses only the file you select."),
                None,
            )
        } else if let Some(files) = self.without_data {
            self.missing_data_text(files)
        } else if self.needed_level().is_some() {
            // Nothing failed, so there is no technical reason to show.
            let offer = self.offer.sentence();
            (
                self.diagnosis.failure.summary(&self.name()),
                format!("{}{offer}", self.explanation()),
                None,
            )
        } else if self.reopen {
            let others = match &self.diagnosis.failure {
                OpenFailure::InterpretationRequired {
                    interpretations, ..
                } => interpretations
                    .iter()
                    .map(Interpretation::description)
                    .collect::<Vec<_>>()
                    .join(", "),
                _ => String::new(),
            };
            (
                format!("Open “{}” another way?", self.name()),
                format!(
                    "It can also be read as {others}. An archive that does not start the file opens read-only."
                ),
                None,
            )
        } else {
            (
                self.diagnosis.failure.summary(&self.name()),
                self.explanation(),
                Some(self.diagnosis.technical.clone()),
            )
        };
        // A file with an archive inside it asks how to read it, and so does
        // a document that ArcForge can look into: nothing failed, so the
        // alert asks a question rather than reporting an error, and Windows
        // shows it without the error icon. So does a file that needs more
        // memory than is available.
        let kind = if dictionary.is_some()
            || self.without_data.is_some() && !self.rejected_choice
            || self.diagnosis.failure.contents_format().is_some()
            || matches!(
                self.diagnosis.failure,
                OpenFailure::InterpretationRequired { .. }
            ) {
            AlertKind::Question
        } else if self.needed_level().is_some() {
            AlertKind::Information
        } else if self.memory_needed().is_some() {
            AlertKind::Warning
        } else {
            AlertKind::Error
        };
        NativeAlert {
            question,
            detail,
            details,
            actions: actions.iter().map(|action| action.alert_action()).collect(),
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind,
            // This edition can do nothing about the file, so OK is the default.
            dismiss: if actions.contains(&FailureAction::ShowArcForge) {
                Dismiss::Ok
            } else {
                Dismiss::Cancel
            },
            appearance,
        }
    }
}

/// The most buttons rfd's AppKit alert has besides Cancel. An alert with
/// more goes to the shell's NSAlert sheet, which stacks any number.
const RFD_ACTIONS: usize = 2;

/// The Open As buttons for interpretations given as (format label,
/// offset), in Windows sentence case or the title case of macOS and GNOME:
/// each by its format, and by where it starts when another has the same
/// format, so no two buttons read alike.
pub(super) fn open_as_labels(places: &[(&str, u64)], windows: bool) -> Vec<String> {
    places
        .iter()
        .map(|&(label, offset)| {
            let format = match label {
                "" if windows => "archive",
                "" => "Archive",
                label => label,
            };
            if places.iter().filter(|other| other.0 == label).count() == 1 {
                format!("Open as {format}")
            } else if windows {
                format!("Open as {format} at byte {}", group_digits(offset))
            } else {
                format!("Open as {format} at Byte {}", group_digits(offset))
            }
        })
        .collect()
}

/// Whether an alert with `actions` buttons goes to the shell's review
/// sheet: only in place of rfd, whose AppKit alert has room for two.
pub(super) fn needs_review_sheet(has_presenter: bool, has_sheet: bool, actions: usize) -> bool {
    !has_presenter && has_sheet && actions > RFD_ACTIONS
}

/// `value` with a comma between each group of three digits.
pub(super) fn group_digits(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// Each file manager's own name for showing a file: title case on macOS
/// and GNOME, sentence case on Windows.
pub(super) fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(target_os = "windows") {
        "Open file location"
    } else {
        "Show in Folder"
    }
}

/// A step the alert offers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum FailureAction {
    /// Open the file as the interpretation at `index` of the failure's
    /// list, read-only when the archive does not start the file.
    OpenAs {
        index: usize,
        label: String,
        access_key: char,
    },
    /// Try the same unreadable source again, or use the regular Open dialog.
    RetryOpen,
    ChooseArchive,
    /// Forget only the failed source's exact path.
    RemoveRecent,
    /// List the entries from their local headers, read-only.
    ScanEntries,
    /// Hand the file to the usual application for what it contains: a PDF
    /// named "report.zip" goes to the PDF viewer, not to the archiver its
    /// name points at.
    OpenInDefaultApp,
    /// Show the file in Finder, Explorer or the file manager.
    Reveal,
    /// Choose the missing or refused part, such as a volume of a set, in
    /// an open panel and open the archive again with it.
    ChooseFile,
    /// Check the RAR set against its recovery volumes and rebuild the
    /// volumes it lacks (#83).
    RebuildVolumes,
    /// Write a repaired copy of a RAR from its recovery record (#83).
    Repair,
    /// Let decoders take the memory the open needs, past what is
    /// available, and open the file again.
    OpenAnyway,
    /// Show the page of ArcForge, which opens the file (#1163). Only in
    /// ArcForge Unpacker.
    ShowArcForge,
    /// Show the level that opens the file: in the store, or on the page about the
    /// levels.
    ShowLevel {
        level: Level,
        label: String,
    },
}

impl FailureAction {
    /// The button label in each platform's capitalization and wording:
    /// title case on macOS and GNOME, sentence case on Windows, and each
    /// file manager's own name for showing a file.
    pub(super) fn label(&self) -> &str {
        let windows = cfg!(target_os = "windows");
        match self {
            Self::OpenAs { label, .. } | Self::ShowLevel { label, .. } => label,
            Self::RetryOpen => "Retry",
            Self::ChooseArchive => "Choose file…",
            Self::RemoveRecent => "Remove from recents",
            Self::ScanEntries if windows => "Scan for entries",
            Self::ScanEntries => "Scan for Entries",
            Self::OpenInDefaultApp if windows => "Open in default app",
            Self::OpenInDefaultApp => "Open in Default App",
            Self::Reveal => reveal_label(),
            Self::ChooseFile if windows => "Choose file…",
            Self::ChooseFile => "Choose File…",
            Self::RebuildVolumes => super::recovery::rebuild_title(),
            Self::Repair => "Repair…",
            Self::ShowArcForge => super::arcforge_page::SHOW,
            Self::OpenAnyway if windows => "Open anyway",
            Self::OpenAnyway => "Open Anyway",
        }
    }

    fn alert_action(&self) -> AlertAction {
        AlertAction {
            label: self.label().to_owned().into(),
            access_key: match self {
                Self::OpenAs { access_key, .. } => *access_key,
                Self::RetryOpen => 'R',
                Self::ChooseArchive => 'h',
                Self::RemoveRecent => 'm',
                Self::ScanEntries => 'S',
                Self::OpenInDefaultApp => 'O',
                Self::Reveal if cfg!(target_os = "windows") => 'l',
                Self::Reveal => 'F',
                Self::ChooseFile => 'C',
                Self::RebuildVolumes | Self::Repair => 'R',
                Self::OpenAnyway => 'A',
                Self::ShowArcForge => 'V',
                Self::ShowLevel { .. } => 'T',
            },
        }
    }
}

/// Open `path` with the usual application for files like `example`
/// ("document.pdf"), whatever the file's own name says, so a PDF named
/// "report.zip" does not go back to an archiver. ArcForge itself is never
/// chosen. Blocking; called off the event loop.
pub(super) fn open_by_content(
    applications: &dyn Applications,
    path: &Path,
    example: &str,
) -> Result<(), String> {
    let listed: Vec<_> = applications
        .list(example, None)?
        .into_iter()
        .filter(|application| application.name != "ArcForge")
        .collect();
    let chosen = listed
        .iter()
        .find(|application| application.default)
        .or_else(|| listed.first())
        .ok_or("no application on this computer opens this kind of file")?;
    applications.open(path, example, chosen)
}

/// What a file is chosen for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ChosenFor {
    /// An archive that did not open without it.
    Open,
    /// An entry in the document that is on screen.
    Entry(super::EntryId),
    /// All entries without data in that document.
    Document,
}

/// The part of an archive the open panel chooses a file for, and how to
/// open the archive again once it is chosen.
#[derive(Clone, Debug)]
pub(super) struct SidecarChoice {
    pub chosen_for: ChosenFor,
    pub path: PathBuf,
    /// What the part is to the archive, such as "volume 2".
    pub kind: String,
    /// The name the archive needs it under, for people.
    pub reference: String,
    /// The same name as the file system has it, which the chosen file is
    /// given under: on Linux it need not be UTF-8.
    pub native: std::ffi::OsString,
    pub generation: u64,
    pub open_as: Option<String>,
}

/// An explicit choice for one unavailable entry, or for all of them, in a document
/// that still has readable content. No approval is persisted outside this workspace.
pub(super) struct PickedSource {
    pub entry: Option<super::EntryId>,
    pub archive: PathBuf,
    pub files: Vec<(std::ffi::OsString, PathBuf)>,
    pub context: egui::Context,
}

pub(super) fn selectable_source(error: &ArchiveError) -> Option<(&str, &str, &std::ffi::OsStr)> {
    match error {
        ArchiveError::MissingSidecar {
            kind,
            reference,
            native,
            ..
        }
        | ArchiveError::SidecarDenied {
            kind,
            reference,
            native,
            selectable: true,
            ..
        } if !native.is_empty() => Some((kind, reference, native.as_os_str())),
        _ => None,
    }
}

impl SidecarChoice {
    /// The open panel's title: what is chosen and for which archive.
    pub(super) fn panel_title(&self) -> String {
        // The archive does not name its base, so the name stands for nothing.
        if self.kind == SidecarKind::BASE_WIM {
            return format!(
                "Choose the WIM that “{}” is based on",
                archive_label(&self.path)
            );
        }
        format!(
            "Choose “{}”, {} of “{}”",
            self.reference,
            self.kind,
            archive_label(&self.path)
        )
    }
}

/// The action chosen, None for Cancel, or why the alert could not be shown.
type Answer = Pin<Box<dyn Future<Output = Result<Option<FailureAction>, String>> + Send>>;

/// The alert waiting to be shown, or on screen.
pub(super) enum Pending {
    Ask(Box<OpenFailed>),
    Asking {
        failed: Box<OpenFailed>,
        future: Answer,
        waker: Waker,
    },
}

impl ArchiveWorkspace {
    /// The file did not open: say why in the window and ask what to do next.
    /// An alert already on screen stays; the window then explains the newer
    /// failure without a second alert.
    pub(super) fn report_open_failure(&mut self, mut failed: OpenFailed) {
        failed.generation = self.generation;
        failed.offer = self.level_offer();
        if failed.nested.is_some() {
            self.report_nested_failure(failed);
            return;
        }
        if let Some(need) = failed.refused.take() {
            self.ask_and_open_again(need, failed);
            return;
        }
        // A file whose list of entries is encrypted opens with its
        // password: ask for it, or again after a wrong one, instead of
        // reporting a failure.
        let attempt = self
            .password_open
            .take()
            .filter(|attempt| attempt.generation == failed.generation);
        if failed.memory_needed().is_some() {
            failed.password_source = attempt.as_ref().map(|attempt| attempt.source);
        }
        let retry = match failed.diagnosis.failure {
            OpenFailure::PasswordRequired { .. } => Some(None),
            OpenFailure::WrongPassword { evidence } => {
                Some(Some(match attempt.map(|attempt| attempt.source) {
                    // A remembered password the file refused leaves the
                    // store; the prompt starts with the choice to remember
                    // checked, so the right password replaces it.
                    Some(super::password_prompt::Source::Remembered(kind)) => {
                        self.discard_remembered_password(&failed.path);
                        super::password_prompt::Retry::Remembered(kind, evidence)
                    }
                    _ => super::password_prompt::Retry::Wrong(evidence),
                }))
            }
            _ => None,
        };
        if let Some(retry) = retry
            && self.native_passwords.is_some()
        {
            self.ask_password(
                super::password_prompt::Purpose::Open {
                    path: failed.path,
                    generation: failed.generation,
                    open_as: failed.open_as,
                },
                retry,
            );
            return;
        }
        let failure = &failed.diagnosis.failure;
        // Files chosen for the archive's parts stay for the open that asks
        // for the next one, a password or a way to read it. Any other
        // failure may come from a wrong choice, so the next open starts
        // without them and can ask again.
        let inputs = self.sidecars_for_open(&failed.path);
        if !matches!(
            failure,
            OpenFailure::MissingSidecar { .. }
                | OpenFailure::SidecarDenied { .. }
                | OpenFailure::InterpretationRequired { .. }
                | OpenFailure::PasswordRequired { .. }
                | OpenFailure::WrongPassword { .. }
        ) && inputs
            .as_ref()
            .is_some_and(|(path, _)| *path == failed.path)
        {
            *inputs = None;
        }
        // A file refused for a name may be one the user chose, which is
        // used before any file beside the archive: it is dropped, so the
        // next open looks beside the archive again or asks for the file.
        if let OpenFailure::SidecarDenied { native, .. } = failure
            && let Some((path, files)) = inputs
            && *path == failed.path
        {
            let previous = files.len();
            files.retain(|(chosen, _)| chosen != native);
            failed.rejected_choice = files.len() != previous;
        }
        self.status = failed
            .dictionary_prompt()
            .map_or_else(|| failure.summary(&failed.name()), |(question, _)| question);
        let asks = !self.failure_actions(&failed).is_empty();
        // The alert shows the explanation, and the technical reason under
        // Details: the error bar would repeat it behind the alert (#504).
        // A failure nothing is asked about keeps both in the bar, and so
        // does one whose alert cannot show them, below.
        self.error = (!asks).then(|| failed.error_text());
        if asks && !matches!(self.open_failure, Some(Pending::Asking { .. })) {
            self.open_failure = Some(Pending::Ask(Box::new(failed)));
        }
    }

    /// Ask for what the App Sandbox refused and open the archive again.
    /// Without it an archive whose other files are refused is reported, and
    /// its alert can choose them one by one.
    fn ask_and_open_again(&mut self, need: Need, failed: OpenFailed) {
        let name = failed.name();
        let refused_file = need.path == failed.path;
        self.status = format!("“{name}” needs your permission.");
        self.ask_access([need], None, move |workspace, allowed, context| {
            #[cfg(target_os = "macos")]
            if !workspace.can_resume_open(failed.generation, &failed.path) {
                return;
            }
            if allowed {
                let password = failed.password.as_ref().map(ArchivePassword::share);
                workspace.open_document_within(
                    failed.path,
                    password,
                    failed.open_as,
                    None,
                    context,
                );
            } else if !refused_file {
                workspace.report_open_failure(failed);
            } else if workspace.error.is_none() {
                workspace.status =
                    format!("“{name}” was not opened: ArcForge is not allowed to read it.");
            }
        });
        #[cfg(target_os = "macos")]
        if let Some(waiting) = &mut self.file_access {
            waiting.opening = self.opening_document.as_ref().map(|(ticket, _)| *ticket);
        }
    }

    /// The archive is open, but some of its data is in files beside it, and
    /// ArcForge may not look into their folder (#639). Ask for the folder
    /// once, and open the archive again with it. Otherwise it stays open with
    /// what it has.
    pub(super) fn ask_for_files_beside(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let path = document.snapshot.path().to_owned();
        // The answer was yes just now. What is missing still is not there.
        let reopened = self.reopened_with_folder.take().as_ref() == Some(&path);
        if reopened || !self.access.is_sandboxed() || !document.snapshot.folder_refused() {
            return;
        }
        let Some(folder) = path.parent().map(Path::to_owned) else {
            return;
        };
        let name = archive_label(&path);
        let need = Need::read_folder(&folder, &format!("open the other files of “{name}”"));
        let generation = self.generation;
        self.ask_access([need], None, move |workspace, allowed, context| {
            if allowed && workspace.generation == generation {
                workspace.reopened_with_folder = Some(path.clone());
                workspace.open_document_within(path, None, None, None, context);
            }
        });
    }

    /// Another document is being opened: an alert not yet shown is no
    /// longer wanted. One on screen stays until answered, and its Scan for
    /// Entries is then ignored as stale.
    pub(super) fn forget_open_failure(&mut self) {
        if matches!(self.open_failure, Some(Pending::Ask(_))) {
            self.open_failure = None;
        }
    }

    /// The alert about a file that did not open, if one is waiting.
    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn open_failure_alert(&self) -> Option<NativeAlert> {
        let failed = match self.open_failure.as_ref()? {
            Pending::Ask(failed) | Pending::Asking { failed, .. } => failed,
        };
        let actions = self.failure_actions(failed);
        Some(failed.native_alert(&actions, self.appearance))
    }

    /// The alert has been presented and has not closed yet.
    pub(super) fn open_failure_on_screen(&self) -> bool {
        matches!(self.open_failure, Some(Pending::Asking { .. }))
    }

    /// Present the alert attached to the window where the platform supports
    /// it, and act on the answer when it closes.
    pub(super) fn service_open_failure_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if self.native_picker.is_none()
            && matches!(self.open_failure, Some(Pending::Ask(_)))
            && let Some(Pending::Ask(failed)) = self.open_failure.take()
        {
            let actions = self.failure_actions(&failed);
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            let mut alert = failed.native_alert(&actions, self.appearance);
            // Without a presenter, rfd's AppKit alert has room for two
            // buttons beside Cancel; more go to the shell's review sheet,
            // which shows them all. Its accessory text is for lists, so the
            // technical detail stays in the window.
            let presenter = if needs_review_sheet(
                self.native_alerts.is_some(),
                self.native_input_review.is_some(),
                actions.len(),
            ) {
                alert.details = None;
                if !matches!(
                    failed.diagnosis.failure,
                    OpenFailure::InterpretationRequired { .. }
                ) {
                    self.error = Some(failed.error_text());
                }
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let Some(answer) = present_alert(presenter, alert, parent) else {
                return;
            };
            let future: Answer = Box::pin(async move {
                match answer.await {
                    NativeAlertAnswer::Action(index) => Ok(actions.get(index).cloned()),
                    NativeAlertAnswer::Cancel => Ok(None),
                    NativeAlertAnswer::Unavailable(reason) => Err(reason),
                }
            });
            self.open_failure = Some(Pending::Asking {
                failed,
                future,
                waker,
            });
        }
        let answered = match &mut self.open_failure {
            Some(Pending::Asking { future, waker, .. }) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Ready(action) => Some(action),
                    Poll::Pending => None,
                }
            }
            _ => None,
        };
        if let Some(answer) = answered
            && let Some(Pending::Asking { failed, .. }) = self.open_failure.take()
        {
            let action = answer.unwrap_or_else(|reason| {
                eprintln!("arcforge: the native alert could not be shown: {reason}");
                // The window is then the only place that says why.
                self.error = Some(failed.error_text());
                None
            });
            self.answer_open_failure(&failed, action, context);
        }
    }

    /// Open a read-only listing from the local headers. The caller checks
    /// that this is still the same open attempt.
    pub(super) fn scan_for_entries(&mut self, path: PathBuf, context: &egui::Context) {
        let replacing = cfg!(target_os = "macos") && self.document.is_some();
        if !self.begin_open(replacing) {
            return;
        }
        if !replacing {
            self.prepare_open(false);
        }
        let name = archive_label(&path);
        self.submit(
            Task::Open {
                path: path.clone(),
                policy: super::FilenamePolicy::default(),
                preferences: self.filename_preferences_path.clone(),
                how: super::jobs::OpenAs::Scan,
                mode: self.preferred_view,
                password: None,
                open_as: None,
                sidecars: Vec::new(),
                memory: None,
            },
            true,
            &format!("Scanning “{name}” for entries…"),
            context,
        );
        self.opening_document = self.current.map(|ticket| (ticket, path));
    }

    pub(super) fn answer_open_failure(
        &mut self,
        failed: &OpenFailed,
        action: Option<FailureAction>,
        context: &egui::Context,
    ) {
        let name = failed.name();
        if let Some(nested) = &failed.nested
            && !failed.reopen
        {
            self.answer_nested_failure(failed, nested, action, context);
            return;
        }
        if failed.without_data.is_some() {
            if action.is_none() {
                left_without().insert(failed.path.clone());
            } else if failed.generation == self.generation {
                self.choose_missing_source();
            }
            return;
        }
        match action {
            None =>
            {
                #[cfg(target_os = "macos")]
                if self.can_resume_open(failed.generation, &failed.path) {
                    self.incoming_sidecars = None;
                }
            }
            Some(
                action @ (FailureAction::RetryOpen
                | FailureAction::ChooseArchive
                | FailureAction::RemoveRecent),
            ) if !self.can_resume_open(failed.generation, &failed.path)
                || !self.workspace_idle()
                || !self.failure_actions(failed).contains(&action) => {}
            Some(FailureAction::RetryOpen) => {
                self.open_document_with(failed.path.clone(), None, failed.open_as.clone(), context)
            }
            Some(FailureAction::ChooseArchive) => self.request_open_archive(),
            Some(FailureAction::RemoveRecent) => self.change_recent_archives(
                super::RecentArchiveChange::Removed(failed.path.clone()),
                context,
            ),
            Some(FailureAction::OpenAs { index, .. }) if failed.reopen => {
                let Some(id) = failed.open_as_id(index) else {
                    return;
                };
                self.reopen_as(&failed.path, failed.generation, id, context);
            }
            Some(FailureAction::OpenAs { index, .. }) => {
                let Some(id) = failed.open_as_id(index) else {
                    return;
                };
                if !self.can_resume_open(failed.generation, &failed.path) {
                    self.status = format!("“{name}” was not opened: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                self.open_document_with(failed.path.clone(), None, Some(id), context);
            }
            Some(FailureAction::ScanEntries) => {
                if !self.can_resume_open(failed.generation, &failed.path) {
                    self.status = format!("“{name}” was not scanned: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not scanned: wait for the current task to finish.");
                    return;
                }
                self.scan_for_entries(failed.path.clone(), context);
            }
            Some(FailureAction::OpenInDefaultApp) => {
                let (Some(example), Some(open_with)) =
                    (failed.diagnosis.failure.type_example(), &self.open_with)
                else {
                    return;
                };
                let applications = Arc::clone(&open_with.provider);
                let path = failed.path.clone();
                self.on_helper_thread("arcforge-open", context, move || {
                    open_by_content(&*applications, &path, example)
                        .map_err(|error| format!("“{name}” could not be opened: {error}"))
                });
            }
            Some(FailureAction::ChooseFile) => {
                let Some((kind, reference, native)) = failed.sidecar() else {
                    return;
                };
                if !self.can_resume_open(failed.generation, &failed.path) {
                    self.status = format!("“{name}” was not opened: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                self.sidecar_choice = Some(SidecarChoice {
                    chosen_for: ChosenFor::Open,
                    path: failed.path.clone(),
                    kind: kind.to_owned(),
                    reference: reference.to_owned(),
                    native: native.to_owned(),
                    generation: failed.generation,
                    open_as: failed.open_as.clone(),
                });
                self.native_picker_request = Some(super::NativePickerPurpose::Sidecar);
            }
            Some(FailureAction::OpenAnyway) => {
                let Some(needed) = failed.memory_needed() else {
                    return;
                };
                if !self.can_resume_open(failed.generation, &failed.path) {
                    self.status = format!("“{name}” was not opened: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                // The user agreed to the amount for this file: its
                // decoders take as much, as long as it stays open. A
                // password it was opened with is given again.
                self.open_document_within(
                    failed.path.clone(),
                    failed.password.as_ref().map(ArchivePassword::share),
                    failed.open_as.clone(),
                    Some(needed),
                    context,
                );
                if self.current.is_some()
                    && failed.password.is_some()
                    && let Some(source) = failed.password_source
                {
                    self.password_open = Some(super::password_prompt::OpenAttempt {
                        path: failed.path.clone(),
                        generation: self.generation,
                        source,
                    });
                }
            }
            Some(FailureAction::ShowLevel { .. }) => {
                if let Some(wanted) = failed.wanted() {
                    self.show_level(wanted);
                }
            }
            Some(FailureAction::RebuildVolumes) => {
                // The check writes nothing and replaces no document, so the
                // open that failed need not still be the latest.
                self.start_rebuild(failed.path.clone(), context);
            }
            Some(FailureAction::Repair) => self.start_repair(failed.path.clone()),
            Some(FailureAction::ShowArcForge) => self.show_arcforge_page(),
            Some(FailureAction::Reveal) => {
                let Some(desktop) = self.help.desktop.clone() else {
                    return;
                };
                let path = failed.path.clone();
                self.on_helper_thread("arcforge-reveal", context, move || {
                    desktop
                        .reveal(&path)
                        .map_err(|error| format!("“{name}” could not be shown: {error}"))
                });
            }
        }
    }

    /// A partial list keeps its readable entries. Only a deliberate Preview
    /// or Open, never a selection change, may ask for a missing input.
    pub(super) fn choose_entry_source(&mut self, entry: super::EntryId) -> bool {
        let Some(document) = &self.document else {
            return false;
        };
        let Err(error) = document
            .snapshot
            .check_entry(super::EntryAccess::Preview, entry)
        else {
            return false;
        };
        let Some((kind, reference, native)) = selectable_source(&error) else {
            return false;
        };
        if !self.can_choose_entry_source() {
            return false;
        }
        self.sidecar_choice = Some(SidecarChoice {
            path: document.snapshot.path().to_owned(),
            kind: kind.to_owned(),
            reference: reference.to_owned(),
            native: native.to_owned(),
            generation: self.generation,
            open_as: None,
            chosen_for: ChosenFor::Entry(entry),
        });
        self.native_picker_request = Some(super::NativePickerPurpose::Sidecar);
        true
    }

    /// Ask for the file that has the rest of the data of the archive that just
    /// opened, once for each archive.
    pub(super) fn offer_missing_source(&mut self) {
        if self.can_choose_missing_source()
            && self.open_failure.is_none()
            && let Some(document) = &self.document
            && !left_without().contains(document.snapshot.path())
        {
            self.open_failure =
                OpenFailed::missing_source(&document.snapshot, self.generation, None)
                    .map(|offer| Pending::Ask(Box::new(offer)));
        }
    }

    /// The chosen file is not the right one: say why, and offer the choice again.
    pub(super) fn missing_source_refused(&mut self, error: &ArchiveError) -> bool {
        if !matches!(error, ArchiveError::SidecarDenied { .. })
            || matches!(self.open_failure, Some(Pending::Asking { .. }))
        {
            return false;
        }
        let offer = self.document.as_ref().and_then(|document| {
            OpenFailed::missing_source(&document.snapshot, self.generation, Some(error))
        });
        let Some(offer) = offer else {
            return false;
        };
        self.open_failure = Some(Pending::Ask(Box::new(offer)));
        true
    }

    pub(super) fn can_choose_missing_source(&self) -> bool {
        self.can_choose_entry_source()
            && self
                .document
                .as_ref()
                .is_some_and(|document| document.snapshot.missing_source().is_some())
    }

    /// Open the panel for the file that has the data which the open archive lacks.
    pub(super) fn choose_missing_source(&mut self) {
        if !self.can_choose_missing_source() {
            return;
        }
        let missing = (self.document.as_ref())
            .and_then(|document| Some((document, document.snapshot.missing_source()?)));
        let Some((document, missing)) = missing else {
            return;
        };
        let Some((kind, reference, native)) = selectable_source(&missing.error) else {
            return;
        };
        self.sidecar_choice = Some(SidecarChoice {
            chosen_for: ChosenFor::Document,
            path: document.snapshot.path().to_owned(),
            kind: kind.to_owned(),
            reference: reference.to_owned(),
            native: native.to_owned(),
            generation: self.generation,
            open_as: None,
        });
        self.native_picker_request = Some(super::NativePickerPurpose::Sidecar);
    }

    fn can_choose_entry_source(&self) -> bool {
        self.workspace_idle()
            && !self.source_changed
            && !self.blocks_selection
            && !self.has_unsaved_changes()
            && !self.levels.is_nested()
            && self
                .document
                .as_ref()
                .is_some_and(|doc| !doc.snapshot.is_lent())
    }

    /// A failed choice must leave the complete original view usable,
    /// including the raw streams and any previously confirmed media.
    pub(super) fn install_with_source(
        &mut self,
        document: Arc<super::jobs::PreparedDocument>,
        rows: Vec<super::jobs::ViewRow>,
        picked: PickedSource,
    ) {
        // The same rows are selected again, when they are still the same.
        let entry = picked.entry.or(self.selected);
        let old = (self.document.as_ref())
            .zip(entry)
            .and_then(|(old, id)| old.entry(id));
        let current = entry.and_then(|id| document.entry(id));
        let matching = old.zip(current).is_some_and(|(a, b)| {
            // Without the chosen file, a WIM does not know the size.
            let same_size = a.recorded_size().is_none_or(|size| size == b.size);
            a.name.display == b.name.display && same_size && !b.is_directory
        });
        if !matching && picked.entry.is_some() || document.snapshot.path() != picked.archive {
            self.status = "The file list changed. Reopen the archive to continue.".into();
            self.restore_filter();
            return;
        }
        if let Some(entry) = picked.entry
            && let Err(error) = document
                .snapshot
                .check_entry(super::EntryAccess::Preview, entry)
        {
            self.status = "The chosen file could not be used. Choose another file.".into();
            self.error = Some(super::native_path::archive_error(&error));
            self.restore_filter();
            return;
        }
        let missing = document.snapshot.missing_source();
        self.sidecar_files = Some((picked.archive, picked.files));
        self.reset_document_view();
        self.install_document(document, rows, String::new(), self.view_mode);
        if let Some(entry) = entry.filter(|_| matching) {
            self.reveal_entry(entry, &picked.context);
        }
        if let Some(missing) = missing {
            self.status = format!(
                "The data of {} is still missing. Choose another file in Info.",
                super::counted(missing.files, "file", "files")
            );
        }
    }

    /// The open panel of Choose File… closed. A chosen file is used for the
    /// part's name, with any chosen before for the same archive, and the
    /// archive opens again on the worker.
    pub(super) fn sidecar_chosen(&mut self, chosen: Option<PathBuf>, context: &egui::Context) {
        let Some(choice) = self.sidecar_choice.take() else {
            return;
        };
        let name = archive_label(&choice.path);
        let entry = match choice.chosen_for {
            ChosenFor::Open => None,
            ChosenFor::Entry(entry) => Some(Some(entry)),
            ChosenFor::Document => Some(None),
        };
        if let Some(entry) = entry {
            if choice.generation != self.generation
                || !self.can_choose_entry_source()
                || !self
                    .document
                    .as_ref()
                    .is_some_and(|d| d.snapshot.path() == choice.path)
            {
                self.status = "The chosen file no longer belongs to the current request.".into();
                return;
            }
            let Some(file) = chosen else {
                self.status = format!("No file was chosen. “{name}” remains open.");
                return;
            };
            let mut files = self
                .sidecar_files
                .as_ref()
                .filter(|(p, _)| *p == choice.path)
                .map(|(_, files)| files.clone())
                .unwrap_or_default();
            files.retain(|(native, _)| *native != choice.native);
            files.push((choice.native, file));
            self.reload_document(
                Some(PickedSource {
                    entry,
                    archive: choice.path,
                    files,
                    context: context.clone(),
                }),
                context,
            );
            return;
        }
        let Some(file) = chosen else {
            #[cfg(target_os = "macos")]
            if self.can_resume_open(choice.generation, &choice.path) {
                self.incoming_sidecars = None;
            }
            self.status = format!("“{name}” was not opened: no file was chosen.");
            return;
        };
        if !self.can_resume_open(choice.generation, &choice.path) {
            self.status = format!("“{name}” was not opened: another archive was opened.");
            return;
        }
        let files = match self.sidecars_for_open(&choice.path) {
            Some((path, files)) if *path == choice.path => files,
            slot => &mut slot.insert((choice.path.clone(), Vec::new())).1,
        };
        files.retain(|(native, _)| *native != choice.native);
        files.push((choice.native, file));
        // An archive whose list of entries is encrypted asks for its
        // password again: the failed open's is not kept.
        self.open_document_with(choice.path, None, choice.open_as, context);
    }

    pub(super) fn failure_actions(&self, failed: &OpenFailed) -> Vec<FailureAction> {
        if self.windows_workspace
            && failed.nested.is_none()
            && failed.without_data.is_none()
            && matches!(failed.diagnosis.failure, OpenFailure::Unreadable { .. })
        {
            let mut actions = vec![FailureAction::RetryOpen, FailureAction::ChooseArchive];
            if self.recent_archives.contains(&failed.path) {
                actions.push(FailureAction::RemoveRecent);
            }
            if self.help.desktop.is_some() {
                actions.push(FailureAction::Reveal);
            }
            return actions;
        }
        failed.actions(self.help.desktop.is_some(), self.open_with.is_some())
    }

    /// File > Open As: ask which of the open document's other
    /// interpretations to open, with the same native alert as a file that
    /// needs a choice.
    pub(super) fn offer_open_as(&mut self) {
        if !self.toolbar_state().can_open_as
            || matches!(self.open_failure, Some(Pending::Asking { .. }))
        {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let nested = self.nested_target();
        if let Some(offer) = OpenFailed::other_interpretations(
            &document.snapshot,
            self.edition().level,
            self.generation,
            nested,
        ) {
            self.open_failure = Some(Pending::Ask(Box::new(offer)));
        }
    }

    /// The menu of the open document's other interpretations, for the
    /// Info card's context menu: one item per interpretation.
    pub(super) fn open_as_menu(&self) -> Vec<super::MenuEntry> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        let Some(offer) = OpenFailed::other_interpretations(
            &document.snapshot,
            self.edition().level,
            self.generation,
            None,
        ) else {
            return Vec::new();
        };
        let enabled = self.toolbar_state().can_open_as;
        offer
            .actions(false, false)
            .into_iter()
            .filter_map(|action| {
                let FailureAction::OpenAs { index, label, .. } = action else {
                    return None;
                };
                let id = offer.interpretation(index)?.id.clone();
                // The labels are in the platform's case already, and name
                // formats.
                Some(super::row_menu::named_item(
                    &label,
                    enabled,
                    None,
                    super::MenuCommand::Workspace(super::WorkspaceCommand::OpenAsInterpretation(
                        id,
                    )),
                ))
            })
            .collect()
    }

    /// Show the Open As items as the context menu of the Info card at
    /// `card`, natively where the shell shows menus.
    pub(super) fn info_card_context_menu(&mut self, ui: &egui::Ui, card: egui::Rect) {
        if !card.is_positive() || !ui.rect_contains_pointer(card) {
            return;
        }
        let opens = ui.input(|input| {
            let pointer = &input.pointer;
            let control = cfg!(target_os = "macos") && input.modifiers.ctrl;
            if super::row_menu::OPENS_ON_PRESS {
                pointer.button_pressed(egui::PointerButton::Secondary)
                    || control && pointer.button_pressed(egui::PointerButton::Primary)
            } else {
                pointer.button_released(egui::PointerButton::Secondary)
            }
        });
        if !opens {
            return;
        }
        let entries = self.open_as_menu();
        if entries.is_empty() {
            return;
        }
        let anchor = ui.ctx().pointer_interact_pos().unwrap_or(card.left_top());
        self.open_context_menu(entries, anchor);
    }

    /// Open the document's file again as interpretation `id`, replacing it.
    /// Only a document without staged changes, still the one the choice was
    /// made for, is replaced. An archive inside another is left first, and
    /// the same entry opens again from the level behind it.
    pub(super) fn reopen_as(
        &mut self,
        path: &Path,
        generation: u64,
        id: String,
        context: &egui::Context,
    ) {
        let entry = self.levels.current_entry().cloned();
        let name = match &entry {
            Some(entry) => super::bounded_display(entry.file_name()),
            None => archive_label(path),
        };
        let current = self
            .document
            .as_ref()
            .is_some_and(|document| document.snapshot.path() == path);
        if generation != self.generation || !current {
            self.status = format!("“{name}” was not opened again: another archive was opened.");
            return;
        }
        if !self.toolbar_state().can_open_as {
            self.status = format!(
                "“{name}” was not opened again: save or discard the changes, and wait for the current task to finish."
            );
            return;
        }
        let Some(entry) = entry else {
            self.open_document_with(path.to_owned(), None, Some(id), context);
            return;
        };
        if self.leave_levels(1, context) {
            self.reopen_child(
                arcforge_core::archive::nesting::NestedEntry {
                    open_as: Some(id),
                    ..entry
                },
                context,
            );
        }
    }

    /// Run a desktop hand-off off the event loop; its error, if any, comes
    /// back through the Help results.
    pub(super) fn on_helper_thread(
        &mut self,
        name: &str,
        context: &egui::Context,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        let sender = self.help.sender.clone();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Err(error) = work() {
                    let _ = sender.send(error);
                    context.request_repaint();
                }
            });
        if let Err(error) = spawned {
            self.error = Some(format!("ArcForge could not start a thread: {error}"));
        }
    }

    pub(super) fn recovered_listing(&self) -> Option<&ArchiveSnapshot> {
        let snapshot = &self.document.as_ref()?.snapshot;
        (snapshot.capabilities().format.id == RECOVERED_FORMAT).then_some(snapshot)
    }

    /// Damage belongs to the archive. Keep the warning visible even after
    /// another command changes the status or clears its own error.
    pub(super) fn damage_warning(&self) -> Option<&'static str> {
        self.recovered_listing()
            .map(|_| "The archive's directory is missing or damaged.")
    }

    /// The Inspector keeps the full explanation. A successful scan is a
    /// status update and must leave errors from the same open request intact.
    pub(super) fn describe_recovered(&mut self) {
        let Some(snapshot) = self.recovered_listing() else {
            return;
        };
        let prefix = if snapshot.warnings.len() > 1 {
            "Partial scan · "
        } else {
            ""
        };
        self.status = format!(
            "{prefix}{} recovered from local headers · Read-only · “{}”",
            super::counted(snapshot.entries.len() as u64, "entry", "entries"),
            archive_label(snapshot.path()),
        );
    }
}
