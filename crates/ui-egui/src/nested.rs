//! An archive inside another, opened in the same window as one more level
//! of its navigation (#54, `docs/decisions/nested-archives.md`). The open
//! copies the entry on the worker with progress and Cancel; a failure or a
//! cancellation leaves the parent as it was. Back at the child's root,
//! Enclosing Folder and the path bar return to the parent's folder with
//! the entry selected; Forward opens the child again from a new copy.
//! Leaving a level releases its document, and with the last snapshot that
//! reads it, its private copy. Writable ZIP children save to a new file,
//! then stage that file in the exact enclosing entry.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use arcforge_core::archive::nesting::{NestedEntry, NestedOffer, Step, nested_offer};
use arcforge_core::archive::temporary::TemporaryCopy;
use arcforge_core::archive::{
    ArchiveError, ArchivePassword, ArchiveSnapshot, EntryId, EntryKind, FilenamePolicy, OpenFailure,
};

use super::jobs::{PreparedDocument, PreparedPreview, Task, Ticket, ViewMode, ViewRow};
use super::open_choice::DoubleClick;
use super::open_failure::{FailureAction, NestedTarget, OpenFailed};
use super::password_prompt::{Purpose, Resume, Retry};
use super::{
    ArchiveWorkspace, ExtractionDialog, RowKey, archive_label, bounded_display, columns,
    filename_review, listing, native_path, open_file, row_key, temporary_copies, view_status,
};

/// The separator of levels and folders in the path a window shows for an
/// archive inside another, as `info` and the CLI's messages use.
const CHAIN: &str = " › ";

/// What the window keeps of a level while a child covers it, to show it
/// again as it was.
pub(super) struct KeptLevel {
    document: Arc<PreparedDocument>,
    #[cfg(target_os = "macos")]
    scroll_generation: u64,
    #[cfg(target_os = "macos")]
    positions: super::folder_positions::Positions,
    #[cfg(target_os = "macos")]
    visible_rows: std::ops::Range<usize>,
    rows: Vec<ViewRow>,
    selected: Option<EntryId>,
    selected_entries: BTreeSet<EntryId>,
    selected_folders: BTreeSet<String>,
    selected_folder: Option<String>,
    selection_anchor: Option<RowKey>,
    folder: Option<String>,
    query: String,
    view_mode: ViewMode,
    list_order: columns::Order,
    expanded_folders: BTreeSet<String>,
    inspector_tab: u8,
    /// The selected entry's preview, shown again as it was.
    preview: Option<PreparedPreview>,
    preview_hex: bool,
    preview_show_image: bool,
    preview_pages: [usize; 2],
    policy: FilenamePolicy,
    document_token: u64,
    source_changed: bool,
    show_search: bool,
}

/// What the worker needs to stage the saved child and refresh its parent.
pub(super) struct NestedSaveParent {
    document: Arc<PreparedDocument>,
    entry: EntryId,
    query: String,
    folder: Option<String>,
    mode: ViewMode,
    expanded_folders: BTreeSet<String>,
    order: columns::Order,
}

impl NestedSaveParent {
    pub(super) fn stage(
        &self,
        saved: &arcforge_core::archive::nesting::SavedNestedArchive,
    ) -> Result<(Arc<PreparedDocument>, Vec<ViewRow>), ArchiveError> {
        // The child has been published. Finish the in-memory handoff even
        // when Stop raced the commit.
        let cancel = arcforge_core::archive::CancellationToken::new();
        let source = &self.document.source;
        let mut edits = self.document.edits.clone();
        let mut staged = arcforge_core::archive::nesting::stage_nested_replacement(
            source,
            saved,
            edits.changes(),
            &cancel,
        )?;
        let replacement = staged
            .replaced
            .remove(&self.entry)
            .ok_or(ArchiveError::SourceChanged)?;
        edits.replace_input(self.entry, replacement);
        let mut parent = PreparedDocument::with_edits(Arc::clone(source), edits, &cancel)?;
        parent.filename_preferences = self.document.filename_preferences.clone();
        parent.agree_memory(self.document.agreed_memory());
        let mut rows = parent.view_rows_with(
            &self.query,
            self.folder.as_deref(),
            self.mode,
            &self.expanded_folders,
            self.order.filter(false),
            &cancel,
        )?;
        columns::sort_rows(&parent, &mut rows, self.order, &cancel);
        Ok((Arc::new(parent), rows))
    }
}

/// The name the window shows for a snapshot: the file's, or for an
/// archive inside another, the name of the entry it was opened from.
pub(super) fn level_label(snapshot: &ArchiveSnapshot) -> String {
    let entry = snapshot
        .location
        .as_ref()
        .filter(|location| location.is_nested())
        .and_then(|location| location.current())
        .and_then(|layer| layer.entry.as_ref());
    match entry {
        Some(entry) => bounded_display(file_name(&entry.name)),
        None => archive_label(snapshot.path()),
    }
}

