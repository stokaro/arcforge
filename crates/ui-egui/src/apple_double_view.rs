//! The inspector's view of macOS metadata stored in an archive (#554).
//!
//! One presentation with two entry points, as
//! `docs/decisions/apple-double-viewer.md` records: a **macOS Metadata**
//! section on the file or folder an AppleDouble file describes, and the
//! same groups on the AppleDouble file itself. Both are drawn from one
//! reading of the file's bytes, [`inspect_apple_double`], made on a thread
//! of its own through the archive's normal stream, so they cannot drift
//! apart. The view never says the metadata is set on anything: it is what
//! the archive stores, the same under every extraction choice.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::Duration;

use arcforge_core::archive::{
    AppleDoubleContent, AppleDoubleInspection, AppleDoubleMember, AppleDoubleTarget, ArchiveEntry,
    ArchiveError, ArchiveSnapshot, ByteSpan, CancellationToken, EntryId, PlistValue, StreamLimits,
    ValueView, apple_double_text, inspect_apple_double, plist_date, read_apple_double,
    write_apple_double_value,
};

#[cfg(target_os = "macos")]
use super::WorkspaceCommand;
use super::jobs::{PreparedDocument, PreviewLoad};
use super::new_archive::platform_case;
use super::row_menu::{MenuCommand, MenuEntry};
use super::{ArchiveWorkspace, NativePickerPurpose, RowKey, ViewMode, typography};

/// The largest AppleDouble file read without being asked: a selection
/// shows its metadata at once, and a larger file waits for Read Metadata.
pub(super) const AUTOMATIC_BYTES: u64 = 1024 * 1024;
/// Text shown at once; longer text is paged.
const TEXT_PAGE: usize = 64 * 1024;
/// Bytes shown at once as hex rows.
const HEX_PAGE: usize = 4 * 1024;
/// Property list values drawn in a tree; Copy Value and Export Value…
/// give all of them.
const TREE_LIMIT: usize = 2_000;
/// Bytes of a property list data value drawn in its row; Copy Value gives
/// all of them.
const DATA_SHOWN: usize = 32;

/// What reading an AppleDouble file found.
pub(super) struct Inspected {
    pub bytes: Arc<Vec<u8>>,
    pub inspection: AppleDoubleInspection,
}

enum Outcome {
    Read(Arc<Inspected>),
    Failed {
        reason: String,
        locked: bool,
    },
    /// The user canceled the read.
    Canceled,
    /// Larger than an automatic read: waits for Read Metadata.
    Waiting,
}

/// What the view shows for one AppleDouble file.
pub(super) enum State {
    Unread,
    Waiting,
    Reading {
        written: u64,
        discarded: u64,
        size: u64,
    },
    Read(Arc<Inspected>),
    Failed {
        reason: String,
        locked: bool,
    },
    Canceled,
}

struct Loading {
    member: EntryId,
    cancel: CancellationToken,
    written: Arc<AtomicU64>,
    discarded: Arc<AtomicU64>,
    size: u64,
    reply: mpsc::Receiver<Result<Inspected, ArchiveError>>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// A part of an AppleDouble file whose value is shown, copied or exported.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Part {
    FinderInfo,
    Attribute(usize),
    ResourceFork,
    Record(usize),
}

/// A context menu command on a name or value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValueCommand {
    /// A name or a short value, as shown.
    Copy(String),
    /// The value of `part`: its text, or its bytes as hex rows.
    CopyValue { member: EntryId, part: Part },
    /// Export Value…: the value's original bytes, to a file chosen in the
    /// platform's save panel.
    Export { member: EntryId, part: Part },
}

/// The bytes Export Value… writes, waiting for the save panel.
pub(super) struct Export {
    pub name: String,
    bytes: Arc<Vec<u8>>,
    span: ByteSpan,
    document: Arc<PreparedDocument>,
}

/// What the inspector has read of the open document's AppleDouble files.
#[derive(Default)]
pub(super) struct AppleDoubleViews {
    /// The archive the outcomes were read from; another one forgets them.
    source: Weak<ArchiveSnapshot>,
    outcomes: HashMap<EntryId, Outcome>,
    loading: Option<Loading>,
    pages: HashMap<(EntryId, Part), usize>,
    pub(super) export: Option<Export>,
    copying: Option<PendingCopy>,
    exporting: Option<mpsc::Receiver<Result<String, String>>>,
}

impl AppleDoubleViews {
    /// Forget everything read from another archive than `source`.
    fn follow(&mut self, source: &Arc<ArchiveSnapshot>) {
        if !std::ptr::eq(self.source.as_ptr(), Arc::as_ptr(source)) {
            *self = Self {
                source: Arc::downgrade(source),
                exporting: self.exporting.take(),
                ..Self::default()
            };
        }
    }

    pub(super) fn state(&self, member: EntryId) -> State {
        if let Some(loading) = self
            .loading
            .as_ref()
            .filter(|loading| loading.member == member)
        {
            return State::Reading {
                written: loading.written.load(Ordering::Relaxed),
                discarded: loading.discarded.load(Ordering::Relaxed),
                size: loading.size,
            };
        }
        match self.outcomes.get(&member) {
            None => State::Unread,
            Some(Outcome::Read(inspected)) => State::Read(Arc::clone(inspected)),
            Some(Outcome::Failed { reason, locked }) => State::Failed {
                reason: reason.clone(),
                locked: *locked,
            },
            Some(Outcome::Canceled) => State::Canceled,
            Some(Outcome::Waiting) => State::Waiting,
        }
    }

    /// The file being read, if any.
    #[cfg(test)]
    pub(super) fn reading(&self) -> Option<EntryId> {
        self.loading.as_ref().map(|loading| loading.member)
    }

    fn read(&self, member: EntryId) -> Option<Arc<Inspected>> {
        match self.outcomes.get(&member) {
            Some(Outcome::Read(inspected)) => Some(Arc::clone(inspected)),
            _ => None,
        }
    }

