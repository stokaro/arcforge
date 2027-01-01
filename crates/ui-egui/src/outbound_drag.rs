//! Bind an outbound drag to the selected rows of its current archive view.
//! The native host invokes one writer per accepted promise off the UI thread.

#[cfg(target_os = "macos")]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use arcforge_core::archive::temporary::{
    CopyOptions, CopyOrigin, PrivateFolder, Sensitivity, Session, TemporaryCopy,
};
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use arcforge_core::archive::{
    AppleDoubleChoice, ArchiveError, ExtractionLimits, ExtractionStatus, PromisedExtraction,
    extract_promised,
};
use arcforge_core::archive::{
    ArchiveCapability, CancellationToken, EntryId, EntryKind, ExtractionProgress, NameState,
    local_file_name,
};
use arcforge_core::settings::AppleDoublePolicy;

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use arcforge_core::archive::{ArchiveLimits, DecoderMemory, MemoryLimit};
#[cfg(target_os = "macos")]
use arcforge_core::archive::{
    ReviewedPromiseReplacement, extract_reviewed_promise, portable_collision_key,
};

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use super::folder_key;
use super::{MovePayload, inside_any, parent_folder};
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use crate::jobs::PreparedDocument;
use crate::{ArchiveWorkspace, RowKey, counted, native_path, nested};

#[cfg(target_os = "macos")]
#[path = "drag_file_urls.rs"]
pub(crate) mod file_urls;

#[cfg(target_os = "macos")]
type PromiseWriter = Arc<dyn Fn(&Path, bool) -> Result<MacPromiseDelivery, String> + Send + Sync>;

/// How the file promise for the receiver's assigned name ended.
#[cfg(target_os = "macos")]
pub enum MacPromiseDelivery {
    Written,
    Cancelled,
}

/// Write a recovery-folder copy for an app that reads the file URL, once,
/// and give its path.
#[cfg(target_os = "macos")]
type AppOpener = Arc<dyn Fn() -> Result<std::path::PathBuf, String> + Send + Sync>;

#[cfg(target_os = "macos")]
pub struct ArchiveDragRequest {
    pub name: String,
    pub directory: bool,
    /// Finder's file promise: extract into the destination it names.
    pub write: PromiseWriter,
    /// An app or the Dock reads a file URL instead. `None` when the drag
    /// offers apps nothing: it holds a folder, or more than
    /// [`APP_DRAG_LIMIT`] bytes.
    pub open: Option<AppOpener>,
    /// The completed copy on the promise itself. In this case there is
    /// no second, lazy URL item.
    pub immediate: Option<std::path::PathBuf>,
    /// Told as the drag ends that Finder took the promise, whatever read
    /// the file URL while the button was held. The Dock, which asks for the
    /// promise too but gets the file URL, does not tell it.
    pub claimed: PromiseClaim,
}

#[cfg(target_os = "macos")]
pub type PromiseClaim = Arc<dyn Fn() + Send + Sync>;

/// The most a drag writes for a receiver that asks while the pointer is only
/// passing over it. On macOS, AppKit asks for a file URL on the main thread
/// and waits for the answer, and Finder and the Dock ask during the hold,
/// so the copy is written then, with the window waiting and no Stop. A
/// larger selection, or one with a folder, goes only to Finder, which takes
/// the promise and extracts with progress and Stop. On Wayland, a GTK 3
/// receiver such as Thunar asks for the file list during motion and refuses
/// the drop until it has it, while the compositor delivers the drop without
/// waiting for the source; such a selection is written when it asks. On
/// Windows, File Explorer can give the paths to an app through a shortcut or
/// a program in its window, so such a selection goes to Explorer as copies
/// that can stay.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub const APP_DRAG_LIMIT: u64 = 128 * 1024 * 1024;

/// What ends a macOS drag: whether the receiver took it.
#[cfg(target_os = "macos")]
pub type ArchiveDragEnded = Box<dyn FnOnce(bool)>;

#[cfg(windows)]
pub struct WindowsArchiveDrop {
    pub paths: Vec<std::path::PathBuf>,
    new_names: u64,
    pub staging: arcforge_core::archive::temporary::PrivateFolder,
}

#[cfg(windows)]
pub struct WindowsVirtualFile {
    pub name: String,
    pub size: Option<u64>,
    pub modified_utc: Option<i64>,
    pub contents: Option<WindowsVirtualLoader>,
}

#[cfg(windows)]
type WindowsVirtualLoader =
    Box<dyn Fn() -> Result<(arcforge_core::archive::VirtualEntryFile, u64), String> + Send + Sync>;

#[cfg(any(windows, target_os = "linux"))]
pub enum DropOutcome {
    Canceled,
    Copied,
    /// The receiver has paths or a stream, but has yet to confirm the copy.
    #[cfg(windows)]
    Published,
}

#[cfg(windows)]
pub struct WindowsArchiveDragRequest {
    /// Recheck the opened source just before accepting a drop.
    pub verify: Box<dyn FnOnce() -> Result<(), String> + Send>,
    /// Describe Explorer's virtual selection without writing any files.
    pub describe: Box<dyn FnOnce() -> Result<Vec<WindowsVirtualFile>, String> + Send>,
    /// Explorer copies a private staging folder that goes after the drop.
    pub stage: Box<dyn FnOnce() -> Result<WindowsArchiveDrop, String> + Send>,
    /// An app gets recovery-folder copies that stay and are watched.
    /// Ask to preserve archived metadata when Explorer may copy the files.
    pub open: Box<dyn FnOnce(bool) -> Result<AppCopies, String> + Send>,
    /// Whether Explorer gets `open`'s copies instead of the staging: files
    /// within [`APP_DRAG_LIMIT`] that may be opened by an app. Explorer can give the paths to an app
    /// through a shortcut or a program in its window, and then the copies
    /// stay and are watched; they go when Explorer reports that it copied
    /// them.
    pub explorer_copies: bool,
    pub cancel: Box<dyn Fn()>,
    pub stopped: Box<dyn Fn() -> bool>,
    /// Keep a drop waiting on a native transfer visible and cancellable.
    pub writing: Box<dyn Fn()>,
    pub complete: Box<dyn FnOnce(Result<DropOutcome, String>)>,
}

/// Recovery-folder copies written for an app that takes the dragged
/// files, as Open in Default App writes them.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub struct AppCopies {
    paths: Vec<std::path::PathBuf>,
    copies: Vec<TemporaryCopy>,
    staging: Option<PrivateFolder>,
    warnings: Vec<String>,
    document: Arc<PreparedDocument>,
    progress: Arc<Mutex<Progress>>,
    repaint: egui::Context,
}

/// The paths of copies for an app, named before anything is written,
/// and the work that writes them there.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub struct PlannedAppCopies {
    pub paths: Vec<std::path::PathBuf>,
    /// Write the files at `paths`. A stopped writer leaves no files to hand off.
    pub write: Box<dyn FnOnce() -> Result<Option<AppCopies>, String> + Send>,
}

/// A drag to another Linux client, over Wayland or X11.
#[cfg(target_os = "linux")]
pub struct LinuxArchiveDragRequest {
    /// Name the paths without writing: an X11 file manager such as Thunar
    /// asks for the list while the button is held, and refuses the drop
    /// until it has one.
    pub plan: Box<dyn FnOnce() -> Result<PlannedAppCopies, String> + Send>,
    pub canceled: Box<dyn Fn() -> bool + Send>,
    /// What the cursor shows. X11 has no drag image or cursor of its own,
    /// so the source sets the window's cursor; a Wayland compositor draws
    /// its own and never calls this.
    pub feedback: Box<dyn Fn(DropFeedback) + Send>,
    pub complete: Box<dyn FnOnce(Result<bool, String>) + Send>,
    /// Whether the files may be written before the drop, for a Wayland
    /// receiver that asks for the list while the pointer is over it: only
    /// files within [`APP_DRAG_LIMIT`], as a macOS drag offers apps.
    pub early: bool,
}

/// Whether the window under the pointer takes the dragged files.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DropFeedback {
    Copy,
    Refused,
    Ended,
}

pub struct ArchiveDragWork {
    cancel: CancellationToken,
    state: Arc<Mutex<Progress>>,
    #[cfg(target_os = "macos")]
    conflict_alert: Option<DropConflictAlert>,
}

#[cfg(target_os = "macos")]
enum DropQuestion {
    Choose {
        replacement: Option<std::path::PathBuf>,
    },
    ConfirmReplacement,
    AuthorizeOutput(std::path::PathBuf),
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Eq, PartialEq)]
enum DropAnswer {
    Cancel,
    KeepBoth,
    FolderGranted,
    Replace,
}

#[cfg(target_os = "macos")]
struct DropConflict {
    name: String,
    question: DropQuestion,
    reply: std::sync::mpsc::Sender<DropAnswer>,
}

