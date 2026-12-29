//! Archive items to and from other windows and applications (#55).
//!
//! Paste in an archive window stages the files on the clipboard as Add
//! would, from Finder, File Explorer, a Linux file manager or another
//! ArcForge window. Copy and Cut name the selected rows on the clipboard as
//! before and create a transfer folder for them (see
//! `arcforge_core::archive::temporary::Outgoing`). The rows are extracted
//! into it only when something needs the files: when the window loses focus,
//! which is how the user reaches another application, or when another
//! ArcForge window pastes them. The window then puts the extracted files on
//! the clipboard, so a file manager can paste them too. A paste within the
//! same archive extracts nothing.
//!
//! Prepared files stay until ArcForge quits, as an application may still
//! read them; decrypted ones only while their archive is open and its
//! password is known. Quitting first takes them off the clipboard, so no
//! application is left with paths that are gone, and ends the session
//! only once the folders are removed: a session folder left behind would
//! be offered for deletion at the next start, as if ArcForge had crashed.
//!
//! Another application gets copies after Cut too. A cut moves only between
//! ArcForge windows: the window that pastes it reports what its save wrote,
//! and this window stages the removal of exactly those rows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use arcforge_core::archive::temporary::{
    ImportedTicket, Moved, Outgoing, PrivateFolder, Sensitivity, Ticket, clipboard_key,
    process_session,
};
use arcforge_core::archive::{
    AppleDoubleChoice, ArchiveCapability, ArchiveSnapshot, EntryId, ExtractionSelection,
    PasswordStatus, WrittenNames, could_not_ask_apple_double,
};
use arcforge_core::jobs::{Claims, JobId};
use arcforge_core::settings::AppleDoublePolicy;

use super::edits::EditAction;
use super::jobs::{PreparedDocument, TransferItems};
use super::system_clipboard::ClipboardError;
use super::{ArchiveWorkspace, RowKey, archive_label};

/// How long one clipboard request waits for a clipboard another process
/// holds open, as the text clipboard does on Windows (#709).
const BUSY_LIMIT: Duration = Duration::from_millis(500);
/// How often a transfer's folder is looked at for a request or a move.
const WATCH_PERIOD: Duration = Duration::from_millis(200);
/// How long quitting waits for something other than the transfer threads
/// to let go of a transfer folder. Nothing should hold one then; if a
/// holder remains, the folder stays for the next start's scan.
const RELEASE_LIMIT: Duration = Duration::from_secs(10);

/// The files of the system clipboard. Each call is one attempt; a busy
/// clipboard returns [`ClipboardError::Busy`].
pub trait FileClipboard: Send + 'static {
    /// The files on the clipboard, `None` when it holds none.
    fn read_files(&mut self) -> Result<Option<Vec<PathBuf>>, ClipboardError>;
    /// Replace what the clipboard holds with `files`. `private` asks
    /// clipboard histories and cloud clipboards to leave them out.
    fn write_files(&mut self, files: &[PathBuf], private: bool) -> Result<(), ClipboardError>;
    /// The clipboard's text, `None` when it holds none.
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError>;
    /// Empty the clipboard.
    fn clear(&mut self) -> Result<(), ClipboardError>;
}

/// The platform's file clipboard, or why the window has none.
pub enum FileClipboardSupport {
    Available(Box<dyn FileClipboard>),
    /// Completes "Other apps cannot get them: …".
    Missing(&'static str),
}

impl FileClipboardSupport {
    /// Whether the window reads the clipboard's files itself.
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available(_))
    }
}

/// Messages from a transfer's thread.
enum Event {
    Created(u64, std::io::Result<Arc<Outgoing>>),
    /// Another window asked for the files.
    Wanted(u64),
    /// The target of a cut saved these items.
    Moved(u64, Moved),
}

#[derive(Default)]
pub(super) struct Transfers {
    clipboard: Option<FileClipboardSupport>,
    events: Option<(Sender<Event>, Receiver<Event>)>,
    next: u64,
    /// Prepared folders, kept while an application may read them.
    handed_out: Vec<HandedOut>,
    /// Pasted items of other windows' transfers, staged in a document.
    incoming: Vec<Incoming>,
    /// Whether the window had focus at the last frame.
    focused: bool,
    /// The status line after the edit job with this ticket: the removal
    /// of moved rows.
    after_edit: Option<(super::jobs::Ticket, String)>,
    /// Threads that remove released folders; quitting waits for them.
    removals: Vec<JoinHandle<()>>,
}

struct HandedOut {
    outgoing: Arc<Outgoing>,
    /// The document token of the archive the files came from.
    document: u64,
    paths: Vec<PathBuf>,
}

struct Incoming {
    source: Weak<ArchiveSnapshot>,
    tickets: Vec<ImportedTicket>,
}

/// What a paste plans: other windows' items, imported into this session.
pub(super) struct TransferIn {
    pub folder: Arc<PrivateFolder>,
    pub tickets: Vec<ImportedTicket>,
}

