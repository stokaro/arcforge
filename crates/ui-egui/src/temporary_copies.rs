//! Temporary copies handed to other apps (#39): when each one is removed,
//! the native question before a changed copy is deleted, and recovery of
//! the work a session left when it ended unexpectedly.
//!
//! The copies live in the session folder that `arcforge_core` keeps
//! private. A decrypted copy is released when its document closes or its
//! password is forgotten; every other copy when ArcForge quits. Releasing
//! removes a copy that is as it was written. A copy that changed, or whose
//! archive is gone, is the user's work: a native alert asks whether to keep
//! it, through the native Save or folder panel, or delete it. File work runs
//! on a background thread; the alerts and panels are presented here, one at
//! a time and only while no other alert or panel is open. The recovery alert
//! also offers the checked archive of a save that did not finish, which
//! `arcforge_core` finds beside the archive the save was writing.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::temporary::{
    AbandonedSession, FoundCopy, FoundSave, RecoveredEditorEdit, RecoveryScan, Released,
    RemoveFailure, ScanLimits, Sensitivity, Session, StaleSpools, TemporaryCopy, process_session,
};
use arcforge_core::archive::{ArchiveError, CancellationToken, escape_display};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::file_picker::{FilePickerFuture, FilePickerMode, FilePickerRequest, Picked};
use super::jobs::{PreparedDocument, Ticket};
use super::lifecycle::{
    AlertAction, AlertKind, AlertParent, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertFuture, Transition, present_alert,
};
use super::{ArchiveWorkspace, PickerRepaint, archive_label, counted};

#[path = "editor_watching.rs"]
mod editor_watching;
pub(super) use editor_watching::EditorReplacement;
use editor_watching::{ARCHIVE_CHANGED, EditorOffer, EditorWatches, Observation, Probe};

/// What released a group of copies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Why {
    /// The document of a decrypted copy closed.
    Closed,
    /// The document's password was forgotten.
    PasswordForgotten,
    /// ArcForge is quitting.
    Exit,
}

/// Why a copy cannot simply be removed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Concern {
    /// Another app changed it.
    Changed,
    /// Its archive is no longer on disk, so it is the only copy left.
    OnlyCopy,
}

struct Question {
    why: Why,
    copies: Vec<(TemporaryCopy, Concern)>,
    /// When quitting: the changed copy whose edit the archive can take
    /// now, offered as Update in Archive.
    update: Option<usize>,
}

/// A document transition that waits for an answer about edits in other
/// apps that the archive does not have yet.
struct BeforeClose {
    transition: Transition,
    paths: Vec<PathBuf>,
    /// How the question names each copy: a decrypted one without its name.
    names: Vec<String>,
    archive: String,
}

/// What a session that ended unexpectedly left: its copies worth keeping,
/// the checked archives of saves that did not finish, and private folders
/// of other components, which are only deleted.
struct Recovery {
    sessions: Vec<AbandonedSession>,
    spools: Option<StaleSpools>,
}

impl Recovery {
    fn copies(&self) -> impl Iterator<Item = &FoundCopy> {
        self.sessions.iter().flat_map(|session| &session.copies)
    }

    fn first_update(&self) -> Option<(usize, usize, &FoundCopy, &Path)> {
        self.sessions
            .iter()
            .enumerate()
            .find_map(|(session, work)| {
                work.copies.iter().enumerate().find_map(|(index, copy)| {
                    copy.editor_update_source()
                        .map(|source| (session, index, copy, source))
                })
            })
    }

    /// Private folders: the sessions' own and stale spool folders.
    fn folders(&self) -> usize {
        self.sessions
            .iter()
            .map(|session| session.work_folders)
            .sum::<usize>()
            + self.spools.as_ref().map_or(0, StaleSpools::len)
    }

    fn saves(&self) -> impl Iterator<Item = &FoundSave> {
        self.sessions.iter().flat_map(|session| &session.saves)
    }

    /// Whether it holds anything to recover, rather than only folders.
    fn has_work(&self) -> bool {
        self.copies().next().is_some() || self.saves().next().is_some()
    }
}

struct RecoveryUpdate {
    recovery: Recovery,
    session: usize,
    index: usize,
    source: PathBuf,
}

