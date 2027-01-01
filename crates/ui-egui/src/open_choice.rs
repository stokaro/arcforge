//! Ask how to open a file in the archive that belongs to another program and
//! is an archive itself, such as an Android app (#1057).
//!
//! The contents decide and not the name, so the worker looks at them first.
//! A file that the archive has in one piece is read where it is, and copied
//! only when a program gets it. Any other file is copied for its program, as
//! for every file, and the worker looks at that copy. A file that is no
//! archive goes to its program directly, except that Windows asks before
//! sharing a decrypted copy. For an archive, the window asks each
//! time; nothing is remembered. The program gets the copy that was looked
//! at, or the archive opens from it.
//!
//! A partition or a volume of a disk image is no file that somebody packed.
//! It opens in the window without a question.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::nesting::{
    FileContents, NestedEntry, NestedOffer, is_disk_part, plain_archive_name,
};
use arcforge_core::archive::source::{TraversalBudget, TraversalLimits};
use arcforge_core::archive::temporary::{Sensitivity, TemporaryCopy};
use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId, builtin_registry,
    escape_display,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::Task;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::new_archive::platform_case;
use super::open_file::{Handoff, OpeningFile, opens_as_program};
use super::open_with::{Application, Applications};
use super::{Appearance, ArchiveWorkspace, PickerRepaint, bounded_display};

/// What a double-click on a file does.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum DoubleClick {
    /// Open it as an archive in this window.
    Window,
    /// Hand it to its program.
    Program,
    /// Look at its contents first.
    Look,
}

/// The program that opens a file, when the system can name it.
type Program = Option<(Application, SharedApplications)>;

/// How the worker looks at a file before its program gets it.
pub(super) struct Look {
    /// The programs of the system, when the shell has them.
    applications: Option<Arc<dyn Applications>>,
    /// The name belongs to a format this build opens, so the window opens
    /// the file, and says what is wrong with it, when no program does.
    listed: bool,
    /// The entry is a part of a disk image.
    disk_part: bool,
    /// The program for the file, once the system was asked. None inside
    /// when only ArcForge opens it.
    program: OnceLock<Option<Program>>,
}

/// What the worker found.
pub(super) enum Found {
    /// The program opens it.
    Program,
    /// It opens in the window: no other program would.
    Window,
    /// The user chooses between the window and this program, or the one the
    /// system starts when it cannot name it.
    Choice(Program),
    /// The program is known, but must not receive the copy without consent.
    Confirm(Arc<Handoff>),
}

/// The provider an application came from, which also starts it.
#[derive(Clone)]
pub(super) struct SharedApplications(pub Arc<dyn Applications>);

impl std::fmt::Debug for SharedApplications {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Applications")
    }
}