/// The rows of a Cut or Copy, as other windows and applications get them.
pub(super) struct Transfer {
    id: u64,
    cut: bool,
    document: Arc<PreparedDocument>,
    document_token: u64,
    keys: Vec<RowKey>,
    /// The archive paths of the rows the clipboard names: the selection
    /// without what a selected folder holds.
    items: Vec<String>,
    sensitive: bool,
    /// The names come from an archive whose names are encrypted, or from
    /// inside an encrypted archive: they go to other ArcForge windows
    /// only, never to other apps through the clipboard.
    private_names: bool,
    /// The window lost focus while the folder was being created: prepare
    /// once it exists.
    prepare_when_created: bool,
    outgoing: Option<Arc<Outgoing>>,
    stage: Stage,
    /// Stops the transfer's thread when the transfer drops.
    stop: Arc<AtomicBool>,
    /// A move reported while the window could not stage the removal yet.
    moved: Option<Moved>,
    /// Where the extracted items are that have other names there.
    names: WrittenNames,
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// Its folder is being created.
    Creating,
    /// Nothing asked for the files yet.
    Waiting,
    /// The archive's password is needed and was not given.
    Locked,
    Preparing(JobId),
    Ready(Vec<PathBuf>),
    /// Its folder or files could not be created.
    Failed,
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Transfer {
    /// The password must be given before the rows can be extracted.
    pub(super) fn locked(&self) -> bool {
        self.stage == Stage::Locked
    }

    /// The files the clipboard holds once they are prepared.
    pub(super) fn ready_files(&self) -> Option<&[PathBuf]> {
        match &self.stage {
            Stage::Ready(paths) => Some(paths),
            _ => None,
        }
    }
}

/// Where pasted or dropped files come from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Arrival {
    /// They go into the open folder, wherever the drop lands.
    Drop,
    /// They go where Add puts them: the selected folder, or the open one.
    Paste,
}

impl ArchiveWorkspace {
    /// Let the window exchange files with other applications through the
    /// system clipboard, or record why it cannot.
    pub fn set_file_clipboard(&mut self, support: FileClipboardSupport) {
        self.transfers.clipboard = Some(support);
    }

    /// The desktop set the window up to exchange items with other windows
    /// and applications.
    pub(super) fn transfers_enabled(&self) -> bool {
        self.transfers.clipboard.is_some()
    }

    /// The window can read and write the clipboard's files.
    pub(super) fn has_file_clipboard(&self) -> bool {
        matches!(
            self.transfers.clipboard,
            Some(FileClipboardSupport::Available(_))
        )
    }

    fn file_clipboard(&mut self) -> Option<&mut Box<dyn FileClipboard>> {
        match &mut self.transfers.clipboard {
            Some(FileClipboardSupport::Available(clipboard)) => Some(clipboard),
            _ => None,
        }
    }

    /// The files on the clipboard: `None` without a file clipboard.
    pub(super) fn read_clipboard_files(
        &mut self,
    ) -> Option<Result<Option<Vec<PathBuf>>, ClipboardError>> {
        self.with_file_clipboard(|clipboard| clipboard.read_files())
    }