enum Job {
    ObserveEditor(Box<Probe>),
    CheckEditorSource(Box<EditorOffer>, u64),
    ExportEditor(Box<EditorReplacement>, PathBuf, PathBuf),
    Release(Why, Vec<TemporaryCopy>),
    Remove(Why, Vec<TemporaryCopy>),
    KeepAt(Why, (TemporaryCopy, Concern), PathBuf),
    KeepIn(Why, Vec<(TemporaryCopy, Concern)>, PathBuf),
    Scan(Arc<Session>),
    PrepareRecoveryUpdate {
        update: RecoveryUpdate,
        document: Arc<PreparedDocument>,
        active_session: Arc<Session>,
        generation: u64,
    },
    Recover(Recovery, PathBuf),
    Discard(Recovery),
    #[cfg(target_os = "macos")]
    LeaveForRecovery(Vec<(TemporaryCopy, RemoveFailure)>),
    /// Quitting released every copy: end the session.
    End(Arc<Session>),
    /// Quitting: remove the folders of files cut or copied for other apps
    /// and windows, so the session can end.
    ReleaseTransfers(super::file_transfer::ReleasedTransfers),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Operation {
    Release,
    Remove,
    Keep,
}

#[derive(Default)]
struct Handled {
    removed: usize,
    kept: Vec<PathBuf>,
    ask: Vec<(TemporaryCopy, Concern)>,
    /// Not removed; tried again when ArcForge quits.
    failed: Vec<(TemporaryCopy, RemoveFailure)>,
    /// Not moved where the user chose; asked again.
    unkept: Vec<(TemporaryCopy, Concern, RemoveFailure)>,
}

enum Reply {
    EditorObserved(Observation),
    EditorSourceChecked(Box<EditorOffer>, u64, bool),
    EditorExported {
        result: Result<bool, arcforge_core::archive::ArchiveError>,
        copy: PathBuf,
        destination: PathBuf,
    },
    Handled(Why, Operation, Handled),
    Scanned(Arc<Session>, RecoveryScan),
    RecoveryUpdatePrepared {
        update: RecoveryUpdate,
        result: Box<Result<Option<RecoveredEditorEdit>, ArchiveError>>,
        generation: u64,
    },
    Recovered {
        moved: usize,
        folder: PathBuf,
        failed: Vec<String>,
    },
    Discarded {
        failed: Vec<String>,
    },
    Ended,
    #[cfg(target_os = "macos")]
    LeftForRecovery,
    TransfersReleased,
    /// A defect ended the job.
    Stopped,
}

fn run(job: Job) -> Reply {
    let mut handled = Handled::default();
    // The editor can reopen a copy while the question or Save panel is up.
    #[cfg(target_os = "macos")]
    let started = std::time::Instant::now();
    let (why, operation) = match job {
        Job::ObserveEditor(probe) => return Reply::EditorObserved(probe.observe()),
        Job::CheckEditorSource(offer, generation) => {
            let unchanged = offer.replacement.check_dragged_source().is_ok();
            return Reply::EditorSourceChecked(offer, generation, unchanged);
        }
        Job::ExportEditor(replacement, copy, destination) => {
            return Reply::EditorExported {
                result: replacement.export(&destination),
                copy,
                destination,
            };
        }
        Job::Release(why, copies) => {
            let started = std::time::Instant::now();
            for copy in copies {
                match copy.release(started) {
                    Released::Removed => handled.removed += 1,
                    Released::Retained => {}
                    Released::Changed(copy) => handled.ask.push((copy, Concern::Changed)),
                    Released::SourceMissing(copy) => handled.ask.push((copy, Concern::OnlyCopy)),
                    Released::Unremoved(unremoved) => {
                        handled.failed.push((unremoved.copy, unremoved.reason));
                    }
                }
            }
            (why, Operation::Release)
        }
        Job::Remove(why, copies) => {
            for copy in copies {
                #[cfg(target_os = "macos")]
                if let Err(reason) = copy.check_drag_edit(started) {
                    handled.failed.push((copy, reason));
                    continue;
                }
                match copy.remove() {
                    Ok(()) => handled.removed += 1,
                    Err(unremoved) => handled.failed.push((unremoved.copy, unremoved.reason)),
                }
            }
            (why, Operation::Remove)
        }
        Job::KeepAt(why, (copy, concern), path) => {
            #[cfg(target_os = "macos")]
            if let Err(reason) = copy.check_drag_edit(started) {
                handled.failed.push((copy, reason));
                return Reply::Handled(why, Operation::Keep, handled);
            }
            match copy.keep_at(&path) {
                Ok(path) => handled.kept.push(path),
                Err(unkept) => handled.unkept.push((unkept.copy, concern, unkept.reason)),
            }
            (why, Operation::Keep)
        }
        Job::KeepIn(why, copies, folder) => {
            for (copy, concern) in copies {
                #[cfg(target_os = "macos")]
                if let Err(reason) = copy.check_drag_edit(started) {
                    handled.failed.push((copy, reason));
                    continue;
                }
                match copy.keep_in(&folder) {
                    Ok(path) => handled.kept.push(path),
                    Err(unkept) => handled.unkept.push((unkept.copy, concern, unkept.reason)),
                }
            }
            (why, Operation::Keep)
        }
        Job::Scan(session) => {
            let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
            return Reply::Scanned(session, scan);
        }
        Job::PrepareRecoveryUpdate {
            update,
            document,
            active_session,
            generation,
        } => {
            let result = update.recovery.sessions[update.session].stage_editor_update(
                update.index,
                &document.source,
                &active_session,
                &CancellationToken::new(),
                &mut |_| {},
            );
            return Reply::RecoveryUpdatePrepared {
                update,
                result: Box::new(result),
                generation,
            };
        }
        Job::Recover(recovery, folder) => {
            let (mut moved, mut failed) = (0, Vec::new());
            for session in recovery.sessions {
                let recovered = session.recover_into(&folder);
                moved += recovered.moved.len();
                failed.extend(recovered.failed);
            }
            // Spool folders hold nothing to recover.
            if let Some(spools) = recovery.spools {
                failed.extend(spools.discard());
            }
            return Reply::Recovered {
                moved,
                folder,
                failed,
            };
        }
        Job::Discard(recovery) => {
            let mut failed: Vec<String> = recovery
                .sessions
                .into_iter()
                .filter_map(|session| session.discard().err())
                .collect();
            if let Some(spools) = recovery.spools {
                failed.extend(spools.discard());
            }
            return Reply::Discarded { failed };
        }
        #[cfg(target_os = "macos")]
        Job::LeaveForRecovery(copies) => {
            // Drop writes the recovery records. Wait for this worker before
            // ending the session so the next launch sees the latest edits.
            drop(copies);
            return Reply::LeftForRecovery;
        }
        Job::End(session) => {
            session.end();
            return Reply::Ended;
        }
        Job::ReleaseTransfers(released) => {
            released.remove();
            return Reply::TransfersReleased;
        }
    };
    Reply::Handled(why, operation, handled)
}

/// What an alert or panel on screen is about.
enum Prompt {
    Editor(Box<EditorOffer>),
    Question(Question),
    BeforeClose(BeforeClose),
    /// Copies another app still holds, when ArcForge quits.
    Blocked,
    Recovery(Recovery),
}

enum OnScreen {
    Alert {
        prompt: Prompt,
        future: NativeAlertFuture,
        waker: Waker,
    },
    Panel {
        prompt: Prompt,
        future: FilePickerFuture,
        waker: Waker,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Exit {
    #[default]
    Idle,
    /// Quitting waits for work in progress, then releases every copy.
    Requested,
    /// Every copy was released; quitting waits for the answers.
    Releasing,
    /// The session is ending: its folder, marker and lock go.
    Ending,
    /// Nothing is left: the window may close.
    Done,
}

enum EditorReopen {
    Checking(u64),
    Opening(Box<EditorOffer>),
}

/// The temporary copies of one window and the prompts about them.
pub(super) struct TemporaryWork {
    pub(super) editors: EditorWatches,
    /// The recovery root, when not the user's default.
    root: Option<PathBuf>,
    independent_session: bool,
    session: Option<Result<Arc<Session>, String>>,
    copies: Vec<TemporaryCopy>,
    blocked: Vec<(TemporaryCopy, RemoveFailure)>,
    sender: Sender<Reply>,
    replies: Receiver<Reply>,
    running: usize,
    questions: VecDeque<Question>,
    recovery: Option<Recovery>,
    #[cfg(target_os = "macos")]
    open_routing_pending: bool,
    opening_for_update: Option<RecoveryUpdate>,
    opening_for_editor: Option<EditorReopen>,
    applying_recovery_update: Option<(Ticket, RecoveryUpdate)>,
    before_close: Option<BeforeClose>,
    /// Don't Update was chosen for this document generation: its next
    /// transition goes on without asking again.
    close_without_update: Option<u64>,
    on_screen: Option<OnScreen>,
    exit: Exit,
    repaint: Option<egui::Context>,
}

impl Default for TemporaryWork {
    fn default() -> Self {
        let (sender, replies) = channel();
        // Tests share a root of their own, never the user's recovery root.
        let root = cfg!(test).then(|| std::env::temp_dir().join("arcforge-test-sessions"));
        Self {
            editors: EditorWatches::default(),
            root,
            independent_session: false,
            session: None,
            copies: Vec::new(),
            blocked: Vec::new(),
            sender,
            replies,
            running: 0,
            questions: VecDeque::new(),
            recovery: None,
            #[cfg(target_os = "macos")]
            open_routing_pending: false,
            opening_for_update: None,
            opening_for_editor: None,
            applying_recovery_update: None,
            before_close: None,
            close_without_update: None,
            on_screen: None,
            exit: Exit::Idle,
            repaint: None,
        }
    }
}

impl TemporaryWork {
    /// Quitting has released every copy: end this window's session in the
    /// background, through the same path the CLI uses on Ctrl+C, so its
    /// folder, marker and lock go now rather than whenever the process
    /// drops the last holder, which an app that quits may never do. A
    /// session that still holds a retained copy or a private folder keeps
    /// them for the next start. True when nothing is left to wait for.
    fn end_session(&mut self) -> bool {
        match &self.session {
            Some(Ok(session)) if !session.has_ended() => {
                let session = Arc::clone(session);
                self.exit = Exit::Ending;
                self.spawn(Job::End(session));
                false
            }
            _ => {
                self.exit = Exit::Done;
                true
            }
        }
    }

    /// This window's session, started on first use. A session that could
    /// not start is reported each time a copy is asked for, and nothing is
    /// written outside a private folder.
    pub(super) fn session(&mut self) -> Result<Arc<Session>, String> {
        // A window that goes on after quitting ended its session starts a
        // new one.
        if matches!(&self.session, Some(Ok(session)) if session.has_ended()) {
            self.session = None;
        }
        let root = &self.root;
        self.session
            .get_or_insert_with(|| match root {
                Some(root) => Session::start(root).map_err(|error| error.to_string()),
                None if self.independent_session => {
                    arcforge_core::archive::temporary::recovery_root()
                        .map_err(|error| error.to_string())
                        .and_then(|root| Session::start(&root).map_err(|error| error.to_string()))
                }
                None => process_session().map_err(|error| error.to_string()),
            })
            .clone()
    }

    /// Quitting has started and waits for the copies.
    pub(super) fn quitting(&self) -> bool {
        self.exit != Exit::Idle
    }

    /// Own a copy another app was given.
    pub(super) fn adopt(&mut self, copy: TemporaryCopy, watch: bool) {
        if watch {
            self.editors.add(&copy);
        }
        self.copies.push(copy);
        if self.exit == Exit::Done {
            self.exit = Exit::Idle;
        }
    }

    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn copies(&self) -> &[TemporaryCopy] {
        &self.copies
    }

    /// One of this module's alerts or panels is open.
    pub(super) fn on_screen(&self) -> bool {
        self.on_screen.is_some()
    }

    /// An alert about a copy is open, or waits for its turn.
    pub(super) fn asks(&self) -> bool {
        self.on_screen() || !self.questions.is_empty() || !self.blocked.is_empty()
    }

    #[cfg(target_os = "macos")]
    fn resume_blocked(&mut self) {
        self.copies
            .extend(self.blocked.drain(..).map(|(copy, _)| copy));
        self.editors.retain_owned(&self.copies);
    }

    fn leave_blocked(&mut self) {
        #[cfg(target_os = "macos")]
        {
            let copies = std::mem::take(&mut self.blocked);
            self.spawn(Job::LeaveForRecovery(copies));
        }
        #[cfg(not(target_os = "macos"))]
        self.blocked.clear();
    }

    fn spawn(&mut self, job: Job) {
        self.start_job(job);
    }

    fn start_job(&mut self, job: Job) -> bool {
        let sender = self.sender.clone();
        let repaint = self.repaint.clone();
        self.running += 1;
        let spawned = std::thread::Builder::new()
            .name("arcforge-temporary".into())
            .spawn(move || {
                // The window counts the replies before it quits.
                let reply = catch_unwind(AssertUnwindSafe(|| run(job))).unwrap_or(Reply::Stopped);
                let _ = sender.send(reply);
                if let Some(context) = repaint {
                    context.request_repaint();
                }
            });
        if let Err(error) = spawned {
            // Copies the job could not check are kept for the next start.
            self.running -= 1;
            eprintln!("arcforge: temporary file work could not start: {error}");
            return false;
        }
        true
    }
}

/// “notes.txt”, or a decrypted file from “locked.rar” for a copy whose
/// name came from an encrypted archive: an alert's text can reach a helper
/// process's command line, which other users may read.
fn copy_label(copy: &TemporaryCopy) -> String {
    match copy.sensitivity() {
        Sensitivity::Ordinary => format!("“{}”", archive_label(copy.path())),
        Sensitivity::Sensitive => {
            format!("a decrypted file from “{}”", archive_label(copy.source()))
        }
    }
}

/// A copy as a sentence that also names its archive calls it: a decrypted
/// file without its name, which an alert's text could disclose.
fn label_in_archive(copy: &TemporaryCopy) -> String {
    match copy.sensitivity() {
        Sensitivity::Ordinary => format!("“{}”", archive_label(copy.path())),
        Sensitivity::Sensitive => "a decrypted file".to_owned(),
    }
}

fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

/// One line per archive: its ordinary files by name, its decrypted files by
/// count only.
#[derive(Default)]
struct Group {
    names: Vec<String>,
    unnamed: usize,
    missing: bool,
}

fn group_lines(groups: BTreeMap<String, Group>) -> String {
    const ARCHIVES: usize = 6;
    const NAMES: usize = 3;
    let mut lines = String::new();
    let total = groups.len();
    for (archive, group) in groups.into_iter().take(ARCHIVES) {
        let mut parts = Vec::new();
        if !group.names.is_empty() {
            let mut named = group
                .names
                .iter()
                .take(NAMES)
                .map(|name| format!("“{name}”"))
                .collect::<Vec<_>>()
                .join(", ");
            if group.names.len() > NAMES {
                let _ = write!(named, " and {} more", group.names.len() - NAMES);
            }
            parts.push(named);
        }
        if group.unnamed > 0 {
            parts.push(counted(
                group.unnamed as u64,
                "decrypted file",
                "decrypted files",
            ));
        }
        let _ = write!(lines, "{} from {archive}", parts.join(" and "));
        if group.missing {
            lines.push_str(", which is no longer on disk");
        }
        lines.push('\n');
    }
    if total > ARCHIVES {
        let _ = writeln!(
            lines,
            "and {} more",
            counted((total - ARCHIVES) as u64, "archive", "archives")
        );
    }
    lines.pop();
    lines
}

fn archive_key(source: Option<&Path>) -> String {
    source.map_or_else(
        || "an unknown archive".to_owned(),
        |source| format!("“{}”", archive_label(source)),
    )
}

impl Question {
    fn alert(&self, appearance: arcforge_core::settings::Appearance) -> NativeAlert {
        let why = match self.why {
            Why::Closed => "ArcForge deletes decrypted copies when their archive closes.",
            Why::PasswordForgotten => {
                "ArcForge deletes decrypted copies when it forgets the archive's password."
            }
            Why::Exit => "ArcForge deletes its temporary copies when it quits.",
        };
        let (question, mut detail) = if let [(copy, concern)] = self.copies.as_slice() {
            let label = copy_label(copy);
            let archive = archive_label(copy.source());
            match concern {
                Concern::Changed => (
                    format!("Do you want to keep the changes made to {label}?"),
                    format!("It was opened from “{archive}” and changed in another app. {why}"),
                ),
                Concern::OnlyCopy => (
                    format!("Do you want to keep {label}?"),
                    format!(
                        "“{archive}” is no longer where it was, so this temporary copy is the only one left. {why}"
                    ),
                ),
            }
        } else {
            let mut groups = BTreeMap::<String, Group>::new();
            for (copy, concern) in &self.copies {
                let group = groups.entry(archive_key(Some(copy.source()))).or_default();
                match copy.sensitivity() {
                    Sensitivity::Ordinary => group.names.push(archive_label(copy.path())),
                    Sensitivity::Sensitive => group.unnamed += 1,
                }
                group.missing |= *concern == Concern::OnlyCopy;
            }
            let count = self.copies.len() as u64;
            let question = if self
                .copies
                .iter()
                .all(|(_, concern)| *concern == Concern::Changed)
            {
                format!(
                    "Do you want to keep the changes made to {}?",
                    counted(count, "file", "files")
                )
            } else {
                format!(
                    "Do you want to keep {}?",
                    counted(count, "temporary copy", "temporary copies")
                )
            };
            (
                question,
                format!(
                    "These files were changed in another app, or their archive is gone:\n\n{}\n\n{why}",
                    group_lines(groups)
                ),
            )
        };
        detail.push_str(if self.copies.len() == 1 {
            " Keep moves the file to a place you choose; the archive is not changed."
        } else {
            " Keep moves them to a folder you choose; the archives are not changed."
        });
        let mut actions = vec![
            AlertAction {
                label: "Keep…".into(),
                access_key: 'K',
            },
            AlertAction {
                label: "Delete".into(),
                access_key: 'D',
            },
        ];
        if let Some((copy, _)) = self.update.and_then(|index| self.copies.get(index)) {
            let _ = write!(
                detail,
                "\n\nUpdate in Archive cancels quitting and stages {} in “{}”. Save the archive to apply it.",
                label_in_archive(copy),
                archive_label(copy.source())
            );
            if self.copies.len() > 1 {
                detail.push_str(" ArcForge then asks about the other changed files.");
            }
            actions.push(AlertAction {
                label: "Update in Archive".into(),
                access_key: 'U',
            });
        }
        NativeAlert {
            question,
            detail,
            details: None,
            actions,
            loses_data: false,
            destructive: Some(1),
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }

    fn panel(&self) -> FilePickerRequest {
        let directory = self
            .copies
            .first()
            .and_then(|(copy, _)| copy.source().parent())
            .filter(|folder| folder.is_dir())
            .map(Path::to_path_buf);
        match self.copies.as_slice() {
            [(copy, _)] => FilePickerRequest {
                title: match copy.sensitivity() {
                    Sensitivity::Ordinary => format!("Keep “{}”", archive_label(copy.path())),
                    Sensitivity::Sensitive => "Keep Decrypted File".into(),
                },
                directory,
                mode: FilePickerMode::Save {
                    name: copy
                        .path()
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                },
                filter: None,
                formats: None,
                access: None,
            },
            _ => FilePickerRequest {
                title: "Choose a Folder for the Changed Files".into(),
                directory,
                mode: FilePickerMode::Folders { multiple: false },
                filter: None,
                formats: None,
                access: None,
            },
        }
    }
}

impl BeforeClose {
    fn alert(&self, appearance: arcforge_core::settings::Appearance) -> NativeAlert {
        let archive = &self.archive;
        let (question, detail) = match self.names.as_slice() {
            [name] => (
                format!("Do you want to update {name} in “{archive}” before closing it?"),
                "It was changed in another app, and the archive does not have the change yet. Update in Archive keeps the archive open and stages the change; save the archive to apply it. Don't Update goes on without it.".to_owned(),
            ),
            names => (
                format!(
                    "Do you want to update {} in “{archive}” before closing it?",
                    counted(names.len() as u64, "changed file", "changed files")
                ),
                "They were changed in another app, and the archive does not have the changes yet. Update in Archive keeps the archive open and asks about each file. Don't Update goes on without them.".to_owned(),
            ),
        };
        NativeAlert {
            question,
            detail,
            details: None,
            actions: vec![
                AlertAction {
                    label: "Update in Archive".into(),
                    access_key: 'U',
                },
                AlertAction {
                    label: "Don't Update".into(),
                    access_key: 'D',
                },
            ],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }
}

fn blocked_alert(
    blocked: &[(TemporaryCopy, RemoveFailure)],
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    let failure = blocked.iter().find_map(|(_, reason)| match reason {
        RemoveFailure::Failed(reason) => Some(reason),
        RemoveFailure::Locked => None,
    });
    let question = if failure.is_some() {
        "ArcForge could not remove the remaining temporary copies.".into()
    } else if let [(copy, _)] = blocked {
        format!(
            "{} is still open in another app.",
            capitalized(&copy_label(copy))
        )
    } else {
        format!(
            "{} are still open in another app.",
            counted(blocked.len() as u64, "temporary copy", "temporary copies")
        )
    };
    let them = if blocked.len() == 1 { "it" } else { "them" };
    #[cfg(target_os = "macos")]
    let keeps = format!(
        "Quit Anyway leaves {them} in ArcForge’s private temporary folder for recovery. macOS can remove temporary files, including at restart."
    );
    #[cfg(not(target_os = "macos"))]
    let keeps = format!(
        "If you quit now, ArcForge keeps {them} in its private temporary folder and offers {them} the next time it opens.",
    );
    let detail = failure.map_or_else(
        || format!("Close {them} in the other app and try again. {keeps}"),
        |reason| format!("{reason}\n\n{keeps}"),
    );
    NativeAlert {
        question,
        detail,
        details: None,
        actions: vec![
            AlertAction {
                label: "Try Again".into(),
                access_key: 'T',
            },
            AlertAction {
                label: "Quit Anyway".into(),
                access_key: 'Q',
            },
        ],
        loses_data: false,
        destructive: None,
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

fn recovery_alert(
    recovery: &Recovery,
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    let folders = recovery.folders() as u64;
    let folder_note = counted(folders, "temporary folder", "temporary folders");
    if !recovery.has_work() {
        return NativeAlert {
            question: format!(
                "Do you want to delete {folder_note} that ArcForge left when it ended unexpectedly?"
            ),
            detail: "They hold copies ArcForge made while reading archives, such as an archive opened inside another or the list of a large archive, and may hold decrypted data. They hold no changes of yours.".into(),
            details: None,
            actions: vec![AlertAction {
                label: "Delete".into(),
                access_key: 'D',
            }],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        };
    }
    let mut groups = BTreeMap::<String, Group>::new();
    let mut count = 0_u64;
    for copy in recovery.copies() {
        count += 1;
        let group = groups
            .entry(archive_key(copy.source.as_deref()))
            .or_default();
        match copy.file_name() {
            Some(name) => group
                .names
                .push(super::native_path::bounded(Path::new(name))),
            None => group.unnamed += 1,
        }
        group.missing |= copy.source_missing;
    }
    let saves: Vec<&FoundSave> = recovery.saves().collect();
    let has_dragged_copy = recovery.copies().any(FoundCopy::was_dragged_out);
    let mut detail = String::new();
    if count > 0 {
        if has_dragged_copy {
            detail.push_str("ArcForge found these temporary copies from a previous session:\n\n");
        } else {
            detail.push_str("ArcForge ended before it could remove these temporary copies, which were changed in another app or are the only copy left:\n\n");
        }
        let _ = write!(detail, "{}\n\n", group_lines(groups));
    }
    if !saves.is_empty() {
        let _ = write!(
            detail,
            "ArcForge did not finish saving {}:\n\n{}\n\n",
            if saves.len() == 1 {
                "this archive"
            } else {
                "these archives"
            },
            save_lines(&saves)
        );
    }
    detail.push_str(if count == 0 && saves.len() == 1 {
        #[cfg(target_os = "macos")]
        {
            "Recover saves the archive under a free name in a folder you choose. Discard deletes only the offered copy. Cancel asks again the next time ArcForge starts."
        }
        #[cfg(not(target_os = "macos"))]
        "Recover moves it to a folder you choose. Discard deletes it."
    } else {
        "Recover moves them to a folder you choose. Discard deletes them."
    });
    if folders > 0 {
        let _ = write!(
            detail,
            " Both delete {folder_note} with copies ArcForge made while reading archives, which hold no changes."
        );
    }
    let question = if count == 0 {
        // A save that could not publish is kept even when ArcForge ends
        // normally, so this does not say that it ended unexpectedly.
        format!(
            "Do you want to recover {} that ArcForge did not finish saving?",
            if saves.len() == 1 {
                "an archive".to_owned()
            } else {
                counted(saves.len() as u64, "archive", "archives")
            }
        )
    } else if has_dragged_copy {
        format!(
            "Do you want to recover {} from a previous session?",
            counted(count + saves.len() as u64, "file", "files")
        )
    } else {
        format!(
            "Do you want to recover {} from a session that ended unexpectedly?",
            counted(count + saves.len() as u64, "file", "files")
        )
    };
    let mut actions = vec![
        AlertAction {
            label: "Recover…".into(),
            access_key: 'R',
        },
        AlertAction {
            label: "Discard".into(),
            access_key: 'D',
        },
    ];
    if let Some((_, _, copy, source)) = recovery.first_update() {
        let name = copy.file_name().map_or_else(
            || "the decrypted file".to_owned(),
            |name| format!("“{}”", archive_label(Path::new(name))),
        );
        let _ = write!(
            detail,
            "\n\nUpdate in Archive stages {name} in “{}”. Save the archive to apply it.",
            archive_label(source),
        );
        actions.push(AlertAction {
            label: "Update in Archive".into(),
            access_key: 'U',
        });
    }
    NativeAlert {
        question,
        detail,
        details: None,
        actions,
        loses_data: false,
        destructive: Some(1),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

/// One line per save, including its intended destination.
fn save_lines(saves: &[&FoundSave]) -> String {
    const SAVES: usize = 6;
    let mut lines = String::new();
    for save in saves.iter().take(SAVES) {
        // A volume published before ArcForge ended and moved since is not
        // among the ones offered.
        if save.incomplete {
            let _ = write!(
                lines,
                "{} of ",
                counted(save.files as u64, "remaining volume", "remaining volumes")
            );
        } else if save.files > 1 {
            let _ = write!(
                lines,
                "{} of ",
                counted(save.files as u64, "volume", "volumes")
            );
        }
        let _ = write!(lines, "“{}”", archive_label(&save.target));
        if let Some(folder) = save
            .target
            .parent()
            .filter(|folder| folder.file_name().is_some())
        {
            let _ = write!(lines, " in “{}”", archive_label(folder));
        }
        lines.push_str(if save.target_present {
            #[cfg(target_os = "macos")]
            {
                ". The existing file stays in place.\n"
            }
            #[cfg(not(target_os = "macos"))]
            ", which is unchanged on disk\n"
        } else {
            ", which was not saved under that name\n"
        });
    }
    if saves.len() > SAVES {
        let _ = writeln!(
            lines,
            "and {} more",
            counted((saves.len() - SAVES) as u64, "archive", "archives")
        );
    }
    lines.pop();
    lines
}

fn recovery_panel(recovery: &Recovery) -> FilePickerRequest {
    FilePickerRequest {
        title: "Choose a Folder for the Recovered Files".into(),
        directory: recovery
            .copies()
            .filter_map(|copy| copy.source.as_deref())
            .chain(recovery.saves().map(|save| save.target.as_path()))
            .find_map(|source| source.parent().map(Path::to_path_buf))
            .filter(|folder| folder.is_dir()),
        mode: FilePickerMode::Folders { multiple: false },
        filter: None,
        formats: None,
        access: None,
    }
}

impl ArchiveWorkspace {
    /// Desktop documents have separate copy lifetimes even when they share
    /// a process. Only startup needs to look for copies from earlier runs.
    pub fn begin_independent_temporary_session(&mut self, context: &egui::Context, recover: bool) {
        self.temporary.independent_session = true;
        if recover {
            self.begin_temporary_session(context);
        }
    }

    /// Keep scanning while the desktop decides which document window owns
    /// a Finder request. Only the startup recovery sheet waits for routing.
    #[cfg(target_os = "macos")]
    pub fn set_open_routing_pending(&mut self, pending: bool) {
        self.temporary.open_routing_pending = pending;
    }

    pub(super) fn resume_after_closed_window(&mut self) {
        if self.temporary.exit == Exit::Done {
            self.temporary.exit = Exit::Idle;
        }
    }

    /// Start this window's session and look for work an earlier session
    /// left, in the background. The desktop calls this once at startup.
    pub fn begin_temporary_session(&mut self, context: &egui::Context) {
        self.temporary.repaint = Some(context.clone());
        match self.temporary.session() {
            Ok(session) => self.temporary.spawn(Job::Scan(session)),
            Err(error) => eprintln!("arcforge: {error}"),
        }
    }

    /// Release the decrypted copies of document `document`.
    pub(super) fn release_sensitive_copies(&mut self, document: u64, why: Why) {
        self.release_sensitive_transfers(document);
        let (release, keep) = std::mem::take(&mut self.temporary.copies)
            .into_iter()
            .partition::<Vec<_>, _>(|copy| {
                copy.sensitivity() == Sensitivity::Sensitive && copy.origin().document == document
            });
        self.temporary.copies = keep;
        self.temporary.editors.retain_owned(&self.temporary.copies);
        if !release.is_empty() {
            self.temporary.spawn(Job::Release(why, release));
        }
    }

    /// Whether quitting must wait: copies are being released, or a changed
    /// copy needs an answer first. The first call starts the release.
    pub(super) fn hold_exit(&mut self) -> bool {
        match self.temporary.exit {
            Exit::Done => return false,
            Exit::Idle => {
                // The exit waits for this job, as it does for copies.
                let released = self.release_transfers();
                if !released.is_empty() {
                    self.temporary.spawn(Job::ReleaseTransfers(released));
                }
                self.temporary.editors.suspend();
                self.temporary.exit = Exit::Requested;
            }
            Exit::Requested | Exit::Releasing | Exit::Ending => {}
        }
        self.poll_temporary_replies();
        self.advance_exit();
        self.temporary.exit != Exit::Done
    }

    /// Move the exit forward; true when it has just finished.
    fn advance_exit(&mut self) -> bool {
        let work = &mut self.temporary;
        match work.exit {
            Exit::Requested => {
                if work.running > 0 || work.on_screen.is_some() {
                    return false;
                }
                let mut copies = std::mem::take(&mut work.copies);
                // A question not asked yet is asked once, for quitting.
                for question in work.questions.drain(..) {
                    copies.extend(question.copies.into_iter().map(|(copy, _)| copy));
                }
                copies.extend(work.blocked.drain(..).map(|(copy, _)| copy));
                // Found work stays locked by nobody; the next start offers it.
                work.recovery = None;
                if copies.is_empty() {
                    return work.end_session();
                }
                work.exit = Exit::Releasing;
                work.spawn(Job::Release(Why::Exit, copies));
                false
            }
            Exit::Releasing => {
                if work.running > 0
                    || work.on_screen.is_some()
                    || !work.questions.is_empty()
                    || !work.blocked.is_empty()
                {
                    return false;
                }
                if !work.copies.is_empty() {
                    work.exit = Exit::Requested;
                    return false;
                }
                work.end_session()
            }
            Exit::Ending => {
                if work.running > 0 {
                    return false;
                }
                // A copy handed over meanwhile lives in a new session.
                if !work.copies.is_empty() {
                    work.exit = Exit::Requested;
                    return false;
                }
                work.editors.retain_owned(&work.copies);
                work.exit = Exit::Done;
                true
            }
            Exit::Idle | Exit::Done => false,
        }
    }

    /// Wait for the background work and apply its results. Tests only.
    #[cfg(test)]
    pub(super) fn finish_temporary_work(&mut self) {
        while self.temporary.running > 0 {
            let reply = self
                .temporary
                .replies
                .recv()
                .expect("temporary work replies");
            self.temporary.running -= 1;
            self.apply_temporary_reply(reply);
        }
    }

    pub(super) fn poll_temporary_replies(&mut self) {
        while let Ok(reply) = self.temporary.replies.try_recv() {
            self.temporary.running = self.temporary.running.saturating_sub(1);
            self.apply_temporary_reply(reply);
        }
    }

    fn apply_temporary_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Stopped => self.error = Some(super::queue::LOST.into()),
            Reply::EditorSourceChecked(offer, generation, unchanged) => {
                self.open_editor_source(offer, generation, unchanged);
            }
            Reply::EditorObserved(observation) => {
                if let Some(reason) = self.temporary.editors.observe(observation) {
                    self.error = Some(reason);
                }
            }
            Reply::EditorExported {
                result,
                copy,
                destination,
            } => match result {
                Ok(true) => {
                    self.error = None;
                    self.status = format!("Saved a copy as “{}”.", archive_label(&destination));
                }
                Ok(false) => {
                    self.temporary.editors.review_again(&copy);
                    self.status = "The editor file changed during review. Watching for the next settled save.".into();
                }
                Err(error) => {
                    self.temporary.editors.review_again(&copy);
                    self.error = Some(format!(
                        "Could not save the edited copy. {}",
                        super::native_path::archive_error(&error)
                    ));
                }
            },
            Reply::Handled(why, operation, handled) => {
                self.temporary_handled(why, operation, handled)
            }
            Reply::Scanned(session, scan) => {
                #[cfg(all(target_os = "linux", feature = "native-capture"))]
                if std::env::var_os("ARCFORGE_PROBE_WAYLAND_DRAG").is_some() {
                    let copies = scan
                        .sessions
                        .iter()
                        .map(|session| session.copies.len())
                        .sum::<usize>();
                    eprintln!(
                        "wayland archive drag: startup scan found {copies} recoverable copies"
                    );
                }
                if scan.incomplete {
                    eprintln!(
                        "arcforge: the temporary folder scan stopped at its limits; the rest is checked next time"
                    );
                }
                for problem in &scan.problems {
                    eprintln!("arcforge: {problem}");
                }
                if let Some(problem) = scan.problems.first() {
                    self.error = Some(format!(
                        "ArcForge could not remove some files an earlier session left ({problem}). They stay in “{}”.",
                        session.root().display()
                    ));
                }
                if (!scan.sessions.is_empty() || scan.spools.is_some())
                    && self.temporary.exit == Exit::Idle
                {
                    self.temporary.recovery = Some(Recovery {
                        sessions: scan.sessions,
                        spools: scan.spools,
                    });
                }
            }
            Reply::RecoveryUpdatePrepared {
                update,
                result,
                generation,
            } => {
                self.apply_prepared_recovery_update(update, *result, generation);
            }
            Reply::Recovered {
                moved,
                folder,
                failed,
            } => {
                if moved > 0 {
                    self.status = format!(
                        "Recovered {} to “{}”.",
                        counted(moved as u64, "file", "files"),
                        archive_label(&folder)
                    );
                }
                if let Some(first) = failed.first() {
                    self.error = Some(format!(
                        "{} could not be recovered: {first}. ArcForge keeps them and offers them again the next time it opens.",
                        counted(failed.len() as u64, "file", "files")
                    ));
                }
            }
            #[cfg(target_os = "macos")]
            Reply::LeftForRecovery => {}
            Reply::Ended | Reply::TransfersReleased => {}
            Reply::Discarded { failed } => {
                if let Some(first) = failed.first() {
                    self.error = Some(format!(
                        "Some files ArcForge left when it ended unexpectedly could not be deleted: {first}. ArcForge offers them again the next time it opens."
                    ));
                } else {
                    self.status =
                        "Deleted the files ArcForge left when it ended unexpectedly.".into();
                }
            }
        }
    }

    fn temporary_handled(&mut self, why: Why, operation: Operation, handled: Handled) {
        match (operation, handled.kept.as_slice()) {
            (Operation::Keep, [path]) => {
                self.status = format!("Kept “{}”.", archive_label(path));
            }
            (Operation::Keep, [first, ..]) => {
                self.status = format!(
                    "Kept {} in “{}”.",
                    counted(handled.kept.len() as u64, "file", "files"),
                    first.parent().map_or_else(String::new, archive_label)
                );
            }
            (Operation::Remove, _) if handled.removed > 0 => {
                self.status = format!(
                    "Deleted {}.",
                    counted(handled.removed as u64, "temporary copy", "temporary copies")
                );
            }
            _ => {}
        }
        if !handled.ask.is_empty() {
            self.temporary.questions.push_back(Question {
                why,
                copies: handled.ask,
                update: None,
            });
        }
        if let Some((copy, reason)) = handled.failed.first()
            && why != Why::Exit
        {
            let label = capitalized(&copy_label(copy));
            self.error = Some(match reason {
                RemoveFailure::Locked => format!(
                    "{label} is open in another app, so ArcForge could not delete it. ArcForge tries again when it quits."
                ),
                RemoveFailure::Failed(reason) => format!(
                    "{label} could not be deleted ({reason}). ArcForge tries again when it quits."
                ),
            });
        }
        self.temporary.blocked.extend(handled.failed);
        if !handled.unkept.is_empty() {
            let (copy, _, reason) = &handled.unkept[0];
            let label = copy_label(copy);
            self.error = Some(match reason {
                RemoveFailure::Locked => format!(
                    "Could not keep {label}: it is open in another app. The temporary copy is unchanged."
                ),
                RemoveFailure::Failed(reason) => {
                    format!("Could not keep {label}: {reason}. The temporary copy is unchanged.")
                }
            });
            self.temporary.questions.push_front(Question {
                why,
                copies: handled
                    .unkept
                    .into_iter()
                    .map(|(copy, concern, _)| (copy, concern))
                    .collect(),
                update: None,
            });
        }
    }

    fn temporary_prompt_allowed(&self) -> bool {
        self.temporary.on_screen.is_none()
            && self.password_prompt.is_none()
            && self.workspace_idle()
    }

    /// Present, poll and answer this module's alerts and panels; called on
    /// every frame with the window that owns them.
    pub(super) fn service_temporary_work<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        self.temporary.repaint = Some(context.clone());
        self.poll_temporary_replies();
        self.poll_temporary_prompt(parent, context);
        self.advance_recovery_update();
        self.advance_editor_reopen(context);
        if self.advance_exit() {
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let work = &mut self.temporary;
        if work.exit == Exit::Idle && work.running == 0 {
            let now = std::time::Instant::now();
            if let Some(probe) = work.editors.probe(now) {
                work.spawn(Job::ObserveEditor(Box::new(probe)));
            } else if let Some(delay) = work.editors.delay(now) {
                context.request_repaint_after(delay);
            }
        }
        if !self.temporary_prompt_allowed() {
            return;
        }
        let work = &mut self.temporary;
        if work.opening_for_editor.is_some() {
            return;
        }
        #[cfg(target_os = "macos")]
        let wait_for_open = work.open_routing_pending
            || self.system_open.is_some()
            || self
                .opening_document
                .as_ref()
                .is_some_and(|(ticket, _)| Some(*ticket) == self.current);
        #[cfg(not(target_os = "macos"))]
        let wait_for_open = false;
        let prompt = if work.exit == Exit::Idle
            && let Some(before) = work.before_close.take()
        {
            Prompt::BeforeClose(before)
        } else if let Some(question) = work.questions.pop_front() {
            Prompt::Question(self.with_update(question))
        } else if work.exit == Exit::Releasing && work.running == 0 && !work.blocked.is_empty() {
            Prompt::Blocked
        } else if work.exit == Exit::Idle
            && !wait_for_open
            && let Some(recovery) = work.recovery.take()
        {
            Prompt::Recovery(recovery)
        } else if work.exit == Exit::Idle
            && self.current.is_none()
            && self.inline_rename.is_none()
            && self.context_menu.is_none()
            && self.drawn_menu.is_none()
            && let Some(offer) = work.editors.next_offer(
                &work.copies,
                self.document_token,
                self.document.as_deref(),
                self.source_changed,
            )
        {
            if offer.automatic && offer.problem.is_none() {
                self.confirm_editor_offer(offer, parent, context);
                return;
            }
            Prompt::Editor(Box::new(offer))
        } else {
            return;
        };
        let alert = match &prompt {
            Prompt::Editor(offer) => offer.alert(self.appearance),
            Prompt::Question(question) => question.alert(self.appearance),
            Prompt::BeforeClose(before) => before.alert(self.appearance),
            Prompt::Blocked => blocked_alert(&self.temporary.blocked, self.appearance),
            Prompt::Recovery(recovery) => recovery_alert(recovery, self.appearance),
        };
        match present_alert(&mut self.native_alerts, alert, parent) {
            Some(future) => {
                self.temporary.on_screen = Some(OnScreen::Alert {
                    prompt,
                    future,
                    waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
                });
            }
            None => self.temporary_unavailable(prompt, "the native alert is unavailable"),
        }
    }

    fn poll_temporary_prompt<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(on_screen) = self.temporary.on_screen.take() else {
            return;
        };
        match on_screen {
            OnScreen::Alert {
                prompt,
                mut future,
                waker,
            } => match future.as_mut().poll(&mut TaskContext::from_waker(&waker)) {
                Poll::Pending => {
                    self.temporary.on_screen = Some(OnScreen::Alert {
                        prompt,
                        future,
                        waker,
                    });
                }
                Poll::Ready(answer) => self.answer_temporary_alert(prompt, answer, parent, context),
            },
            OnScreen::Panel {
                prompt,
                mut future,
                waker,
            } => match future.as_mut().poll(&mut TaskContext::from_waker(&waker)) {
                Poll::Pending => {
                    self.temporary.on_screen = Some(OnScreen::Panel {
                        prompt,
                        future,
                        waker,
                    });
                }
                Poll::Ready(answer) => self.answer_temporary_panel(prompt, answer, context),
            },
        }
    }

    fn answer_temporary_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        prompt: Prompt,
        answer: NativeAlertAnswer,
        parent: &W,
        context: &egui::Context,
    ) {
        match (prompt, answer) {
            (prompt, NativeAlertAnswer::Unavailable(reason)) => {
                self.temporary_unavailable(prompt, &reason);
            }
            (Prompt::Recovery(recovery), NativeAlertAnswer::Action(0)) if !recovery.has_work() => {
                self.temporary.spawn(Job::Discard(recovery));
            }
            (
                prompt @ (Prompt::Question(_) | Prompt::Recovery(_)),
                NativeAlertAnswer::Action(0),
            ) => {
                let request = match &prompt {
                    Prompt::Question(question) => question.panel(),
                    Prompt::Recovery(recovery) => recovery_panel(recovery),
                    Prompt::Editor(_) | Prompt::BeforeClose(_) | Prompt::Blocked => {
                        unreachable!("Prompt has no panel")
                    }
                };
                self.show_temporary_panel(prompt, request, parent, context);
            }
            (Prompt::Editor(offer), NativeAlertAnswer::Action(0)) => {
                self.confirm_editor_offer(*offer, parent, context);
            }
            (Prompt::Editor(offer), NativeAlertAnswer::Action(1)) => {
                self.temporary.editors.stop(&offer.path);
                self.status =
                    "Stopped watching the edited file. Its temporary copy is kept.".into();
            }
            (Prompt::Editor(_), _) => {}
            (Prompt::Question(question), NativeAlertAnswer::Action(2))
                if question.update.is_some() =>
            {
                self.update_instead_of_quitting(question, parent, context);
            }
            (Prompt::BeforeClose(before), NativeAlertAnswer::Action(0)) => {
                self.update_before_closing(before, parent, context);
            }
            (Prompt::BeforeClose(before), NativeAlertAnswer::Action(1)) => {
                self.temporary.close_without_update = Some(self.generation);
                self.request_transition(before.transition, context);
            }
            (Prompt::BeforeClose(before), _) => self.keep_open_for_update(&before.transition),
            (Prompt::Question(question), NativeAlertAnswer::Action(_)) => {
                let copies = question.copies.into_iter().map(|(copy, _)| copy).collect();
                self.temporary.spawn(Job::Remove(question.why, copies));
            }
            (Prompt::Question(question), _) => self.decide_later(question),
            (Prompt::Blocked, NativeAlertAnswer::Action(0)) => {
                let copies = self
                    .temporary
                    .blocked
                    .drain(..)
                    .map(|(copy, _)| copy)
                    .collect();
                self.temporary.spawn(Job::Release(Why::Exit, copies));
            }
            (Prompt::Blocked, NativeAlertAnswer::Action(_)) => {
                // Dropped copies stay in the private folder: a changed one
                // is marked for recovery, an unchanged one is tried once
                // more as the session ends.
                self.temporary.leave_blocked();
            }
            (Prompt::Blocked, _) => {
                self.window_close_canceled = true;
                self.temporary.exit = Exit::Idle;
                #[cfg(target_os = "macos")]
                self.temporary.resume_blocked();
                self.status = "Quitting was canceled. The temporary copies are kept.".into();
            }
            (Prompt::Recovery(recovery), NativeAlertAnswer::Action(1)) => {
                self.temporary.spawn(Job::Discard(recovery));
            }
            (Prompt::Recovery(recovery), NativeAlertAnswer::Action(2)) => {
                self.begin_recovery_update(recovery, context);
            }
            (Prompt::Recovery(recovery), _) => {
                drop(recovery);
                self.status =
                    "The files ArcForge left when it ended unexpectedly are kept. It asks again the next time it opens."
                        .into();
            }
        }
    }

    fn begin_recovery_update(&mut self, recovery: Recovery, context: &egui::Context) {
        let Some((session, index, _, source)) = recovery.first_update() else {
            self.temporary.recovery = Some(recovery);
            return;
        };
        let source = source.to_owned();
        let already_open = self
            .document
            .as_ref()
            .is_some_and(|document| document.source.path() == source);
        self.temporary.opening_for_update = Some(RecoveryUpdate {
            recovery,
            session,
            index,
            source: source.clone(),
        });
        if !already_open {
            self.open(source, context);
        }
    }

    fn advance_recovery_update(&mut self) {
        if self.temporary.exit != Exit::Idle {
            self.temporary.opening_for_update = None;
            return;
        }
        if self.current.is_some()
            || self.transition.is_some()
            || !self.temporary_prompt_allowed()
            || self
                .temporary
                .opening_for_update
                .as_ref()
                .is_some_and(|update| self.waiting_for_window_open(&update.source))
        {
            return;
        }
        let Some(update) = self.temporary.opening_for_update.take() else {
            return;
        };
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.source.path() == update.source)
        else {
            self.refuse_recovery_update(update, "ArcForge could not reopen the original archive.");
            return;
        };
        let Ok(active_session) = self.temporary.session() else {
            self.refuse_recovery_update(
                update,
                "ArcForge could not create a private working folder.",
            );
            return;
        };
        self.status = "Checking the recovered file…".into();
        self.temporary.spawn(Job::PrepareRecoveryUpdate {
            update,
            document,
            active_session,
            generation: self.generation,
        });
    }

    fn apply_prepared_recovery_update(
        &mut self,
        update: RecoveryUpdate,
        result: Result<Option<RecoveredEditorEdit>, ArchiveError>,
        generation: u64,
    ) {
        if self.temporary.exit != Exit::Idle {
            return;
        }
        if self.generation != generation || self.current.is_some() || self.transition.is_some() {
            self.refuse_recovery_update(update, "A different archive operation took precedence.");
            return;
        }
        match (result, self.temporary.repaint.clone()) {
            (Ok(Some(edit)), Some(context)) => {
                self.edit(
                    super::edits::EditAction::RecoveredReplacement(Box::new(edit)),
                    &context,
                );
                if self.edit_pending
                    && let Some(ticket) = self.current
                {
                    self.temporary.applying_recovery_update = Some((ticket, update));
                } else {
                    self.refuse_recovery_update(
                        update,
                        "ArcForge could not stage the recovered file.",
                    );
                }
            }
            (Err(error), _) => {
                self.refuse_recovery_update(update, &super::native_path::archive_error(&error))
            }
            _ => self.refuse_recovery_update(update, "The copy changed after the recovery scan."),
        }
    }

    fn refuse_recovery_update(&mut self, mut update: RecoveryUpdate, reason: &str) {
        update.recovery.sessions[update.session].refuse_editor_update(update.index);
        self.temporary.recovery = Some(update.recovery);
        self.error = Some(format!(
            "The recovered edit could not be staged. {reason} You can recover the copy as a file."
        ));
    }

    /// Keep a recovery copy available when another workspace owns its archive.
    pub fn keep_recovery_for_other_archive_window(&mut self, path: &Path) {
        const REASON: &str = "The original archive is already open in another ArcForge window.";
        if let Some(update) = self
            .temporary
            .opening_for_update
            .take_if(|update| update.source == path)
        {
            self.refuse_recovery_update(update, REASON);
        }
        if let Some(EditorReopen::Opening(mut offer)) = self.temporary.opening_for_editor.take_if(
            |state| matches!(state, EditorReopen::Opening(offer) if offer.replacement.source() == path)
        ) {
            offer.problem = Some(REASON);
            self.temporary.editors.defer(*offer);
        }
    }

    pub(super) fn finish_recovery_update(&mut self, ticket: Ticket, applied: bool) -> bool {
        if self
            .temporary
            .applying_recovery_update
            .as_ref()
            .is_none_or(|(waiting, _)| *waiting != ticket)
        {
            return false;
        }
        let (_, mut update) = self
            .temporary
            .applying_recovery_update
            .take()
            .expect("the matching update");
        let session = &mut update.recovery.sessions[update.session];
        if applied {
            session.leave_staged_copy(update.index);
        } else {
            session.refuse_editor_update(update.index);
        }
        if update.recovery.has_work() || update.recovery.folders() > 0 {
            self.temporary.recovery = Some(update.recovery);
        }
        applied
    }

    fn show_temporary_panel<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        prompt: Prompt,
        request: FilePickerRequest,
        parent: &W,
        context: &egui::Context,
    ) {
        let future = self
            .native_picker_presenter
            .and_then(|present| present(&request, AlertParent::of(parent)))
            .unwrap_or_else(|| request.present(parent));
        self.temporary.on_screen = Some(OnScreen::Panel {
            prompt,
            future,
            waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
        });
        context.request_repaint();
    }

    fn confirm_editor_offer<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        mut offer: EditorOffer,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(copy) = self
            .temporary
            .copies
            .iter()
            .find(|copy| copy.path() == offer.path)
        else {
            return;
        };
        if offer.problem.is_some() {
            let request = FilePickerRequest {
                title: match copy.sensitivity() {
                    Sensitivity::Ordinary => format!("Keep “{}”", archive_label(copy.path())),
                    Sensitivity::Sensitive => "Keep Decrypted File".into(),
                },
                directory: copy.source().parent().map(Path::to_path_buf),
                mode: FilePickerMode::Save {
                    name: copy
                        .path()
                        .file_name()
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                },
                filter: None,
                formats: None,
                access: None,
            };
            self.show_temporary_panel(Prompt::Editor(Box::new(offer)), request, parent, context);
        } else if offer.requires_reopen(self.document_token) {
            self.status = "Checking the original archive…".into();
            if self.temporary.start_job(Job::CheckEditorSource(
                Box::new(offer.clone()),
                self.generation,
            )) {
                self.temporary.opening_for_editor = Some(EditorReopen::Checking(self.generation));
            } else {
                offer.problem = Some("ArcForge could not start checking the original archive.");
                self.temporary.editors.defer(offer);
            }
        } else if let Some(problem) = offer.conflict(
            self.document_token,
            self.document.as_deref(),
            self.source_changed,
        ) {
            offer.problem = Some(problem);
            self.temporary.editors.defer(offer);
        } else {
            self.stage_editor_offer(offer, context);
        }
    }

    fn open_editor_source(
        &mut self,
        mut offer: Box<EditorOffer>,
        generation: u64,
        unchanged: bool,
    ) {
        if self.temporary.exit != Exit::Idle
            || !matches!(
                self.temporary.opening_for_editor,
                Some(EditorReopen::Checking(checked)) if checked == generation
            )
        {
            return;
        }
        self.temporary.opening_for_editor = None;
        if !unchanged {
            offer.problem = Some(ARCHIVE_CHANGED);
        } else if self.generation != generation
            || self.current.is_some()
            || self.transition.is_some()
            || !self.temporary_prompt_allowed()
        {
            offer.problem = Some("A different archive operation took precedence.");
        }
        if offer.problem.is_some() {
            self.temporary.editors.defer(*offer);
            return;
        }
        let Some(context) = self.temporary.repaint.clone() else {
            return;
        };
        let source = offer.replacement.source().to_owned();
        let already_open = self
            .document
            .as_ref()
            .is_some_and(|document| document.source.path() == source);
        self.temporary.opening_for_editor = Some(EditorReopen::Opening(offer));
        if !already_open {
            // This approval is for the editor file. It cannot confirm
            // discarding another document's unsaved changes.
            self.alert_unavailable = None;
            self.open(source, &context);
        }
    }

    fn advance_editor_reopen(&mut self, context: &egui::Context) {
        if self.temporary.exit != Exit::Idle {
            self.temporary.opening_for_editor = None;
            return;
        }
        if self.current.is_some()
            || self.transition.is_some()
            || !self.temporary_prompt_allowed()
            || matches!(
                &self.temporary.opening_for_editor,
                Some(EditorReopen::Opening(offer))
                    if self.waiting_for_window_open(offer.replacement.source())
            )
        {
            return;
        }
        let mut offer = match self.temporary.opening_for_editor.take() {
            Some(EditorReopen::Opening(offer)) => offer,
            checking => {
                self.temporary.opening_for_editor = checking;
                return;
            }
        };
        offer.problem = match self.document.as_deref() {
            Some(document) if document.source.path() == offer.replacement.source() => {
                if self.source_changed {
                    Some(ARCHIVE_CHANGED)
                } else {
                    offer.replacement.bind_reopened(document)
                }
            }
            _ => Some("ArcForge could not reopen the original archive."),
        };
        if offer.problem.is_some() {
            self.temporary.editors.defer(*offer);
        } else {
            self.stage_editor_offer(*offer, context);
        }
    }

    fn stage_editor_offer(&mut self, offer: EditorOffer, context: &egui::Context) {
        self.edit(
            super::edits::EditAction::EditorReplacement(Box::new(offer.replacement.clone())),
            context,
        );
        if self.edit_pending
            && let Some(ticket) = self.current
        {
            self.temporary.editors.start_update(ticket, offer);
        }
    }

    fn answer_temporary_panel(
        &mut self,
        prompt: Prompt,
        answer: Result<Option<Picked>, String>,
        context: &egui::Context,
    ) {
        let path = match answer {
            Ok(picked) => picked.and_then(|picked| picked.paths.into_iter().next()),
            Err(error) => {
                self.error = Some(escape_display(&format!(
                    "Could not open the file chooser: {error}"
                )));
                match prompt {
                    Prompt::Question(question) => self.decide_later(question),
                    Prompt::Recovery(recovery) => drop(recovery),
                    Prompt::Blocked | Prompt::Editor(_) | Prompt::BeforeClose(_) => {}
                }
                return;
            }
        };
        match (prompt, path) {
            (Prompt::Editor(offer), Some(destination)) => {
                self.status = "Saving the edited copy…".into();
                self.temporary.spawn(Job::ExportEditor(
                    Box::new(offer.replacement),
                    offer.path,
                    destination,
                ));
            }
            (Prompt::Question(mut question), Some(path)) => {
                if question.copies.len() == 1 {
                    let copy = question.copies.pop().expect("one copy");
                    self.temporary.spawn(Job::KeepAt(question.why, copy, path));
                } else {
                    self.temporary
                        .spawn(Job::KeepIn(question.why, question.copies, path));
                }
            }
            // Canceling the panel goes back to the question.
            (Prompt::Question(question), None) => self.temporary.questions.push_front(question),
            #[cfg(target_os = "macos")]
            (Prompt::Editor(offer), None) => self.temporary.editors.defer(*offer),
            #[cfg(not(target_os = "macos"))]
            (Prompt::Editor(_), None) => {}
            (Prompt::Recovery(recovery), Some(folder)) => {
                self.temporary.spawn(Job::Recover(recovery, folder));
            }
            (Prompt::Recovery(recovery), None) => self.temporary.recovery = Some(recovery),
            (Prompt::Blocked | Prompt::BeforeClose(_), _) => {}
        }
        context.request_repaint();
    }

    /// Cancel on a question: keep the copies for now. When quitting, this
    /// cancels quitting.
    /// Before a transition ends the document: ask about edits made in
    /// other apps that the document could still stage, and that would be
    /// left behind. True when the transition waits for the answer.
    pub(super) fn ask_before_closing(&mut self, transition: &Transition) -> bool {
        // Quitting asks about changed copies with its own question.
        if !matches!(
            transition,
            Transition::NewArchive | Transition::Open(_) | Transition::CloseArchive
        ) || self.document.is_none()
            || self.temporary.exit != Exit::Idle
        {
            return false;
        }
        if self.temporary.before_close.is_some() {
            return true;
        }
        if self.temporary.close_without_update.take() == Some(self.generation) {
            return false;
        }
        let paths = self.temporary.editors.undecided(
            self.document_token,
            self.document.as_deref(),
            self.source_changed,
        );
        let copies = paths
            .iter()
            .filter_map(|path| {
                self.temporary
                    .copies
                    .iter()
                    .find(|copy| copy.path() == path)
            })
            .collect::<Vec<_>>();
        let Some(first) = copies.first() else {
            return false;
        };
        let names = copies.iter().map(|copy| label_in_archive(copy)).collect();
        let archive = archive_label(first.source());
        self.temporary.before_close = Some(BeforeClose {
            transition: transition.clone(),
            paths,
            names,
            archive,
        });
        if let Some(context) = &self.temporary.repaint {
            context.request_repaint();
        }
        true
    }

    fn keep_open_for_update(&mut self, transition: &Transition) {
        if let Transition::Open(path) = transition {
            self.forget_not_opened(Some(path));
        }
        self.status = format!("ArcForge {}.", transition.kept());
    }

    /// Update in Archive before a close: stage the one changed file, or
    /// ask about each of several, and keep the document.
    fn update_before_closing<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        before: BeforeClose,
        parent: &W,
        context: &egui::Context,
    ) {
        self.keep_open_for_update(&before.transition);
        if let [path] = before.paths.as_slice() {
            self.stage_accepted(path, parent, context);
        } else {
            for path in &before.paths {
                self.temporary.editors.review_again(path);
            }
        }
    }