#[cfg(target_os = "macos")]
struct DropConflictAlert {
    answer: crate::NativeAlertFuture,
    question: DropQuestion,
    reply: std::sync::mpsc::Sender<DropAnswer>,
    dismiss: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct Progress {
    writing: bool,
    current: Option<ExtractionProgress>,
    failed: bool,
    results: Vec<PromiseOutcome>,
    /// Items with a name that this system cannot use, or that another item
    /// has already.
    new_names: u64,
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    handed_off: Vec<TemporaryCopy>,
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    handoff_warnings: Vec<String>,
    // The UI can adopt and drain handed_off before the receiver answers.
    #[cfg(target_os = "linux")]
    released_paths: bool,
    /// An app, not a file manager, received copies.
    #[cfg(any(target_os = "macos", windows))]
    to_app: bool,
    /// Copies an app read while the button was held, kept until the drag
    /// ends: the drop may still go elsewhere.
    #[cfg(target_os = "macos")]
    pending: Vec<AppCopies>,
    /// An app has accepted the URL. Its copy must be registered before quit.
    #[cfg(target_os = "macos")]
    registering: bool,
    /// Finder took a promised file, told just before the drag ends. The
    /// write itself does not tell: the Dock's write may come first.
    #[cfg(target_os = "macos")]
    promised: bool,
    /// Native review for this Finder selection.
    #[cfg(target_os = "macos")]
    conflict: Option<DropConflict>,
    #[cfg(target_os = "macos")]
    reviewing_drop: bool,
    #[cfg(target_os = "macos")]
    kept_drop_names: BTreeSet<(std::path::PathBuf, String)>,
    /// Only the first promised output in a folder can inspect the rest of
    /// the selection before this drop has written any of its own files.
    #[cfg(target_os = "macos")]
    checked_drop_folders: BTreeSet<std::path::PathBuf>,
    /// A conflict in a later promise may be reviewed before the first
    /// output is written. Only its exact destination can use the review.
    #[cfg(target_os = "macos")]
    reviewed_drop_files: BTreeMap<std::path::PathBuf, ReviewedPromiseReplacement>,
    drop_status: Option<&'static str>,
    /// The settings are Ask for macOS metadata, and the drag has not said
    /// yet that it could not ask.
    wants_mac_metadata_choice: bool,
    /// Items that need more memory than their decoder may take. The hosts
    /// hand errors back as text, so the message finds its refusal once the
    /// drop has failed with it.
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    memory_refusals: Vec<MemoryRefusal>,
    /// The window has asked about memory for this drag.
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    asked_memory: bool,
    /// Why a file URL read during the drag could not be written. Reported
    /// only if the drop went to an app: Finder may still take the promise.
    #[cfg(target_os = "macos")]
    open_errors: Vec<String>,
    /// Once AppKit ends the drag, only an app that took the drop may read a
    /// late file URL. None means the drag is still in progress.
    #[cfg(target_os = "macos")]
    ended_in_app: Option<bool>,
    /// The cursor an X11 drag asks for while the button is held.
    #[cfg(target_os = "linux")]
    cursor: Option<egui::CursorIcon>,
}

#[cfg(any(windows, target_os = "linux"))]
impl Progress {
    fn finish_transfer(
        &mut self,
        result: Result<DropOutcome, String>,
        stopped: bool,
        mut warnings: Vec<String>,
    ) {
        self.drop_status = match result {
            #[cfg(target_os = "linux")]
            Ok(DropOutcome::Canceled) if self.released_paths => {
                Some("Drop not confirmed. If a file opens empty, use Extract…")
            }
            // A declined gesture has no write to cancel.
            Ok(DropOutcome::Canceled) if self.writing && stopped => Some("Canceled the drop"),
            #[cfg(windows)]
            Ok(DropOutcome::Published) => {
                Some("The receiving app may still be copying. Check the destination.")
            }
            _ => None,
        };
        self.writing = false;
        self.current = None;
        if !matches!(result, Ok(DropOutcome::Canceled)) {
            warnings.append(&mut self.handoff_warnings);
            self.results.push(PromiseOutcome {
                delivery: result.map(|_| ()),
                warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
                new_names: 0,
                #[cfg(windows)]
                mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
            });
        }
    }
}

/// A dropped item that was not copied for want of memory.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) struct MemoryRefusal {
    pub document: Arc<PreparedDocument>,
    pub name: String,
    pub needed: u64,
    pub limit: MemoryLimit,
    pub message: String,
}

/// The dragged item that an error is about.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
struct DraggedItem<'a> {
    name: &'a str,
    document: &'a Arc<PreparedDocument>,
    progress: &'a Mutex<Progress>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl DraggedItem<'_> {
    /// What to say about `error`. A drag cannot wait for an answer, so a
    /// need for more memory is kept for a question after the drag.
    fn error(&self, error: &ArchiveError) -> String {
        let ArchiveError::MemoryNeeded { needed, limit } = *error else {
            return drop_error(error);
        };
        let message = crate::memory_prompt::drop_message(self.name, needed, limit);
        if let Ok(mut progress) = self.progress.lock() {
            progress.memory_refusals.push(MemoryRefusal {
                document: Arc::clone(self.document),
                name: self.name.to_owned(),
                needed,
                limit,
                message: message.clone(),
            });
        }
        message
    }

    /// How the extraction of the item ended.
    fn outcome(&self, mut report: arcforge_core::archive::ExtractionReport) -> PromiseOutcome {
        // A drop that has begun cannot wait for an answer, and says so once.
        if !report.apple_double.is_empty()
            && let Ok(mut progress) = self.progress.lock()
            && std::mem::take(&mut progress.wants_mac_metadata_choice)
        {
            report.could_not_ask_apple_double(AppleDoubleChoice::default());
        }
        let refused = report
            .error
            .clone()
            .filter(|error| matches!(error, ArchiveError::MemoryNeeded { .. }));
        let mut outcome = promise_outcome(report);
        if let Some(error) = refused {
            outcome.delivery = Err(self.error(&error));
        }
        outcome
    }
}

struct PromiseOutcome {
    delivery: Result<(), String>,
    warning: Option<String>,
    new_names: u64,
    #[cfg(windows)]
    mark: arcforge_core::archive::DownloadMarkOutcome,
}

#[cfg(target_os = "macos")]
struct FinderDropItem {
    name: String,
    duplicate: bool,
    regular: bool,
}

#[derive(Clone)]
struct Selection {
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    path: String,
    directory: bool,
    entry: Option<EntryId>,
}

impl ArchiveWorkspace {
    pub fn set_native_archive_drag_attached(&mut self, attached: bool) {
        self.native_archive_drag_attached = attached;
    }

    pub(crate) fn can_begin_archive_drag(&self) -> bool {
        self.native_archive_drag_attached
            && !self.is_unpacker()
            && self.workspace_idle()
            && !self.source_changed
            && !self.blocks_selection
            && self.document.as_ref().is_some_and(|document| {
                !document.edits.is_dirty()
                    && document
                        .snapshot
                        .capabilities()
                        .supports(ArchiveCapability::Extract)
            })
    }

    #[cfg(windows)]
    pub fn has_native_archive_drag_payload(&self, context: &egui::Context) -> bool {
        self.can_begin_archive_drag()
            && egui::DragAndDrop::payload::<MovePayload>(context)
                .is_some_and(|payload| payload.belongs_to(self))
    }

    fn drag_selection(&self, context: &egui::Context) -> Option<Vec<(String, Selection)>> {
        if !self.can_begin_archive_drag() {
            return None;
        }
        let payload = egui::DragAndDrop::payload::<MovePayload>(context)?;
        if !payload.belongs_to(self) {
            return None;
        }
        let document = self.document.as_ref()?;
        let mut selections = Vec::new();
        let mut folders = BTreeSet::new();
        for key in &payload.keys {
            let (path, directory, entry) = match key {
                RowKey::Folder(path) => (path.as_str(), true, None),
                RowKey::Entry(id) => {
                    let entry = document.entry(*id)?;
                    if entry.name.state != NameState::Resolved
                        || !document.snapshot.renames_kind(entry.kind)
                    {
                        return None;
                    }
                    (entry.name.display.as_str(), entry.is_directory, Some(*id))
                }
                RowKey::Staged(_) => return None,
            };
            let path = path.trim_end_matches('/');
            if inside_any(&payload.folders, parent_folder(path)) {
                continue;
            }
            if directory && !folders.insert(path) {
                continue;
            }
            let name = path.rsplit('/').next().filter(|name| !name.is_empty())?;
            if matches!(name, "." | "..") || name.contains('\0') {
                return None;
            }
            let selection = Selection {
                #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
                path: path.to_owned(),
                directory,
                entry,
            };
            selections.push((local_file_name(name), selection));
        }
        (!selections.is_empty()).then_some(selections)
    }