    /// Why other applications cannot get files from this window, if so.
    pub(super) fn file_clipboard_missing(&self) -> Option<&'static str> {
        match &self.transfers.clipboard {
            Some(FileClipboardSupport::Available(_)) => None,
            Some(FileClipboardSupport::Missing(reason)) => Some(reason),
            None => Some("this window has no access to the clipboard's files"),
        }
    }

    /// One clipboard request, repeated while another process holds the
    /// clipboard open.
    pub(super) fn with_file_clipboard<T>(
        &mut self,
        mut request: impl FnMut(&mut dyn FileClipboard) -> Result<T, ClipboardError>,
    ) -> Option<Result<T, ClipboardError>> {
        let clipboard = self.file_clipboard()?;
        let deadline = Instant::now() + BUSY_LIMIT;
        Some(loop {
            match request(clipboard.as_mut()) {
                Err(ClipboardError::Busy) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                result => break result,
            }
        })
    }

    /// Copy and Cut can name rows for other windows and applications: the
    /// archive is saved, so its entries are what the rows show, and it can
    /// be extracted.
    pub(super) fn can_hand_out(&self) -> bool {
        !self.is_unpacker()
            // Quitting removes every transfer folder; a new one would outlive it.
            && !self.temporary.quitting()
            && self.workspace_idle()
            && !self.blocks_selection
            && !self.source_changed
            && self.selection_count() != 0
            && self.document.as_ref().is_some_and(|document| {
                !document.edits.is_dirty()
                    && document
                        .snapshot
                        .capabilities()
                        .supports(ArchiveCapability::Extract)
            })
    }

    /// Edit > Copy is available: within the archive, or for other windows
    /// and applications.
    pub(super) fn can_copy_selection(&self) -> bool {
        self.selection_count() != 0 && (self.can_copy() || self.can_hand_out())
    }

    /// Start the transfer of the rows just cut or copied, named on the
    /// clipboard by `text`. Returns it, or `None` when they stay within
    /// the archive.
    pub(super) fn begin_transfer(
        &mut self,
        keys: &[RowKey],
        text: &str,
        cut: bool,
        context: &egui::Context,
    ) -> Option<Transfer> {
        // A window the desktop did not set up for transfers keeps rows
        // within the archive.
        if self.transfers.clipboard.is_none() || !self.can_hand_out() {
            return None;
        }
        let document = self.document.clone()?;
        let items = top_items(&document, keys);
        if items.is_empty() {
            return None;
        }
        let snapshot = &document.snapshot;
        let private_names = snapshot.names_encrypted() || snapshot.inside_encrypted_layer();
        let encrypted = !matches!(
            snapshot.password_status(),
            PasswordStatus::NotNeeded | PasswordStatus::Unmarked
        );
        let sensitive = encrypted || private_names;
        self.transfers.next += 1;
        let id = self.transfers.next;
        let stop = Arc::new(AtomicBool::new(false));
        let sender = self.transfers.events.get_or_insert_with(channel).0.clone();
        let key = clipboard_key(text);
        let archive = archive_label(snapshot.path());
        let sensitivity = if sensitive {
            Sensitivity::Sensitive
        } else {
            Sensitivity::Ordinary
        };
        let watching = Arc::clone(&stop);
        // The watcher runs between frames. Wake the window that owns the
        // transfer even if the root or the receiving window is active.
        let viewport = context.viewport_id();
        let context = context.clone();
        let repaint = move || context.request_repaint_of(viewport);
        let spawned = std::thread::Builder::new()
            .name("arcforge-transfer".into())
            .spawn(move || {
                watch_transfer(
                    id,
                    key,
                    cut,
                    &archive,
                    sensitivity,
                    &watching,
                    &sender,
                    repaint,
                );
            });
        if spawned.is_err() {
            return None;
        }
        let mut transfer = Transfer {
            id,
            cut,
            document_token: self.document_token,
            keys: keys.to_vec(),
            items,
            sensitive,
            private_names,
            prepare_when_created: false,
            outgoing: None,
            stage: Stage::Creating,
            stop,
            moved: None,
            names: WrittenNames::default(),
            document: Arc::clone(&document),
        };
        // Extraction asks for the password first; ask now, while the
        // user is in this window, and not when it loses focus.
        if self.transfer_needs_password(&transfer) {
            transfer.stage = Stage::Locked;
        }
        Some(transfer)
    }

    fn transfer_needs_password(&self, transfer: &Transfer) -> bool {
        let document = &transfer.document;
        let entries = selection_entries(document, &transfer.keys);
        super::password_prompt::needed(
            document,
            entries.iter().filter_map(|id| document.entry(*id)),
        )
    }

    /// Ask for the password of the rows just cut or copied, if they need
    /// it to be extracted.
    pub(super) fn unlock_transfer(&mut self) {
        let Some(transfer) = self.current_transfer() else {
            return;
        };
        if transfer.stage != Stage::Locked {
            return;
        }
        let document = Arc::clone(&transfer.document);
        let entry = selection_entries(&document, &transfer.keys)
            .into_iter()
            .find(|id| document.entry(*id).is_some_and(|entry| entry.encrypted));
        self.ask_password(
            super::password_prompt::Purpose::Unlock {
                document,
                entry,
                resume: super::password_prompt::Resume::Transfer,
            },
            None,
        );
    }

    /// The password was given: the transfer reads the document that has it.
    pub(super) fn transfer_unlocked(&mut self, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let wanted = {
            let Some(transfer) = self.current_transfer_mut() else {
                return;
            };
            if transfer.stage != Stage::Locked
                || !Arc::ptr_eq(&transfer.document.source, &document.source)
            {
                return;
            }
            transfer.document = document;
            transfer.stage = if transfer.outgoing.is_some() {
                Stage::Waiting
            } else {
                Stage::Creating
            };
            transfer
                .outgoing
                .as_ref()
                .is_some_and(|outgoing| outgoing.wanted())
        };
        if wanted {
            self.prepare_transfer(context);
        }
    }

    fn current_transfer(&self) -> Option<&Transfer> {
        self.clipboard.as_ref()?.transfer()
    }

    fn current_transfer_mut(&mut self) -> Option<&mut Transfer> {
        self.clipboard.as_mut()?.transfer_mut()
    }

    /// Extract the rows of the current transfer for other windows and
    /// applications, unless that is done or under way.
    fn prepare_transfer(&mut self, context: &egui::Context) {
        let Some(transfer) = self.current_transfer() else {
            return;
        };
        if transfer.stage != Stage::Waiting {
            return;
        }
        let Some(outgoing) = transfer.outgoing.clone() else {
            return;
        };
        let document = Arc::clone(&transfer.document);
        let (ids, folders) = extraction_selection(&document, &transfer.keys);
        let items = transfer.items.clone();
        let count = items.len();
        let title = match count {
            1 => format!("Preparing “{}” for other apps", leaf(&items[0])),
            count => format!("Preparing {count} items for other apps"),
        };
        let claims = Claims::default()
            .read(document.source.path())
            .write(&outgoing.items_path());
        let operation = super::operations::Operation::Transfer {
            label: archive_label(document.snapshot.path()),
            task: Some(Box::new(super::jobs::Task::PrepareTransfer {
                document,
                selection: ExtractionSelection::Entries(ids),
                folders,
                outgoing,
                items,
            })),
        };
        match self.submit_operation(operation, &title, claims, context) {
            Ok((id, _)) => {
                if let Some(transfer) = self.current_transfer_mut() {
                    transfer.stage = Stage::Preparing(id);
                }
            }
            Err(reason) => {
                if let Some(transfer) = self.current_transfer_mut() {
                    transfer.stage = Stage::Failed;
                    if let Some(outgoing) = &transfer.outgoing {
                        let _ = outgoing.fail(&reason);
                    }
                }
                self.status = format!("Other apps cannot paste the items: {reason}");
            }
        }
    }

    /// The preparation job `id` ended with `paths`, the extracted items,
    /// or why it did not.
    /// With the items come the names that the disk could not hold.
    pub(super) fn finish_transfer(&mut self, id: JobId, result: Result<TransferItems, String>) {
        let current = self
            .current_transfer()
            .is_some_and(|transfer| transfer.stage == Stage::Preparing(id));
        if !current {
            return;
        }
        let Some(transfer) = self.current_transfer() else {
            return;
        };
        let (outgoing, document, sensitive, private_names) = (
            transfer.outgoing.clone(),
            transfer.document_token,
            transfer.sensitive,
            transfer.private_names,
        );
        // File managers and the clipboard name files without the `\\?\`
        // prefix that Windows resolves the session folder to.
        let result = result.map(|items| {
            let paths = items.paths.into_iter().map(plain_path).collect::<Vec<_>>();
            (paths, WrittenNames::new(&items.names), items.mac_metadata)
        });
        match result {
            Ok((paths, names, mac_metadata)) if !paths.is_empty() => {
                if mac_metadata && self.apple_double_policy == AppleDoublePolicy::Ask {
                    self.status = could_not_ask_apple_double(AppleDoubleChoice::default());
                }
                if let Some(outgoing) = outgoing {
                    self.transfers.handed_out.push(HandedOut {
                        outgoing,
                        document,
                        paths: paths.clone(),
                    });
                }
                if let Some(transfer) = self.current_transfer_mut() {
                    transfer.stage = Stage::Ready(paths.clone());
                    transfer.names = names;
                }
                if !private_names {
                    self.offer_files(&paths, sensitive);
                }
            }
            Ok(_) => {
                if let Some(transfer) = self.current_transfer_mut() {
                    transfer.stage = Stage::Failed;
                }
                self.status = "Other apps cannot paste the items: none could be extracted.".into();
            }
            Err(reason) => {
                if let Some(transfer) = self.current_transfer_mut() {
                    transfer.stage = Stage::Failed;
                }
                self.status = format!("Other apps cannot paste the items: {reason}");
            }
        }
    }

    /// Put the prepared `paths` on the clipboard, if it still names the
    /// rows they come from: the user may have copied something else since.
    fn offer_files(&mut self, paths: &[PathBuf], private: bool) {
        let Some(text) = self.clipboard.as_ref().map(|items| items.text().to_owned()) else {
            return;
        };
        let still_ours = self
            .with_file_clipboard(|clipboard| clipboard.read_text())
            .is_some_and(|read| {
                read.is_ok_and(|read| read.is_some_and(|read| read.replace("\r\n", "\n") == text))
            });
        if !still_ours {
            return;
        }
        let paths = paths.to_vec();
        match self.with_file_clipboard(|clipboard| clipboard.write_files(&paths, private)) {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                self.status = format!("Other apps cannot paste the items: {error}.");
            }
            None => {}
        }
    }

    /// Take the transfers' messages and react to ArcForge losing focus.
    /// Called once a frame, also while the window is minimized or covered.
    pub(super) fn poll_transfers(&mut self, context: &egui::Context) {
        // Focus that moves to a preview window of this ArcForge keeps it;
        // so does a file panel, the password prompt or the Add review that
        // the window shows. Settings and Activity are platform windows that
        // egui does not know, so focus there counts as lost.
        let focused = context.input(|input| {
            input.focused
                || input
                    .raw
                    .viewports
                    .values()
                    .any(|viewport| viewport.focused == Some(true))
        }) || self.native_picker_pending()
            || self.password_prompt.is_some()
            || self.add_review.is_some();
        let lost = self.transfers.focused && !focused;
        self.transfers.focused = focused;
        let events: Vec<Event> = self
            .transfers
            .events
            .as_ref()
            .map(|(_, receiver)| receiver.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            match event {
                Event::Created(id, created) => self.transfer_created(id, created, context),
                Event::Wanted(id) => {
                    if self
                        .current_transfer()
                        .is_some_and(|transfer| transfer.id == id)
                    {
                        self.transfer_wanted(context);
                    }
                }
                Event::Moved(id, moved) => {
                    if let Some(transfer) = self
                        .current_transfer_mut()
                        .filter(|transfer| transfer.id == id && transfer.cut)
                    {
                        transfer.moved = Some(moved);
                    }
                }
            }
        }
        if lost {
            self.prepare_for_other_apps(context);
        }
        self.apply_moved(context);
        // Rows of an archive the window no longer shows are not prepared
        // any more, and a cut of them no longer moves: its thread withdraws
        // it when the transfer drops.
        let stale = self.clipboard.is_some() && !self.has_clipboard_items();
        if stale && let Some(items) = &mut self.clipboard {
            items.forget_transfer();
        }
    }

    fn transfer_created(
        &mut self,
        id: u64,
        created: std::io::Result<Arc<Outgoing>>,
        context: &egui::Context,
    ) {
        let Some(transfer) = self
            .current_transfer_mut()
            .filter(|transfer| transfer.id == id)
        else {
            return;
        };
        match created {
            Ok(outgoing) => {
                let wanted = outgoing.wanted();
                let lost = std::mem::take(&mut transfer.prepare_when_created);
                transfer.outgoing = Some(outgoing);
                if transfer.stage == Stage::Creating {
                    transfer.stage = Stage::Waiting;
                }
                if wanted {
                    self.transfer_wanted(context);
                } else if lost {
                    self.prepare_for_other_apps(context);
                }
            }
            Err(error) => {
                transfer.stage = Stage::Failed;
                self.status = format!("Other apps cannot paste the items: {error}.");
            }
        }
    }

    fn transfer_wanted(&mut self, context: &egui::Context) {
        let Some(transfer) = self.current_transfer() else {
            return;
        };
        if transfer.stage == Stage::Locked {
            if let Some(outgoing) = &transfer.outgoing {
                let _ = outgoing.fail(&format!(
                    "“{}” needs its password. Enter it in that window, then paste again.",
                    archive_label(transfer.document.snapshot.path())
                ));
            }
            // The prompt waits in this window. With the password the rows
            // are prepared, and the next paste gets them.
            if self.password_prompt.is_none() {
                self.unlock_transfer();
            }
            return;
        }
        self.prepare_transfer(context);
    }

    /// ArcForge lost focus, which is how the user reaches another app:
    /// prepare the files it will paste. Names that must stay private are
    /// prepared only when another ArcForge window asks.
    fn prepare_for_other_apps(&mut self, context: &egui::Context) {
        let Some(transfer) = self.current_transfer_mut() else {
            return;
        };
        if transfer.private_names {
            return;
        }
        if transfer.stage == Stage::Creating {
            transfer.prepare_when_created = true;
            return;
        }
        self.prepare_transfer(context);
    }

    /// Stage the removal of the rows a cut's target saved, once the window
    /// can stage an edit.
    fn apply_moved(&mut self, context: &egui::Context) {
        if !self
            .current_transfer()
            .is_some_and(|transfer| transfer.moved.is_some())
        {
            return;
        }
        // The rows belong to the archive the window shows.
        if !self.has_clipboard_items() {
            if let Some(transfer) = self.current_transfer_mut() {
                transfer.moved = None;
            }
            return;
        }
        if !self.workspace_idle() || self.blocks_selection || !self.can_move() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(transfer) = self.current_transfer_mut() else {
            return;
        };
        let Some(moved) = transfer.moved.take() else {
            return;
        };
        let keys = transfer.keys.clone();
        let ready = transfer.ready_files().map(<[PathBuf]>::to_vec);
        let ids = moved_entries(&document, &keys, &moved.paths, &transfer.names);
        #[cfg(target_os = "macos")]
        if moved.paths.is_empty() {
            self.status = format!(
                "Saved a copy in “{}”. ArcForge couldn’t verify the clipboard files, so the originals stay here.",
                moved.archive,
            );
            self.clipboard = None;
            return;
        }
        // The cut is done: another paste of it would copy the rows again,
        // so its files leave the clipboard, as a file manager's cut does.
        self.clipboard = None;
        if let Some(ready) = ready
            && let Some(Ok(Some(files))) =
                self.with_file_clipboard(|clipboard| clipboard.read_files())
            && files == ready
        {
            let _ = self.with_file_clipboard(|clipboard| clipboard.clear());
        }
        if ids.is_empty() {
            return;
        }
        let count = ids.len();
        // Edits staged since the cut could be inside a moved folder, and
        // its removal would drop them too: the rows stay (a cut needs a
        // saved archive, so the user made these edits after it).
        if document.edits.is_dirty() {
            self.status = format!(
                "Moved {} to “{}”. They stay here too, because this archive has unsaved changes; \
                 delete them when you no longer need them.",
                super::counted(count as u64, "item", "items"),
                moved.archive,
            );
            return;
        }
        self.edit(
            EditAction::Delete {
                ids,
                folders: BTreeSet::new(),
                staged: BTreeSet::new(),
            },
            context,
        );
        let note = format!(
            "Moved {} to “{}”. Save to remove {} here.",
            super::counted(count as u64, "item", "items"),
            moved.archive,
            if count == 1 { "it" } else { "them" }
        );
        self.transfers.after_edit = self.current.map(|ticket| (ticket, note.clone()));
        self.status = note;
    }

    /// The status line for the finished edit job `ticket`, when it removed
    /// moved rows.
    pub(super) fn transfer_edit_finished(&mut self, ticket: super::jobs::Ticket) -> Option<String> {
        let (expected, _) = self.transfers.after_edit.as_ref()?;
        if *expected != ticket {
            return None;
        }
        self.transfers.after_edit.take().map(|(_, note)| note)
    }

    /// Paste outside a text field: the rows cut or copied in this archive,
    /// the files on the clipboard, or the rows another ArcForge window
    /// named there. `text` is the clipboard's text when the window layer
    /// read it already; a menu command reads it here.
    pub(super) fn paste_into_workspace(&mut self, text: Option<&str>, context: &egui::Context) {
        // Quitting removes every transfer folder, and the rows of another
        // window are taken into one.
        if self.temporary.quitting() {
            return;
        }
        // Such an edition only opens an archive by Paste: it adds nothing.
        if self.document.is_some() && !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        // An empty paste comes from a shortcut whose text was not read.
        let text = match text.filter(|text| !text.is_empty()) {
            Some(text) => Some(text.to_owned()),
            None => match self.with_file_clipboard(|clipboard| clipboard.read_text()) {
                Some(Ok(text)) => text.map(|text| text.replace("\r\n", "\n")),
                Some(Err(error)) => {
                    self.status = format!("Paste did nothing: {error}. Try again.");
                    return;
                }
                None => None,
            },
        };
        let files = match self.with_file_clipboard(|clipboard| clipboard.read_files()) {
            Some(Ok(files)) => files.filter(|files| !files.is_empty()),
            Some(Err(error)) => {
                self.status = format!("Paste did nothing: {error}. Try again.");
                return;
            }
            None => None,
        };
        // The rows of this archive move or copy within it.
        let own = self.has_clipboard_items()
            && self.clipboard.as_ref().is_some_and(|items| {
                text.as_deref() == Some(items.text())
                    || files.as_deref().is_some_and(|files| {
                        items
                            .transfer()
                            .and_then(Transfer::ready_files)
                            .is_some_and(|ready| ready == files)
                    })
            });
        if own {
            let text = self.clipboard.as_ref().map(|items| items.text().to_owned());
            self.paste_items(text.as_deref(), context);
            return;
        }
        if let Some(files) = files {
            self.receive_files(files, Arrival::Paste, context);
            return;
        }
        if let Some(text) = text.as_deref().filter(|text| !text.trim().is_empty())
            && self.transfers_enabled()
            && self.can_add()
        {
            self.plan_named_items(clipboard_key(text), context);
            return;
        }
        if self.clipboard.is_some() {
            // Says why the remembered rows were not pasted.
            self.paste_items(text.as_deref(), context);
        } else if self.document.is_some() {
            self.status = if self.can_add() {
                "The clipboard holds no files or archive items to paste.".into()
            } else {
                "Paste is not available: this archive cannot be changed.".into()
            };
        } else {
            self.status = "The clipboard holds no archive to open.".into();
        }
    }

    /// Files dropped or pasted from outside: Add for an archive that takes
    /// them, Open for one archive in a window that can open it.
    pub(super) fn receive_files(
        &mut self,
        sources: Vec<PathBuf>,
        arrival: Arrival,
        context: &egui::Context,
    ) {
        match arrival {
            Arrival::Drop => self.handle_disk_drop(sources, context),
            Arrival::Paste => {
                if sources.is_empty() {
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        "Paste is not available while the archive is busy or changed on disk."
                            .into();
                    return;
                }
                if let Some(target) =
                    self.add_target(arcforge_core::archive::UpdateMode::AddReplace, false)
                {
                    self.plan_add_inputs(target, sources, false, context);
                } else if self.document.is_none()
                    && let [path] = sources.as_slice()
                {
                    self.open_from_outside(path.clone(), context);
                } else if self.document.is_some() {
                    self.status = "Paste is not available: this archive cannot be changed.".into();
                } else {
                    self.status = format!(
                        "Paste opens one archive; the clipboard holds {}. Open them one at a time.",
                        super::counted(sources.len() as u64, "file", "files")
                    );
                }
            }
        }
    }

    /// Plan the rows another ArcForge window named on the clipboard by text
    /// with this key, once that window prepared them.
    fn plan_named_items(&mut self, key: String, context: &egui::Context) {
        let Some(target) = self.add_target(arcforge_core::archive::UpdateMode::AddReplace, false)
        else {
            return;
        };
        let Some(document) = self.document.clone() else {
            return;
        };
        self.submit(
            super::jobs::Task::PlanInputs {
                document,
                target,
                sources: Vec::new(),
                check_archive_drop: false,
                named: Some(key),
            },
            true,
            "Getting the pasted items…",
            context,
        );
        self.edit_pending = self.current.is_some();
    }

    /// A planned paste holds items of other windows' transfers: remember
    /// them for the save that writes them.
    pub(super) fn adopt_transfer_in(&mut self, transfer: Option<TransferIn>) {
        let (Some(transfer), Some(document)) = (transfer, &self.document) else {
            return;
        };
        // The staged inputs keep the folder; only the tickets are needed.
        drop(transfer.folder);
        if transfer.tickets.is_empty() {
            return;
        }
        self.transfers.incoming.push(Incoming {
            source: Arc::downgrade(&document.source),
            tickets: transfer.tickets,
        });
    }

    /// The document is about to be saved: tell the sources of pasted cuts
    /// what the save wrote of their items, once it succeeded. Returns a
    /// sentence for the status line, if a cut moves.
    pub(super) fn report_saved_transfers(
        &mut self,
        #[cfg(target_os = "macos")] destination: &std::path::Path,
    ) -> Option<String> {
        let document = self.document.clone()?;
        let (mine, others): (Vec<Incoming>, Vec<Incoming>) =
            std::mem::take(&mut self.transfers.incoming)
                .into_iter()
                .partition(|incoming| {
                    incoming
                        .source
                        .upgrade()
                        .is_some_and(|source| Arc::ptr_eq(&source, &document.source))
                });
        self.transfers.incoming = others
            .into_iter()
            .filter(|incoming| incoming.source.strong_count() > 0)
            .collect();
        let files = document.edits.files();
        let saved: Vec<(PathBuf, bool)> = files
            .added
            .values()
            .chain(files.replaced.values())
            .map(|input| (input.source.clone(), input.directory))
            .collect();
        #[cfg(not(target_os = "macos"))]
        let destination = document.snapshot.path();
        let archive = archive_label(destination);
        // Two pastes of one cut, saved together, report once with both:
        // the source reads its report once.
        let mut reports: Vec<(Ticket, BTreeSet<String>)> = Vec::new();
        let mut sources = BTreeSet::new();
        for incoming in mine {
            for ticket in incoming.tickets {
                if !ticket.moving {
                    continue;
                }
                let paths = ticket.saved(
                    saved
                        .iter()
                        .map(|(path, directory)| (path.as_path(), *directory)),
                );
                if paths.is_empty() {
                    continue;
                }
                sources.insert(ticket.ticket.archive().to_owned());
                match reports
                    .iter_mut()
                    .find(|(known, _)| known.folder() == ticket.ticket.folder())
                {
                    Some((_first, known)) => {
                        #[cfg(target_os = "macos")]
                        _first.include_paste(&ticket.ticket, &paths);
                        known.extend(paths);
                    }
                    None => reports.push((ticket.ticket, paths)),
                }
            }
        }
        if reports.is_empty() {
            return None;
        }
        // Small writes into the source's folder, off the window's thread.
        let _ = std::thread::Builder::new()
            .name("arcforge-transfer-moved".into())
            .spawn(move || {
                for (ticket, paths) in reports {
                    let _ = ticket.report_moved(&archive, &paths);
                }
            });
        #[cfg(target_os = "macos")]
        {
            Some(match sources.len() {
                1 => format!(
                    "Check “{}” before saving it to remove the originals.",
                    sources.first().map_or("", String::as_str)
                ),
                _ => "Check the source archives before saving them to remove the originals.".into(),
            })
        }
        #[cfg(not(target_os = "macos"))]
        Some(match sources.len() {
            1 => format!(
                "“{}” removes the moved items when it is saved.",
                sources.first().map_or("", String::as_str)
            ),
            _ => "The source archives remove the moved items when they are saved.".into(),
        })
    }

    /// The archive with document token `document` closed, or its password
    /// was forgotten: its decrypted files go.
    pub(super) fn release_sensitive_transfers(&mut self, document: u64) {
        let (release, keep): (Vec<HandedOut>, Vec<HandedOut>) =
            std::mem::take(&mut self.transfers.handed_out)
                .into_iter()
                .partition(|handed| {
                    handed.document == document
                        && handed.outgoing.sensitivity() == Sensitivity::Sensitive
                });
        self.transfers.handed_out = keep;
        if release.is_empty() {
            return;
        }
        if self
            .current_transfer()
            .is_some_and(|transfer| transfer.sensitive && transfer.document_token == document)
            && let Some(items) = &mut self.clipboard
        {
            items.forget_transfer();
        }
        self.take_off_clipboard(&release);
        self.transfers
            .removals
            .retain(|removal| !removal.is_finished());
        self.transfers
            .removals
            .extend(remove_in_background(release));
    }

    /// ArcForge quits: take its files off the clipboard, stop the
    /// transfers' threads and give up the folders. The caller removes them
    /// with [`ReleasedTransfers::remove`] before the session ends.
    pub(super) fn release_transfers(&mut self) -> ReleasedTransfers {
        let mut folders = Vec::new();
        if let Some(items) = &mut self.clipboard {
            // Dropping the transfer stops its thread.
            if let Some(outgoing) = items
                .transfer_mut()
                .and_then(|transfer| transfer.outgoing.take())
            {
                folders.push(outgoing);
            }
            items.forget_transfer();
        }
        let release = std::mem::take(&mut self.transfers.handed_out);
        self.take_off_clipboard(&release);
        folders.extend(release.into_iter().map(|handed| handed.outgoing));
        ReleasedTransfers {
            folders,
            events: self.transfers.events.take().map(|(_, events)| events),
            removals: std::mem::take(&mut self.transfers.removals),
        }
    }

    /// Empty the clipboard if it holds files of `released`, which are about
    /// to be removed.
    fn take_off_clipboard(&mut self, released: &[HandedOut]) {
        if released.is_empty() {
            return;
        }
        let Some(Ok(Some(files))) = self.with_file_clipboard(|clipboard| clipboard.read_files())
        else {
            return;
        };
        let ours = files.iter().any(|file| {
            released
                .iter()
                .any(|handed| handed.paths.iter().any(|path| path == file))
        });
        if ours {
            let _ = self.with_file_clipboard(|clipboard| clipboard.clear());
        }
    }

    /// A sentence for the status line after Cut or Copy, about other
    /// windows and applications.
    pub(super) fn transfer_note(&self, transfer: Option<&Transfer>) -> String {
        self.transfer_note_text(transfer).into()
    }

    fn transfer_note_text(&self, transfer: Option<&Transfer>) -> std::borrow::Cow<'static, str> {
        if self.transfers.clipboard.is_none() {
            return "".into();
        }
        if let Some(reason) = self.file_clipboard_missing() {
            return format!(" Other apps cannot get them: {reason}.").into();
        }
        let Some(transfer) = transfer else {
            return if self
                .document
                .as_ref()
                .is_some_and(|document| document.edits.is_dirty())
            {
                " Save the archive to paste them in other apps.".into()
            } else {
                "".into()
            };
        };
        if transfer.private_names {
            return " Only other ArcForge windows can paste them, because their names are encrypted."
                .into();
        }
        if transfer.stage == Stage::Locked {
            return " Other apps can paste them once the password is entered.".into();
        }
        if transfer.cut {
            " Other apps receive copies.".into()
        } else {
            "".into()
        }
    }
}

