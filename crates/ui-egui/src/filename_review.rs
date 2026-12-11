//! Transactional filename decisions in the document workspace.
//!
//! The active document remains untouched until a revision-bound worker preview
//! has been accepted. File choosers continue to belong to the native desktop host.

pub mod native;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use arcforge_core::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, CommentChoice,
    EntryId, FilenameChoice, FilenameDecisionLimits, FilenameDecisionPreview,
    FilenameDecisionScope, FilenameEncoding, NameState, OpenProgressSink, Utf8ConversionPlan,
    apply_filename_decision, forget_filename_policy, load_remembered_filename_policy,
    plan_utf8_conversion_with, preview_filename_decision_with_progress,
    preview_filename_policy_with_progress, reinterpret_with_progress, remember_filename_policy,
};

use super::appearance::ContrastScroll as _;
use super::edits::EditHistory;
use super::jobs::{
    PreparedDocument, ReportProgress, Task, ViewMode, ViewRow, check_cancel, open_progress,
    preparation_sample, work_progress,
};
use super::row_menu::EncodingMenu;
use super::{
    ArchiveWorkspace, ExtractionScope, NativePickerPurpose, RowKey, appearance, encoding_picker,
    keys,
};

/// Status-line actions of the review's progress, matching the status each
/// task starts with.
const REVIEW_ACTION: &str = "Preparing filename changes for review";
const APPLY_ACTION: &str = "Applying the reviewed filenames";

#[derive(Clone, Debug, Default)]
pub(super) struct PreferenceState {
    pub active: bool,
    pub recorded: bool,
    pub diagnostic: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ReviewPurpose {
    #[default]
    Interpretation,
    Conversion,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ReviewScope {
    #[default]
    Archive,
    Selection,
    Entry(EntryId),
}

#[derive(Clone, Default)]
pub(super) struct FilenameSelection {
    pub ids: BTreeSet<EntryId>,
    pub folders: BTreeSet<String>,
}

#[derive(Clone)]
pub(super) struct ReviewView {
    query: String,
    folder: Option<String>,
    mode: ViewMode,
    expanded: BTreeSet<String>,
    /// View > Only Staged Changes was on.
    changed_only: bool,
    selection: FilenameSelection,
}

#[derive(Clone, Debug)]
pub(super) enum PlacementAction {
    OpenFile(EntryId, super::open_file::OpenTarget),
    Extract {
        scope: ExtractionScope,
        keep_name: bool,
    },
}

#[derive(Default)]
pub(super) struct FilenameReview {
    pub open: bool,
    pub purpose: ReviewPurpose,
    pub scope: ReviewScope,
    pub choice: FilenameChoice,
    pub choice_changed: bool,
    pub comment_choice: CommentChoice,
    pub selection: FilenameSelection,
    pub prepared: Option<Arc<PreparedFilenameReview>>,
    pub preparing: bool,
    pub applying: bool,
    pub remember: bool,
    pub needs_preview: bool,
    pub placement: Option<PlacementAction>,
    pub check_placement: bool,
    pub resume_placement: bool,
    #[cfg(feature = "native-capture")]
    pub controls: std::collections::BTreeMap<&'static str, egui::Rect>,
}

pub(super) enum PreparedChange {
    Interpretation(FilenameDecisionPreview),
    Conversion(Utf8ConversionPlan),
}

pub(super) struct PreparedFilenameReview {
    document: Arc<PreparedDocument>,
    selected: BTreeSet<EntryId>,
    comment_choice: CommentChoice,
    pub change: PreparedChange,
}

impl PreparedFilenameReview {
    pub fn can_apply(&self) -> bool {
        match &self.change {
            PreparedChange::Interpretation(preview) => preview.can_apply,
            PreparedChange::Conversion(plan) => !plan.conversions.is_empty(),
        }
    }

    pub fn can_place(&self) -> bool {
        match &self.change {
            PreparedChange::Interpretation(preview) => preview.can_place,
            PreparedChange::Conversion(_) => true,
        }
    }
}

pub(super) enum FilenameTask {
    Preview {
        document: Arc<PreparedDocument>,
        purpose: ReviewPurpose,
        scope: ReviewScope,
        selection: FilenameSelection,
        choice: FilenameChoice,
        use_current_policy: bool,
        comment_choice: CommentChoice,
    },
    Apply {
        prepared: Arc<PreparedFilenameReview>,
        remember_at: Option<PathBuf>,
        view: ReviewView,
    },
    Forget {
        document: Arc<PreparedDocument>,
        path: PathBuf,
    },
    Placement {
        document: Arc<PreparedDocument>,
        selection: FilenameSelection,
        all: bool,
    },
}

pub(super) enum FilenameCompleted {
    Preview(Arc<PreparedFilenameReview>),
    Applied {
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        folder: Option<String>,
        expanded: BTreeSet<String>,
        selection: FilenameSelection,
        converted: bool,
        /// The rows are the staged-changes list.
        changed_only: bool,
    },
    Forgot(Arc<PreparedDocument>),
    Placement {
        selected: BTreeSet<EntryId>,
        unresolved: bool,
    },
}

/// Why filename choices for `document` stay in the session, if they do:
/// those of an encrypted archive, and of one read from inside an encrypted
/// archive, which was decrypted to reach it (#54), are never written to
/// the preferences file.
fn session_only(document: &PreparedDocument) -> Option<&'static str> {
    if document.snapshot.inside_encrypted_layer() {
        Some("Inside an encrypted archive: session only")
    } else if document.properties.archive.encrypted_entries != 0
        || document.properties.header_encrypted == Some(true)
    {
        Some("Encrypted archive: session only")
    } else {
        None
    }
}

/// The paths in `after` of those `folders` of `before` that still exist. The
/// entries are the same, but another encoding can rename a folder, and can
/// split it when it changes only some of the names in it.
fn renamed_folders(
    before: &PreparedDocument,
    after: &PreparedDocument,
    folders: &BTreeSet<String>,
    cancel: &CancellationToken,
) -> Result<BTreeMap<String, BTreeSet<String>>, ArchiveError> {
    let mut renamed = BTreeMap::<String, BTreeSet<String>>::new();
    if folders.is_empty() {
        return Ok(renamed);
    }
    let path = |entry: &ArchiveEntry| {
        let name = entry.name.display.trim_end_matches('/');
        format!("{name}{}", if entry.is_directory { "/" } else { "" })
    };
    for entry in &before.snapshot.entries {
        check_cancel(cancel)?;
        let Some(new) = after.entry(entry.id) else {
            continue;
        };
        let (old, new) = (path(entry), path(new));
        for ((from, _), (to, _)) in old.match_indices('/').zip(new.match_indices('/')) {
            if folders.contains(&old[..=from]) {
                let names = renamed.entry(old[..=from].into()).or_default();
                names.insert(new[..=to].into());
            }
        }
    }
    // A new empty folder has no entry in the archive.
    for folder in folders {
        renamed
            .entry(folder.clone())
            .or_insert_with(|| BTreeSet::from([folder.clone()]));
    }
    for names in renamed.values_mut() {
        names.retain(|name| after.folders.binary_search(name).is_ok());
    }
    Ok(renamed)
}

fn now_seconds() -> Result<u64, ArchiveError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|error| ArchiveError::Io(format!("cannot read preference timestamp: {error}")))
}