    #[cfg(target_os = "macos")]
    pub fn prepare_native_archive_drag(
        &mut self,
        context: &egui::Context,
    ) -> Option<(Vec<ArchiveDragRequest>, ArchiveDragEnded, ArchiveDragWork)> {
        let selections = self.drag_selection(context)?;
        let document = Arc::clone(self.document.as_ref()?);
        let session = self.temporary.session();
        let origin = CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        let work = self.archive_drag_work(&selections);
        let for_apps = offers_apps(&document, &selections);
        let ready = self
            .drag_file_urls
            .take(context, origin, selections.len())
            .filter(|_| for_apps);
        let mut promises = Vec::with_capacity(selections.len());
        let items = finder_drop_items(&document, &selections);
        for (index, (name, selection)) in selections.into_iter().enumerate() {
            let directory = selection.directory;
            let open = (for_apps && ready.is_none()).then(|| {
                self.app_opener(AppCopyPlan {
                    document: Arc::clone(&document),
                    selections: vec![(name.clone(), selection.clone())],
                    // A session that could not start fails the read.
                    session: match &session {
                        Ok(session) => Arc::clone(session),
                        Err(error) => {
                            let error = error.clone();
                            return Arc::new(move || Err(error.clone())) as AppOpener;
                        }
                    },
                    copy_options: CopyOptions {
                        origin,
                        ..CopyOptions::default()
                    },
                    cancel: work.cancel.clone(),
                    progress: work.state.clone(),
                    repaint: context.clone(),
                })
            });
            promises.push(ArchiveDragRequest {
                name,
                directory,
                write: self.promise_writer(&document, selection, (&items, index), &work, context),
                open,
                immediate: ready.as_ref().map(|urls| urls.paths[index].clone()),
                claimed: promise_claim(&work),
            });
        }
        let state = work.state.clone();
        let repaint = context.clone();
        let ended: ArchiveDragEnded = Box::new(move |accepted| {
            let Ok(mut progress) = state.lock() else {
                return;
            };
            let pending = std::mem::take(&mut progress.pending);
            let open_errors = std::mem::take(&mut progress.open_errors);
            // Finder took a promise: an app did not get the copies it read
            // while the button was held.
            let to_app = accepted && !progress.promised;
            progress.ended_in_app = Some(to_app);
            if let Some(urls) = ready
                && to_app
            {
                if urls.accepted.send(state.clone()).is_ok() {
                    progress.registering = true;
                } else {
                    progress.results.push(PromiseOutcome {
                        delivery: Err("The workspace could not register the dropped files".into()),
                        warning: None,
                        new_names: 0,
                    });
                }
            }
            for error in open_errors.into_iter().filter(|_| to_app) {
                progress.results.push(PromiseOutcome {
                    delivery: Err(error),
                    warning: None,
                    new_names: 0,
                });
            }
            drop(progress);
            let handed = !pending.is_empty() && to_app;
            let mut errors = Vec::new();
            for copies in pending {
                if to_app {
                    errors.extend(copies.hand_off_published().err());
                } else {
                    copies.withdraw();
                }
            }
            if let Ok(mut progress) = state.lock()
                && handed
            {
                let warnings = std::mem::take(&mut progress.handoff_warnings);
                progress.results.push(PromiseOutcome {
                    delivery: if errors.is_empty() {
                        Ok(())
                    } else {
                        Err(errors.join("\n"))
                    },
                    warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
                    new_names: 0,
                });
            }
            repaint.request_repaint();
        });
        Some((promises, ended, work))
    }

    /// The file URL an app or the Dock reads: write the copies once, keep
    /// them until the drag ends, and give the same path to every read.
    #[cfg(target_os = "macos")]
    fn app_opener(&self, plan: AppCopyPlan) -> AppOpener {
        let state = plan.progress.clone();
        let repaint = plan.repaint.clone();
        let plan = Mutex::new(Some(plan));
        let opened = Mutex::new(None::<Result<std::path::PathBuf, String>>);
        Arc::new(move || {
            let mut opened = opened
                .lock()
                .map_err(|_| "The dropped file could not be written".to_owned())?;
            if state
                .lock()
                .map_err(|_| "The workspace could not register the dropped files")?
                .ended_in_app
                == Some(false)
            {
                return Err(native_path::archive_error(&ArchiveError::Cancelled));
            }
            if let Some(result) = opened.as_ref() {
                return result.clone();
            }
            let plan = plan.lock().ok().and_then(|mut plan| plan.take());
            let result = plan
                .ok_or_else(|| "The dropped file could not be written".to_owned())
                .and_then(AppCopyPlan::write)
                .and_then(|copies| {
                    let path = copies
                        .paths()
                        .first()
                        .cloned()
                        .ok_or("The drag has no file to give.")?;
                    let mut progress = state
                        .lock()
                        .map_err(|_| "The workspace could not register the dropped files")?;
                    match progress.ended_in_app {
                        None => progress.pending.push(copies),
                        Some(true) => {
                            drop(progress);
                            copies.hand_off()?;
                        }
                        Some(false) => {
                            drop(progress);
                            copies.withdraw();
                            return Err(native_path::archive_error(&ArchiveError::Cancelled));
                        }
                    }
                    Ok(path)
                });
            if let Ok(mut progress) = state.lock() {
                progress.writing = false;
                progress.current = None;
                match (&result, progress.ended_in_app) {
                    (Ok(_), Some(true)) => {
                        let warnings = std::mem::take(&mut progress.handoff_warnings);
                        progress.results.push(PromiseOutcome {
                            delivery: Ok(()),
                            warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
                            new_names: 0,
                        });
                    }
                    (Err(error), Some(true)) => progress.results.push(PromiseOutcome {
                        delivery: Err(error.clone()),
                        warning: None,
                        new_names: 0,
                    }),
                    (Err(error), None) => progress.open_errors.push(error.clone()),
                    _ => {}
                }
            }
            repaint.request_repaint();
            *opened = Some(result.clone());
            result
        })
    }

    /// Finder's promise: extract the selection into the destination it
    /// names.
    #[cfg(target_os = "macos")]
    fn promise_writer(
        &self,
        document: &Arc<PreparedDocument>,
        selection: Selection,
        (items, index): (&Arc<[FinderDropItem]>, usize),
        work: &ArchiveDragWork,
        context: &egui::Context,
    ) -> PromiseWriter {
        let document = Arc::clone(document);
        let items = Arc::clone(items);
        let repaint = context.clone();
        let cancel = work.cancel.clone();
        let state = work.state.clone();
        let access = self.access.clone();
        Arc::new(move |destination, renamed| {
            let update = |change: &mut dyn FnMut(&mut Progress)| {
                if let Ok(mut state) = state.lock() {
                    change(&mut state);
                }
                repaint.request_repaint();
            };
            if cancel.is_cancelled() {
                return Ok(MacPromiseDelivery::Cancelled);
            }
            let folder = destination
                .parent()
                .ok_or_else(|| "The drop destination has no parent folder.".to_owned())?;
            let requested = folder.join(&items[index].name);
            let mut reviewed = state
                .lock()
                .ok()
                .and_then(|mut progress| progress.reviewed_drop_files.remove(&requested).map(Ok));

            // The first callback can see conflicts in later promises before
            // this drop writes any of its own files. Later callbacks use
            // Finder's assigned names so they do not conflict with our work.
            let first = state
                .lock()
                .is_ok_and(|mut progress| progress.checked_drop_folders.insert(folder.to_owned()));
            if reviewed.is_none()
                && let Some(conflict) = finder_drop_conflict(&items, index, folder, renamed, first)
            {
                let item = &items[conflict];
                let original = folder.join(&item.name);
                let can_review = !item.duplicate
                    && item.regular
                    && finder_existing_regular(&original, conflict == index && renamed);
                let keep_key = (folder.to_owned(), portable_collision_key(&item.name));
                if !state
                    .lock()
                    .is_ok_and(|progress| progress.kept_drop_names.contains(&keep_key))
                {
                    let question = DropQuestion::Choose {
                        replacement: can_review.then(|| folder.to_owned()),
                    };
                    match ask_finder_drop(&item.name, question, &state, &cancel, &repaint) {
                        DropAnswer::KeepBoth => {
                            if let Ok(mut progress) = state.lock() {
                                progress.kept_drop_names.insert(keep_key);
                            }
                        }
                        DropAnswer::FolderGranted => {
                            let _hold = access.hold([folder]);
                            match ReviewedPromiseReplacement::review(&document.snapshot, &original)
                            {
                                Ok(file) => {
                                    if ask_finder_drop(
                                        &item.name,
                                        DropQuestion::ConfirmReplacement,
                                        &state,
                                        &cancel,
                                        &repaint,
                                    ) == DropAnswer::Replace
                                    {
                                        if conflict == index {
                                            reviewed = Some(Ok(file));
                                        } else if let Ok(mut progress) = state.lock() {
                                            progress.reviewed_drop_files.insert(original, file);
                                        }
                                    } else {
                                        cancel.cancel();
                                    }
                                }
                                Err(error) => reviewed = Some(Err(error)),
                            }
                        }
                        DropAnswer::Cancel | DropAnswer::Replace => cancel.cancel(),
                    }
                }
            }
            // Finder can authorize the filename assigned to a promise
            // without granting the parent access needed for a checked
            // extraction. Ask before opening or modifying the destination.
            if reviewed.is_none()
                && access.is_sandboxed()
                && !cancel.is_cancelled()
                && ask_finder_drop(
                    &items[index].name,
                    DropQuestion::AuthorizeOutput(folder.to_owned()),
                    &state,
                    &cancel,
                    &repaint,
                ) != DropAnswer::FolderGranted
            {
                cancel.cancel();
            }
            if cancel.is_cancelled() {
                update(&mut |progress| progress.drop_status = Some("Canceled the drop"));
                return Ok(MacPromiseDelivery::Cancelled);
            }
            update(&mut |progress| {
                progress.writing = true;
                progress.current = None;
            });
            let replacing = reviewed.is_some();
            let unused_promise = replacing && renamed;
            let result = {
                let mut progress = |current: ExtractionProgress| {
                    update(&mut |progress| progress.current = Some(current.clone()));
                };
                let _hold = access.hold([folder]);
                match reviewed {
                    Some(Ok(file)) => extract_finder_replacement(
                        &document,
                        &selection,
                        &requested,
                        file,
                        &cancel,
                        &mut progress,
                    ),
                    Some(Err(error)) => Err(error),
                    None => {
                        extract_promise(&document, &selection, destination, &cancel, &mut progress)
                    }
                }
            };
            let cancelled = matches!(&result, Err(ArchiveError::Cancelled))
                || matches!(&result, Ok(report) if report.status == ExtractionStatus::Cancelled);
            let item = DraggedItem {
                name: &items[index].name,
                document: &document,
                progress: &state,
            };
            let mut outcome = match result {
                Ok(report) => item.outcome(report),
                Err(error) => PromiseOutcome {
                    delivery: Err(item.error(&error)),
                    warning: None,
                    new_names: 0,
                },
            };
            if cancelled {
                // AppKit dismisses a cancellation. Report any retained output
                // without claiming that the user chose a failed extraction.
                outcome.delivery = Ok(());
            }
            let delivery = outcome.delivery.clone();
            if replacing && delivery.is_err() {
                cancel.cancel();
            }
            if let Ok(mut progress) = state.lock() {
                progress.writing = false;
                progress.current = None;
                progress.drop_status = cancelled.then_some("Canceled the drop");
                progress.new_names += outcome.new_names;
                progress.results.push(outcome);
            }
            repaint.request_repaint();
            delivery.map(|()| {
                if cancelled || unused_promise {
                    MacPromiseDelivery::Cancelled
                } else {
                    MacPromiseDelivery::Written
                }
            })
        })
    }