/// The thread of one transfer: create its folder, then report requests for
/// its files and moves of its rows until the transfer drops.
#[allow(clippy::too_many_arguments)]
fn watch_transfer(
    id: u64,
    key: String,
    cut: bool,
    archive: &str,
    sensitivity: Sensitivity,
    stop: &AtomicBool,
    sender: &Sender<Event>,
    repaint: impl Fn(),
) {
    let created = process_session()
        .map_err(std::io::Error::other)
        .and_then(|session| Outgoing::create(&session, key, cut, archive, sensitivity))
        .map(Arc::new);
    let outgoing = created.as_ref().ok().cloned();
    let _ = sender.send(Event::Created(id, created));
    repaint();
    let Some(outgoing) = outgoing else {
        return;
    };
    let mut wanted = false;
    let mut moved = false;
    while !stop.load(Ordering::Relaxed) {
        if !wanted && outgoing.wanted() {
            wanted = true;
            let _ = sender.send(Event::Wanted(id));
            repaint();
        }
        if cut
            && !moved
            && let Ok(Some(report)) = outgoing.moved()
        {
            moved = true;
            let _ = sender.send(Event::Moved(id, report));
            repaint();
        }
        std::thread::sleep(WATCH_PERIOD);
    }
    if cut {
        outgoing.withdraw();
    }
}