impl Look {
    /// Decide without a copy how `entry`, called `name`, opens. None when
    /// its contents cannot be read in the archive. Blocking.
    pub(super) fn before_a_copy(
        &self,
        parent: &ArchiveSnapshot,
        entry: EntryId,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<Found>, ArchiveError> {
        // With no program for the type, the copy would be for nobody.
        if self.listed && self.program(name).is_none() {
            return Ok(Some(Found::Window));
        }
        let budget = TraversalBudget::new(TraversalLimits::default(), cancel);
        let limits = ArchiveLimits::user_started();
        match builtin_registry().detect_entry(parent, entry, &budget, &limits) {
            Ok(Some(detection)) => Ok(Some(self.decide(FileContents::of(&detection), name))),
            Ok(None) => Ok(None),
            Err(error @ (ArchiveError::Cancelled | ArchiveError::SourceChanged)) => Err(error),
            // The copy reads the whole entry and says what is wrong with it.
            Err(_) => Ok(None),
        }
    }

    /// Decide by the contents of the copy at `path` of the entry `name`.
    /// Blocking.
    pub(super) fn at(
        &self,
        path: &Path,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<Found, ArchiveError> {
        // The same detection, and the same limits, as the open that would
        // follow, so both see the same archive.
        let budget = TraversalBudget::new(TraversalLimits::default(), cancel);
        let contents =
            match builtin_registry().detect(path, &budget, &ArchiveLimits::user_started()) {
                Ok(detection) => FileContents::of(&detection),
                Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
                Err(_) => FileContents::Other,
            };
        Ok(self.decide(contents, name))
    }

    fn decide(&self, contents: FileContents, name: &str) -> Found {
        match contents {
            FileContents::Other if !self.listed => Found::Program,
            FileContents::Archive if self.disk_part => Found::Window,
            _ => match self.program(name) {
                None => Found::Window,
                Some(program) if contents == FileContents::Archive => {
                    Found::Choice(program.clone())
                }
                Some(_) => Found::Program,
            },
        }
    }

    /// The program of the system for the entry `name`, asked for once.
    fn program(&self, name: &str) -> Option<&Program> {
        let find = || {
            let Some(applications) = &self.applications else {
                return Some(None);
            };
            let name = name.rsplit('/').next().unwrap_or(name);
            // A system that cannot list its programs may still have one.
            applications
                .list(name, None)
                .map(|list| other_program(applications, list))
                .unwrap_or(Some(None))
        };
        self.program.get_or_init(find).as_ref()
    }
}

/// The program the system opens a file with, from its `list`: its default,
/// or else the first it recommends. None when there is none, or when it is
/// ArcForge.
fn other_program(
    applications: &Arc<dyn Applications>,
    mut list: Vec<Application>,
) -> Option<Program> {
    let index = list
        .iter()
        .position(|application| application.default)
        .unwrap_or(0);
    if index >= list.len() || applications.is_arcforge(&list[index]) {
        return None;
    }
    Some(Some((
        list.swap_remove(index),
        SharedApplications(Arc::clone(applications)),
    )))
}

/// A copy that waits in a job until the worker takes it. A job that never
/// runs drops it, which removes the file.
pub(super) struct HeldCopy(Mutex<Option<TemporaryCopy>>);

impl HeldCopy {
    pub(super) fn new(copy: TemporaryCopy) -> Self {
        Self(Mutex::new(Some(copy)))
    }

    pub(super) fn take(&self) -> Option<TemporaryCopy> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// A file that was looked at, until it opens here or its question is
/// answered.
pub(super) struct OpenChoice {
    entry: NestedEntry,
    /// The copy that was looked at. None when the archive has the contents
    /// where they can be read.
    copy: Option<TemporaryCopy>,
    found: Found,
    /// The document the file is in.
    generation: u64,
    document: u64,
    #[cfg(target_os = "macos")]
    protected: bool,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl OpenChoice {
    fn question(&self, appearance: Appearance) -> Option<NativeAlert> {
        match &self.found {
            Found::Confirm(_) => Some(NativeAlert {
                question: "Open a decrypted copy in another app?".into(),
                detail: "The other app can read this file without the archive password. It may keep a copy after you close the archive.".into(),
                details: None,
                actions: vec![AlertAction { label: "Open".into(), access_key: 'O' }],
                // A disclosure cannot be undone. Return should keep the file private.
                loses_data: true,
                destructive: None,
                document_close: false,
                kind: AlertKind::Question,
                dismiss: Dismiss::Cancel,
                appearance,
                close_requested: None,
            }),
            Found::Choice(_) => self.choice_question(appearance),
            Found::Window | Found::Program => None,
        }
    }

    fn canceled(&self) -> String {
        if matches!(self.found, Found::Confirm(_)) {
            "The decrypted copy was not shared.".into()
        } else {
            format!("“{}” was not opened.", self.display_name())
        }
    }
}

fn choice_alert(name: &str, program: Option<&str>, appearance: Appearance) -> NativeAlert {
    let archive = platform_case("Open as Archive");
    let (open, does) = match program {
        Some(program) => {
            let program = bounded_display(program);
            let open = format!("Open in {program}");
            let does = format!("{open} gives that app a temporary copy.");
            (open, does)
        }
        None => {
            let open = platform_case("Open in Default App");
            let does = format!(
                "{open} gives a temporary copy to the app that the system uses for such files."
            );
            (open, does)
        }
    };
    NativeAlert {
        question: format!("How do you want to open “{name}”?"),
        detail: format!(
            "This file is an archive, and another app can open it. {archive} shows its files in this window. {does}"
        ),
        details: None,
        actions: vec![
            AlertAction {
                label: archive.into(),
                access_key: 'A',
            },
            AlertAction {
                label: open.into(),
                access_key: 'O',
            },
        ],
        loses_data: false,
        destructive: None,
        document_close: false,
        kind: AlertKind::Question,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

impl ArchiveWorkspace {
    /// What a double-click on `entry`, Go > Open and Return do with it.
    pub(super) fn double_click(&self, entry: EntryId) -> DoubleClick {
        let Some(document) = &self.document else {
            return DoubleClick::Program;
        };
        let Some(record) = document.entry(entry) else {
            return DoubleClick::Program;
        };
        let name = &record.name.display;
        // An editor chosen for the kind, and the list of documents in
        // Settings, are choices the user already made.
        if self.preferred_editor(name).is_some() || self.is_document(Path::new(name)) {
            return DoubleClick::Program;
        }
        let listed = self.offer_by_name(&document.snapshot, entry) == NestedOffer::ByName;
        // ArcForge gives no program to another one, and a partition is no
        // file for another app, so there is nothing to choose between.
        if listed
            && (plain_archive_name(name)
                || opens_as_program(Path::new(name))
                || is_disk_part(&document.snapshot, entry))
        {
            return DoubleClick::Window;
        }
        // An archive that cannot open here now, such as one in an archive
        // with staged changes, leaves its program.
        if self.archive_offer(entry).available() && !opens_as_program(Path::new(name)) {
            DoubleClick::Look
        } else {
            DoubleClick::Program
        }
    }

    /// The hand-over of a double-click on `entry`, which looks at the file
    /// first when its contents decide.
    pub(super) fn look_first(&self, entry: EntryId) -> Option<Handoff> {
        if self.double_click(entry) != DoubleClick::Look {
            return None;
        }
        let document = self.document.as_ref()?;
        Some(Handoff::Look(Look {
            applications: self.open_with.as_ref().map(|open| open.provider.clone()),
            listed: self.offer_by_name(&document.snapshot, entry) == NestedOffer::ByName,
            disk_part: is_disk_part(&document.snapshot, entry),
            program: OnceLock::new(),
        }))
    }

    /// The worker looked at `entry`, which its program does not get at once.
    /// The next frame opens it here, or asks.
    pub(super) fn file_looked_at(
        &mut self,
        entry: EntryId,
        copy: Option<TemporaryCopy>,
        found: Found,
    ) {
        let Some(entry) = self
            .document
            .as_ref()
            .and_then(|document| NestedEntry::new(&document.snapshot, entry, None))
        else {
            return;
        };
        #[cfg(target_os = "macos")]
        let protected = !self.windows_workspace
            && self
                .document
                .as_ref()
                .is_some_and(|doc| super::macos_external_copy::protected(doc, entry.entry_id));
        let choice = OpenChoice {
            entry,
            copy,
            found,
            #[cfg(target_os = "macos")]
            protected,
            generation: self.generation,
            document: self.document_token,
            alert: None,
        };
        self.status = if matches!(choice.found, Found::Confirm(_)) {
            "Waiting for permission to share a decrypted copy.".into()
        } else {
            format!("Choose how to open “{}”.", choice.display_name())
        };
        self.error = None;
        self.open_choice = Some(choice);
    }

    /// Open the file as an archive in this window: from the copy that was
    /// looked at, or as Open Archive does.
    fn open_choice_here(&mut self, choice: OpenChoice, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        match choice.copy {
            Some(copy) => self.submit_nested_copy(document, choice.entry, copy, context),
            None => self.submit_nested_open(document, choice.entry, None, None, context),
        }
    }

    /// Give the file to `program`: the copy that was looked at, or one that
    /// is made now.
    fn open_choice_in(
        &mut self,
        entry: &NestedEntry,
        copy: Option<TemporaryCopy>,
        program: Program,
        context: &egui::Context,
    ) {
        let (handoff, app) = match program {
            Some((application, applications)) => {
                let app = bounded_display(&application.name);
                (Handoff::Application(applications.0, application), app)
            }
            None => (Handoff::DefaultApp, "the default app".to_owned()),
        };
        let Some(copy) = copy else {
            let Some(document) = self.document.clone() else {
                return;
            };
            let status = format!("Preparing a temporary copy for {app}…");
            self.submit_open_file(
                document,
                entry.entry_id,
                Arc::new(handoff),
                &status,
                context,
            );
            return;
        };
        let handoff = Arc::new(handoff);
        if self.windows_workspace && copy.sensitivity() == Sensitivity::Sensitive {
            self.file_looked_at(entry.entry_id, Some(copy), Found::Confirm(handoff));
            return;
        }
        self.hand_over(copy, handoff, &app, context);
    }

    fn hand_over(
        &mut self,
        copy: TemporaryCopy,
        handoff: Arc<Handoff>,
        app: &str,
        context: &egui::Context,
    ) {
        self.submit(
            Task::HandOver {
                copy: HeldCopy::new(copy),
                handoff,
            },
            true,
            &format!("Opening the file in {app}…"),
            context,
        );
        if self.current.is_some() {
            self.opening_file = Some(OpeningFile {
                stopped: false,
                again: None,
            });
        }
    }

    pub(super) fn service_open_choice<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(choice) = &mut self.open_choice else {
            return;
        };
        if choice.alert.is_none() {
            let Some(alert) = choice.question(self.appearance) else {
                if let Some(choice) = self.open_choice.take().filter(|it| self.shows(it)) {
                    self.open_choice_here(choice, context);
                }
                return;
            };
            let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                self.status = choice.canceled();
                self.open_choice = None;
                self.error = Some("Could not ask how to open the file.".into());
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
        let Some(choice) = self.open_choice.take() else {
            return;
        };
        context.request_repaint();
        self.status = choice.canceled();
        // Dropping the choice removes the copy: no program has seen it.
        if !self.shows(&choice) {
            return;
        }
        match answer {
            NativeAlertAnswer::Action(0) => {
                if let Found::Confirm(handoff) = choice.found {
                    if let Some(copy) = choice.copy {
                        self.hand_over(copy, handoff, "another app", context);
                    }
                } else {
                    self.open_choice_here(choice, context);
                }
            }
            NativeAlertAnswer::Action(1) => {
                if let Found::Choice(program) = choice.found {
                    let copy = choice.copy;
                    // The file on disk might have changed while the question
                    // was open, even before a change notification arrives.
                    // Read a protected member through the original snapshot
                    // again and apply its download mark to the new copy.
                    #[cfg(target_os = "macos")]
                    let copy = copy.filter(|_| !choice.protected);
                    self.open_choice_in(&choice.entry, copy, program, context);
                }
            }
            NativeAlertAnswer::Unavailable(reason) => {
                self.error = Some(escape_display(&format!(
                    "Could not ask how to open the file. {reason}"
                )));
            }
            NativeAlertAnswer::Action(_) | NativeAlertAnswer::Cancel => {}
        }
    }

    /// The question on the screen, for the capture harness.
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_open_choice_alert(&self) -> Option<NativeAlert> {
        let choice = self
            .open_choice
            .as_ref()
            .filter(|choice| choice.alert.is_some())?;
        choice.question(self.appearance)
    }

    /// Whether the window still shows the archive that the file is in.
    fn shows(&self, choice: &OpenChoice) -> bool {
        #[cfg(target_os = "macos")]
        if choice.protected && self.source_changed {
            return false;
        }
        choice.generation == self.generation && choice.document == self.document_token
    }
}

impl OpenChoice {
    fn display_name(&self) -> String {
        #[cfg(target_os = "macos")]
        if self.protected {
            return "a decrypted file".into();
        }
        entry_name(&self.entry)
    }

    fn choice_question(&self, appearance: Appearance) -> Option<NativeAlert> {
        let Found::Choice(program) = &self.found else {
            return None;
        };
        let program = program
            .as_ref()
            .map(|(application, _)| application.name.as_str());
        let alert = choice_alert(&self.display_name(), program, appearance);
        #[cfg(target_os = "macos")]
        if self.protected {
            return Some(NativeAlert {
                question: "How do you want to open this protected archive?".into(),
                detail: format!(
                    "Open as Archive keeps it inside ArcForge. {}",
                    super::macos_external_copy::DISCLOSURE
                ),
                loses_data: true,
                ..alert
            });
        }
        Some(alert)
    }
}

fn entry_name(entry: &NestedEntry) -> String {
    bounded_display(entry.file_name())
}