    /// Read `member` of `snapshot` on a thread of its own. A read the user
    /// asked for has no limit but the 32 MiB that makes a file metadata;
    /// one that starts by itself keeps the short background budget.
    fn start(
        &mut self,
        snapshot: Arc<ArchiveSnapshot>,
        member: EntryId,
        folder: Option<bool>,
        asked: bool,
        context: &egui::Context,
    ) {
        self.loading = None;
        self.outcomes.remove(&member);
        let size = snapshot.entry(member).map_or(0, |entry| entry.size);
        let limits = if asked {
            StreamLimits::user_started()
        } else {
            StreamLimits::default()
        };
        let cancel = CancellationToken::new();
        let written = Arc::new(AtomicU64::new(0));
        let discarded = Arc::new(AtomicU64::new(0));
        let (send, reply) = mpsc::channel();
        let thread = (
            cancel.clone(),
            Arc::clone(&written),
            Arc::clone(&discarded),
            context.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("arcforge-apple-double".into())
            .spawn(move || {
                let (cancel, written, discarded, context) = thread;
                let result = read_apple_double(&snapshot, member, &limits, &cancel, &mut |at| {
                    written.store(at.entry_bytes_written, Ordering::Relaxed);
                    discarded.store(at.bytes_discarded, Ordering::Relaxed);
                    context.request_repaint_after(Duration::from_millis(100));
                })
                .map(|bytes| {
                    let inspection = inspect_apple_double(&bytes, folder);
                    Inspected {
                        bytes: Arc::new(bytes),
                        inspection,
                    }
                });
                let _ = send.send(result);
                context.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.loading = Some(Loading {
                    member,
                    cancel,
                    written,
                    discarded,
                    size,
                    reply,
                });
            }
            Err(error) => {
                self.outcomes.insert(
                    member,
                    Outcome::Failed {
                        reason: format!("the reading could not start: {error}"),
                        locked: false,
                    },
                );
            }
        }
    }

    /// Take a finished read, which stays valid for its file. A read still
    /// running for another file than `wanted` is canceled and leaves no
    /// outcome, so it starts again when its file is shown again.
    fn poll(&mut self, wanted: Option<EntryId>) {
        let Some(loading) = &self.loading else {
            return;
        };
        let outcome = match loading.reply.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                if Some(loading.member) != wanted {
                    self.loading = None;
                }
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Outcome::Failed {
                reason: "the reading stopped".into(),
                locked: false,
            },
            Ok(Ok(inspected)) => Outcome::Read(Arc::new(inspected)),
            Ok(Err(ArchiveError::Cancelled)) => Outcome::Canceled,
            Ok(Err(
                error
                @ (ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. }),
            )) => Outcome::Failed {
                reason: error.to_string(),
                locked: true,
            },
            Ok(Err(error)) => Outcome::Failed {
                reason: error.to_string(),
                locked: false,
            },
        };
        let member = loading.member;
        self.loading = None;
        self.outcomes.insert(member, outcome);
    }

    pub(super) fn cancel_by_user(&mut self) {
        if let Some(loading) = self.loading.take() {
            self.outcomes.insert(loading.member, Outcome::Canceled);
        }
    }

    fn page(&self, member: EntryId, part: Part) -> usize {
        self.pages.get(&(member, part)).copied().unwrap_or(0)
    }

    /// Copy Value: the text of `part`, or its bytes as hex rows, made on
    /// a thread of its own, as a value may be large.
    fn copy_value(&mut self, inspected: Arc<Inspected>, part: Part, context: &egui::Context) {
        let (send, text) = mpsc::channel();
        let cancel = CancellationToken::new();
        let worker_cancel = cancel.clone();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-apple-double-copy".into())
            .spawn(move || {
                let copied = match part_text(&inspected, part) {
                    Some(text) => Ok(text),
                    None => part_span(&inspected.inspection, part).map_or_else(
                        || Ok(String::new()),
                        |span| {
                            super::jobs::format_preview_hex(
                                span.of(&inspected.bytes),
                                &worker_cancel,
                            )
                        },
                    ),
                };
                if let Ok(copied) = copied
                    && !worker_cancel.is_cancelled()
                    && send.send(copied).is_ok()
                {
                    context.request_repaint();
                }
            });
        if spawned.is_ok() {
            self.copying = Some(PendingCopy { text, cancel });
        }
    }

    /// Text a background copy finished.
    fn copied(&mut self) -> Option<String> {
        let result = self.copying.as_ref()?.text.try_recv();
        match result {
            Ok(text) => {
                self.copying = None;
                Some(text)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.copying = None;
                None
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }

    /// The status of a finished export.
    fn exported(&mut self) -> Option<Result<String, String>> {
        let result = self.exporting.as_ref()?.try_recv();
        match result {
            Ok(result) => {
                self.exporting = None;
                Some(result)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.exporting = None;
                None
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

/// The text a background thread makes for Copy Value.
struct PendingCopy {
    text: mpsc::Receiver<String>,
    cancel: CancellationToken,
}

impl Drop for PendingCopy {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// What the inspector shows for the selection.
pub(super) enum Shown {
    /// The selection is an AppleDouble file.
    Member(AppleDoubleMember),
    /// The selection is an item that AppleDouble files describe, named
    /// `name`.
    Item {
        members: Vec<AppleDoubleMember>,
        name: String,
    },
}

impl Shown {
    /// The AppleDouble file whose bytes the view reads: the selected one,
    /// or the one file that describes the selected item. An ambiguous
    /// item reads nothing, nor does a file that waits for the password or
    /// whose size or first bytes already say it is not metadata.
    fn reads(&self) -> Option<&AppleDoubleMember> {
        let member = match self {
            Self::Member(member) => member,
            Self::Item { members, .. } if members.len() == 1 && !ambiguous(&members[0]) => {
                &members[0]
            }
            Self::Item { .. } => return None,
        };
        (!matches!(
            member.content,
            AppleDoubleContent::NotAppleDouble
                | AppleDoubleContent::TooLarge
                | AppleDoubleContent::Locked
        ))
        .then_some(member)
    }
}

fn ambiguous(member: &AppleDoubleMember) -> bool {
    matches!(member.target, AppleDoubleTarget::Ambiguous { .. })
}

/// What the inspector shows for the entry `selected` or the folder
/// `folder`, which has no entry of its own.
pub(super) fn shown(
    document: &PreparedDocument,
    selected: Option<EntryId>,
    folder: Option<&str>,
) -> Option<Shown> {
    let snapshot = &document.snapshot;
    let mut ids: &[EntryId] = &[];
    let mut name = String::new();
    if let Some(entry) = selected.and_then(|id| document.entry(id)) {
        if let Some(member) = snapshot.apple_double_member(entry.id) {
            return Some(Shown::Member(member));
        }
        ids = snapshot.apple_double_describing(entry.id);
        name = super::display_basename(entry);
    }
    if ids.is_empty()
        && let Some(folder) = folder.filter(|folder| !folder.trim_end_matches('/').is_empty())
    {
        ids = snapshot.apple_double_describing_folder(folder);
        name = super::bounded_display(base_name(folder));
    }
    if ids.is_empty() {
        return None;
    }
    Some(Shown::Item {
        members: ids
            .iter()
            .filter_map(|&id| snapshot.apple_double_member(id))
            .collect(),
        name,
    })
}

fn base_name(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path)
}

/// The Kind of a file named like an AppleDouble file: the same for each
/// one, whether or not its bytes have been read, so selecting one does not
/// change its Kind or its place in a sort by Kind. Its File tab says what
/// the bytes hold. Only bytes found not to be AppleDouble give the file its
/// extension's kind.
pub(super) fn kind(document: &PreparedDocument, entry: &ArchiveEntry) -> Option<&'static str> {
    if entry.is_directory {
        return None;
    }
    match document.snapshot.apple_double_member(entry.id)?.content {
        AppleDoubleContent::NotAppleDouble => None,
        _ => Some("AppleDouble file"),
    }
}

/// Whether the File tab shows `entry`'s macOS metadata in place of a
/// preview: it is named like an AppleDouble file and its bytes are not
/// known to be something else.
pub(super) fn replaces_preview(document: &PreparedDocument, entry: &ArchiveEntry) -> bool {
    document
        .snapshot
        .apple_double_member(entry.id)
        .is_some_and(|member| member.content != AppleDoubleContent::NotAppleDouble)
}

/// Whether an AppleDouble file is small enough, and its archive quick
/// enough to read, for the view to read it without being asked.
fn automatic(snapshot: &ArchiveSnapshot, member: &AppleDoubleMember) -> bool {
    snapshot.entry(member.entry_id).is_some_and(|entry| {
        entry.size <= AUTOMATIC_BYTES
            && PreviewLoad::Automatic.permits(entry)
            && PreviewLoad::Automatic.permits_archive(snapshot, entry.id)
    })
}

/// Whether the item `member` describes is a folder, whose Finder info
/// has another layout, when the archive says.
fn describes_folder(snapshot: &ArchiveSnapshot, member: &AppleDoubleMember) -> Option<bool> {
    let item = |id: &EntryId| snapshot.entry(*id).map(|entry| entry.is_directory);
    match &member.target {
        AppleDoubleTarget::Entry { entry_id } => item(entry_id),
        AppleDoubleTarget::Root | AppleDoubleTarget::ImplicitFolder => Some(true),
        AppleDoubleTarget::Ambiguous { items, .. } => items.first().and_then(item),
        AppleDoubleTarget::Missing => None,
    }
}

impl ArchiveWorkspace {
    /// The AppleDouble file the inspector reads now, if any: the view is
    /// visible, one item is selected and no file job could conflict.
    fn apple_double_wanted(&self, document: &PreparedDocument) -> Option<AppleDoubleMember> {
        let visible =
            self.show_inspector && (!self.uses_inspector_tabs() || self.inspector_tab == 0);
        if !visible || self.selection_count() != 1 || !self.workspace_idle() {
            return None;
        }
        shown(document, self.selected, self.selected_folder.as_deref())?
            .reads()
            .cloned()
    }

    /// Each frame: follow the document, take finished reads and start the
    /// read the selection needs.
    pub(super) fn poll_apple_double(&mut self, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            self.apple_double.loading = None;
            self.apple_double.outcomes.clear();
            return;
        };
        self.apple_double.follow(&document.source);
        if let Some(text) = self.apple_double.copied() {
            context.copy_text(text);
        }
        match self.apple_double.exported() {
            Some(Ok(status)) => self.status = status,
            Some(Err(error)) => self.error = Some(error),
            None => {}
        }
        let member = self.apple_double_wanted(&document);
        self.apple_double
            .poll(member.as_ref().map(|member| member.entry_id));
        let Some(member) = member else {
            return;
        };
        if matches!(self.apple_double.state(member.entry_id), State::Unread) && !self.source_changed
        {
            if automatic(&document.snapshot, &member) {
                self.start_apple_double_read(&member, false, context);
            } else {
                self.apple_double
                    .outcomes
                    .insert(member.entry_id, Outcome::Waiting);
            }
        }
    }

    pub(super) fn start_apple_double_read(
        &mut self,
        member: &AppleDoubleMember,
        asked: bool,
        context: &egui::Context,
    ) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let folder = describes_folder(&document.snapshot, member);
        self.apple_double.start(
            Arc::clone(&document.snapshot),
            member.entry_id,
            folder,
            asked,
            context,
        );
    }

    /// After the password prompt for an encrypted AppleDouble file.
    pub(super) fn resume_apple_double(&mut self, member: EntryId, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if let Some(member) = document
            .snapshot
            .apple_double_member(member)
            .filter(|_| self.workspace_idle())
        {
            self.start_apple_double_read(&member, true, context);
        }
    }

    /// The macOS metadata of the selection, under its property card.
    pub(super) fn apple_double_section(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        let Some(shown) = shown(document, self.selected, self.selected_folder.as_deref()) else {
            return;
        };
        ui.add_space(10.0);
        if self.selection_count() > 1 {
            ui.weak("Select one item to see its macOS metadata.");
            return;
        }
        match shown {
            Shown::Member(member) => self.member_view(ui, &member),
            Shown::Item { members, name } => {
                let heading = platform_case("macOS Metadata");
                let _section = egui::CollapsingHeader::new(&heading)
                    .id_salt("apple_double_item_metadata")
                    .default_open(true)
                    .show(ui, |ui| self.item_view(ui, &members, &name));
                #[cfg(feature = "native-capture")]
                {
                    self.capture_apple_double.heading =
                        Some((heading, in_view(ui, _section.header_response.rect)));
                }
            }
        }
    }

    /// The section on the item: where its metadata is stored, then the
    /// metadata itself.
    fn item_view(&mut self, ui: &mut egui::Ui, members: &[AppleDoubleMember], name: &str) {
        if members.len() > 1 || members.iter().any(ambiguous) {
            ui.label(format!(
                "More than one AppleDouble file describes “{name}”, so extraction applies none of them and treats each as an ordinary file:"
            ));
            for member in members {
                self.reveal_button(ui, member.entry_id, &member.path);
            }
            return;
        }
        let Some(member) = members.first() else {
            return;
        };
        ui.label(format!(
            "Stored in the archive in {}",
            super::bounded_display(&member.path)
        ));
        if ui
            .button(platform_case("Show AppleDouble File"))
            .on_hover_text("Select the AppleDouble file in the list.")
            .clicked()
        {
            self.reveal_entry(member.entry_id, ui.ctx());
        }
        if member.target == AppleDoubleTarget::ImplicitFolder {
            ui.weak(
                "This folder has no entry of its own in the archive, so extraction treats the AppleDouble file as an ordinary file.",
            );
        }
        ui.add_space(6.0);
        self.member_contents(ui, member);
    }

    /// The view of an AppleDouble file: what it describes, then its
    /// metadata.
    fn member_view(&mut self, ui: &mut egui::Ui, member: &AppleDoubleMember) {
        let described = super::bounded_display(base_name(&member.describes));
        let heading = if member.target == AppleDoubleTarget::Root {
            "Metadata for the extraction folder".to_owned()
        } else {
            format!("Metadata for “{described}”")
        };
        let _heading = ui.label(
            egui::RichText::new(&heading).font(typography::semibold(typography::INSPECTOR_SECTION)),
        );
        #[cfg(feature = "native-capture")]
        {
            self.capture_apple_double.heading = Some((heading, in_view(ui, _heading.rect)));
        }
        ui.add_space(4.0);
        match &member.target {
            AppleDoubleTarget::Entry { entry_id } => {
                if ui
                    .button(format!("Show “{described}”"))
                    .on_hover_text("Select the item this file describes.")
                    .clicked()
                {
                    self.reveal_entry(*entry_id, ui.ctx());
                }
            }
            AppleDoubleTarget::Root => {
                ui.weak(
                    "This file describes the folder the archive was made from, which is the folder extraction writes into.",
                );
            }
            AppleDoubleTarget::ImplicitFolder => {
                ui.weak(format!(
                    "“{described}” has no entry of its own in the archive, so extraction treats this file as an ordinary file."
                ));
            }
            AppleDoubleTarget::Missing => {
                let _line = ui.label(super::appearance::strong(ui, "No matching item"));
                #[cfg(feature = "native-capture")]
                {
                    self.capture_apple_double.no_matching_item = Some(in_view(ui, _line.rect));
                }
                ui.weak(format!(
                    "Nothing named “{}” is in the archive. Extraction treats this file as an ordinary file.",
                    super::bounded_display(&member.describes)
                ));
            }
            AppleDoubleTarget::Ambiguous { items, members } => {
                if items.len() > 1 {
                    ui.weak(format!(
                        "More than one item is named “{}”, so extraction applies this metadata to none of them and treats this file as an ordinary file.",
                        super::bounded_display(&member.describes)
                    ));
                } else {
                    ui.weak(
                        "Other AppleDouble files describe the same item, so extraction applies none of them and treats each as an ordinary file:",
                    );
                    let document = self.document.clone();
                    for other in members.iter().filter(|other| **other != member.entry_id) {
                        if let Some(entry) = document
                            .as_ref()
                            .and_then(|document| document.entry(*other))
                        {
                            let path = entry.name.display.clone();
                            self.reveal_button(ui, *other, &path);
                        }
                    }
                }
            }
        }
        ui.add_space(6.0);
        self.member_contents(ui, member);
    }

    fn reveal_button(&mut self, ui: &mut egui::Ui, entry: EntryId, path: &str) {
        if ui
            .link(super::bounded_display(path))
            .on_hover_text("Select this file in the list.")
            .clicked()
        {
            self.reveal_entry(entry, ui.ctx());
        }
    }

    /// The metadata of `member` as far as it is read.
    fn member_contents(&mut self, ui: &mut egui::Ui, member: &AppleDoubleMember) {
        let state = self.apple_double.state(member.entry_id);
        let read_label = platform_case("Read Metadata");
        let can_read = self.workspace_idle() && !self.source_changed;
        match (&state, &member.content) {
            (State::Read(inspected), _) => {
                if let AppleDoubleContent::Unreadable { reason } = &member.content {
                    ui.weak(format!(
                        "Extraction treats this file as an ordinary file: {reason}."
                    ));
                }
                self.show_inspection(ui, member, inspected);
            }
            (
                State::Reading {
                    written,
                    discarded,
                    size,
                },
                _,
            ) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.weak(if *written == 0 && *discarded > 0 {
                        format!(
                            "Decoding the files stored before it: {}",
                            super::format_bytes(*discarded)
                        )
                    } else {
                        format!(
                            "Reading metadata… {} of {}",
                            super::format_bytes(*written),
                            super::format_bytes(*size)
                        )
                    });
                });
                if ui.button("Cancel").clicked() {
                    self.apple_double.cancel_by_user();
                }
            }
            (_, AppleDoubleContent::NotAppleDouble) => {
                ui.weak("Its data is not AppleDouble, so it is an ordinary file.");
            }
            (_, AppleDoubleContent::TooLarge) => {
                ui.label("Larger than 32 MiB, more than macOS metadata takes, so it is an ordinary file.");
                ui.weak(if self.uses_inspector_tabs() {
                    "The Hex tab shows its bytes."
                } else {
                    "The preview shows its bytes."
                });
            }
            (State::Failed { locked: true, .. }, _) | (_, AppleDoubleContent::Locked) => {
                ui.label("Encrypted.");
                ui.weak("Enter the archive's password to read its metadata.");
                let label = platform_case("Enter Password…");
                if ui
                    .add_enabled(
                        !self.password_pending() && can_read,
                        egui::Button::new(label),
                    )
                    .clicked()
                    && let Some(document) = self.document.clone()
                {
                    self.ask_password(
                        super::password_prompt::Purpose::Unlock {
                            document,
                            entry: Some(member.entry_id),
                            resume: super::password_prompt::Resume::AppleDouble(member.entry_id),
                        },
                        None,
                    );
                }
            }
            (State::Failed { reason, .. }, _) => {
                ui.label("The metadata could not be read.");
                ui.weak(super::escape_display(reason));
                if ui
                    .add_enabled(can_read, egui::Button::new(platform_case("Try Again")))
                    .clicked()
                {
                    self.start_apple_double_read(member, true, ui.ctx());
                }
            }
            (State::Unread | State::Waiting | State::Canceled, content) => {
                if let AppleDoubleContent::Metadata { summary } = content {
                    ui.label(summary_text(summary));
                }
                if matches!(state, State::Canceled) {
                    ui.weak("Reading was canceled.");
                } else if matches!(state, State::Waiting) {
                    let size = self
                        .document
                        .as_ref()
                        .and_then(|document| document.snapshot.entry(member.entry_id))
                        .map_or(0, |entry| entry.size);
                    ui.weak(format!(
                        "Reading this file ({}) takes longer than an automatic read.",
                        super::format_bytes(size)
                    ));
                }
                if !matches!(state, State::Unread)
                    && ui
                        .add_enabled(can_read, egui::Button::new(read_label))
                        .clicked()
                {
                    self.start_apple_double_read(member, true, ui.ctx());
                }
            }
        }
    }

    /// The groups of an AppleDouble file that was read.
    fn show_inspection(
        &mut self,
        ui: &mut egui::Ui,
        member: &AppleDoubleMember,
        inspected: &Arc<Inspected>,
    ) {
        let inspection = &inspected.inspection;
        let id = member.entry_id;
        if !inspection.apple_double {
            ui.weak("Its data is not AppleDouble, so it is an ordinary file.");
            return;
        }
        let summary = inspection_summary(inspection);
        let _summary = ui.label(&summary);
        #[cfg(feature = "native-capture")]
        {
            if self.capture_reveal_apple_double == Some(0) {
                _summary.scroll_to_me(Some(egui::Align::Center));
            }
            if let Some(frames) = &mut self.capture_reveal_apple_double {
                *frames = frames.saturating_add(1);
            }
            self.capture_apple_double.summary = Some((summary, in_view(ui, _summary.rect)));
        }
        if let Some(reason) = &inspection.not_metadata {
            ui.weak(format!(
                "Extraction treats this file as an ordinary file: {reason}."
            ));
        }
        if let Some(info) = &inspection.finder_info {
            group_heading(ui, &platform_case("Finder Info"));
            let mut menu = None;
            if info.empty {
                let rect = ui.weak("Nothing set").rect;
                menu = menu_requested(ui, rect).map(|anchor| (anchor, None));
            } else {
                for field in &info.fields {
                    let rect = ui
                        .scope(|ui| super::inspector_property(ui, field.name, &field.value))
                        .response
                        .on_hover_text(format!("Bytes: {}", field.raw))
                        .rect;
                    if let Some(anchor) = menu_requested(ui, rect) {
                        menu = Some((anchor, Some(field)));
                    }
                }
            }
            if let Some((anchor, field)) = menu {
                let mut entries = Vec::new();
                if let Some(field) = field {
                    entries.push(copy_item("Copy Name", field.name.to_owned()));
                    entries.push(copy_item("Copy Value", field.value.clone()));
                    entries.push(MenuEntry::Separator);
                }
                entries.push(value_item(
                    "Copy Finder Info",
                    ValueCommand::CopyValue {
                        member: id,
                        part: Part::FinderInfo,
                    },
                ));
                entries.push(value_item(
                    "Export Finder Info…",
                    ValueCommand::Export {
                        member: id,
                        part: Part::FinderInfo,
                    },
                ));
                self.open_context_menu(entries, anchor);
            }
        }
        if !inspection.attributes.is_empty() {
            group_heading(ui, &platform_case("Extended Attributes"));
            for (index, attribute) in inspection.attributes.iter().enumerate() {
                let part = Part::Attribute(index);
                let block = ui
                    .scope(|ui| {
                        ui.add(
                            egui::Label::new(super::appearance::strong(
                                ui,
                                super::bounded_display(&attribute.name),
                            ))
                            .wrap(),
                        );
                        ui.weak(format!(
                            "{} · {}",
                            attribute.value.label(),
                            super::detailed_size(attribute.span.length)
                        ));
                        if let Some(meaning) = &attribute.meaning {
                            ui.add(egui::Label::new(super::bounded_display(meaning)).wrap());
                        }
                        if let Some(reason) = attribute.not_applied {
                            ui.weak(format!("Not set by extraction: {reason}."));
                        }
                    })
                    .response
                    .rect;
                let value = egui::CollapsingHeader::new("Value")
                    .id_salt(("apple_double_value", id, index))
                    .default_open(false)
                    .show(ui, |ui| self.value_view(ui, id, part, inspected));
                let rect = block.union(value.header_response.rect);
                if let Some(anchor) = menu_requested(ui, rect) {
                    self.open_context_menu(
                        vec![
                            copy_item("Copy Name", attribute.name.clone()),
                            value_item("Copy Value", ValueCommand::CopyValue { member: id, part }),
                            MenuEntry::Separator,
                            value_item("Export Value…", ValueCommand::Export { member: id, part }),
                        ],
                        anchor,
                    );
                }
                ui.add_space(4.0);
            }
        }
        if let Some(fork) = inspection.resource_fork {
            group_heading(ui, &platform_case("Resource Fork"));
            let rect = ui
                .scope(|ui| {
                    super::inspector_property(ui, "Size", &super::detailed_size(fork.length))
                })
                .response
                .rect;
            let value = egui::CollapsingHeader::new("Bytes")
                .id_salt(("apple_double_fork", id))
                .default_open(false)
                .show(ui, |ui| {
                    self.value_view(ui, id, Part::ResourceFork, inspected)
                });
            if let Some(anchor) = menu_requested(ui, rect.union(value.header_response.rect)) {
                self.open_context_menu(value_menu(id, Part::ResourceFork), anchor);
            }
        }
        let others: Vec<(usize, &arcforge_core::archive::RecordView)> = inspection
            .records
            .iter()
            .enumerate()
            .filter(|(_, record)| !matches!(record.id, 2 | 9))
            .collect();
        if !others.is_empty() {
            group_heading(ui, &platform_case("Other Records"));
            for (index, record) in others {
                let size = record.span.map_or_else(
                    || "Outside the file".to_owned(),
                    |span| super::detailed_size(span.length),
                );
                let rect = ui
                    .scope(|ui| super::inspector_property(ui, record.label, &size))
                    .response
                    .rect;
                if record.span.is_some()
                    && let Some(anchor) = menu_requested(ui, rect)
                {
                    self.open_context_menu(value_menu(id, Part::Record(index)), anchor);
                }
            }
        }
        if !inspection.problems.is_empty() {
            group_heading(ui, &platform_case("Problems"));
            for problem in &inspection.problems {
                ui.add(egui::Label::new(super::bounded_display(problem)).wrap());
            }
        }
    }

    /// A value: its text, its property list as a tree, or its bytes as hex
    /// rows, a page at a time.
    fn value_view(
        &mut self,
        ui: &mut egui::Ui,
        member: EntryId,
        part: Part,
        inspected: &Inspected,
    ) {
        let inspection = &inspected.inspection;
        let Some(span) = part_span(inspection, part) else {
            return;
        };
        let bytes = span.of(&inspected.bytes);
        let value = match part {
            Part::Attribute(index) => inspection
                .attributes
                .get(index)
                .map(|attribute| &attribute.value),
            _ => None,
        };
        match value {
            Some(ValueView::Empty) => {
                ui.weak("Empty");
            }
            Some(ValueView::Text {
                text,
                nul_terminated,
            }) => {
                self.text_pages(ui, member, part, apple_double_text(&inspected.bytes, *text));
                if *nul_terminated {
                    ui.weak("Ends with a NUL byte, which Copy Value leaves out.");
                }
            }
            Some(ValueView::XmlPlist { text }) => {
                self.text_pages(ui, member, part, apple_double_text(&inspected.bytes, *text));
            }
            Some(ValueView::Shared) => {
                ui.weak(
                    "These bytes are also part of an earlier value, which shows what they hold.",
                );
                self.hex_pages(ui, member, part, bytes);
            }
            Some(ValueView::Plist { root }) => {
                let mut budget = TREE_LIMIT;
                plist_tree(
                    ui,
                    &inspected.bytes,
                    root,
                    None,
                    ui.make_persistent_id(("apple_double_plist", member, part)),
                    0,
                    &mut budget,
                );
                if budget == 0 {
                    ui.weak("More values follow. Copy Value or Export Value… gives all of them.");
                }
            }
            Some(ValueView::Binary { problem }) => {
                if let Some(problem) = problem {
                    ui.weak(format!(
                        "Not read as a property list: {}.",
                        super::bounded_display(problem)
                    ));
                }
                self.hex_pages(ui, member, part, bytes);
            }
            None => self.hex_pages(ui, member, part, bytes),
        }
    }

    fn text_pages(&mut self, ui: &mut egui::Ui, member: EntryId, part: Part, text: &str) {
        let pages = page_bounds(text);
        let page = self.apple_double.page(member, part).min(pages.len() - 1);
        let range = pages[page].clone();
        ui.add(
            egui::Label::new(super::escape_display(&text[range.clone()]))
                .selectable(true)
                .wrap(),
        );
        if pages.len() > 1 {
            self.pager(
                ui,
                member,
                part,
                page,
                pages.len(),
                format!(
                    "Characters {}–{} of {}",
                    text[..range.start].chars().count() + 1,
                    text[..range.end].chars().count(),
                    text.chars().count()
                ),
            );
        }
    }

    fn hex_pages(&mut self, ui: &mut egui::Ui, member: EntryId, part: Part, bytes: &[u8]) {
        if bytes.is_empty() {
            ui.weak("Empty");
            return;
        }
        let pages = bytes.len().div_ceil(HEX_PAGE);
        let page = self.apple_double.page(member, part).min(pages - 1);
        let start = page * HEX_PAGE;
        let shown = &bytes[start..bytes.len().min(start + HEX_PAGE)];
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        let rows = shown.len().div_ceil(16);
        egui::ScrollArea::both()
            .id_salt(("apple_double_hex", member, part, page))
            .max_height(row_height * 12.0)
            .auto_shrink([false, true])
            .show_rows(ui, row_height, rows, |ui, visible| {
                for row in visible {
                    let mut line = String::with_capacity(75);
                    let chunk = &shown[row * 16..shown.len().min(row * 16 + 16)];
                    super::jobs::write_hex_row(&mut line, start / 16 + row, chunk);
                    ui.add(egui::Label::new(egui::RichText::new(line).monospace()).extend());
                }
            });
        if pages > 1 {
            self.pager(
                ui,
                member,
                part,
                page,
                pages,
                format!(
                    "Bytes {}–{} of {}",
                    start,
                    start + shown.len() - 1,
                    super::detailed_size(bytes.len() as u64)
                ),
            );
        }
    }

    #[allow(clippy::too_many_arguments)] // The page, its count and its label.
    fn pager(
        &mut self,
        ui: &mut egui::Ui,
        member: EntryId,
        part: Part,
        page: usize,
        pages: usize,
        label: String,
    ) {
        ui.weak(label);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.apple_double.pages.insert((member, part), page - 1);
            }
            if ui
                .add_enabled(page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                self.apple_double.pages.insert((member, part), page + 1);
            }
        });
    }

    pub(super) fn run_apple_double_command(
        &mut self,
        command: ValueCommand,
        context: &egui::Context,
    ) {
        match command {
            ValueCommand::Copy(text) => context.copy_text(text),
            ValueCommand::CopyValue { member, part } => {
                let Some(inspected) = self.apple_double.read(member) else {
                    return;
                };
                self.apple_double.copy_value(inspected, part, context);
            }
            ValueCommand::Export { member, part } => {
                let (Some(inspected), Some(document)) =
                    (self.apple_double.read(member), self.document.clone())
                else {
                    return;
                };
                let (Some(span), Some(info)) = (
                    part_span(&inspected.inspection, part),
                    document.snapshot.apple_double_member(member),
                ) else {
                    return;
                };
                self.apple_double.export = Some(Export {
                    name: export_name(&info, &inspected.inspection, part),
                    bytes: Arc::clone(&inspected.bytes),
                    span,
                    document: Arc::clone(&document),
                });
                self.native_picker_request = Some(NativePickerPurpose::ExportAppleDoubleValue);
            }
        }
    }

    /// Write the value the save panel was opened for to `path`, on a
    /// thread of its own.
    pub(super) fn export_apple_double_value(&mut self, path: PathBuf, context: &egui::Context) {
        let Some(export) = self.apple_double.export.take() else {
            return;
        };
        let (send, reply) = mpsc::channel();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-apple-double-export".into())
            .spawn(move || {
                let bytes = export.span.of(&export.bytes);
                let name = super::native_path::display(
                    path.file_name()
                        .map_or(path.as_path(), std::path::Path::new),
                );
                let result = write_apple_double_value(&export.document.snapshot, &path, bytes)
                    .map(|()| {
                        format!(
                            "Exported {} to “{name}”.",
                            super::detailed_size(bytes.len() as u64)
                        )
                    })
                    .map_err(|error| format!("The value was not exported: {error}"));
                let _ = send.send(result);
                context.request_repaint();
            });
        match spawned {
            Ok(_) => self.apple_double.exporting = Some(reply),
            Err(error) => self.error = Some(format!("The value was not exported: {error}")),
        }
    }

    /// Select the row of `entry`, opening its folder and clearing a search
    /// that hides it. The inspector follows the selection.
    pub(super) fn reveal_entry(&mut self, entry: EntryId, context: &egui::Context) {
        if self.blocks_selection || !self.workspace_idle() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(item) = document.entry(entry) else {
            return;
        };
        let path = item.name.display.trim_end_matches('/');
        #[cfg(target_os = "macos")]
        if arcforge_core::archive::is_hidden_archive_path(path) {
            self.reveal_hidden_rows();
        }
        let key = if item.is_directory {
            RowKey::Folder(format!("{path}/"))
        } else {
            RowKey::Entry(entry)
        };
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| super::row_key(&document, *row) == key)
        {
            self.select_row_key(&key, egui::Modifiers::NONE, context);
            self.reveal_keyboard_row = Some(index);
            return;
        }
        let parent = path
            .rsplit_once('/')
            .map(|(parent, _)| format!("{parent}/"));
        self.query.clear();
        if self.view_mode == ViewMode::Outline {
            if let Some(parent) = &parent {
                for (offset, character) in parent.char_indices() {
                    if character == '/' {
                        self.expanded_folders.insert(parent[..=offset].to_owned());
                    }
                }
            }
            let inside = self
                .folder
                .as_ref()
                .is_none_or(|folder| path.starts_with(folder.as_str()));
            if inside {
                self.filter(context);
            } else {
                self.navigate(None, context);
            }
        } else if self.folder != parent {
            self.navigate(parent, context);
        } else {
            self.filter(context);
        }
        self.reveal_after_filter = Some(key);
    }

    /// Select the row a reveal waited for, once the list shows it.
    pub(super) fn finish_reveal(&mut self, context: &egui::Context) {
        if self.current.is_some() || !self.workspace_idle() {
            return;
        }
        // A Direct Mode save: list the saved archive in the view it
        // started in, then select the row once the list shows it.
        if std::mem::take(&mut self.direct_refilter) {
            self.filter(context);
            return;
        }
        let Some(key) = self.reveal_after_filter.take() else {
            return;
        };
        #[cfg(target_os = "macos")]
        let extract = std::mem::take(&mut self.extract_revealed);
        let Some(document) = self.document.clone() else {
            return;
        };
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| super::row_key(&document, *row) == key)
        {
            self.select_row_key(&key, egui::Modifiers::NONE, context);
            self.reveal_keyboard_row = Some(index);
            #[cfg(target_os = "macos")]
            if extract {
                self.dispatch_command(WorkspaceCommand::ExtractSelected, context);
            }
        } else {
            #[cfg(target_os = "macos")]
            if extract {
                self.error = Some("The list does not show this file. Use Extract All.".into());
            }
        }
    }

    /// Select the entry, also in another folder, and extract it.
    #[cfg(target_os = "macos")]
    pub(super) fn extract_entry(&mut self, entry: EntryId, context: &egui::Context) {
        self.reveal_after_filter = None;
        self.reveal_entry(entry, context);
        self.extract_revealed = self.reveal_after_filter.is_some();
        if !self.extract_revealed && self.selected == Some(entry) {
            self.dispatch_command(WorkspaceCommand::ExtractSelected, context);
        }
    }
}