/// The transfer folders of a window that quits, and the messages of their
/// threads, which may still bring a folder created as it quit.
pub(super) struct ReleasedTransfers {
    folders: Vec<Arc<Outgoing>>,
    events: Option<Receiver<Event>>,
    /// Removals started before, when an archive closed.
    removals: Vec<JoinHandle<()>>,
}

impl ReleasedTransfers {
    pub(super) fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.events.is_none() && self.removals.is_empty()
    }

    /// Remove every folder, off the window's thread: a prepared one can be
    /// as large as the archive. Returns once they are gone, or once
    /// [`RELEASE_LIMIT`] passed for one still held elsewhere.
    pub(super) fn remove(self) {
        let Self {
            mut folders,
            events,
            removals,
        } = self;
        if let Some(events) = events {
            // Ends when every transfer thread ended: each holds a sender,
            // and their transfers are gone, so they stop within a period.
            folders.extend(events.iter().filter_map(|event| match event {
                Event::Created(_, Ok(outgoing)) => Some(outgoing),
                _ => None,
            }));
        }
        // The transfer and its handed-out files share one folder.
        let mut unique: Vec<Arc<Outgoing>> = Vec::with_capacity(folders.len());
        for outgoing in folders {
            if !unique.iter().any(|kept| Arc::ptr_eq(kept, &outgoing)) {
                unique.push(outgoing);
            }
        }
        for mut outgoing in unique {
            let deadline = Instant::now() + RELEASE_LIMIT;
            loop {
                match Arc::try_unwrap(outgoing) {
                    // Removed as it drops, here.
                    Ok(owned) => break drop(owned),
                    Err(_) if Instant::now() >= deadline => break,
                    Err(shared) => {
                        outgoing = shared;
                        std::thread::sleep(WATCH_PERIOD / 10);
                    }
                }
            }
        }
        let deadline = Instant::now() + RELEASE_LIMIT;
        for removal in removals {
            while !removal.is_finished() && Instant::now() < deadline {
                std::thread::sleep(WATCH_PERIOD / 10);
            }
            if removal.is_finished() {
                let _ = removal.join();
            }
        }
    }
}