/// How reports name a snapshot: the file's name, or for an archive inside
/// another, the whole chain, as "outer.zip › docs/inner.zip".
pub(super) fn chain_label(snapshot: &ArchiveSnapshot) -> String {
    #[cfg(target_os = "macos")]
    if snapshot.inside_encrypted_layer() {
        return format!("{}{CHAIN}Private archive", archive_label(snapshot.path()));
    }
    match &snapshot.location {
        Some(location) if location.is_nested() => bounded_display(&location.nesting_path(CHAIN)),
        _ => archive_label(snapshot.path()),
    }
}

/// The path whose name an extraction folder is proposed from: the file's,
/// or beside it, the entry an archive inside another came from, with a name
/// that this system can hold.
pub(super) fn extraction_name(snapshot: &ArchiveSnapshot) -> std::path::PathBuf {
    let path = snapshot.path();
    let entry = snapshot
        .location
        .as_ref()
        .filter(|location| location.is_nested())
        .and_then(|location| location.current())
        .and_then(|layer| layer.entry.as_ref())
        .map(|entry| file_name(&entry.name));
    match entry {
        Some(name) if !matches!(name, "" | "." | "..") => {
            let name = name.replace(char::is_control, "_");
            path.with_file_name(arcforge_core::archive::local_file_name(&name))
        }
        _ => path.to_owned(),
    }
}

/// One component of the path a window shows: a label and the level and
/// folder a click on it shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PathItem {
    pub label: String,
    pub depth: usize,
    pub folder: Option<String>,
}

/// The components of a folder path, each with the folder it names.
fn folder_items(
    folder: Option<&str>,
    depth: usize,
    limit: usize,
) -> impl Iterator<Item = PathItem> + '_ {
    let folder = folder.unwrap_or_default().trim_end_matches('/');
    folder
        .match_indices('/')
        .map(|(index, _)| index)
        .chain((!folder.is_empty()).then_some(folder.len()))
        .take(limit)
        .scan(0, move |start, end| {
            let label = bounded_display(&folder[*start..end]);
            *start = end + 1;
            Some(PathItem {
                label,
                depth,
                folder: Some(format!("{}/", &folder[..end])),
            })
        })
}

impl ArchiveWorkspace {
    /// The original document even while a nested archive is in view.
    pub(super) fn outermost_document(&self) -> Option<&PreparedDocument> {
        self.levels
            .outer()
            .first()
            .map(|outer| outer.kept.document.as_ref())
            .or(self.document.as_deref())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn parent_archive_label(&self) -> Option<String> {
        let parent = self.levels.outer().last()?;
        Some(level_label(&parent.kept.document.snapshot))
    }

    pub(super) fn nested_save_parent(&self) -> Option<NestedSaveParent> {
        let outer = self.levels.outer().last()?;
        let kept = &outer.kept;
        Some(NestedSaveParent {
            document: Arc::clone(&kept.document),
            entry: outer.child.entry_id,
            query: kept.query.clone(),
            folder: kept.folder.clone(),
            mode: kept.view_mode,
            expanded_folders: kept.expanded_folders.clone(),
            order: kept.list_order,
        })
    }

    pub(super) fn apply_nested_save(
        &mut self,
        path: &Path,
        report: &arcforge_core::archive::EditReport,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), ArchiveError>,
    ) {
        // A pending Close/Open must not discard the newly staged parent.
        self.transition = None;
        let saved = native_path::bounded(path);
        self.status = format!("Saved the child copy to {saved}.");
        let (document, rows) = match view {
            Ok(view) => view,
            Err(error) => {
                self.source_changed |= error == ArchiveError::SourceChanged;
                self.error = Some(format!(
                    "Could not update the enclosing archive. The saved copy is at {saved}. {}",
                    native_path::archive_error(&error)
                ));
                return;
            }
        };
        let Some(outer) = self.levels.outer_mut().last_mut() else {
            return;
        };
        outer.kept.document = document;
        outer.kept.rows = rows;
        outer.kept.preview = None;
        self.comment_draft = None;
        if self.restore_levels(1, None) {
            self.status = format!(
                "Saved the child copy to {saved}. Save this archive to keep the staged replacement."
            );
        }
        self.error = (!report.post_commit_warnings.is_empty())
            .then(|| super::escape_display(&report.post_commit_warnings.join(" ")));
    }