    /// Update in Archive when quitting: quitting stops, every copy stays
    /// watched, and the chosen edit is staged.
    fn update_instead_of_quitting<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        question: Question,
        parent: &W,
        context: &egui::Context,
    ) {
        let index = question.update.expect("an update was offered");
        let chosen = question.copies[index].0.path().to_owned();
        let others = question
            .copies
            .iter()
            .filter(|(copy, concern)| *concern == Concern::Changed && copy.path() != chosen)
            .map(|(copy, _)| copy.path().to_owned())
            .collect::<Vec<_>>();
        self.decide_later(question);
        for path in &others {
            self.temporary.editors.review_again(path);
        }
        self.stage_accepted(&chosen, parent, context);
    }

    fn stage_accepted<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        path: &Path,
        parent: &W,
        context: &egui::Context,
    ) {
        let document = self.document.clone();
        let work = &mut self.temporary;
        let offer = work
            .copies
            .iter()
            .find(|copy| copy.path() == path)
            .and_then(|copy| {
                work.editors.accepted_offer(
                    copy,
                    self.document_token,
                    document.as_deref(),
                    self.source_changed,
                )
            });
        match offer {
            Some(offer) => self.confirm_editor_offer(offer, parent, context),
            None => {
                self.error = Some(
                    "ArcForge could not stage the edited file. It asks about it again after its next change."
                        .into(),
                );
            }
        }
    }

    /// The quit question offers Update in Archive for the first changed
    /// copy whose edit can be staged now.
    fn with_update(&self, mut question: Question) -> Question {
        question.update = (question.why == Why::Exit)
            .then(|| {
                question.copies.iter().position(|(copy, concern)| {
                    *concern == Concern::Changed
                        && self.temporary.editors.can_update(
                            copy.path(),
                            self.document_token,
                            self.document.as_deref(),
                            self.source_changed,
                        )
                })
            })
            .flatten();
        question
    }

    fn decide_later(&mut self, question: Question) {
        if question.why == Why::Exit {
            self.window_close_canceled = true;
            self.temporary.exit = Exit::Idle;
            for later in std::mem::take(&mut self.temporary.questions) {
                if later.why == Why::Exit {
                    self.temporary
                        .copies
                        .extend(later.copies.into_iter().map(|(copy, _)| copy));
                } else {
                    self.temporary.questions.push_back(later);
                }
            }
            self.status = "Quitting was canceled. The temporary copies are kept.".into();
        } else {
            self.status =
                "The temporary copies are kept. ArcForge asks again when it quits.".into();
        }
        self.temporary
            .copies
            .extend(question.copies.into_iter().map(|(copy, _)| copy));
        if question.why == Why::Exit {
            #[cfg(target_os = "macos")]
            self.temporary.resume_blocked();
            #[cfg(not(target_os = "macos"))]
            self.temporary.editors.retain_owned(&self.temporary.copies);
        }
    }

    /// No alert could be shown. Nothing is deleted without an answer: the
    /// copies are kept, and when quitting they stay in the private folder
    /// for the next start.
    fn temporary_unavailable(&mut self, prompt: Prompt, reason: &str) {
        eprintln!("arcforge: temporary copy alert: {reason}");
        match prompt {
            Prompt::Editor(offer) => {
                let retry = self.temporary.editors.retry_alert(*offer);
                if let Some(context) = &self.temporary.repaint {
                    context.request_repaint_after(retry);
                }
                self.error = Some(
                    "ArcForge could not ask about the editor changes. The temporary copy is kept."
                        .into(),
                );
            }
            Prompt::Question(question) if question.why == Why::Exit => {
                // Dropping marks a changed copy for recovery at the next
                // start.
                drop(question);
                self.error = Some(
                    "ArcForge could not ask about the changed temporary copies, so it keeps them and offers them the next time it opens.".into(),
                );
            }
            Prompt::Question(question) => {
                self.temporary
                    .copies
                    .extend(question.copies.into_iter().map(|(copy, _)| copy));
                self.error = Some(
                    "ArcForge could not ask about the changed temporary copies, so it keeps them until it quits.".into(),
                );
            }
            Prompt::BeforeClose(before) => {
                // Repeating the action closes without asking, as for the
                // unsaved-changes alert.
                self.temporary.close_without_update = Some(self.generation);
                self.error = Some(format!(
                    "ArcForge could not ask about the changes made in another app, so it {}. Repeat the action to go on without them.",
                    before.transition.kept()
                ));
            }
            Prompt::Blocked => self.temporary.leave_blocked(),
            Prompt::Recovery(recovery) => {
                drop(recovery);
                self.error = Some(
                    "ArcForge found files from a session that ended unexpectedly, but could not ask what to do with them. It asks again the next time it opens.".into(),
                );
            }
        }
    }
}