/// Remove the folders of `released` on another thread: a prepared folder
/// can be as large as the archive, and the window must not wait for it.
fn remove_in_background(released: Vec<HandedOut>) -> Option<JoinHandle<()>> {
    if released.is_empty() {
        return None;
    }
    std::thread::Builder::new()
        .name("arcforge-transfer-release".into())
        .spawn(move || drop(released))
        .ok()
}

/// The archive paths of `keys`, without those inside another selected
/// folder.
fn top_items(document: &PreparedDocument, keys: &[RowKey]) -> Vec<String> {
    let paths: Vec<(String, bool)> = keys
        .iter()
        .filter_map(|key| match key {
            RowKey::Entry(id) => document.entry(*id).map(|entry| {
                (
                    entry.name.display.trim_end_matches('/').to_owned(),
                    entry.is_directory,
                )
            }),
            RowKey::Folder(path) => Some((path.trim_end_matches('/').to_owned(), true)),
            RowKey::Staged(_) => None,
        })
        .filter(|(path, _)| !path.is_empty())
        .collect();
    let folders: Vec<&str> = paths
        .iter()
        .filter(|(_, directory)| *directory)
        .map(|(path, _)| path.as_str())
        .collect();
    let mut items: Vec<String> = paths
        .iter()
        .filter(|(path, _)| {
            !folders
                .iter()
                .any(|folder| path.len() > folder.len() && path.starts_with(&format!("{folder}/")))
        })
        .map(|(path, _)| path.clone())
        .collect();
    items.sort();
    items.dedup();
    items
}