    #[cfg(windows)]
    pub fn prepare_windows_archive_drag(
        &mut self,
        context: &egui::Context,
    ) -> Option<(WindowsArchiveDragRequest, ArchiveDragWork)> {
        let selections = self.drag_selection(context)?;
        let document = Arc::clone(self.document.as_ref()?);
        let session = self.temporary.session();
        let origin = CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        let work = self.archive_drag_work(&selections);
        let explorer_copies = offers_apps(&document, &selections)
            && selections
                .iter()
                .all(|(name, _)| !crate::open_file::opens_as_program(Path::new(name)));
        let copies = (
            Arc::clone(&document),
            selections.clone(),
            work.cancel.clone(),
            work.state.clone(),
            context.clone(),
        );
        let open = move |preserve_metadata| {
            let (document, selections, cancel, progress, repaint) = copies;
            AppCopyPlan {
                document,
                selections,
                session: session?,
                copy_options: CopyOptions {
                    origin,
                    preserve_metadata,
                    ..CopyOptions::default()
                },
                cancel,
                progress,
                repaint,
            }
            .write()
        };
        let at_release = Arc::clone(&document);
        let release_cancel = work.cancel.clone();
        let verify = move || {
            use arcforge_core::archive::{StreamLimits, begin_stream};

            let mut limits = StreamLimits::user_started();
            limits.decoder_memory = at_release.decoder_memory();
            let stream = begin_stream(&at_release.snapshot, &limits, &release_cancel)
                .map_err(|error| drop_error(&error))?;
            stream
                .finish()
                .map(drop)
                .map_err(|error| drop_error(&error))
        };
        let for_descriptors = Arc::clone(&document);
        let descriptor_selections = selections.clone();
        let description_cancel = work.cancel.clone();
        let description_state = work.state.clone();
        let describe = move || {
            describe_windows_drag(
                for_descriptors,
                &descriptor_selections,
                &description_cancel,
                description_state,
            )
            .map_err(|error| drop_error(&error))
        };
        let stop = work.cancel.clone();
        let cancel = work.cancel.clone();
        let detached = work.cancel.clone();
        let progress = work.state.clone();
        let finish = work.state.clone();
        let writing_state = work.state.clone();
        let repaint = context.clone();
        let finished = context.clone();
        let writing_repaint = context.clone();
        let notices = Arc::new(Mutex::new(Vec::new()));
        let warnings = notices.clone();
        let stage = move || {
            if let Ok(mut state) = progress.lock() {
                state.writing = true;
            }
            repaint.request_repaint();
            stage_for_explorer(
                &document,
                &selections,
                &cancel,
                &mut |current| {
                    if let Ok(mut state) = progress.lock() {
                        state.current = Some(current);
                    }
                    repaint.request_repaint();
                },
                (&warnings, &progress),
            )
            .inspect(|drop| {
                if let Ok(mut state) = progress.lock() {
                    state.new_names += drop.new_names;
                }
            })
        };
        let stopped = work.cancel.clone();
        let complete = move |result: Result<DropOutcome, String>| {
            let warnings = notices
                .lock()
                .map(|mut items| std::mem::take(&mut *items))
                .unwrap_or_default();
            if let Ok(mut state) = finish.lock() {
                state.finish_transfer(result, stopped.is_cancelled(), warnings);
            }
            finished.request_repaint();
        };
        Some((
            WindowsArchiveDragRequest {
                verify: Box::new(verify),
                describe: Box::new(describe),
                stage: Box::new(stage),
                open: Box::new(open),
                explorer_copies,
                cancel: Box::new(move || stop.cancel()),
                stopped: Box::new(move || detached.is_cancelled()),
                writing: Box::new(move || {
                    if let Ok(mut state) = writing_state.lock() {
                        state.writing = true;
                    }
                    writing_repaint.request_repaint();
                }),
                complete: Box::new(complete),
            },
            work,
        ))
    }

    #[cfg(target_os = "linux")]
    pub fn prepare_linux_archive_drag(
        &mut self,
        context: &egui::Context,
    ) -> Option<(LinuxArchiveDragRequest, ArchiveDragWork)> {
        let selections = self.drag_selection(context)?;
        let document = Arc::clone(self.document.as_ref()?);
        let session = self.temporary.session().ok()?;
        let origin = CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        let work = self.archive_drag_work(&selections);
        let checks = work.cancel.clone();
        let results = work.state.clone();
        let pointing = work.state.clone();
        let finished = context.clone();
        let cursor_repaint = context.clone();
        let feedback = move |feedback: DropFeedback| {
            if let Ok(mut state) = pointing.lock() {
                state.cursor = match feedback {
                    DropFeedback::Copy => Some(egui::CursorIcon::Copy),
                    DropFeedback::Refused => Some(egui::CursorIcon::NoDrop),
                    DropFeedback::Ended => None,
                };
            }
            cursor_repaint.request_repaint();
        };
        let early = offers_apps(&document, &selections);
        let copies = AppCopyPlan {
            document,
            selections,
            session,
            copy_options: CopyOptions {
                origin,
                ..CopyOptions::default()
            },
            cancel: work.cancel.clone(),
            progress: work.state.clone(),
            repaint: context.clone(),
        };
        let plan = move || copies.plan();
        let stopped = work.cancel.clone();
        let complete = move |result: Result<bool, String>| {
            if let Ok(mut state) = results.lock() {
                let outcome = result.map(|delivered| {
                    if delivered {
                        DropOutcome::Copied
                    } else {
                        DropOutcome::Canceled
                    }
                });
                state.finish_transfer(outcome, stopped.is_cancelled(), Vec::new());
            }
            finished.request_repaint();
        };
        Some((
            LinuxArchiveDragRequest {
                plan: Box::new(plan),
                canceled: Box::new(move || checks.is_cancelled()),
                feedback: Box::new(feedback),
                complete: Box::new(complete),
                early,
            },
            work,
        ))
    }

    pub fn native_archive_drag_started(&mut self, work: ArchiveDragWork, context: &egui::Context) {
        egui::DragAndDrop::clear_payload(context);
        context.stop_dragging();
        self.archive_drags.push(work);
    }

    /// The cursor an X11 drag asks for, while the button is held.
    #[cfg(target_os = "linux")]
    pub(crate) fn archive_drag_cursor(&self) -> Option<egui::CursorIcon> {
        self.archive_drags
            .iter()
            .find_map(|work| work.state.lock().ok().and_then(|state| state.cursor))
    }

    pub(crate) fn archive_drag_writing(&self) -> bool {
        self.archive_drags.iter().any(ArchiveDragWork::writing)
    }

    pub(crate) fn can_stop_archive_drag(&self) -> bool {
        self.archive_drags
            .iter()
            .any(|work| !work.cancel.is_cancelled() && work.busy())
    }

    pub(crate) fn stop_archive_drag(&self) -> bool {
        if self.can_stop_archive_drag() {
            self.cancel_pending_archive_drags();
            true
        } else {
            false
        }
    }