pub(super) fn load_preferences(
    snapshot: ArchiveSnapshot,
    path: Option<&Path>,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<PreparedDocument, ArchiveError> {
    let mut preferences = PreferenceState::default();
    let mut snapshot = snapshot;
    if let Some(path) = path {
        let loaded = load_remembered_filename_policy(path, &snapshot, now_seconds()?, cancel);
        preferences.diagnostic = loaded.diagnostic;
        if let Some(policy) = loaded.policy {
            // The names are read again, so their count starts again.
            snapshot = reinterpret_with_progress(&snapshot, &policy, cancel, progress)?;
            preferences.active = true;
            preferences.recorded = true;
        }
    }
    progress.report_now(preparation_sample(0, snapshot.entries.len()));
    let mut document = PreparedDocument::with_edits_progress(
        Arc::new(snapshot),
        EditHistory::default(),
        cancel,
        progress,
    )?;
    document.filename_preferences = preferences;
    Ok(document)
}

impl FilenameTask {
    pub fn exclusive(&self) -> bool {
        matches!(self, Self::Apply { .. } | Self::Forget { .. })
    }

    /// Run the task. A review and its apply are work the user started and
    /// can stop, so they have no entry, size, read or time limit and report
    /// their progress.
    pub fn execute(
        &self,
        cancel: &CancellationToken,
        progress: &ReportProgress,
    ) -> Result<FilenameCompleted, ArchiveError> {
        match self {
            Self::Preview {
                document,
                purpose,
                scope,
                selection,
                choice,
                use_current_policy,
                comment_choice,
            } => {
                let selected = match scope {
                    ReviewScope::Archive => BTreeSet::new(),
                    ReviewScope::Selection => {
                        let selected = document.expand_selection(
                            selection.ids.clone(),
                            selection.folders.clone(),
                            cancel,
                        )?;
                        if selected.is_empty() {
                            return Err(ArchiveError::Unsupported(
                                "Select entries or a folder to review their filenames.".into(),
                            ));
                        }
                        selected
                    }
                    ReviewScope::Entry(id) => BTreeSet::from([*id]),
                };
                let change = match purpose {
                    ReviewPurpose::Interpretation => {
                        let scope = if *scope == ReviewScope::Archive {
                            FilenameDecisionScope::Archive
                        } else {
                            FilenameDecisionScope::Entries(selected.clone())
                        };
                        let sink = work_progress(progress, REVIEW_ACTION);
                        PreparedChange::Interpretation(if *use_current_policy {
                            preview_filename_policy_with_progress(
                                &document.source,
                                document.edits.changes(),
                                &scope,
                                &document.source.policy,
                                &FilenameDecisionLimits::user_started(),
                                cancel,
                                &sink,
                            )?
                        } else {
                            preview_filename_decision_with_progress(
                                &document.source,
                                document.edits.changes(),
                                &scope,
                                *choice,
                                &FilenameDecisionLimits::user_started(),
                                cancel,
                                &sink,
                            )?
                        })
                    }
                    ReviewPurpose::Conversion => {
                        PreparedChange::Conversion(plan_utf8_conversion_with(
                            &document.source,
                            document.edits.changes(),
                            &selected,
                            *comment_choice,
                            &ArchiveLimits::user_started(),
                            cancel,
                            &work_progress(progress, REVIEW_ACTION),
                        )?)
                    }
                };
                check_cancel(cancel)?;
                Ok(FilenameCompleted::Preview(Arc::new(
                    PreparedFilenameReview {
                        document: document.clone(),
                        selected,
                        comment_choice: *comment_choice,
                        change,
                    },
                )))
            }
            Self::Apply {
                prepared,
                remember_at,
                view,
            } => {
                if !prepared.can_apply() {
                    return Err(ArchiveError::Unsupported(
                        "Resolve the reported filename problems before applying.".into(),
                    ));
                }
                let document = &prepared.document;
                let mut edits = document.edits.clone();
                let (source, converted) = match &prepared.change {
                    PreparedChange::Interpretation(preview) => (
                        apply_filename_decision(
                            &document.source,
                            edits.changes(),
                            preview,
                            // Apply is the user's; only the decision's own
                            // limits bound it.
                            &ArchiveLimits::user_started(),
                            cancel,
                        )?,
                        false,
                    ),
                    PreparedChange::Conversion(preview) => {
                        let fresh = plan_utf8_conversion_with(
                            &document.source,
                            edits.changes(),
                            &prepared.selected,
                            prepared.comment_choice,
                            &ArchiveLimits::user_started(),
                            cancel,
                            &work_progress(progress, APPLY_ACTION),
                        )?;
                        if fresh.conversions != preview.conversions {
                            return Err(ArchiveError::SourceChanged);
                        }
                        edits.convert(fresh.conversions)?;
                        (document.source.clone(), true)
                    }
                };
                let preparation = open_progress(progress);
                preparation.report_now(preparation_sample(0, source.entries.len()));
                let mut updated =
                    PreparedDocument::with_edits_progress(source, edits, cancel, &preparation)?;
                updated.filename_preferences = document.filename_preferences.clone();
                updated.agree_memory(document.agreed_memory());
                if updated.source.policy != document.source.policy {
                    updated.filename_preferences.active = false;
                }
                let mut shown = view.selection.folders.clone();
                shown.extend(view.expanded.iter().chain(&view.folder).cloned());
                let renamed = renamed_folders(document, &updated, &shown, cancel)?;
                let under_new_names = |folders: &BTreeSet<String>| {
                    let names = folders.iter().filter_map(|folder| renamed.get(folder));
                    names.flatten().cloned().collect::<BTreeSet<_>>()
                };
                let mut folder = view.folder.clone();
                if let Some(names) = folder.as_ref().and_then(|folder| renamed.get(folder))
                    && !names.contains(folder.as_deref().unwrap_or_default())
                    && let Some(name) = names.first()
                {
                    folder = Some(name.clone());
                }
                while let Some(current) = &folder {
                    if updated.folders.binary_search(current).is_ok() {
                        break;
                    }
                    folder = current
                        .trim_end_matches('/')
                        .rfind('/')
                        .map(|end| current[..=end].into());
                }
                let expanded = under_new_names(&view.expanded);
                let selection = FilenameSelection {
                    ids: view.selection.ids.clone(),
                    folders: under_new_names(&view.selection.folders),
                };
                let changed_only = view.changed_only && updated.has_row_changes();
                let rows = updated.view_rows_with(
                    &view.query,
                    folder.as_deref(),
                    view.mode,
                    &expanded,
                    changed_only,
                    cancel,
                )?;
                check_cancel(cancel)?;
                if let Some(path) = remember_at {
                    remember_filename_policy(path, &updated.source, now_seconds()?, cancel)
                        .map_err(|error| ArchiveError::Io(error.to_string()))?;
                    updated.filename_preferences = PreferenceState {
                        active: true,
                        recorded: true,
                        diagnostic: None,
                    };
                }
                // A published preference is a completed operation, including a
                // cancellation arriving after its atomic filesystem commit.
                Ok(FilenameCompleted::Applied {
                    document: Arc::new(updated),
                    rows,
                    folder,
                    expanded,
                    selection,
                    converted,
                    changed_only,
                })
            }
            Self::Forget { document, path } => {
                let mut updated = PreparedDocument::with_edits(
                    document.source.clone(),
                    document.edits.clone(),
                    cancel,
                )?;
                forget_filename_policy(path, &document.source, now_seconds()?, cancel)
                    .map_err(|error| ArchiveError::Io(error.to_string()))?;
                updated.filename_preferences = PreferenceState::default();
                updated.agree_memory(document.agreed_memory());
                Ok(FilenameCompleted::Forgot(Arc::new(updated)))
            }
            Self::Placement {
                document,
                selection,
                all,
            } => {
                let selected = if *all {
                    let mut ids = BTreeSet::new();
                    for entry in &document.snapshot.entries {
                        check_cancel(cancel)?;
                        if !document.edits.removed.contains(&entry.id) {
                            ids.insert(entry.id);
                        }
                    }
                    ids
                } else {
                    document.expand_selection(
                        selection.ids.clone(),
                        selection.folders.clone(),
                        cancel,
                    )?
                };
                let mut unresolved = false;
                for &id in &selected {
                    check_cancel(cancel)?;
                    let entry = document.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
                    unresolved |= entry.name.state != NameState::Resolved;
                }
                Ok(FilenameCompleted::Placement {
                    selected,
                    unresolved,
                })
            }
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn begin_filename_review(
        &mut self,
        purpose: ReviewPurpose,
        scope: ReviewScope,
        context: &egui::Context,
    ) {
        if !self.workspace_idle() || self.blocks_selection || self.source_changed {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let choice = match scope {
            ReviewScope::Entry(id) => document.source.policy.choice_for(id),
            _ => document.source.policy.archive,
        };
        self.error = None;
        self.filename_review = FilenameReview {
            open: true,
            purpose,
            scope,
            choice,
            selection: FilenameSelection {
                ids: self.selected_entries.clone(),
                folders: self.selected_folders.clone(),
            },
            needs_preview: true,
            ..FilenameReview::default()
        };
        self.show_settings = false;
        self.finish_inline_rename(context, false);
        self.pump_filename_review(context);
    }

    pub(super) fn preview_filename_choice(
        &mut self,
        scope: ReviewScope,
        choice: FilenameChoice,
        context: &egui::Context,
    ) {
        self.begin_filename_review(ReviewPurpose::Interpretation, scope, context);
        if self.filename_review.open {
            self.filename_review.choice = choice;
            self.filename_review.choice_changed = true;
            self.filename_review.needs_preview = true;
            self.pump_filename_review(context);
        }
    }

    pub(super) fn cancel_filename_review(&mut self) {
        if self.filename_review.applying {
            self.cancel();
            return;
        }
        self.cancel_worker();
        self.filename_review = FilenameReview::default();
        self.error = None;
        self.status =
            "Filename review cancelled; the document and staged changes are unchanged.".into();
    }

    pub(super) fn queue_filename_placement(&mut self, action: PlacementAction) {
        self.filename_review.placement = Some(action);
        self.filename_review.check_placement = true;
    }

    /// A choice from an encoding pop-up menu of Settings or the review. A
    /// menu whose control has changed or closed since it opened does nothing.
    pub(super) fn choose_menu_encoding(
        &mut self,
        menu: EncodingMenu,
        previous: FilenameChoice,
        encoding: Option<FilenameEncoding>,
        context: &egui::Context,
    ) {
        let choice = super::filename_encoding_choice(previous, encoding);
        if choice == previous {
            return;
        }
        let review = &mut self.filename_review;
        let editable = review.open && !review.applying;
        match menu {
            EncodingMenu::SettingsFallback { generation } => {
                if generation == self.generation && self.policy.archive == previous {
                    self.dispatch_command(
                        super::WorkspaceCommand::ReviewSettingsFilenameFallback {
                            generation,
                            choice,
                        },
                        context,
                    );
                    if self.filename_review.open {
                        self.show_settings = false;
                    }
                }
                return;
            }
            EncodingMenu::ReviewFilename
                if editable
                    && review.purpose == ReviewPurpose::Interpretation
                    && review.choice == previous =>
            {
                review.choice = choice;
                review.choice_changed = true;
            }
            EncodingMenu::ReviewComment
                if editable
                    && review.purpose == ReviewPurpose::Conversion
                    && comment_filename_choice(review.comment_choice) == previous =>
            {
                review.comment_choice = CommentChoice {
                    encoding: choice.encoding,
                    recovery: choice.recovery,
                };
            }
            EncodingMenu::ReviewFilename | EncodingMenu::ReviewComment => return,
        }
        self.filename_review.needs_preview = true;
        self.pump_filename_review(context);
    }

    pub(super) fn pump_filename_review(&mut self, context: &egui::Context) {
        if self.filename_review.resume_placement {
            self.filename_review.resume_placement = false;
            if let Some(action) = self.filename_review.placement.take() {
                match action {
                    PlacementAction::OpenFile(entry, target) => {
                        self.open_file_in(entry, target, context)
                    }
                    PlacementAction::Extract { scope, keep_name } => {
                        self.native_picker_request =
                            Some(NativePickerPurpose::ExtractionParent { scope, keep_name });
                    }
                }
            }
        }
        if self.filename_review.check_placement {
            self.filename_review.check_placement = false;
            let Some(document) = self.document.clone() else {
                return;
            };
            let (selection, all) = match &self.filename_review.placement {
                Some(PlacementAction::OpenFile(id, _)) => (
                    FilenameSelection {
                        ids: BTreeSet::from([*id]),
                        folders: BTreeSet::new(),
                    },
                    false,
                ),
                Some(PlacementAction::Extract { scope, .. }) => (
                    FilenameSelection {
                        ids: self.selected_entries.clone(),
                        folders: self.selected_folders.clone(),
                    },
                    *scope == ExtractionScope::All,
                ),
                None => return,
            };
            self.submit(
                Task::Filenames(FilenameTask::Placement {
                    document,
                    selection,
                    all,
                }),
                true,
                "Checking filenames before creating paths…",
                context,
            );
            self.filename_review.preparing = self.current.is_some();
        }
        if self.filename_review.open
            && self.filename_review.needs_preview
            && !self.filename_review.applying
        {
            self.filename_review.needs_preview = false;
            self.filename_review.prepared = None;
            let Some(document) = self.document.clone() else {
                return;
            };
            self.submit(
                Task::Filenames(FilenameTask::Preview {
                    document,
                    purpose: self.filename_review.purpose,
                    scope: self.filename_review.scope,
                    selection: self.filename_review.selection.clone(),
                    choice: self.filename_review.choice,
                    use_current_policy: !self.filename_review.choice_changed,
                    comment_choice: self.filename_review.comment_choice,
                }),
                true,
                "Preparing filename changes for review…",
                context,
            );
            self.filename_review.preparing = self.current.is_some();
        }
    }

    pub(super) fn apply_filename_review(&mut self, context: &egui::Context) {
        if self.filename_review.preparing || self.filename_review.applying {
            return;
        }
        let Some(prepared) = self.filename_review.prepared.clone() else {
            return;
        };
        if !prepared.can_apply()
            || (self.filename_review.placement.is_some() && !prepared.can_place())
            || !self
                .document
                .as_ref()
                .is_some_and(|document| Arc::ptr_eq(document, &prepared.document))
        {
            return;
        }
        let remember_at = if self.filename_review.remember
            && session_only(&prepared.document).is_none()
        {
            let Some(path) = self.filename_preferences_path.clone() else {
                self.error = Some("The desktop configuration directory is unavailable; this choice can be used for the current session.".into());
                return;
            };
            Some(path)
        } else {
            None
        };
        let view = ReviewView {
            query: self.query.clone(),
            folder: self.folder.clone(),
            mode: self.view_mode,
            expanded: self.expanded_folders.clone(),
            changed_only: self.applied_show_changes,
            selection: FilenameSelection {
                ids: self.selected_entries.clone(),
                folders: self.selected_folders.clone(),
            },
        };
        self.submit(
            Task::Filenames(FilenameTask::Apply {
                prepared,
                remember_at,
                view,
            }),
            true,
            "Applying the reviewed filenames…",
            context,
        );
        self.filename_review.applying = self.current.is_some();
    }

    pub(super) fn forget_filename_decisions(&mut self, context: &egui::Context) {
        if self.filename_review.applying || self.filename_review.preparing {
            return;
        }
        let (Some(document), Some(path)) = (
            self.document.clone(),
            self.filename_preferences_path.clone(),
        ) else {
            return;
        };
        self.submit(
            Task::Filenames(FilenameTask::Forget { document, path }),
            true,
            "Removing remembered filename decisions…",
            context,
        );
        self.filename_review.applying = self.current.is_some();
    }

    pub(super) fn apply_filename_completion(&mut self, completed: FilenameCompleted) {
        self.filename_review.preparing = false;
        self.filename_review.applying = false;
        match completed {
            FilenameCompleted::Preview(prepared) => {
                if self.filename_review.open
                    && self
                        .document
                        .as_ref()
                        .is_some_and(|document| Arc::ptr_eq(document, &prepared.document))
                {
                    self.filename_review.prepared = Some(prepared);
                    self.status = "Review the proposed filenames, then Apply or Cancel.".into();
                }
            }
            FilenameCompleted::Applied {
                document,
                rows,
                folder,
                expanded,
                selection,
                converted,
                changed_only,
            } => {
                let placement = self.filename_review.placement.take();
                self.show_changes = changed_only;
                self.applied_show_changes = changed_only;
                self.policy = document.snapshot.policy.clone();
                self.clear_preview();
                self.apply_edit(document, rows, folder, expanded, None);
                self.selected_entries = selection.ids;
                self.selected_folders = selection.folders;
                self.selected_folder = (self.selection_count() == 1)
                    .then(|| self.selected_folders.first().cloned())
                    .flatten();
                if self.selection_anchor.is_none() {
                    self.selection_anchor = self.selected_folder.clone().map(RowKey::Folder);
                }
                // An extraction that waits for these names still needs its
                // items, also when a search no longer finds the new names.
                if placement.is_none() {
                    self.keep_visible_selection();
                }
                self.filename_review = FilenameReview {
                    placement,
                    ..FilenameReview::default()
                };
                if self.filename_review.placement.is_some() {
                    self.filename_review.check_placement = true;
                }
                self.status = if converted {
                    "UTF-8 conversion staged. Use Save As to create the copy, or Undo to restore the original representation."
                } else { "Filename interpretation applied. Archive bytes and staged edits are unchanged." }.into();
            }
            FilenameCompleted::Forgot(document) => {
                self.document = Some(document);
                self.filename_review.prepared = None;
                self.filename_review.needs_preview = self.filename_review.open;
                self.filename_review.remember = false;
                self.status = "Remembered filename choices removed. The current session and staged edits are unchanged.".into();
            }
            FilenameCompleted::Placement {
                selected,
                unresolved,
            } => {
                if unresolved {
                    self.filename_review.open = true;
                    self.filename_review.purpose = ReviewPurpose::Interpretation;
                    self.filename_review.scope = ReviewScope::Selection;
                    self.filename_review.selection = FilenameSelection {
                        ids: selected,
                        folders: BTreeSet::new(),
                    };
                    self.filename_review.choice = FilenameChoice::default();
                    self.filename_review.needs_preview = true;
                    self.status =
                        "Choose or accept filenames before creating filesystem paths.".into();
                } else {
                    self.filename_review.resume_placement = true;
                }
            }
        }
    }

    pub(super) fn filename_banner(&mut self, ui: &mut egui::Ui) {
        let Some(document) = &self.document else {
            return;
        };
        let unresolved = document.unresolved_names;
        let preferences = document.filename_preferences.clone();
        if unresolved == 0 && !preferences.active && preferences.diagnostic.is_none() {
            return;
        }
        egui::Panel::top("filename_decisions_banner")
            .frame(
                egui::Frame::NONE
                    .fill(super::content_color(ui))
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if unresolved != 0 {
                        ui.label(if unresolved == 1 {
                            "1 filename needs a decision before extraction.".to_owned()
                        } else {
                            format!("{unresolved} filenames need a decision before extraction.")
                        });
                    }
                    if preferences.active {
                        ui.label("Remembered filename choices active");
                    }
                    if ui
                        .add_enabled(
                            self.workspace_idle() && !self.blocks_selection,
                            egui::Button::new("Review filenames…"),
                        )
                        .clicked()
                    {
                        self.begin_filename_review(
                            ReviewPurpose::Interpretation,
                            ReviewScope::Archive,
                            ui.ctx(),
                        );
                    }
                });
                if let Some(diagnostic) = preferences.diagnostic {
                    ui.weak(diagnostic);
                }
            });
    }

    pub(super) fn show_filename_review(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(super::content_color(ui))
                    .inner_margin(12),
            )
            .show(ui, |ui| self.filename_review_contents(ui));
    }

    fn filename_review_contents(&mut self, ui: &mut egui::Ui) {
        let title = if self.filename_review.purpose == ReviewPurpose::Conversion {
            "Convert filenames to UTF-8"
        } else {
            "Filename encoding"
        };
        // A control counts only while the window shows it.
        #[cfg(feature = "native-capture")]
        self.filename_review.controls.clear();
        ui.heading(title);
        ui.label(if self.filename_review.purpose == ReviewPurpose::Conversion {
            "Review filename, comment and metadata changes. Apply stages one undoable change; Save As writes the copy."
        } else { "Review the affected paths before applying a reading choice. The original archive is preserved." });
        let busy = self.filename_review.applying;
        let mut changed = false;
        let previous_choice = self.filename_review.choice;
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Scope");
                changed |= ui.selectable_value(&mut self.filename_review.scope, ReviewScope::Archive, "Entire archive").changed();
                let has_selection = !self.filename_review.selection.ids.is_empty() || !self.filename_review.selection.folders.is_empty();
                let selection = ui.add_enabled_ui(has_selection, |ui| ui.selectable_value(&mut self.filename_review.scope, ReviewScope::Selection, "Selected entries / folders"));
                #[cfg(feature = "native-capture")]
                self.filename_review.controls.insert("selection", selection.inner.rect);
                changed |= selection.inner.changed();
                if let Some(id) = self.selected {
                    changed |= ui.selectable_value(&mut self.filename_review.scope, ReviewScope::Entry(id), format!("Entry {id}")).changed();
                }
            });
            if self.filename_review.purpose == ReviewPurpose::Interpretation {
                let current = self.filename_review.choice;
                let (button, recovery) = encoding_picker(ui, "Filename encoding", &mut self.filename_review.choice);
                changed |= recovery;
                #[cfg(feature = "native-capture")]
                self.filename_review.controls.insert("encoding", button.rect);
                if button.clicked() {
                    self.open_encoding_menu(EncodingMenu::ReviewFilename, current, &button);
                }
                ui.horizontal_wrapped(|ui| {
                    let accept = ui.button("Accept current CP437");
                    let reset = ui.button("Reset to Automatic");
                    #[cfg(feature = "native-capture")]
                    {
                        self.filename_review.controls.insert("accept-cp437", accept.rect);
                        self.filename_review.controls.insert("reset", reset.rect);
                    }
                    if accept.clicked() {
                        self.filename_review.choice = FilenameChoice { encoding: Some(FilenameEncoding::Cp437), ..FilenameChoice::default() };
                        self.filename_review.choice_changed = true;
                        changed = true;
                    }
                    if reset.clicked() { self.filename_review.choice = FilenameChoice::default(); self.filename_review.choice_changed = true; changed = true; }
                });
                if let ReviewScope::Entry(id) = self.filename_review.scope
                    && let Some(entry) = self.document.as_ref().and_then(|document| document.entry(id)) {
                    for candidate in &entry.name.candidates {
                        let response = ui.radio(self.filename_review.choice.representation == Some(candidate.id), appearance::window_text(ui, format!("{}: {}", super::name_candidate_origin(candidate.id), super::escape_display(&candidate.display))));
                        if response.clicked() {
                            self.filename_review.choice = FilenameChoice { representation: Some(candidate.id), ..FilenameChoice::default() };
                            changed = true;
                        }
                    }
                }
                let preferences = self.document.as_ref().map(|document| document.filename_preferences.clone()).unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    let private = self.document.as_deref().and_then(session_only);
                    let _remember = ui.add_enabled(self.filename_preferences_path.is_some() && private.is_none(), egui::Checkbox::new(&mut self.filename_review.remember, appearance::window_text(ui, "Remember for this archive")));
                    #[cfg(feature = "native-capture")]
                    self.filename_review.controls.insert("remember", _remember.rect);
                    if let Some(reason) = private { ui.weak(reason); }
                    if preferences.active { ui.weak("Remembered choices active"); }
                    if preferences.recorded && ui.button("Forget remembered choices").clicked() { self.forget_filename_decisions(ui.ctx()); }
                });
                ui.small("Automatic may leave legacy names provisional. Fallback respects valid Unicode metadata; Recovery deliberately overrides declarations.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Entry comments");
                    let mut choice = comment_filename_choice(self.filename_review.comment_choice);
                    let current = choice;
                    let (button, recovery) = encoding_picker(ui, "Entry comment encoding", &mut choice);
                    if recovery {
                        self.filename_review.comment_choice = CommentChoice { encoding: choice.encoding, recovery: choice.recovery };
                        changed = true;
                    }
                    if button.clicked() {
                        self.open_encoding_menu(EncodingMenu::ReviewComment, current, &button);
                    }
                });
            }
        });
        if previous_choice != self.filename_review.choice {
            self.filename_review.choice_changed = true;
        }
        if self.filename_review.choice.representation.is_some()
            && !matches!(self.filename_review.scope, ReviewScope::Entry(_))
        {
            self.filename_review.choice.representation = None;
            self.filename_review.choice_changed = true;
            changed = true;
        }
        if changed {
            self.filename_review.needs_preview = true;
            self.pump_filename_review(ui.ctx());
        }
        ui.separator();
        let prepared = self.filename_review.prepared.clone();
        let can_apply = !busy
            && !self.filename_review.preparing
            && prepared.as_ref().is_some_and(|preview| {
                preview.can_apply()
                    && (self.filename_review.placement.is_none() || preview.can_place())
            });
        ui.horizontal(|ui| {
            let apply = ui.add_enabled(
                can_apply,
                egui::Button::new(
                    if self.filename_review.purpose == ReviewPurpose::Conversion {
                        "Stage UTF-8 conversion"
                    } else {
                        "Apply"
                    },
                ),
            );
            let cancel = ui.add_enabled(!busy, egui::Button::new("Cancel"));
            #[cfg(feature = "native-capture")]
            {
                self.filename_review.controls.insert("apply", apply.rect);
                self.filename_review.controls.insert("cancel", cancel.rect);
            }
            if apply.clicked() {
                self.apply_filename_review(ui.ctx());
            }
            if cancel.clicked() {
                self.cancel_filename_review();
            }
            if self.filename_review.preparing || busy {
                ui.spinner();
            }
        });
        if can_apply
            && !egui::Popup::is_any_open(ui.ctx())
            && ui
                .input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::Enter))
        {
            self.apply_filename_review(ui.ctx());
        }
        if !self.filename_review.open {
            return;
        }
        if let Some(prepared) = prepared {
            match &prepared.change {
                PreparedChange::Interpretation(preview) => {
                    ui.label(format!(
                        "Affected paths: {} · Unresolved: {} · Collisions: {}",
                        preview.rows.len(),
                        preview.unresolved_entries.len(),
                        preview.collisions.len()
                    ));
                    if !preview.can_apply {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            "Resolve decoding, evidence or destination conflicts before Apply.",
                        );
                    }
                    if !preview.can_place && preview.can_apply {
                        ui.weak("This reading choice does not yet authorize pathname-producing operations.");
                    }
                    egui::ScrollArea::both()
                        .id_salt("filename_decision_rows")
                        .auto_shrink([false, false])
                        .show_rows_contrasted(ui, 166.0, preview.rows.len(), |ui, range| {
                            for index in range {
                                let row = &preview.rows[index];
                                ui.allocate_ui(
                                    egui::vec2(ui.available_width().max(760.0), 166.0),
                                    |ui| {
                                        egui::Frame::NONE
                                            .inner_margin(egui::Margin::symmetric(2, 0))
                                            .show(ui, |ui| {
                                                ui.style_mut().wrap_mode =
                                                    Some(egui::TextWrapMode::Extend);
                                                ui.label(appearance::strong(
                                                    ui,
                                                    format!("Entry {}", row.entry_id),
                                                ));
                                                ui.label(format!(
                                                    "Previous: {}",
                                                    super::escape_display(&row.previous_path)
                                                ));
                                                ui.label(format!(
                                                    "Proposed: {}",
                                                    super::escape_display(&row.proposed_path)
                                                ));
                                                ui.small(format!(
                                                    "{:?} to {:?} · {:?} to {:?} · {}",
                                                    row.previous_state,
                                                    row.state,
                                                    row.previous_provenance,
                                                    row.provenance,
                                                    row.encoding
                                                        .map(FilenameEncoding::label)
                                                        .unwrap_or("No codec")
                                                ));
                                                let evidence = row
                                                    .evidence
                                                    .iter()
                                                    .map(|candidate| {
                                                        format!(
                                                            "{} [{}]: {}",
                                                            super::name_candidate_origin(
                                                                candidate.id
                                                            ),
                                                            candidate.id,
                                                            super::escape_display(
                                                                &candidate.display
                                                            )
                                                        )
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join("\n");
                                                ui.small(format!(
                                                    "Evidence: {} (hover for full paths)",
                                                    row.evidence
                                                        .iter()
                                                        .map(|candidate| candidate.id.to_string())
                                                        .collect::<Vec<_>>()
                                                        .join(", ")
                                                ))
                                                .on_hover_text(evidence);
                                                ui.small(format!(
                                            "Declarations overridden: {} · Diagnostics: {:?}",
                                            row.declarations_overridden, row.diagnostics
                                        ));
                                                if !row.problems.is_empty() {
                                                    ui.colored_label(
                                                        ui.visuals().error_fg_color,
                                                        row.problems.join(" · "),
                                                    );
                                                }
                                                ui.separator();
                                            });
                                    },
                                );
                            }
                        });
                }
                PreparedChange::Conversion(plan) => {
                    ui.label(format!(
                        "Reviewed entries: {} · Representation changes: {}",
                        plan.rows.len(),
                        plan.conversions.len()
                    ));
                    if plan.conversions.is_empty() {
                        ui.weak("The selected representations already use UTF-8. No conversion is needed.");
                    } else if let Some(policy) = plan.metadata_policy {
                        ui.weak(policy.summary);
                    }
                    egui::ScrollArea::both().id_salt("filename_conversion_rows").auto_shrink([false, false]).show_rows_contrasted(ui, 158.0, plan.rows.len(), |ui, range| {
                        for index in range {
                            let row = &plan.rows[index];
                            ui.allocate_ui(egui::vec2(ui.available_width().max(760.0), 158.0), |ui| {
                                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(2, 0)).show(ui, |ui| {
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                                ui.label(appearance::strong(ui, format!("Entry {}{}", row.entry_id, if row.representation_changed { " · UTF-8 representation change" } else { " · Unchanged" })));
                                ui.label(format!("Previous: {}", super::escape_display(&row.name_before)));
                                ui.label(format!("Proposed: {}", super::escape_display(&row.name_after)));
                                ui.small(format!("Comment bytes: {}", row.comment_before_hex));
                                ui.small(format!("Comment after: {} · {}", super::escape_display(&row.comment_after), row.comment_provenance));
                                ui.small(format!("Flags local {:04x}, central {:04x} to {:04x} · Removed Unicode fields local {:?}, central {:?}", row.local_flags_before, row.central_flags_before, row.flags_after, row.removed_local_unicode_fields, row.removed_central_unicode_fields));
                                ui.separator();
                                });
                            });
                        }
                    });
                }
            }
        }
    }
}

/// A comment reading as the choice an encoding pop-up button shows.
fn comment_filename_choice(choice: CommentChoice) -> FilenameChoice {
    FilenameChoice {
        encoding: choice.encoding,
        recovery: choice.recovery,
        representation: None,
    }
}