/// The entries `keys` name, folders expanded to what they hold.
fn selection_entries(document: &PreparedDocument, keys: &[RowKey]) -> Vec<EntryId> {
    let folders: Vec<String> = top_items(document, keys)
        .into_iter()
        .map(|path| format!("{path}/"))
        .collect();
    let mut ids: BTreeSet<EntryId> = keys
        .iter()
        .filter_map(|key| match key {
            RowKey::Entry(id) => Some(*id),
            _ => None,
        })
        .collect();
    for entry in &document.snapshot.entries {
        if folders
            .iter()
            .any(|folder| entry.name.display.starts_with(folder.as_str()))
        {
            ids.insert(entry.id);
        }
    }
    ids.into_iter().collect()
}

/// The extraction of `keys`: the entries they name, and the folders whose
/// entries go with them.
fn extraction_selection(
    document: &PreparedDocument,
    keys: &[RowKey],
) -> (Vec<EntryId>, BTreeSet<String>) {
    let mut ids = Vec::new();
    let mut folders = BTreeSet::new();
    for key in keys {
        match key {
            RowKey::Entry(id) => {
                ids.push(*id);
                if let Some(entry) = document.entry(*id).filter(|entry| entry.is_directory) {
                    folders.insert(super::moving::folder_key(&entry.name.display));
                }
            }
            RowKey::Folder(path) => {
                folders.insert(super::moving::folder_key(path));
            }
            RowKey::Staged(_) => {}
        }
    }
    (ids, folders)
}