    /// The path of the levels behind the current one, outermost first: each
    /// archive and the folders that hold the next one.
    pub(super) fn outer_path_items(&self, limit: usize) -> Vec<PathItem> {
        let mut items = Vec::new();
        for (depth, outer) in self.levels.outer().iter().enumerate() {
            items.push(PathItem {
                label: level_label(&outer.kept.document.snapshot),
                depth,
                folder: None,
            });
            items.extend(folder_items(outer.child.folder().as_deref(), depth, limit));
        }
        items
    }

    /// Every component of the path bar: the selected file, its folders, an
    /// archive inside it and its folders, down to the focused folder of
    /// the current level; and the focused file, which is not a place.
    pub(super) fn path_items(&self, limit: usize) -> Option<(Vec<PathItem>, Option<String>)> {
        let document = self.document.as_ref()?;
        let (folder, leaf) = self.archive_path_focus();
        let depth = self.levels.depth();
        let mut items = self.outer_path_items(limit);
        items.push(PathItem {
            label: level_label(&document.snapshot),
            depth,
            folder: None,
        });
        items.extend(folder_items(folder, depth, limit));
        Some((items, leaf.map(bounded_display)))
    }

    /// The window title on Windows and Linux: the archives from the
    /// innermost out, then ArcForge, with `*` while edits are staged.
    pub(super) fn chain_title(&self, document: &PreparedDocument, separator: &str) -> String {
        let mut title = String::new();
        if self.has_unsaved_changes() {
            title.push('*');
        }
        title.push_str(&level_label(&document.snapshot));
        for outer in self.levels.outer().iter().rev() {
            title.push_str(separator);
            title.push_str(&level_label(&outer.kept.document.snapshot));
        }
        title.push_str(separator);
        title.push_str("ArcForge");
        title
    }

    /// The macOS window subtitle for an archive inside another: where it
    /// is, as "in outer.zip › docs". Empty for a file.
    pub(super) fn chain_subtitle(&self) -> String {
        if !self.levels.is_nested() {
            return String::new();
        }
        let path: Vec<_> = self
            .outer_path_items(usize::MAX)
            .into_iter()
            .map(|item| item.label)
            .collect();
        format!("in {}", path.join(CHAIN))
    }

    /// Whether and how the selected entry `entry` can open as an archive
    /// in this window now.
    pub(super) fn archive_offer(&self, entry: EntryId) -> NestedOffer {
        let Some(document) = &self.document else {
            return NestedOffer::Unavailable("No archive is open.".into());
        };
        if self.source_changed {
            return NestedOffer::Unavailable(format!(
                "“{}” changed on disk. Open it again first.",
                level_label(&document.snapshot)
            ));
        }
        // The child is copied from the saved archive, and a staged change
        // may replace or move the very entry.
        if self.has_unsaved_changes() {
            return NestedOffer::Unavailable(
                "Save or revert the staged changes first: an archive inside this one opens from the saved file."
                    .into(),
            );
        }
        self.offer_by_name(&document.snapshot, entry)
    }

    /// What the archive offers for `entry`. A file that Settings lists as a
    /// document is offered by its content, under Open as Archive.
    pub(super) fn offer_by_name(&self, snapshot: &ArchiveSnapshot, entry: EntryId) -> NestedOffer {
        match nested_offer(snapshot, entry) {
            NestedOffer::ByName
                if snapshot
                    .entry(entry)
                    .is_some_and(|record| self.is_document(Path::new(&record.name.display))) =>
            {
                NestedOffer::ByContent
            }
            offer => offer,
        }
    }

    /// The single selected file, which Go > Open opens as a double-click
    /// does.
    pub(super) fn selected_file_to_open(&self) -> Option<EntryId> {
        if self.selection_count() != 1 || !self.selected_folders.is_empty() {
            return None;
        }
        let entry = *self.selected_entries.first()?;
        self.document
            .as_ref()?
            .entry(entry)
            .filter(|record| !record.is_directory && record.kind == EntryKind::File)?;
        // The menu item is off where a double-click would only say why the
        // archive cannot open here now.
        (self.double_click(entry) != DoubleClick::Window || self.archive_offer(entry).available())
            .then_some(entry)
    }