/// One of this module's alerts as it was presented, for the native
/// capture.
#[cfg(feature = "native-capture")]
pub(super) struct ShownAlert {
    pub(super) alert: NativeAlert,
    /// The recovery alert, not a question about this window's copies.
    pub(super) recovery: bool,
    /// The copies it asks about or offers.
    pub(super) copies: usize,
}

#[cfg(any(test, feature = "native-capture"))]
impl TemporaryWork {
    /// Nothing runs, waits for an answer or is on screen.
    pub(super) fn settled(&self) -> bool {
        self.running == 0
            && self.on_screen.is_none()
            && self.questions.is_empty()
            && self.recovery.is_none()
            && self.opening_for_update.is_none()
            && self.opening_for_editor.is_none()
            && self.applying_recovery_update.is_none()
    }
}

#[cfg(feature = "native-capture")]
impl TemporaryWork {
    /// The capture can wait for these jobs through the usual workspace poll.
    pub(super) fn background_work_pending(&self) -> bool {
        self.running != 0
    }

    /// The alert on screen, rebuilt as it was presented.
    pub(super) fn shown_alert(
        &self,
        appearance: arcforge_core::settings::Appearance,
    ) -> Option<ShownAlert> {
        let Some(OnScreen::Alert { prompt, .. }) = &self.on_screen else {
            return None;
        };
        Some(match prompt {
            Prompt::Editor(offer) => ShownAlert {
                alert: offer.alert(appearance),
                recovery: false,
                copies: 1,
            },
            Prompt::Question(question) => ShownAlert {
                alert: question.alert(appearance),
                recovery: false,
                copies: question.copies.len(),
            },
            Prompt::BeforeClose(before) => ShownAlert {
                alert: before.alert(appearance),
                recovery: false,
                copies: before.paths.len(),
            },
            Prompt::Blocked => ShownAlert {
                alert: blocked_alert(&self.blocked, appearance),
                recovery: false,
                copies: self.blocked.len(),
            },
            Prompt::Recovery(recovery) => ShownAlert {
                alert: recovery_alert(recovery, appearance),
                recovery: true,
                copies: recovery.copies().count(),
            },
        })
    }

    /// The actual editor update prompt, once the platform is presenting it.
    pub(super) fn shown_editor_alert(
        &self,
        appearance: arcforge_core::settings::Appearance,
    ) -> Option<NativeAlert> {
        if let Some(OnScreen::Alert {
            prompt: Prompt::Editor(offer),
            ..
        }) = &self.on_screen
        {
            Some(offer.alert(appearance))
        } else {
            None
        }
    }

    /// Avoid interpreting the capture driver's cleanup as another editor save.
    pub(super) fn stop_capture_editor_watch(&mut self, path: &Path) {
        self.editors.stop(path);
    }
}

#[cfg(test)]
impl TemporaryWork {
    /// Use `root` instead of the shared test root.
    pub(super) fn set_root(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.session = None;
    }

    pub(super) fn exit_done(&self) -> bool {
        self.exit == Exit::Done
    }

    #[cfg(windows)]
    pub(super) fn blocked(&self) -> usize {
        self.blocked.len()
    }
}