/// Of the entries `keys` name, those a cut's target saved, by path below
/// the transfer's `items/`: every file it saved, and every folder entry all
/// of whose contents it saved. `names` says where the entries are there.
fn moved_entries(
    document: &PreparedDocument,
    keys: &[RowKey],
    saved: &BTreeSet<String>,
    names: &WrittenNames,
) -> BTreeSet<EntryId> {
    let entries: BTreeMap<String, (EntryId, bool)> = selection_entries(document, keys)
        .into_iter()
        .filter_map(|id| {
            let entry = document.entry(id)?;
            let path = entry.name.display.trim_end_matches('/');
            Some((
                names.of(Some(id), path, entry.is_directory),
                (id, entry.is_directory),
            ))
        })
        .collect();
    let mut moved: BTreeSet<EntryId> = entries
        .iter()
        .filter(|(path, (_, directory))| !directory && saved.contains(path.as_str()))
        .map(|(_, (id, _))| *id)
        .collect();
    // Deepest folders first, so a parent sees its emptied children.
    let mut folders: Vec<(&String, EntryId)> = entries
        .iter()
        .filter(|(_, (_, directory))| *directory)
        .map(|(path, (id, _))| (path, *id))
        .collect();
    folders.sort_by_key(|(path, _)| std::cmp::Reverse(path.matches('/').count()));
    for (path, id) in folders {
        let prefix = format!("{path}/");
        let mut contents = entries
            .iter()
            .filter(|(other, _)| other.starts_with(&prefix))
            .peekable();
        let emptied = if contents.peek().is_none() {
            saved.contains(&prefix)
        } else {
            contents.all(|(_, (other, _))| moved.contains(other))
        };
        if emptied {
            moved.insert(id);
        }
    }
    moved
}

/// `path` without the `\\?\` prefix of a drive path on Windows.
fn plain_path(path: PathBuf) -> PathBuf {
    arcforge_core::archive::temporary::plain_path(&path).unwrap_or(path)
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
impl ArchiveWorkspace {
    pub(super) fn has_transfer(&self) -> bool {
        self.current_transfer().is_some()
    }

    /// The folder of the current transfer, once it exists.
    pub(super) fn current_transfer_folder(&self) -> Option<PathBuf> {
        Some(
            self.current_transfer()?
                .outgoing
                .as_ref()?
                .path()
                .to_owned(),
        )
    }
}

#[cfg(test)]
pub(super) fn moved_entries_for_test(
    document: &PreparedDocument,
    keys: &[RowKey],
    saved: &BTreeSet<String>,
) -> BTreeSet<EntryId> {
    moved_entries(document, keys, saved, &WrittenNames::default())
}

#[cfg(test)]
pub(super) fn top_items_for_test(document: &PreparedDocument, keys: &[RowKey]) -> Vec<String> {
    top_items(document, keys)
}