/// Whether `rect` is entirely inside the visible part of `ui`.
#[cfg(feature = "native-capture")]
fn in_view(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.clip_rect().contains_rect(rect)
}

fn group_heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(text).font(typography::semibold(typography::INSPECTOR_SECTION)));
    ui.add_space(2.0);
}

/// The point a context menu opens at, when the user asked for one over
/// `rect` this frame.
fn menu_requested(ui: &egui::Ui, rect: egui::Rect) -> Option<egui::Pos2> {
    if !rect.is_positive() || !ui.rect_contains_pointer(rect) {
        return None;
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
    opens.then(|| ui.ctx().pointer_interact_pos().unwrap_or(rect.left_top()))
}

fn copy_item(title: &str, text: String) -> MenuEntry {
    value_item(title, ValueCommand::Copy(text))
}

fn value_item(title: &str, command: ValueCommand) -> MenuEntry {
    super::row_menu::item(title, true, None, MenuCommand::AppleDouble(command))
}

fn value_menu(member: EntryId, part: Part) -> Vec<MenuEntry> {
    vec![
        value_item("Copy Value", ValueCommand::CopyValue { member, part }),
        MenuEntry::Separator,
        value_item("Export Value…", ValueCommand::Export { member, part }),
    ]
}

fn part_span(inspection: &AppleDoubleInspection, part: Part) -> Option<ByteSpan> {
    match part {
        Part::FinderInfo => inspection.finder_info.as_ref().map(|info| info.span),
        Part::Attribute(index) => inspection
            .attributes
            .get(index)
            .map(|attribute| attribute.span),
        Part::ResourceFork => inspection.resource_fork,
        Part::Record(index) => inspection.records.get(index).and_then(|record| record.span),
    }
}

/// The text Copy Value gives for `part`, or `None` for bytes, which are
/// copied as hex rows.
fn part_text(inspected: &Inspected, part: Part) -> Option<String> {
    let Part::Attribute(index) = part else {
        return None;
    };
    match &inspected.inspection.attributes.get(index)?.value {
        ValueView::Empty => Some(String::new()),
        ValueView::Text { text, .. } | ValueView::XmlPlist { text } => {
            Some(apple_double_text(&inspected.bytes, *text).to_owned())
        }
        ValueView::Plist { root } => {
            let mut text = String::new();
            plist_text(&inspected.bytes, root, None, 0, &mut text);
            Some(text)
        }
        ValueView::Shared | ValueView::Binary { .. } => None,
    }
}

/// The file name Export Value… proposes: the item, the part and an
/// extension for its form, with characters file systems refuse replaced.
fn export_name(
    member: &AppleDoubleMember,
    inspection: &AppleDoubleInspection,
    part: Part,
) -> String {
    let item = match base_name(&member.describes) {
        "" => "Folder",
        name => name,
    };
    let (label, extension) = match part {
        Part::FinderInfo => ("Finder info".to_owned(), "bin"),
        Part::Attribute(index) => match inspection.attributes.get(index) {
            Some(attribute) => (
                attribute.name.clone(),
                match attribute.value {
                    ValueView::Text { .. } => "txt",
                    ValueView::Plist { .. } | ValueView::XmlPlist { .. } => "plist",
                    ValueView::Empty | ValueView::Shared | ValueView::Binary { .. } => "bin",
                },
            ),
            None => ("value".to_owned(), "bin"),
        },
        Part::ResourceFork => ("resource fork".to_owned(), "rsrc"),
        Part::Record(index) => (
            inspection
                .records
                .get(index)
                .map_or("record", |record| record.label)
                .to_owned(),
            "bin",
        ),
    };
    format!("{item} {label}.{extension}")
        .chars()
        .map(|character| {
            if character.is_control() || "/\\:*?\"<>|".contains(character) {
                '-'
            } else {
                character
            }
        })
        .collect()
}

/// The kinds and sizes of metadata stored, in one line.
fn inspection_summary(inspection: &AppleDoubleInspection) -> String {
    let mut parts = Vec::new();
    if inspection
        .finder_info
        .as_ref()
        .is_some_and(|info| !info.empty)
    {
        parts.push("Finder info".to_owned());
    }
    match inspection.attributes.len() {
        0 => {}
        1 => parts.push("1 attribute".to_owned()),
        count => parts.push(format!("{count} attributes")),
    }
    if let Some(fork) = inspection.resource_fork {
        parts.push(format!(
            "Resource fork {}",
            super::format_bytes(fork.length)
        ));
    }
    if parts.is_empty() {
        "No metadata set".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// The summary the listing or an earlier check recorded, before the bytes
/// are read here.
fn summary_text(summary: &arcforge_core::archive::AppleDoubleSummary) -> String {
    let mut parts = Vec::new();
    if summary.finder_info {
        parts.push("Finder info".to_owned());
    }
    match summary.attributes.len() {
        0 => {}
        1 => parts.push("1 attribute".to_owned()),
        count => parts.push(format!("{count} attributes")),
    }
    if summary.resource_fork_bytes > 0 {
        parts.push(format!(
            "Resource fork {}",
            super::format_bytes(summary.resource_fork_bytes)
        ));
    }
    if parts.is_empty() {
        "No metadata set".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Where each page of `text` starts and ends, on character boundaries.
fn page_bounds(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut pages = Vec::new();
    let mut start = 0;
    while start < text.len() || pages.is_empty() {
        let mut end = text.len().min(start + TEXT_PAGE);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        pages.push(start..end);
        if end == start {
            break;
        }
        start = end;
    }
    pages
}

/// A property list value that holds no others as text, with at most
/// `data_shown` bytes of a data value; `member` holds those bytes.
fn leaf_text(member: &[u8], value: &PlistValue, data_shown: usize) -> Option<String> {
    Some(match value {
        PlistValue::Null => "null".to_owned(),
        PlistValue::Bool(value) => value.to_string(),
        PlistValue::Integer(value) => value.to_string(),
        PlistValue::Real(value) => value.to_string(),
        PlistValue::Date(seconds) => plist_date(*seconds),
        PlistValue::Data(span) => {
            let bytes = span.of(member);
            let mut shown = String::with_capacity(bytes.len().min(data_shown) * 2);
            for byte in bytes.iter().take(data_shown) {
                shown.push_str(&format!("{byte:02x}"));
            }
            format!(
                "Data, {}: {shown}{}",
                super::detailed_size(bytes.len() as u64),
                if bytes.len() > data_shown { "…" } else { "" }
            )
        }
        PlistValue::String(text) => format!("“{}”", super::escape_display(text)),
        PlistValue::Uid(value) => format!("UID {value}"),
        PlistValue::Array(_) | PlistValue::Dictionary(_) => return None,
    })
}

fn container_label(value: &PlistValue) -> String {
    match value {
        PlistValue::Array(items) => format!("Array ({})", items.len()),
        PlistValue::Dictionary(entries) => format!("Dictionary ({})", entries.len()),
        _ => String::new(),
    }
}

/// A property list read from `member` as an indented tree, at most
/// `budget` values.
fn plist_tree(
    ui: &mut egui::Ui,
    member: &[u8],
    value: &PlistValue,
    key: Option<&str>,
    id: egui::Id,
    depth: usize,
    budget: &mut usize,
) {
    let prefix = key.map_or_else(String::new, |key| {
        format!("{}: ", super::escape_display(key))
    });
    if let Some(text) = leaf_text(member, value, DATA_SHOWN) {
        ui.add(egui::Label::new(format!("{prefix}{text}")).wrap());
        return;
    }
    egui::CollapsingHeader::new(format!("{prefix}{}", container_label(value)))
        .id_salt(id)
        .default_open(depth < 2)
        .show(ui, |ui| {
            let children: Vec<(String, &PlistValue)> = match value {
                PlistValue::Array(items) => items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| (index.to_string(), item))
                    .collect(),
                PlistValue::Dictionary(entries) => entries
                    .iter()
                    .map(|(key, item)| (key.clone(), item))
                    .collect(),
                _ => Vec::new(),
            };
            let keyed = matches!(value, PlistValue::Dictionary(_));
            for (index, (key, child)) in children.into_iter().enumerate() {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                plist_tree(
                    ui,
                    member,
                    child,
                    keyed.then_some(key.as_str()),
                    id.with(index),
                    depth + 1,
                    budget,
                );
            }
        });
}

/// A property list read from `member` as indented text, for Copy Value:
/// every value whole, data values as all of their bytes in hex.
fn plist_text(
    member: &[u8],
    value: &PlistValue,
    key: Option<&str>,
    depth: usize,
    output: &mut String,
) {
    use std::fmt::Write as _;
    let indent = "  ".repeat(depth);
    let prefix = key.map_or_else(String::new, |key| format!("{key}: "));
    match value {
        PlistValue::Array(items) => {
            let _ = writeln!(output, "{indent}{prefix}{}", container_label(value));
            for item in items {
                plist_text(member, item, None, depth + 1, output);
            }
        }
        PlistValue::Dictionary(entries) => {
            let _ = writeln!(output, "{indent}{prefix}{}", container_label(value));
            for (key, item) in entries {
                plist_text(member, item, Some(key), depth + 1, output);
            }
        }
        PlistValue::String(text) => {
            let _ = writeln!(output, "{indent}{prefix}{text}");
        }
        leaf => {
            let _ = writeln!(
                output,
                "{indent}{prefix}{}",
                leaf_text(member, leaf, usize::MAX).unwrap_or_default()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_break_text_on_character_boundaries() {
        assert_eq!(page_bounds(""), vec![std::ops::Range { start: 0, end: 0 }]);
        assert_eq!(
            page_bounds("short"),
            vec![std::ops::Range { start: 0, end: 5 }]
        );
        let long = "é".repeat(TEXT_PAGE);
        let pages = page_bounds(&long);
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().all(|page| long.is_char_boundary(page.end)));
        assert_eq!(pages.last().unwrap().end, long.len());
    }

    #[test]
    fn copied_property_lists_keep_every_value_and_their_nesting() {
        let root = PlistValue::Dictionary(vec![
            (
                "tags".into(),
                PlistValue::Array(vec![
                    PlistValue::String("Red\n6".into()),
                    PlistValue::Bool(true),
                ]),
            ),
            ("count".into(), PlistValue::Integer(2)),
        ]);
        let mut text = String::new();
        plist_text(&[], &root, None, 0, &mut text);
        assert_eq!(
            text,
            "Dictionary (2)\n  tags: Array (2)\n    Red\n6\n    true\n  count: 2\n"
        );
        // A data value is copied whole, not as the bytes its row shows.
        let member: Vec<u8> = (0..=99).collect();
        let data = PlistValue::Data(ByteSpan {
            offset: 10,
            length: 40,
        });
        let mut text = String::new();
        plist_text(&member, &data, None, 0, &mut text);
        let hex: String = (10..50_u8).map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(text, format!("Data, 40 bytes: {hex}\n"));
        assert!(
            leaf_text(&member, &data, DATA_SHOWN)
                .unwrap()
                .ends_with('…')
        );
    }
}