    /// Open `entry` as an archive in this window, as the user asked: the
    /// row menu, or a double-click or Go > Open on an archive's name.
    pub(super) fn open_entry_as_archive(&mut self, entry: EntryId, context: &egui::Context) {
        if !self.workspace_idle() || self.blocks_selection {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(entry) = NestedEntry::new(&document.snapshot, entry, None) else {
            return;
        };
        if let NestedOffer::Unavailable(reason) = self.archive_offer(entry.entry_id) {
            self.status = format!("“{}” was not opened.", bounded_display(entry.file_name()));
            self.error = Some(bounded_display(&reason));
            return;
        }
        self.open_child(document, entry, context);
    }

    /// Open `entry` of `document`, asking first for the parent's password
    /// when the entry is encrypted and the session has none.
    fn open_child(
        &mut self,
        document: Arc<PreparedDocument>,
        entry: NestedEntry,
        context: &egui::Context,
    ) {
        if super::password_prompt::needed_for(&document, entry.entry_id) {
            self.ask_password(
                Purpose::Unlock {
                    document,
                    entry: Some(entry.entry_id),
                    resume: Resume::OpenNested(entry),
                },
                None,
            );
            return;
        }
        self.submit_nested_open(document, entry, None, None, context);
    }

    /// Copy and open `entry` of `parent` on the worker. The parent stays on
    /// screen, its rows held still, until the child opens or does not. The
    /// copy takes the memory agreed for the parent; the child's open takes
    /// `child_memory`, what the user agreed to for the child.
    pub(super) fn submit_nested_open(
        &mut self,
        parent: Arc<PreparedDocument>,
        entry: NestedEntry,
        password: Option<ArchivePassword>,
        child_memory: Option<u64>,
        context: &egui::Context,
    ) {
        self.submit_child(parent, entry, (password, child_memory, None), context);
    }

    /// [`Self::submit_nested_open`] from a copy of the entry that was made
    /// for another program (#1057).
    pub(super) fn submit_nested_copy(
        &mut self,
        parent: Arc<PreparedDocument>,
        entry: NestedEntry,
        copy: TemporaryCopy,
        context: &egui::Context,
    ) {
        self.submit_child(parent, entry, (None, None, Some(copy)), context);
    }

    fn submit_child(
        &mut self,
        parent: Arc<PreparedDocument>,
        entry: NestedEntry,
        (password, child_memory, copied): (
            Option<ArchivePassword>,
            Option<u64>,
            Option<TemporaryCopy>,
        ),
        context: &egui::Context,
    ) {
        // Forward opens a child where it was left.
        let folder = self
            .levels
            .ahead()
            .filter(|revisit| revisit.entry.opens_alike(&entry))
            .and_then(|revisit| revisit.history.current().map(str::to_owned));
        let status = format!("Opening “{}”…", bounded_display(entry.file_name()));
        let before = self.request;
        self.submit(
            Task::OpenNested {
                parent,
                entry: entry.clone(),
                preferences: self.filename_preferences_path.clone(),
                mode: self.view_mode,
                folder,
                password,
                child_memory,
                copied: copied.map(super::open_choice::HeldCopy::new),
            },
            true,
            &status,
            context,
        );
        if let Some(ticket) = self.current.filter(|ticket| ticket.request != before) {
            self.nested_opening = Some((ticket, entry));
        }
    }

    /// While an entry opens as an archive, a command the window refuses
    /// says to wait or stop; the controls that are dimmed meanwhile stay
    /// silent. False when no entry is opening.
    pub(super) fn refuse_during_nested_open(&mut self) -> bool {
        let Some((_, entry)) = &self.nested_opening else {
            return false;
        };
        self.error = Some(format!(
            "Wait for “{}” to open, or request cancellation.",
            bounded_display(entry.file_name())
        ));
        true
    }

    /// The nested open with this ticket ended: the entry it opened.
    pub(super) fn end_nested_open(&mut self, ticket: Ticket) -> Option<NestedEntry> {
        self.nested_opening
            .take_if(|(opening, _)| *opening == ticket)
            .map(|(_, entry)| entry)
    }

    /// The nested open stopped with `error` before the child opened: the
    /// parent stays as it was, and its copy is gone with the job.
    pub(super) fn nested_open_failed(&mut self, entry: &NestedEntry, error: &ArchiveError) {
        self.source_changed |= *error == ArchiveError::SourceChanged;
        if let Some(document) = &self.document {
            self.policy = document.snapshot.policy.clone();
        }
        self.restore_filter();
        self.status = format!("“{}” was not opened.", bounded_display(entry.file_name()));
        self.error = (*error != ArchiveError::Cancelled).then(|| native_path::archive_error(error));
    }

    /// Stop was chosen during a nested open: the parent stays as it was.
    pub(super) fn cancel_nested_open(&mut self) -> bool {
        let Some((_, entry)) = self.nested_opening.take() else {
            return false;
        };
        self.cancel_worker();
        if let Some(document) = &self.document {
            self.policy = document.snapshot.policy.clone();
        }
        self.restore_filter();
        self.status = format!("“{}” was not opened.", bounded_display(entry.file_name()));
        self.error = None;
        true
    }

    /// The child opened: the parent goes behind it, kept as it is, and the
    /// child is the window's document, at its root or where Forward left
    /// it.
    pub(super) fn enter_level(
        &mut self,
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        entry: NestedEntry,
        folder: Option<String>,
        mode: ViewMode,
    ) {
        let Some(parent) = self.document.take() else {
            return;
        };
        let Some(generation) = self.generation.checked_add(1) else {
            self.document = Some(parent);
            self.error = Some("Document generation limit reached; restart the application.".into());
            return;
        };
        let _ = self.take_inline_rename();
        // An archive inside another is read-only; Direct Mode ends with
        // the level it was on (#102).
        self.end_direct_mode();
        let kept = KeptLevel {
            document: parent,
            #[cfg(target_os = "macos")]
            scroll_generation: self.contents_view_generation,
            #[cfg(target_os = "macos")]
            positions: std::mem::take(&mut self.positions),
            #[cfg(target_os = "macos")]
            visible_rows: self.visible_rows.clone(),
            rows: std::mem::take(&mut self.rows),
            selected: self.selected,
            selected_entries: std::mem::take(&mut self.selected_entries),
            selected_folders: std::mem::take(&mut self.selected_folders),
            selected_folder: self.selected_folder.take(),
            selection_anchor: self.selection_anchor.take(),
            folder: self.applied_folder.clone(),
            query: self.applied_query.clone(),
            view_mode: self.applied_view_mode,
            list_order: self.applied_list_order,
            expanded_folders: self.applied_expanded_folders.clone(),
            inspector_tab: self.inspector_tab,
            preview: self.preview.take(),
            preview_hex: self.preview_hex,
            preview_show_image: self.preview_show_image,
            preview_pages: self.preview_pages,
            policy: self.policy.clone(),
            document_token: self.document_token,
            source_changed: self.source_changed,
            show_search: self.show_search,
        };
        let history = std::mem::take(&mut self.history);
        let mut history = self.levels.enter(history, kept, entry);
        history.settle(&folder);
        // The child is a document of its own: jobs and copies of the
        // parent's generation and token do not apply to it.
        self.generation = generation;
        self.request = 0;
        self.document_token = self.next_document_token();
        self.clear_selection();
        self.clear_level_state();
        self.policy = document.snapshot.policy.clone();
        let status = view_status(rows.len(), document.totals.entries as usize, false);
        self.status = if document
            .snapshot
            .capabilities()
            .supports(arcforge_core::archive::ArchiveCapability::SaveCopy)
        {
            status
        } else {
            format!("{status} · Read-only")
        };
        self.document = Some(document);
        self.rows = rows;
        self.applied_list_order = self.list_order;
        self.query.clear();
        self.applied_query.clear();
        self.show_search = false;
        self.folder.clone_from(&folder);
        self.applied_folder = folder;
        self.view_mode = mode;
        self.applied_view_mode = mode;
        self.show_changes = false;
        self.applied_show_changes = false;
        self.expanded_folders.clear();
        self.applied_expanded_folders.clear();
        self.history = history;
        self.source_changed = false;
        // Its notes are in Info, as a file's are.
        self.error = None;
    }

    /// Per-document views and dialogs that belong to the level on screen.
    fn clear_level_state(&mut self) {
        self.contents_view_generation = self.generation;
        self.visible_rows = 0..0;
        self.reveal_keyboard_row = None;
        self.keyboard_row = None;
        self.extraction = ExtractionDialog::default();
        self.listing = listing::ListingExportState::default();
        self.filename_review = filename_review::FilenameReview::default();
        self.add_review = None;
        self.cleanup_review = None;
        self.comment_draft = None;
        self.created_folder = None;
        self.clear_preview();
        self.forget_password_prompt();
        self.resume_after_unlock = None;
    }

    /// A number no document of this window had before.
    pub(super) fn next_document_token(&mut self) -> u64 {
        self.last_document_token = self.last_document_token.wrapping_add(1);
        self.last_document_token
    }

    /// Leave `count` levels for the one behind them: it shows again as it
    /// was, in the folder that holds the entry, with that entry selected
    /// and in view. The levels left are released, and Forward opens them
    /// again. Refused while a file operation runs; false when nothing was
    /// left.
    pub(super) fn leave_levels(&mut self, count: usize, context: &egui::Context) -> bool {
        if !self.workspace_idle() {
            return false;
        }
        if self.has_unsaved_changes() {
            self.error = Some("Save or revert the changes before leaving this archive.".into());
            return false;
        }
        self.restore_levels(count, Some(context))
    }

    fn restore_levels(&mut self, count: usize, context: Option<&egui::Context>) -> bool {
        if count == 0 || count > self.levels.depth() || !self.next_generation() {
            return false;
        }
        let mut tokens = vec![self.document_token];
        // A change found inside a child is a change to the file.
        let changed = self.source_changed;
        self.document = None;
        self.rows.clear();
        let mut history = std::mem::take(&mut self.history);
        let mut restored = None;
        for step in 0..count {
            let Some(outer) = self.levels.leave(history) else {
                break;
            };
            if step + 1 == count {
                restored = Some(outer);
                break;
            }
            tokens.push(outer.kept.document_token);
            history = outer.history;
        }
        let Some(outer) = restored else {
            return false;
        };
        // Decrypted copies of a level go with it.
        for token in tokens {
            self.release_sensitive_copies(token, temporary_copies::Why::Closed);
        }
        let kept = outer.kept;
        self.clear_level_state();
        self.document_token = kept.document_token;
        #[cfg(target_os = "macos")]
        {
            self.contents_view_generation = kept.scroll_generation;
            self.positions = kept.positions;
        }
        self.policy = kept.policy;
        self.source_changed = kept.source_changed || changed;
        self.show_search = kept.show_search;
        self.inspector_tab = kept.inspector_tab;
        self.selected = kept.selected;
        self.selected_entries = kept.selected_entries;
        self.selected_folders = kept.selected_folders;
        self.selected_staged.clear();
        self.selected_folder = kept.selected_folder;
        self.selection_anchor = kept.selection_anchor;
        self.query.clone_from(&kept.query);
        self.applied_query = kept.query;
        self.folder.clone_from(&kept.folder);
        self.applied_folder = kept.folder;
        self.view_mode = kept.view_mode;
        self.applied_view_mode = kept.view_mode;
        self.applied_list_order = kept.list_order;
        self.expanded_folders.clone_from(&kept.expanded_folders);
        self.applied_expanded_folders = kept.expanded_folders;
        self.show_changes = false;
        self.applied_show_changes = false;
        self.history = outer.history;
        self.status = view_status(
            kept.rows.len(),
            kept.document.totals.entries as usize,
            !self.applied_query.is_empty(),
        );
        let entry = outer.child.entry_id;
        let document = Arc::clone(&kept.document);
        self.document = Some(kept.document);
        self.rows = kept.rows;
        self.error = None;
        // The entry the child came from is selected and shown.
        if !self.selected_entries.contains(&entry) || self.selection_count() != 1 {
            self.selected_entries = BTreeSet::from([entry]);
            self.selected_folders.clear();
            self.selected_folder = None;
            self.selection_anchor = Some(RowKey::Entry(entry));
        }
        self.selected = Some(entry);
        self.reveal_keyboard_row = self
            .rows
            .iter()
            .position(|row| row_key(&document, *row) == RowKey::Entry(entry));
        #[cfg(target_os = "macos")]
        if self
            .reveal_keyboard_row
            .is_some_and(|index| kept.visible_rows.contains(&index))
            || (kept.view_mode == ViewMode::Columns && kept.selected == Some(entry))
        {
            // The parent already showed this row. Let its own scroll
            // areas restore their offsets without a second reveal.
            self.reveal_keyboard_row = None;
        }
        // Its preview shows again as it was; one never read is read as for
        // a selection.
        let preview = kept
            .preview
            .filter(|preview| preview.preview.entry_id == entry);
        let restored = preview.is_some();
        if restored {
            self.preview = preview;
            self.preview_hex = kept.preview_hex;
            self.preview_show_image = kept.preview_show_image;
            self.preview_pages = kept.preview_pages;
        }
        if let Some(context) = context {
            if self.list_order != self.applied_list_order {
                self.filter(context);
            } else if !restored {
                self.preview_selected(context);
            }
        }
        true
    }

    /// Show `folder` of the level `depth` levels from the file: a level
    /// behind the current one is returned to first. The folder that holds
    /// the entry a level was left from is where it returns; another folder
    /// is a new step of its history.
    pub(super) fn go_to_path(
        &mut self,
        depth: usize,
        folder: Option<String>,
        context: &egui::Context,
    ) {
        let current = self.levels.depth();
        if depth > current {
            return;
        }
        if depth < current {
            if !self.leave_levels(current - depth, context) {
                return;
            }
            if self.folder != folder {
                #[cfg(not(target_os = "macos"))]
                self.clear_selection();
                self.navigate(folder, context);
            }
            return;
        }
        self.navigate(folder, context);
    }

    /// Whether the entry this document is can open again from the level
    /// behind it: that level must be as it is on disk. True for a file.
    pub(super) fn can_read_entry_again(&self) -> bool {
        self.levels.outer().last().is_none_or(|outer| {
            !self.source_changed
                && !outer.kept.source_changed
                && !outer.kept.document.edits.is_dirty()
        })
    }

    /// The entry the current document is, when it is inside another archive.
    pub(super) fn nested_target(&self) -> Option<NestedTarget> {
        self.levels.outer().last().map(|outer| NestedTarget {
            parent: Arc::clone(&outer.kept.document),
            entry: outer.child.clone(),
            from_copy: false,
        })
    }

    /// Whether Back or Forward leads anywhere from here.
    pub(super) fn can_step(&self, back: bool) -> bool {
        #[cfg(target_os = "macos")]
        if self.pending_layout.as_ref().is_some_and(|change| {
            self.current == Some(change.ticket) && change.navigation.is_some()
        }) {
            return false;
        }
        if back {
            self.levels.back(&self.history).is_some()
        } else {
            self.levels.forward(&self.history).is_some()
        }
    }

    /// Back or Forward: a folder of this level, the level behind it, or the
    /// child Forward opens again.
    pub(super) fn step_history(&mut self, back: bool, context: &egui::Context) {
        if !self.workspace_idle() {
            return;
        }
        let step = if back {
            self.levels.back(&self.history)
        } else {
            self.levels.forward(&self.history)
        };
        match step {
            Some(Step::Folder) => {
                #[cfg(target_os = "macos")]
                if let Some(folder) = self.history.peek(back) {
                    self.folder = folder.clone();
                    self.filter_and_select(
                        None,
                        context,
                        Some(super::folder_positions::Movement::Step {
                            back,
                            context: context.clone(),
                        }),
                    );
                }
                #[cfg(not(target_os = "macos"))]
                if let Some(folder) = self.history.step(back) {
                    self.folder = folder;
                    self.filter(context);
                }
            }
            Some(Step::Leave) => {
                self.leave_levels(1, context);
            }
            Some(Step::Enter(entry)) => self.reopen_child(entry, context),
            None => {}
        }
    }

    /// Forward into a child that was left, or Open As for one: the same
    /// entry, from a new copy.
    pub(super) fn reopen_child(&mut self, entry: NestedEntry, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        // The same entry, under the name the parent shows now.
        let Some(entry) = entry.found_in(&document.snapshot) else {
            self.levels.visited();
            self.status = format!(
                "“{}” is no longer in this archive.",
                bounded_display(entry.file_name())
            );
            return;
        };
        if let NestedOffer::Unavailable(reason) = self.archive_offer(entry.entry_id) {
            self.status = format!("“{}” was not opened.", bounded_display(entry.file_name()));
            self.error = Some(bounded_display(&reason));
            return;
        }
        self.open_child(document, entry, context);
    }

    /// The document of the file the window shows: the outermost level.
    pub(super) fn file_document(&self) -> Option<Arc<PreparedDocument>> {
        self.levels
            .outer()
            .first()
            .map(|outer| Arc::clone(&outer.kept.document))
            .or_else(|| self.document.clone())
    }

    /// The file was opened again from inside a child, as Reopen does after
    /// a change on disk: every level is left, and Forward opens the chain
    /// again, entry by entry, while the reopened file still holds each
    /// entry under its ID: in the same metadata revision, or under the same
    /// name.
    pub(super) fn leave_for_reopened_file(&mut self) {
        if !self.levels.is_nested() {
            return;
        }
        let mut tokens = vec![self.document_token];
        let mut history = std::mem::take(&mut self.history);
        let mut file_token = self.document_token;
        while let Some(outer) = self.levels.leave(history) {
            history = outer.history;
            file_token = outer.kept.document_token;
            tokens.push(file_token);
        }
        // The file's own copies stay with it, as for a file reopened.
        tokens.pop();
        for token in tokens {
            self.release_sensitive_copies(token, temporary_copies::Why::Closed);
        }
        self.document_token = file_token;
    }

    /// Info's line for an archive opened from one of several entries with
    /// the same name: which one it is.
    pub(super) fn entry_ordinal_row(&self) -> Option<(&'static str, String)> {
        let entry = self.levels.current_entry()?;
        let ordinal = entry.ordinal;
        ordinal.shared().then(|| {
            (
                "Entry",
                format!(
                    "{} of {} named “{}”",
                    ordinal.position,
                    ordinal.count,
                    bounded_display(entry.file_name())
                ),
            )
        })
    }

    /// Enclosing Folder at the root of an archive inside another returns to
    /// the level behind it.
    pub(super) fn leave_at_root(&mut self, context: &egui::Context) -> bool {
        self.folder.is_none() && self.levels.is_nested() && self.leave_levels(1, context)
    }

    /// Another file opens or the window closes: every level behind the
    /// current one goes, with its decrypted copies.
    pub(super) fn release_levels(&mut self) {
        for outer in self.levels.clear() {
            self.release_sensitive_copies(outer.kept.document_token, temporary_copies::Why::Closed);
        }
    }

    /// An entry that did not open as an archive: ask for its password, or
    /// say why with the alert a file gets, naming the entry and its parent.
    pub(super) fn report_nested_failure(&mut self, mut failed: OpenFailed) {
        failed.offer = self.level_offer();
        let Some(nested) = &failed.nested else {
            return;
        };
        let retry = match failed.diagnosis.failure {
            OpenFailure::PasswordRequired { .. } => Some(None),
            OpenFailure::WrongPassword { evidence }
                if failed.password.is_some() || nested.from_copy =>
            {
                Some(Some(Retry::Wrong(evidence)))
            }
            OpenFailure::WrongPassword { .. } => Some(None),
            _ => None,
        };
        if let Some(retry) = retry
            && self.native_passwords.is_some()
        {
            // The entry itself is encrypted in its parent: the parent's
            // password reads it. Otherwise the child's list of files is.
            let purpose = if nested.from_copy {
                Purpose::Unlock {
                    document: Arc::clone(&nested.parent),
                    entry: Some(nested.entry.entry_id),
                    resume: Resume::OpenNested(nested.entry.clone()),
                }
            } else {
                Purpose::OpenNested {
                    parent: Arc::clone(&nested.parent),
                    entry: nested.entry.clone(),
                    generation: failed.generation,
                }
            };
            self.ask_password(purpose, retry);
            return;
        }
        self.status = failed.diagnosis.failure.summary(&nested.quoted_name());
        let asks = !self.failure_actions(&failed).is_empty();
        self.error = (!asks).then(|| failed.error_text());
        if asks
            && !matches!(
                self.open_failure,
                Some(super::open_failure::Pending::Asking { .. })
            )
        {
            self.open_failure = Some(super::open_failure::Pending::Ask(Box::new(failed)));
        }
    }

    /// The answer to the alert about an entry that did not open.
    pub(super) fn answer_nested_failure(
        &mut self,
        failed: &OpenFailed,
        nested: &NestedTarget,
        action: Option<FailureAction>,
        context: &egui::Context,
    ) {
        let name = nested.quoted_name();
        let still_here = failed.generation == self.generation
            && self
                .document
                .as_ref()
                .is_some_and(|document| Arc::ptr_eq(document, &nested.parent));
        if action.is_some() && !still_here {
            self.status = format!("“{name}” was not opened: the window shows another archive.");
            return;
        }
        if action.is_some() && !self.workspace_idle() {
            self.status = format!("“{name}” was not opened: wait for the current task to finish.");
            return;
        }
        match action {
            Some(FailureAction::OpenAs { index, .. }) => {
                let Some(id) = failed.open_as_id(index) else {
                    return;
                };
                let entry = NestedEntry {
                    open_as: Some(id),
                    ..nested.entry.clone()
                };
                self.submit_nested_open(Arc::clone(&nested.parent), entry, None, None, context);
            }
            Some(FailureAction::ShowArcForge) => self.show_arcforge_page(),
            Some(FailureAction::ShowLevel { .. }) => {
                if let Some(wanted) = failed.wanted() {
                    self.show_level(wanted);
                }
            }
            Some(FailureAction::OpenAnyway) => {
                let Some(needed) = failed.memory_needed() else {
                    return;
                };
                // The amount goes with the document whose decoder asked
                // for it: the parent's, for a copy that stopped, which then
                // holds for its extraction and for Forward too; otherwise
                // the child's, once it opens.
                let child_memory = if nested.from_copy {
                    nested.parent.agree_memory(Some(needed));
                    None
                } else {
                    Some(needed)
                };
                self.submit_nested_open(
                    Arc::clone(&nested.parent),
                    nested.entry.clone(),
                    failed.password.as_ref().map(ArchivePassword::share),
                    child_memory,
                    context,
                );
            }
            Some(FailureAction::OpenInDefaultApp) => {
                self.open_file_in(
                    nested.entry.entry_id,
                    open_file::OpenTarget::DefaultApp,
                    context,
                );
            }
            _ => {}
        }
    }
}

pub(super) fn file_name(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit_once('/').map_or(path, |(_, file)| file)
}

/// The document of the level `depth` levels from the file, kept behind
/// the current one, for tests that look behind it.
#[cfg(test)]
pub(super) fn kept_document(
    workspace: &ArchiveWorkspace,
    depth: usize,
) -> Option<Arc<PreparedDocument>> {
    workspace
        .levels
        .outer()
        .get(depth)
        .map(|outer| Arc::clone(&outer.kept.document))
}