    pub(crate) fn cancel_pending_archive_drags(&self) {
        for work in &self.archive_drags {
            work.cancel.cancel();
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn service_finder_drop_conflict<
        W: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle + ?Sized,
    >(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        use std::sync::atomic::Ordering;
        use std::task::{Context, Poll, Waker};

        let other_alert = self.native_alert_pending() || self.native_picker_pending();
        for work in &mut self.archive_drags {
            if let Some(alert) = &mut work.conflict_alert {
                if work.cancel.is_cancelled() {
                    alert.dismiss.store(true, Ordering::Release);
                }
                let waker = Waker::from(Arc::new(crate::PickerRepaint(context.clone())));
                if let Poll::Ready(answer) =
                    alert.answer.as_mut().poll(&mut Context::from_waker(&waker))
                {
                    let alert = work.conflict_alert.take().expect("polled alert");
                    if let (
                        DropQuestion::Choose {
                            replacement: Some(folder),
                        },
                        crate::NativeAlertAnswer::Action(1),
                    ) = (&alert.question, &answer)
                    {
                        let cancel = work.cancel.clone();
                        self.allow_finder_drop_folder(
                            folder,
                            "review the file to replace",
                            cancel,
                            alert.reply,
                            context,
                        );
                    } else {
                        let answer = match (&alert.question, answer) {
                            (DropQuestion::Choose { .. }, crate::NativeAlertAnswer::Action(0)) => {
                                DropAnswer::KeepBoth
                            }
                            (
                                DropQuestion::ConfirmReplacement,
                                crate::NativeAlertAnswer::Action(0),
                            ) => DropAnswer::Replace,
                            _ => DropAnswer::Cancel,
                        };
                        let _ = alert.reply.send(answer);
                    }
                }
                return;
            }
        }
        if other_alert {
            return;
        }

        for work in &mut self.archive_drags {
            let question = work
                .state
                .lock()
                .ok()
                .and_then(|mut state| state.conflict.take());
            let Some(question) = question else { continue };
            if work.cancel.is_cancelled() {
                continue;
            }
            if let DropQuestion::AuthorizeOutput(folder) = &question.question {
                let cancel = work.cancel.clone();
                self.allow_finder_drop_folder(
                    folder,
                    "extract the dropped files",
                    cancel,
                    question.reply,
                    context,
                );
                return;
            }
            let dismiss = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let Some(alert) = finder_drop_alert(&question, self.appearance, Arc::clone(&dismiss))
            else {
                continue;
            };
            if let Some(answer) =
                crate::lifecycle::present_alert(&mut self.native_alerts, alert, parent)
            {
                work.conflict_alert = Some(DropConflictAlert {
                    answer,
                    question: question.question,
                    reply: question.reply,
                    dismiss,
                });
                context.request_repaint();
            }
            return;
        }
    }

    #[cfg(target_os = "macos")]
    fn allow_finder_drop_folder(
        &mut self,
        folder: &Path,
        purpose: &str,
        cancel: CancellationToken,
        reply: std::sync::mpsc::Sender<DropAnswer>,
        context: &egui::Context,
    ) {
        if !self.access.is_sandboxed() {
            let _ = reply.send(if cancel.is_cancelled() {
                DropAnswer::Cancel
            } else {
                DropAnswer::FolderGranted
            });
            return;
        }
        let need = crate::file_access::Need::change_folder(folder, purpose);
        self.ask_access([need], Some(cancel), move |_, allowed, _| {
            let answer = if allowed {
                DropAnswer::FolderGranted
            } else {
                DropAnswer::Cancel
            };
            let _ = reply.send(answer);
        });
        context.request_repaint();
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn finder_drop_alert_open(&self) -> bool {
        self.archive_drags
            .iter()
            .any(|work| work.conflict_alert.is_some())
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn finder_drop_review_pending(&self) -> bool {
        self.archive_drags
            .iter()
            .any(|work| work.state.lock().is_ok_and(|state| state.reviewing_drop))
    }

    pub(crate) fn update_archive_drag(&mut self) {
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        let mut questions = Vec::new();
        for work in &self.archive_drags {
            let Ok(mut progress) = work.state.lock() else {
                continue;
            };
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            for copy in std::mem::take(&mut progress.handed_off) {
                self.temporary.adopt(copy, true);
            }
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            let mut refused = Vec::new();
            for outcome in std::mem::take(&mut progress.results) {
                let mut error = outcome.delivery.err();
                progress.failed |= error.is_some();
                // The question about memory takes the place of the message.
                #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
                if let Some(index) = progress
                    .memory_refusals
                    .iter()
                    .position(|refusal| Some(&refusal.message) == error.as_ref())
                {
                    refused.push(progress.memory_refusals.swap_remove(index));
                    error = None;
                }
                #[cfg(any(target_os = "macos", windows))]
                let to_app = progress.to_app;
                #[cfg(target_os = "linux")]
                let to_app = false;
                self.status = if progress.failed {
                    "One or more dropped items could not be extracted".into()
                } else if to_app {
                    "Gave the dropped items to the app".into()
                } else {
                    if cfg!(windows) {
                        "Copied to File Explorer"
                    } else if cfg!(target_os = "linux") {
                        // A URI list cannot tell us whether the receiver could
                        // read the files inside its own sandbox.
                        "Sent file paths. If a file opens empty, use Extract…"
                    } else {
                        "Extracted to the drop destination"
                    }
                    .into()
                };
                if !progress.failed && progress.new_names > 0 {
                    self.status.push_str(" · ");
                    self.status
                        .push_str(&counted(progress.new_names, "new name", "new names"));
                }
                for notice in [error, outcome.warning].into_iter().flatten() {
                    if let Some(message) = &mut self.error {
                        message.push('\n');
                        message.push_str(&notice);
                    } else {
                        self.error = Some(notice);
                    }
                }
            }
            if let Some(message) = progress.drop_status.take()
                && !progress.failed
            {
                self.status = message.into();
            }
            // One question for each drag, about the largest need.
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            {
                refused.sort_by_key(|refusal| std::cmp::Reverse(refusal.needed));
                questions.extend(refused.into_iter().map(|refusal| {
                    let first = !std::mem::replace(&mut progress.asked_memory, true);
                    (refusal, first)
                }));
            }
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        for (refusal, first) in questions {
            self.ask_memory_for_drop(refusal, first);
        }
        self.archive_drags.retain(|work| {
            #[cfg(target_os = "macos")]
            if work.conflict_alert.is_some() {
                return true;
            }
            // The final writer may have published a result between the
            // drain above and its last reference going away.
            Arc::strong_count(&work.state) > 1
                || work.state.lock().is_ok_and(|state| {
                    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
                    if !state.handed_off.is_empty() {
                        return true;
                    }
                    state.writing || state.drop_status.is_some() || !state.results.is_empty()
                })
        });
    }

    pub(crate) fn archive_drag_progress(&self, ui: &mut egui::Ui) {
        let Some(work) = self.archive_drags.iter().find(|work| work.writing()) else {
            return;
        };
        let progress = work
            .state
            .lock()
            .ok()
            .and_then(|state| state.current.clone());
        ui.spinner();
        #[cfg(target_os = "macos")]
        if work.state.lock().is_ok_and(|state| state.registering) {
            ui.small("Recording the dropped files…");
            return;
        }
        #[cfg(windows)]
        ui.small("Esc to stop");
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if ui
            .add_enabled(
                !work.cancel.is_cancelled(),
                egui::Button::new("Stop").small(),
            )
            .clicked()
        {
            work.cancel.cancel();
        }
        if let Some(progress) = progress {
            ui.small(format!(
                "Extracting dropped items · {} of {}",
                progress.completed_entries, progress.total_entries
            ));
        }
    }
}

/// Whether a drag offers apps and the Dock its files: only files whose
/// size the archive records and that hold at most [`APP_DRAG_LIMIT`] bytes
/// together. A link, whose data is another entry's, is left out, and so is
/// a file whose reading decodes more than that first, as the files before
/// it in a solid archive or a compressed TAR. Memory leaves out nothing: a
/// copy that needs more than its decoder may take is asked about after the
/// drag.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn offers_apps(document: &PreparedDocument, selections: &[(String, Selection)]) -> bool {
    let limits = ArchiveLimits {
        max_preview_bytes: APP_DRAG_LIMIT,
        decoder_memory: DecoderMemory::Allowed(u64::MAX),
        ..ArchiveLimits::default()
    };
    within_app_limit(selections.iter().map(|(_, selection)| {
        let id = selection.entry.filter(|_| !selection.directory)?;
        document
            .entry(id)
            .filter(|entry| entry.kind == EntryKind::File && entry.link.is_none())
            .filter(|_| document.snapshot.preview_within(id, &limits))
            .and_then(|entry| entry.recorded_size())
    }))
}

/// Whether every item is a file, given as `Some(size)`, and the files hold
/// at most [`APP_DRAG_LIMIT`] bytes together.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn within_app_limit(sizes: impl IntoIterator<Item = Option<u64>>) -> bool {
    let mut total = 0_u64;
    sizes.into_iter().all(|size| {
        size.is_some_and(|size| {
            total = total.saturating_add(size);
            total <= APP_DRAG_LIMIT
        })
    })
}

/// Record that Finder took a promised file, told on the main thread just
/// before the drag's end decides where its copies go.
#[cfg(target_os = "macos")]
fn promise_claim(work: &ArchiveDragWork) -> PromiseClaim {
    let state = work.state.clone();
    Arc::new(move || {
        if let Ok(mut progress) = state.lock() {
            progress.promised = true;
        }
    })
}

#[cfg(target_os = "macos")]
fn finder_drop_alert(
    conflict: &DropConflict,
    appearance: arcforge_core::settings::Appearance,
    dismiss: Arc<std::sync::atomic::AtomicBool>,
) -> Option<crate::NativeAlert> {
    let name = arcforge_core::archive::escape_display(&conflict.name);
    let creates_numbered_copy =
        "The destination chooses available names. Cancel stops the remaining extraction.";
    let (question, detail, actions, destructive) = match &conflict.question {
        DropQuestion::Choose { replacement } => {
            let mut actions = vec![crate::AlertAction {
                label: "Keep Both".into(),
                access_key: 'K',
            }];
            if replacement.is_some() {
                actions.push(crate::AlertAction {
                    label: "Review Replacement…".into(),
                    access_key: 'R',
                });
            }
            (
                format!("Keep both items named “{name}”?"),
                creates_numbered_copy,
                actions,
                None,
            )
        }
        DropQuestion::ConfirmReplacement => (
            format!("Replace “{name}”?"),
            "The item in the destination folder will be replaced by the file from the archive.",
            vec![crate::AlertAction {
                label: "Replace".into(),
                access_key: 'R',
            }],
            Some(0),
        ),
        DropQuestion::AuthorizeOutput(_) => return None,
    };
    Some(crate::NativeAlert {
        question,
        detail: detail.into(),
        details: None,
        actions,
        loses_data: destructive.is_some(),
        destructive,
        document_close: false,
        kind: crate::AlertKind::Question,
        dismiss: crate::Dismiss::Cancel,
        appearance,
        close_requested: Some(dismiss),
    })
}

/// AppKit serializes one drag's promise writers. The worker waits for the
/// window's answer without holding its progress lock or blocking the UI.
#[cfg(target_os = "macos")]
fn ask_finder_drop(
    name: &str,
    question: DropQuestion,
    progress: &Mutex<Progress>,
    cancel: &CancellationToken,
    repaint: &egui::Context,
) -> DropAnswer {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    let Ok(mut state) = progress.lock() else {
        return DropAnswer::Cancel;
    };
    let (reply, answer) = mpsc::channel();
    state.reviewing_drop = true;
    state.conflict = Some(DropConflict {
        name: name.to_owned(),
        question,
        reply,
    });
    drop(state);
    repaint.request_repaint();

    let answer = loop {
        if cancel.is_cancelled() {
            break DropAnswer::Cancel;
        }
        match answer.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => break answer,
            Err(RecvTimeoutError::Disconnected) => break DropAnswer::Cancel,
            Err(RecvTimeoutError::Timeout) => continue,
        }
    };
    if let Ok(mut state) = progress.lock() {
        state.reviewing_drop = false;
        state.conflict = None;
    }
    answer
}

#[cfg(target_os = "macos")]
fn finder_drop_items(
    document: &PreparedDocument,
    selections: &[(String, Selection)],
) -> Arc<[FinderDropItem]> {
    let keys: Vec<_> = selections
        .iter()
        .map(|(name, _)| portable_collision_key(name))
        .collect();
    let mut counts = BTreeMap::new();
    for key in &keys {
        *counts.entry(key).or_insert(0_u32) += 1;
    }
    let nested = document
        .snapshot
        .location
        .as_ref()
        .is_some_and(|location| location.is_nested());
    selections
        .iter()
        .zip(&keys)
        .map(|((name, selection), key)| FinderDropItem {
            name: name.clone(),
            duplicate: counts[key] > 1,
            regular: !nested
                && !selection.directory
                && selection
                    .entry
                    .and_then(|entry| document.snapshot.entry(entry))
                    .is_some_and(|entry| entry.kind == EntryKind::File && entry.link.is_none()),
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn finder_drop_conflict(
    items: &[FinderDropItem],
    index: usize,
    folder: &Path,
    renamed: bool,
    first: bool,
) -> Option<usize> {
    if renamed {
        return Some(index);
    }
    if !first {
        return None;
    }
    items
        .iter()
        .enumerate()
        .find(|(other, item)| {
            item.duplicate
                || (*other != index && folder.join(&item.name).symlink_metadata().is_ok())
        })
        .map(|(other, _)| other)
}

#[cfg(target_os = "macos")]
fn finder_existing_regular(path: &Path, renamed: bool) -> bool {
    match path.symlink_metadata() {
        Ok(metadata) => metadata.is_file(),
        // The sandboxed callback can reach its assigned output while the
        // earlier file is still protected. Review starts after a folder grant.
        Err(error) if renamed && error.kind() == std::io::ErrorKind::PermissionDenied => true,
        Err(_) => false,
    }
}

#[cfg(target_os = "macos")]
fn extract_finder_replacement(
    document: &PreparedDocument,
    selection: &Selection,
    destination: &Path,
    reviewed: ReviewedPromiseReplacement,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<arcforge_core::archive::ExtractionReport, ArchiveError> {
    let Some(entry) = selection.entry else {
        return Err(ArchiveError::DestinationChanged);
    };
    let mut limits = ExtractionLimits::default();
    limits.stream.decoder_memory = document.decoder_memory();
    extract_reviewed_promise(
        &document.snapshot,
        PromisedExtraction {
            archive_path: &selection.path,
            directory: false,
            entries: &[entry],
            destination,
        },
        reviewed,
        &limits,
        cancel,
        progress,
    )
}

impl ArchiveWorkspace {
    fn archive_drag_work(&self, selections: &[(String, Selection)]) -> ArchiveDragWork {
        let work = ArchiveDragWork::new(selections);
        if let Ok(mut progress) = work.state.lock() {
            progress.wants_mac_metadata_choice = self.apple_double_policy == AppleDoublePolicy::Ask;
        }
        work
    }
}

impl ArchiveDragWork {
    fn new(selections: &[(String, Selection)]) -> Self {
        let renamed = selections
            .iter()
            .filter(|(name, selection)| name != nested::file_name(&selection.path));
        Self {
            cancel: CancellationToken::new(),
            state: Arc::new(Mutex::new(Progress {
                new_names: renamed.count() as u64,
                ..Progress::default()
            })),
            #[cfg(target_os = "macos")]
            conflict_alert: None,
        }
    }

    fn writing(&self) -> bool {
        self.state.lock().is_ok_and(|state| {
            #[cfg(target_os = "macos")]
            if state.registering {
                return true;
            }
            state.writing
        })
    }

    fn busy(&self) -> bool {
        self.state.lock().is_ok_and(|state| {
            #[cfg(target_os = "macos")]
            if state.reviewing_drop {
                return true;
            }
            state.writing
        })
    }
}

/// What a drag to another app needs to write recovery-folder copies.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
struct AppCopyPlan {
    document: Arc<PreparedDocument>,
    selections: Vec<(String, Selection)>,
    session: Arc<Session>,
    copy_options: CopyOptions,
    cancel: CancellationToken,
    progress: Arc<Mutex<Progress>>,
    repaint: egui::Context,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl AppCopyPlan {
    /// Name the paths without writing anything. Folders go to one private
    /// folder, each in a numbered slot; files to copies of their own.
    fn plan(self) -> Result<PlannedAppCopies, String> {
        let Self {
            document,
            selections,
            session,
            copy_options,
            cancel,
            progress,
            repaint,
        } = self;
        let copy_options = CopyOptions {
            decoder_memory: Some(document.decoder_memory()),
            ..copy_options
        };
        let staging = selections
            .iter()
            .any(|(_, selection)| selection.directory)
            .then(|| session.reserve());
        let mut paths = Vec::with_capacity(selections.len());
        let mut files = Vec::new();
        for (index, (name, selection)) in selections.iter().enumerate() {
            if selection.directory {
                let staging = staging
                    .as_ref()
                    .expect("directory selections have a staging folder");
                paths.push(
                    session
                        .planned_folder(staging)
                        .join(index.to_string())
                        .join(name),
                );
            } else {
                let entry = selection
                    .entry
                    .ok_or("A selected file has no archive entry.")?;
                let reserved = session.reserve();
                paths.push(
                    crate::open_file::planned(
                        &session,
                        &reserved,
                        &document.snapshot,
                        entry,
                        copy_options,
                        &cancel,
                    )
                    .map_err(|error| {
                        DraggedItem {
                            name,
                            document: &document,
                            progress: &progress,
                        }
                        .error(&error)
                    })?,
                );
                files.push((reserved, entry));
            }
        }
        let planned = paths.clone();
        let write = move || {
            if let Ok(mut state) = progress.lock() {
                state.writing = true;
            }
            repaint.request_repaint();
            let staging = staging
                .map(|reserved| {
                    session.private_folder_in(reserved, "archive-drop", Sensitivity::Sensitive)
                })
                .transpose()
                .map_err(|error| error.to_string())?;
            let mut files = files.into_iter();
            let mut paths = Vec::with_capacity(selections.len());
            let mut copies: Vec<TemporaryCopy> = Vec::new();
            let mut warnings = Vec::new();
            for (index, (name, selection)) in selections.iter().enumerate() {
                if cancel.is_cancelled() {
                    for copy in copies {
                        let _ = copy.remove();
                    }
                    return Ok(None);
                }
                let item = DraggedItem {
                    name,
                    document: &document,
                    progress: &progress,
                };
                if selection.directory {
                    let staging = staging
                        .as_ref()
                        .expect("directory selections have a staging folder");
                    let slot = index.to_string();
                    staging
                        .dir()
                        .create_dir(&slot)
                        .map_err(|error| error.to_string())?;
                    let path = staging.path().join(slot).join(name);
                    let report =
                        extract_promise(&document, selection, &path, &cancel, &mut |current| {
                            if let Ok(mut state) = progress.lock() {
                                state.current = Some(current);
                            }
                            repaint.request_repaint();
                        });
                    let outcome = match report {
                        Err(ArchiveError::Cancelled) => return Ok(None),
                        Ok(report) if report.status == ExtractionStatus::Cancelled => {
                            return Ok(None);
                        }
                        Err(error) => return Err(item.error(&error)),
                        Ok(report) => item.outcome(report),
                    };
                    outcome.delivery?;
                    if let Ok(mut state) = progress.lock() {
                        state.new_names += outcome.new_names;
                    }
                    warnings.extend(outcome.warning);
                    paths.push(path);
                } else {
                    let (reserved, entry) = files
                        .next()
                        .expect("every selected file has a reserved copy");
                    let copy = match crate::open_file::prepare_in(
                        &session,
                        reserved,
                        &document.snapshot,
                        entry,
                        copy_options,
                        &cancel,
                    ) {
                        Ok(copy) => copy,
                        Err(ArchiveError::Cancelled) => return Ok(None),
                        Err(error) => return Err(item.error(&error)),
                    };
                    paths.push(copy.path().to_owned());
                    copies.push(copy);
                }
            }
            // A receiver may already hold the planned list.
            if paths != planned {
                for copy in copies {
                    let _ = copy.remove();
                }
                return Err("The dropped files were not written where they were promised.".into());
            }
            Ok(Some(AppCopies {
                paths,
                copies,
                staging,
                warnings,
                document,
                progress,
                repaint,
            }))
        };
        Ok(PlannedAppCopies {
            paths,
            write: Box::new(write),
        })
    }

    /// Write the copies now: the receiver is waiting for them.
    #[cfg(any(target_os = "macos", windows))]
    fn write(self) -> Result<AppCopies, String> {
        (self.plan()?.write)()?.ok_or_else(|| drop_error(&ArchiveError::Cancelled))
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl AppCopies {
    pub fn paths(&self) -> &[std::path::PathBuf] {
        &self.paths
    }

    /// Protect paths offered to Explorer, which can publish them to an
    /// app before it tells ArcForge whether it copied the files itself.
    #[cfg(windows)]
    pub fn prepare_explorer_handoff(&mut self) -> Result<(), String> {
        self.copies.iter_mut().try_for_each(|copy| {
            copy.prepare_drag_handoff(&self.document.snapshot)
                .map_err(|error| format!("The temporary copy could not be recorded: {error}"))
        })
    }

    /// Record the copies as handed to another app, so that they stay in
    /// the recovery folder and are watched.
    pub fn hand_off(self) -> Result<(), String> {
        self.record_handoff(false)
    }

    /// Record an accepted drop whose files were already shared. The
    /// receiver may have opened or edited them before it accepted the drop.
    pub fn hand_off_published(self) -> Result<(), String> {
        self.record_handoff(true)
    }

    fn record_handoff(self, already_published: bool) -> Result<(), String> {
        let Self {
            mut copies,
            staging,
            warnings,
            document,
            progress,
            repaint,
            ..
        } = self;
        let mut recorded = Ok(());
        for copy in &mut copies {
            if already_published {
                copy.mark_handed_off();
            }
            if let Err(error) = copy.mark_dragged_out(&document.snapshot) {
                if recorded.is_ok() {
                    recorded = Err(error);
                }
                if !already_published {
                    break;
                }
            }
        }
        let retained = match (recorded, staging) {
            (Ok(()), Some(staging)) => staging.keep_after_handoff(),
            (result, _) => result,
        };
        if let Err(error) = retained {
            if !already_published {
                for copy in copies {
                    let _ = copy.remove();
                }
            }
            return Err(format!("The temporary copy could not be recorded: {error}"));
        }
        let mut state = progress
            .lock()
            .map_err(|_| "The workspace could not register the dropped files".to_owned())?;
        state.handed_off.extend(copies);
        state.handoff_warnings.extend(warnings);
        #[cfg(target_os = "linux")]
        {
            state.released_paths = true;
            // The receiver now controls the copy. Stop only applies to our write.
            state.writing = false;
            state.current = None;
        }
        #[cfg(any(target_os = "macos", windows))]
        {
            state.to_app = true;
        }
        repaint.request_repaint();
        Ok(())
    }

    /// Remove copies that no app received. The private folder of dragged
    /// folders goes with its handle.
    #[cfg(target_os = "macos")]
    fn withdraw(self) {
        for copy in self.copies {
            let _ = copy.remove();
        }
    }
}

/// Describe the same checked selection that a physical Explorer drop prepares.
/// Path-based delivery stays available for a marked source or a selection the
/// virtual-file format cannot describe without losing information.
#[cfg(windows)]
fn describe_windows_drag(
    document: Arc<PreparedDocument>,
    selections: &[(String, Selection)],
    cancel: &CancellationToken,
    progress: Arc<Mutex<Progress>>,
) -> Result<Vec<WindowsVirtualFile>, ArchiveError> {
    use arcforge_core::archive::{
        ExtractionSelection, begin_stream, export_unmarked_virtual_file, plan_extraction_paths,
    };

    // Explorer's virtual folder merge can replace a nested file after
    // consent to merge the folder alone. Use ordinary file paths so Explorer
    // presents the file conflict for folders and multi-item selections.
    let [(name, selection)] = selections else {
        return Ok(Vec::new());
    };
    let Some(entry) = selection.entry.and_then(|id| document.entry(id)) else {
        return Ok(Vec::new());
    };
    if selection.directory || entry.link.is_some() || name.starts_with("._") {
        return Ok(Vec::new());
    }

    let mut limits = ExtractionLimits::default();
    limits.stream.decoder_memory = document.decoder_memory();
    let stream = begin_stream(&document.snapshot, &limits.stream, cancel)?;
    if stream.download_mark()?.is_some() {
        return Ok(Vec::new());
    }
    stream.finish()?;

    let id = entry.id;
    let plan = plan_extraction_paths(
        &document.snapshot,
        &ExtractionSelection::ExactEntries(vec![id]),
        &limits,
        cancel,
    )?;
    if !plan.skipped.is_empty()
        || !plan
            .destinations()
            .any(|(_, directory, entry)| !directory && entry == Some(id))
    {
        return Ok(Vec::new());
    }
    let size = entry.recorded_size();
    let modified_utc = entry.modified_time.utc_seconds;
    let cancel = cancel.clone();
    let item_name = name.clone();
    Ok(vec![WindowsVirtualFile {
        name: name.clone(),
        size,
        modified_utc,
        contents: Some(Box::new(move || {
            export_unmarked_virtual_file(&document.snapshot, id, &limits.stream, &cancel).map_err(
                |error| {
                    DraggedItem {
                        name: &item_name,
                        document: &document,
                        progress: &progress,
                    }
                    .error(&error)
                },
            )
        })),
    }])
}

#[cfg(windows)]
fn stage_for_explorer(
    document: &Arc<PreparedDocument>,
    selections: &[(String, Selection)],
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
    (warnings, state): (&Mutex<Vec<String>>, &Mutex<Progress>),
) -> Result<WindowsArchiveDrop, String> {
    use arcforge_core::archive::DownloadMarkOutcome;
    use arcforge_core::archive::temporary::{Sensitivity, process_session};

    if cancel.is_cancelled() {
        return Err(native_path::archive_error(&ArchiveError::Cancelled));
    }
    let session = process_session().map_err(|error| error.to_string())?;
    let staging = session
        .private_folder("archive-drop", Sensitivity::Sensitive)
        .map_err(|error| error.to_string())?;
    let mut paths = Vec::with_capacity(selections.len());
    let mut new_names = 0;
    for (index, (name, selection)) in selections.iter().enumerate() {
        // Independent source folders may contain the same basename. Keep
        // that name for Explorer and let it decide destination conflicts.
        let slot = index.to_string();
        staging
            .dir()
            .create_dir(&slot)
            .map_err(|error| error.to_string())?;
        let path = staging.path().join(slot).join(name);
        let item = DraggedItem {
            name,
            document,
            progress: state,
        };
        let outcome = write_promise(&item, selection, &path, cancel, progress)?;
        outcome.delivery?;
        new_names += outcome.new_names;
        if outcome.mark == DownloadMarkOutcome::NotStored {
            return Err("The temporary volume could not keep the archive's download mark".into());
        }
        if let Some(notice) = outcome.warning
            && let Ok(mut warnings) = warnings.lock()
        {
            warnings.push(notice);
        }
        paths.push(path);
    }
    if cancel.is_cancelled() {
        return Err(native_path::archive_error(&ArchiveError::Cancelled));
    }
    Ok(WindowsArchiveDrop {
        paths,
        new_names,
        staging,
    })
}

#[cfg(windows)]
fn write_promise(
    item: &DraggedItem,
    selection: &Selection,
    destination: &Path,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<PromiseOutcome, String> {
    extract_promise(item.document, selection, destination, cancel, progress)
        .map(|report| item.outcome(report))
        .map_err(|error| item.error(&error))
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn extract_promise(
    document: &PreparedDocument,
    selection: &Selection,
    destination: &Path,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ExtractionProgress),
) -> Result<arcforge_core::archive::ExtractionReport, ArchiveError> {
    let folders = selection
        .directory
        .then(|| folder_key(&selection.path))
        .into_iter()
        .collect();
    let entries = document
        .expand_selection(selection.entry.into_iter().collect(), folders, cancel)?
        .into_iter()
        .collect::<Vec<_>>();
    let mut limits = ExtractionLimits::default();
    limits.stream.decoder_memory = document.decoder_memory();
    extract_promised(
        &document.snapshot,
        PromisedExtraction {
            archive_path: &selection.path,
            directory: selection.directory,
            entries: &entries,
            destination,
        },
        &limits,
        cancel,
        progress,
    )
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn promise_outcome(report: arcforge_core::archive::ExtractionReport) -> PromiseOutcome {
    let delivery = if report.status == ExtractionStatus::Completed {
        // A second record of a folder leaves nothing out.
        if report.skipped.iter().all(|item| {
            matches!(
                item.reason,
                arcforge_core::archive::SkipReason::MacMetadataFolder
                    | arcforge_core::archive::SkipReason::Duplicate
            )
        }) {
            Ok(())
        } else {
            Err("The drop left out an item. Use Extract to review the omissions.".into())
        }
    } else {
        let error = report.error.unwrap_or(ArchiveError::Cancelled);
        Err(drop_error(&error))
    };
    let mut warnings = report.warnings;
    if cfg!(target_os = "macos") && delivery.is_err() {
        if let Some(partial) = report.incomplete.as_ref().filter(|item| !item.replacing) {
            let path = arcforge_core::archive::escape_display(&partial.path);
            warnings.push(format!(
                "Incomplete file: {}",
                native_path::bounded_label(&path)
            ));
        } else if report.directories_created > 0 || !report.outputs.is_empty() {
            warnings.push("Some output remains in the drop destination.".into());
        }
    }
    PromiseOutcome {
        delivery,
        warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
        new_names: report.changed_names.len() as u64,
        #[cfg(windows)]
        mark: report.download_mark,
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn drop_error(error: &ArchiveError) -> String {
    match error {
        ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. } => {
            "Use Extract to enter the archive password.".into()
        }
        _ => native_path::archive_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn finder_batch_checks_later_conflicts_before_writing_and_trusts_each_assigned_name() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("Guide.txt"), b"existing").unwrap();
        let items = [
            FinderDropItem {
                name: "Notes.txt".into(),
                duplicate: false,
                regular: true,
            },
            FinderDropItem {
                name: "Guide.txt".into(),
                duplicate: false,
                regular: true,
            },
        ];
        assert_eq!(
            finder_drop_conflict(&items, 0, folder.path(), false, true),
            Some(1)
        );
        assert_eq!(
            finder_drop_conflict(&items, 0, folder.path(), false, false),
            None
        );
        assert_eq!(
            finder_drop_conflict(&items, 1, folder.path(), true, false),
            Some(1)
        );
        assert!(finder_existing_regular(
            &folder.path().join("Guide.txt"),
            true
        ));
        assert!(!finder_existing_regular(
            &folder.path().join("absent.txt"),
            true
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finder_replacement_needs_a_separate_destructive_confirmation() {
        let (reply, _) = std::sync::mpsc::channel();
        let mut conflict = DropConflict {
            name: "Guide.txt".into(),
            question: DropQuestion::Choose {
                replacement: Some("/drop".into()),
            },
            reply,
        };
        let alert = |conflict: &DropConflict| {
            finder_drop_alert(
                conflict,
                arcforge_core::settings::Appearance::default(),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )
        };
        let choices = alert(&conflict).unwrap();
        assert_eq!(choices.actions[0].label, "Keep Both");
        assert_eq!(choices.actions[1].label, "Review Replacement…");
        assert!(!choices.loses_data);

        conflict.question = DropQuestion::ConfirmReplacement;
        let confirm = alert(&conflict).unwrap();
        assert_eq!(confirm.actions[0].label, "Replace");
        assert_eq!(confirm.dismiss.label(), "Cancel");
        assert_eq!(confirm.destructive, Some(0));
        assert!(confirm.loses_data);

        conflict.question = DropQuestion::AuthorizeOutput("/drop".into());
        assert!(alert(&conflict).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_a_retained_incomplete_file_is_named_after_stopping_a_finder_drop() {
        let mut report = crate::tests::extraction_report(ExtractionStatus::Cancelled);
        report.completed_entries.clear();
        report.files_written = 0;
        report.incomplete = Some(arcforge_core::archive::IncompleteExtractionEntry {
            entry_id: 0,
            path: "Large Payload/Part 2.bin".into(),
            bytes_written: 16,
            replacing: false,
        });
        let result = promise_outcome(report.clone());
        assert_eq!(
            result.warning.as_deref(),
            Some("Incomplete file: Large Payload/Part 2.bin")
        );
        report.incomplete.as_mut().unwrap().replacing = true;
        assert!(promise_outcome(report.clone()).warning.is_none());
        report
            .warnings
            .push("The temporary file could not be removed.".into());
        assert_eq!(
            promise_outcome(report).warning.as_deref(),
            Some("The temporary file could not be removed.")
        );
    }

    #[test]
    fn the_stop_command_cancels_the_native_archive_drag() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let work = ArchiveDragWork::new(&[]);
        let cancel = work.cancel.clone();
        work.state.lock().unwrap().writing = true;
        workspace.native_archive_drag_started(work, &context);

        assert!(workspace.toolbar_state().can_cancel);
        workspace.dispatch_command(crate::WorkspaceCommand::CancelOperation, &context);
        assert!(cancel.is_cancelled());
        assert!(!workspace.toolbar_state().can_cancel);
    }

    #[test]
    fn a_finished_drag_counts_the_new_names() {
        let selection = |path: &str| {
            let selection = Selection {
                path: path.into(),
                directory: false,
                entry: Some(0),
            };
            (local_file_name(path), selection)
        };
        // `?` is a name for every system but Windows.
        let work = ArchiveDragWork::new(&[selection("a.txt"), selection("b?.txt")]);
        let dragged = u64::from(cfg!(windows));
        assert_eq!(work.state.lock().unwrap().new_names, dragged);

        let mut workspace = ArchiveWorkspace::default();
        {
            let mut progress = work.state.lock().unwrap();
            // Inside a dragged folder.
            progress.new_names += 2 - dragged;
            progress.results.push(PromiseOutcome {
                delivery: Ok(()),
                warning: None,
                new_names: 0,
                #[cfg(windows)]
                mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
            });
        }
        workspace.archive_drags.push(work);
        workspace.update_archive_drag();
        assert!(
            workspace.status.ends_with(" · 2 new names"),
            "{}",
            workspace.status
        );
    }

    #[test]
    fn multi_item_archive_drag_retains_failures_and_waits_for_a_writer_on_close() {
        let mut workspace = ArchiveWorkspace::default();
        let cancel = CancellationToken::new();
        let state = Arc::new(Mutex::new(Progress {
            writing: true,
            ..Progress::default()
        }));
        workspace.archive_drags.push(ArchiveDragWork {
            cancel: cancel.clone(),
            state: Arc::clone(&state),
            #[cfg(target_os = "macos")]
            conflict_alert: None,
        });
        assert!(workspace.hold_window_close());
        assert!(cancel.is_cancelled());
        assert!(workspace.hold_window_close());

        {
            let mut progress = state.lock().unwrap();
            progress.writing = false;
            progress.results.push(PromiseOutcome {
                delivery: Err("Folder could not be copied".into()),
                warning: Some("Some output remains in the drop destination.".into()),
                new_names: 0,
                #[cfg(windows)]
                mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
            });
        }
        workspace.update_archive_drag();
        assert_eq!(workspace.archive_drags.len(), 1);
        state.lock().unwrap().results.push(PromiseOutcome {
            delivery: Ok(()),
            warning: None,
            new_names: 0,
            #[cfg(windows)]
            mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
        });
        drop(state);
        workspace.update_archive_drag();
        assert!(workspace.archive_drags.is_empty());
        assert_eq!(
            workspace.status,
            "One or more dropped items could not be extracted"
        );
        assert_eq!(
            workspace.error.as_deref(),
            Some("Folder could not be copied\nSome output remains in the drop destination.")
        );
    }
}
