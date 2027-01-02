//! Desktop presentation over shared archive operations.

mod accessible_bounds;
mod activity_log;
mod add_inputs;
#[cfg(test)]
mod alert_inventory;
mod alert_process;
mod appearance;
mod apple_double_view;
mod arcforge_page;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
mod archive_folders;
#[cfg(target_os = "macos")]
pub use archive_folders::{ChangedFolder, FolderUser};
#[cfg(any(target_os = "macos", windows))]
pub use archive_folders::{FolderClose, FolderSession};
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub use archive_folders::{MountArchive, MountProtectedArchive, ShowFolder};
mod archive_password;
mod change_warning;
mod changes;
mod collect;
mod columns;
mod comment;
mod conversion;
mod credentials;
mod disk_drop;
mod display;
mod drop_bar;
mod edition;
mod edits;
mod entry_views;
mod extract_into;
#[cfg(target_os = "macos")]
mod extraction_after;
mod extraction_conflicts;
#[cfg(target_os = "macos")]
mod extraction_filter;
mod extraction_form;
mod extraction_job;
mod extraction_metadata;
mod extraction_pane;
mod extraction_progress;
mod extraction_report;
#[cfg(target_os = "macos")]
mod extraction_space;
mod file_access;
mod file_icons;
mod file_picker;
mod file_transfer;
mod filename_review;
mod filesystem;
mod filter_preview;
mod filter_rules;
mod filter_selection;
mod folder_list;
#[cfg(target_os = "macos")]
mod folder_positions;
mod forms;
pub mod gtk_alert;
mod held_extraction;
mod help;
mod image_damage;
mod jobs;
mod kdialog;
mod keys;
mod keys_after_click;
mod levels;
mod lifecycle;
mod listing;
mod marquee;
mod memory_prompt;
mod message_export;
#[cfg(target_os = "macos")]
mod missing_recent;
mod moving;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub use moving::outbound::{AppCopies, ArchiveDragWork, PlannedAppCopies};
#[cfg(target_os = "macos")]
pub use moving::outbound::{ArchiveDragEnded, ArchiveDragRequest, MacPromiseDelivery};
#[cfg(target_os = "linux")]
pub use moving::outbound::{DropFeedback, LinuxArchiveDragRequest};
#[cfg(windows)]
pub use moving::outbound::{
    DropOutcome, WindowsArchiveDragRequest, WindowsArchiveDrop, WindowsVirtualFile,
};
#[cfg(target_os = "macos")]
mod macos_external_copy;
#[cfg(target_os = "macos")]
mod macos_hex;
#[cfg(target_os = "macos")]
mod macos_move;
#[cfg(target_os = "macos")]
mod macos_name_evidence;
mod native_path;
mod native_stops;
mod nested;
mod new_archive;
mod new_folder;
mod not_shown;
mod open_choice;
mod open_failure;
mod open_file;
mod open_path;
mod open_with;
mod operations;
mod password_prompt;
mod portable_cleanup;
mod post_actions;
mod preferences;
mod preset_use;
mod preview_formatted;
mod preview_image;
mod preview_image_view;
mod preview_pdf;
mod preview_syntax;
#[cfg(target_os = "macos")]
mod quick_look;
#[cfg(target_os = "macos")]
pub use quick_look::{QuickLookFile, QuickLookPresentation};

/// The presentation of the native surface in a detached preview window.
#[cfg(target_os = "macos")]
pub enum EmbeddedQuickLookRequest<'a> {
    Show {
        context: &'a egui::Context,
        file: &'a Arc<QuickLookFile>,
        bounds: egui::Rect,
    },
    /// Keep a ready view while a different representation is visible.
    Hide,
    /// Drop the view before the file lease ends.
    Release,
}

#[cfg(target_os = "macos")]
type UpdateEmbeddedQuickLook = dyn FnMut(EmbeddedQuickLookRequest<'_>) -> bool;

#[cfg(target_os = "macos")]
struct EmbeddedQuickLook {
    allows_pdf: fn(&Path, usize) -> bool,
    update: Box<UpdateEmbeddedQuickLook>,
}

#[cfg(target_os = "macos")]
impl EmbeddedQuickLook {
    fn show(&mut self, ui: &mut egui::Ui, file: &Arc<QuickLookFile>) -> bool {
        let bounds = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        if !bounds.is_positive() {
            (self.update)(EmbeddedQuickLookRequest::Hide);
            return true;
        }
        if !(self.update)(EmbeddedQuickLookRequest::Show {
            context: ui.ctx(),
            file,
            bounds,
        }) {
            return false;
        }
        ui.allocate_rect(bounds, egui::Sense::hover());
        true
    }
}
mod pane_focus;
mod queue;
mod range_preview;
mod recovery;
mod relocation;
mod rename;
mod row_menu;
mod save_review;
mod search_composition;
#[cfg(target_os = "macos")]
mod selection_overview;
#[cfg(target_os = "macos")]
mod sharing;
#[cfg(target_os = "macos")]
pub use sharing::ArchiveShare;
mod shell_failure;
mod side_pane;
mod status_announcement;
mod system_clipboard;
mod system_open;
mod windows_workspace;
pub use system_open::ArchiveFileAction;
mod tab_strip;
mod temporary_copies;
mod testing;
mod thumbnails;
pub mod typography;
pub mod zenity;

mod desktop_menu;
mod desktop_toolbar;
mod direct_mode;

use appearance::ContrastScroll as _;
pub use appearance::SystemContrast;
pub use arcforge_core::settings::{Appearance, FavoritePlace, PaneSizes, Settings, WindowSize};
use arcforge_core::settings::{AppleDoublePolicy, DesktopToolbar, RecentArchiveChange};
pub use columns::Column;
pub use extract_into::ExtractionPolicy;
pub use extraction_conflicts::{
    ExtractionConflictAction, ExtractionConflictReview, ExtractionConflictRow,
    ExtractionConflictRows, extraction_choice_label,
};
pub use extraction_form::{ExtractionFormAction, ExtractionFormPolicy, ExtractionFormView};
pub use extraction_progress::ExtractionProgressView;
pub use file_icons::{FileIconArtwork, FileIconSource};
pub use file_transfer::{FileClipboard, FileClipboardSupport};
pub use filename_review::native::{
    FilenameReviewAction, FilenameReviewPreview, FilenameReviewView,
};
pub use forms::{
    FilterStart, FormHost, FormUpdate, FormWindow, ParentWindow, SettingsPage, ViewportWindows,
};
pub use help::{Desktop, HelpItem, TrashFile};
pub use keys::shortcut_text;
pub use keys_after_click::CommandsAfterClick;
pub use open_path::{
    OpenPathAnswer, OpenPathFuture, OpenPathPresenter, OpenPathRequest, OpenPathResult,
};
pub use open_with::{
    Application, Applications, ArchiveIconPicker, ArchiveIconStyle, Chooser, ChooserFuture,
    ChooserOutcome, DefaultChange,
};
pub use post_actions::SharedPostActionHost;
pub use preferences::settings_path;
pub use preset_use::{EDIT_PRESETS, NO_PRESET, PresetChoice, PresetMenu};
pub use relocation::{MOVE_TO_TRASH, MovePlace, MoveTarget, Place};
pub use row_menu::{ChecksumAlgorithm, ContextMenu, FilesAction, MenuCommand, MenuEntry};
pub use system_clipboard::{
    ClipboardError, SystemClipboard, install_clipboard, install_paste_shortcuts,
};

pub use levels::{Store, Trial, Wanted};
pub use lifecycle::{
    AlertAction, AlertKind, AlertParent, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertFuture, NativeAlertPresenter, answer_from_callback, answer_on_thread,
    password_from_callback, password_on_thread, picked_from_callback, picked_on_thread,
};
pub use password_prompt::{
    NewPasswordAids, PasswordAnswer, PasswordFuture, PasswordPresenter, PasswordRequest,
    RememberChoice, Suggest,
};
pub use zeroize::Zeroizing;

#[cfg(feature = "native-capture")]
pub mod native_capture;

#[cfg(test)]
mod tests;

pub use file_picker::{
    AccessQuestion, FilePickerFuture, FilePickerMode, FilePickerPresenter, FilePickerRequest,
    Picked, SaveFormat, SaveFormats,
};

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::task::{Context as TaskContext, Poll, Wake, Waker};

use arcforge_core::archive::nesting::{FolderHistory, Levels, NestedEntry};
use arcforge_core::archive::post_action::SourceAction;
use arcforge_core::archive::preset::proposed_extraction_folder;
use arcforge_core::archive::source::SidecarKind;
use arcforge_core::archive::{
    ArchiveCapability, ArchiveEntry, ArchiveError, CancellationToken, EntryAccess, EntryId,
    EntryKind, ExtractionOptions, ExtractionPhase, ExtractionProgress, ExtractionReport,
    ExtractionSelection, ExtractionStatus, FilenameChoice, FilenameEncoding, FilenamePolicy,
    ListingFormat, ListingScope, NameCandidateId, NameProvenance, NameState, Placement, UpdateMode,
    escape_display,
};
use arcforge_core::{EditionFeature, VERSION};
use display::format_bytes;
use edits::EditAction;
use extraction_metadata::MacMetadataAnswer;
use file_access::Need;
use filesystem::FilesystemBrowser;
use jobs::{
    Completed, PreparedDocument, PreparedPreview, ProgressReply, Reply, Request, Task, Ticket,
    ViewMode, ViewRow, Worker,
};
use lifecycle::{PendingTransition, Transition};
pub use native_stops::NativeControl;
use nested::{KeptLevel, level_label};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

/// Optional platform decoder for the archive worker. It returns a bounded
/// image in the texture's color space, or leaves the input to the built-in decoder.
pub type PreviewImageDecoder =
    fn(bytes: &[u8], max_side: u32, cancel: &CancellationToken) -> Option<egui::ColorImage>;

#[cfg(target_os = "macos")]
type PreviewWindowRegistration = Box<dyn Fn(&egui::Context)>;

struct PendingNativePicker {
    generation: u64,
    purpose: NativePickerPurpose,
    future: FilePickerFuture,
    waker: Waker,
}

struct PickerRepaint(egui::Context);

impl Wake for PickerRepaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.request_repaint();
    }
}

/// Commands shared by a native menu/toolbar and the portable workspace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkspaceCommand {
    PortableCleanup,
    /// With the default preset, if there is one.
    NewArchive,
    /// File > New Archive with Preset (#48).
    NewArchiveWith(PresetChoice),
    /// Extract with Preset: everything, as Extract All does.
    ExtractWith(PresetChoice),
    /// Settings at the saved presets.
    OpenPresetSettings,
    /// What Pro and Ultimate have, in the window of the store (#1162).
    ShowLevels,
    OpenArchive,
    #[cfg(target_os = "macos")]
    OpenRecentArchive(PathBuf),
    OpenByPath,
    /// File > Open As: ask which other interpretation of the open file to
    /// open (#53).
    OpenAs,
    /// Open the open file again as this interpretation, by its ID.
    OpenAsInterpretation(String),
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    OpenAsFolder,
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    OpenMountedFolder(arcforge_platform_fs::archive_folders::MountKey),
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    UnmountArchive(arcforge_platform_fs::archive_folders::MountKey),
    /// Take the folder away from the programs that use it.
    #[cfg(target_os = "macos")]
    EjectArchiveByForce(arcforge_platform_fs::archive_folders::MountKey),
    /// Give the programs that wait for this entry of a folder an error.
    #[cfg(target_os = "macos")]
    StopFolderRead(arcforge_platform_fs::archive_folders::MountKey, u64),
    OpenSettings,
    OpenToolbarSettings,
    OpenPlacesSettings,
    /// Window > Activity: the log of archive operations (#147).
    ShowActivity,
    /// Help > Find a Command: the menus in one searchable list (#146).
    FindCommand,
    ReviewSettingsFilenameFallback {
        generation: u64,
        choice: FilenameChoice,
    },
    ResetWorkspaceSettings,
    ZipWriteLimits,
    /// Archive > macOS Metadata in Archives…: what extracting an archive does
    /// with its AppleDouble members, in every format (#494, #553).
    MacMetadata,
    CloseArchive,
    CloseWindow,
    NewWindow,
    QuitApplication,
    DeleteSelected,
    RenameSelected,
    Undo,
    Redo,
    Save,
    SaveAs,
    /// Save a verified new archive in a different format.
    ConvertArchive,
    /// Revert to Saved: reload the archive from disk. Staged edits ask first;
    /// after a source conflict they are kept when the file's entries did not
    /// change.
    ReopenArchive,
    FilenameEncoding,
    ConvertFilenamesToUtf8,
    ExportListing {
        scope: ListingScope,
        format: ListingFormat,
    },
    /// Export as EML…: the selected messages of an Outlook file (#1043).
    ExportMessages,
    ExtractAll,
    ExtractSelected,
    TestArchive,
    /// Archive > Set Password…: stage a new password for every file of the
    /// open ZIP, or none (#77).
    ArchivePassword,
    /// Remove the open archive's password from the system's credential
    /// store (#49). The session keeps it while the archive stays open.
    ForgetRememberedPassword,
    /// Remove every archive password ArcForge remembered, after a native
    /// confirmation.
    ForgetAllRememberedPasswords,
    /// Archive > Repair Archive: write a repaired copy of the open RAR from
    /// its recovery record (#83).
    RepairArchive,
    /// Archive > Rebuild Volumes: check the open RAR's volume set against its
    /// recovery volumes and rebuild the volumes it lacks (#83).
    RebuildVolumes,
    PreviewSelected,
    OpenPreviewWindow,
    #[cfg(target_os = "macos")]
    CopyInspectorHex,
    #[cfg(target_os = "macos")]
    ToggleInspectorMetadata,
    BrowseImagesFullScreen,
    SelectAllPreview,
    CopyPreview,
    ViewOutline,
    ViewFlat,
    ViewColumns,
    ViewIcons,
    ViewFlatList,
    ToggleLargeListIcons,
    ToggleFoldersFirst,
    /// View > Sort By: a column, or `None` for the archive's own order.
    /// The column headers are not Tab stops, so the keyboard sorts here
    /// (#703).
    SortBy(Option<Column>),
    SortDescending(bool),
    /// View > Columns and the column header menu.
    ToggleColumn(Column),
    /// Move a column of the archive list one place.
    MoveColumn {
        column: Column,
        left: bool,
    },
    ToggleAutoSizeColumns,
    /// View > Show Staged Changes: show only the rows the next save
    /// changes, or every row again.
    ToggleStagedChanges,
    /// File > Direct Mode: save each edit at once, or stage edits again
    /// (#102).
    ToggleDirectMode,
    /// File > Collect Copied Files: gather the files copied in other
    /// applications for a new archive, or stop (#103).
    ToggleCollectMode,
    /// File > New Archive from Collection…
    NewArchiveFromCollection,
    /// File > Clear Collection: remove every collected item.
    ClearCollection,
    GoBack,
    GoForward,
    OpenSelectedFolder,
    GoToEnclosingFolder,
    ToggleFavorites,
    ToggleInspector,
    ToggleDesktopToolbar,
    /// F11 for the document window, independent of the detached preview.
    #[cfg(windows)]
    ToggleDocumentFullScreen,
    /// Show the Inspector on one of its pages: File, Info or Hex, which
    /// macOS calls Overview, Information and Hex.
    SelectInspectorTab(u8),
    FocusSearch,
    FocusFilesSearch,
    FocusPreviousPane,
    FocusNextPane,
    ToggleSearch,
    SearchQuery(String),
    FilesSearchQuery(String),
    RefreshSelectedPlace,
    SelectAll,
    ClearSelection,
    /// Edit > Select by Filter: choose entries by rules (#47).
    SelectByFilter(FilterStart),
    CancelOperation,
    Cut,
    Copy,
    Paste,
    AddFiles(UpdateMode),
    AddFolder(UpdateMode),
    /// Stage an empty folder and start naming it.
    NewFolder,
    /// View > Appearance: follow the system, or stay light or dark.
    Appearance(Appearance),
    /// View > Show Hidden Files updates Files and, on Mac, the archive.
    ToggleHiddenFiles,
    /// An item of the Help menu.
    Help(HelpItem),
    /// Move, rename or trash the archive file itself.
    MoveArchive(MoveTarget),
}

/// Actual controller state for enabling native controls without duplicating logic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ToolbarState {
    pub title: String,
    /// Where an archive inside another is, as "in outer.zip › docs", for
    /// the macOS window subtitle; empty for a file (#54).
    pub subtitle: String,
    pub dirty: bool,
    pub can_delete: bool,
    pub can_rename: bool,
    pub can_edit_comment: bool,
    /// Move items between folders by dragging or with Cut and Paste.
    pub can_move: bool,
    /// Copy items with Copy and Paste or a modifier drag.
    pub can_copy: bool,
    pub can_new_folder: bool,
    pub can_add: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_save: bool,
    pub can_save_as: bool,
    pub can_convert_archive: bool,
    pub can_reopen: bool,
    /// The open file can be read another way, and the document can be
    /// replaced: it has no staged changes and nothing is running.
    pub can_open_as: bool,
    #[cfg(target_os = "macos")]
    pub can_open_as_folder: bool,
    /// Show and Eject of the archives that are open in Finder.
    #[cfg(target_os = "macos")]
    pub can_use_folders: bool,
    pub can_filename_encoding: bool,
    pub can_cleanup: bool,
    pub can_convert_filenames: bool,
    /// Archive > Set Password…: the provider changes the password of the open
    /// archive's files.
    pub can_change_password: bool,
    pub can_export_listing: bool,
    pub can_export_listing_selection: bool,
    pub can_export_messages: bool,
    pub can_open: bool,
    pub can_open_settings: bool,
    pub can_open_by_path: bool,
    pub can_choose_write_limits: bool,
    pub can_choose_mac_metadata: bool,
    pub can_close: bool,
    pub can_extract_all: bool,
    pub can_extract_selected: bool,
    pub can_test: bool,
    /// A credential store is installed, so the commands that forget
    /// remembered passwords exist.
    pub remembers_passwords: bool,
    pub can_forget_password: bool,
    pub can_forget_all_passwords: bool,
    /// Archive > Repair Archive and Archive > Rebuild Volumes: the open archive's
    /// format repairs, as RAR does, and nothing else runs.
    pub can_repair: bool,
    pub can_rebuild_volumes: bool,
    pub can_preview: bool,
    pub can_open_preview_window: bool,
    pub can_browse_images: bool,
    pub can_select_all: bool,
    pub can_clear_selection: bool,
    pub can_select_by_filter: bool,
    pub can_cancel: bool,
    pub can_search: bool,
    pub can_search_files: bool,
    /// A folder is selected in Files, whose listing can be read again.
    pub can_refresh_files: bool,
    pub can_cycle_panes: bool,
    pub search_visible: bool,
    pub can_change_view: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub can_open_selected_folder: bool,
    pub can_go_to_enclosing_folder: bool,
    pub favorites_visible: bool,
    pub inspector_visible: bool,
    /// Full native titlebar width and the current animated Inspector geometry,
    /// in points. AppKit uses these to size the trailing Search group.
    pub window_width: u16,
    pub favorites_width: u16,
    pub favorites_fraction_per_mille: u16,
    pub inspector_width: u16,
    pub inspector_fraction_per_mille: u16,
    pub inspector_in_titlebar: bool,
    pub inspector_has_archive: bool,
    pub inspector_tab: u8,
    pub archive_view: arcforge_core::settings::ListView,
    pub large_list_icons: bool,
    pub can_change_folder_order: bool,
    pub folders_first: bool,
    /// The sorted column and direction; `None` keeps the archive order.
    pub sort: Option<(Column, bool)>,
    /// The visible archive columns, one bit for each in [`Column::ALL`].
    pub column_mask: u16,
    pub auto_size_columns: bool,
    /// Show Staged Changes is available: some row has a staged change, or
    /// the filter is on.
    pub can_show_changes: bool,
    pub showing_changes: bool,
    /// File > Direct Mode can turn on or off now (#102).
    pub can_toggle_direct_mode: bool,
    /// Direct Mode is on: each edit is saved at once.
    pub direct_mode: bool,
    /// File > Collect Copied Files can turn on or off now (#103).
    pub can_toggle_collect: bool,
    /// Collect Mode is on.
    pub collecting: bool,
    pub can_create_from_collection: bool,
    pub can_clear_collection: bool,
    pub search_query: String,
    pub appearance: Appearance,
    pub hidden_files_visible: bool,
    /// Help > Show Settings File can show it in the file manager.
    pub can_reveal_settings: bool,
    /// The archive file can be moved or renamed, and moved to the Trash.
    pub can_move_archive: bool,
    pub can_trash_archive: bool,
    /// The folders the user added to Files, which the Move menu lists too.
    pub move_places: Vec<MovePlace>,
    /// The saved presets for a new archive and for an extraction (#48).
    pub create_presets: PresetMenu,
    pub extract_presets: PresetMenu,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum RowKey {
    Entry(EntryId),
    Folder(String),
    /// A staged copy, by its new path.
    Staged(String),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ExtractionScope {
    #[default]
    Selected,
    All,
    Results,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CommandSource {
    Workspace,
    FileManager,
}

#[derive(Clone, Copy)]
enum ExtractionParent {
    Initial(CommandSource),
    Browse,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum NativePickerPurpose {
    OpenArchive,
    Favorite,
    Add(add_inputs::AddTarget),
    CreateSources {
        folders: bool,
    },
    /// The folder of the new archive, or of several.
    CreateFolder,
    /// macOS Open With > Other…: an application to open the entry with.
    Application(EntryId),
    SaveAs,
    ConvertArchive,
    ExportListing,
    /// Export as EML…: a new file for one message, or a folder for several
    /// (#1043); what it writes waits in `message_export::State`.
    ExportMessages,
    ExtractionParent {
        scope: ExtractionScope,
        keep_name: bool,
    },
    /// Move To… and Other Folder…: a folder for the archive file.
    MoveFolder,
    /// Rename…, or a move whose folder has a file of the same name: a new
    /// path for the archive file. The panel asks before replacing a file.
    MoveAs,
    /// Choose File… in the alert about a missing or refused part of an
    /// archive, such as a volume of a set (#84); what it is for waits in
    /// `open_failure::SidecarChoice`.
    Sidecar,
    /// Rebuild into Folder…: a folder for the rebuilt volumes of a RAR set
    /// (#83); the set waits in `recovery::RecoveryState`.
    RebuildFolder,
    /// Repair Archive: a new file for the repaired copy of a RAR (#83).
    RepairDestination,
    /// Export Value… in the inspector's macOS metadata: a new file for a
    /// value's original bytes (#554); what it writes waits in
    /// `apple_double_view::AppleDoubleViews::export`.
    ExportAppleDoubleValue,
    /// A folder, a program or a file for the saved preset `id` (#48).
    Preset {
        purpose: forms::PresetPath,
        id: String,
    },
}

#[derive(Default)]
enum ExtractionState {
    #[default]
    Editing,
    Running {
        progress: Option<ExtractionProgress>,
        cancel_requested: bool,
    },
    /// Items in an existing folder need a choice before anything is written.
    Conflicts(Box<extract_into::Conflicts>),
    // Boxed: the report lists every replaced, kept and skipped output.
    Finished(Result<Box<ExtractionReport>, ArchiveError>),
    Interrupted(String),
}

#[derive(Default)]
struct ExtractionDialog {
    pane: Option<extraction_pane::Draft>,
    /// Local to this sheet, including a trip to the destination picker.
    expanded: bool,
    /// The short form uses the destination's metadata defaults. Keep the
    /// intent across an asynchronous permission or password prompt.
    use_defaults: bool,
    /// Keep the request to inspect all paths through permission and password prompts.
    #[cfg(target_os = "macos")]
    show_all: bool,
    /// One draft can override a saved policy without changing the preset
    /// or the mark carried by a copy opened in an external application.
    #[cfg(target_os = "macos")]
    keep_download_mark: Option<bool>,
    #[cfg(target_os = "macos")]
    space: extraction_space::Disclosure,
    #[cfg(target_os = "macos")]
    filters: extraction_filter::Filters,
    #[cfg(target_os = "macos")]
    after: extraction_after::After,
    open: bool,
    /// Activity is showing a question from the pinned background request.
    background_review: bool,
    /// The preset the form was filled in with (#48).
    preset: Option<preset_use::ExtractionPreset>,
    scope: ExtractionScope,
    /// The new folder for `Placement::NewDirectory`; its parent is the folder
    /// chosen in the panel.
    destination: PathBuf,
    name_input: String,
    placement: Placement,
    /// The user picked the placement, so a changed selection or layout does
    /// not propose another one.
    placement_chosen: bool,
    top_level: extract_into::TopLevel,
    /// What `top_level` and the proposed placement were computed for: a hash
    /// of the document, scope, selection and flat layout.
    proposed_for: Option<u64>,
    state: ExtractionState,
    /// The extraction being run, kept so that a recheck and the extraction
    /// after the conflict list read the same entries.
    request: Option<ExtractionRequest>,
    metadata_review: Option<extraction_metadata::Review>,
    metadata_review_unavailable: bool,
    report_presentation: extraction_report::Presentation,
    /// The review a job waits on with the decoder of a solid archive open.
    /// Its answer goes to that job.
    held: Option<held_extraction::Held>,
    /// The queued job the sheet presents (#46), and its request's ticket.
    job: Option<(arcforge_core::jobs::JobId, Ticket)>,
    /// The worker is checking the destination for the conflict list.
    checking: bool,
    /// A check to submit on the next frame, after the extraction found items
    /// that need a choice.
    recheck: bool,
}

impl ExtractionDialog {
    /// The folder the chosen placement writes into.
    fn target(&self) -> PathBuf {
        if self.background_review
            && let Some(request) = &self.request
        {
            return request.destination.clone();
        }
        match self.placement {
            Placement::NewDirectory => self.destination.clone(),
            Placement::ExistingDirectory => self.parent(),
        }
    }

    fn parent(&self) -> PathBuf {
        self.destination
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf()
    }
}

/// A reviewed filter still requires Automation and carries its warning
/// through every review and retry. The selection already holds its IDs.
#[derive(Clone)]
enum ExtractionFilter {
    Rules(arcforge_core::archive::FilterRules),
    #[cfg(target_os = "macos")]
    Reviewed {
        undecided: usize,
    },
}

#[derive(Clone)]
struct ExtractionRequest {
    /// Ask only once, even if this job is resumed from Activity or a late conflict.
    #[cfg(target_os = "macos")]
    choose_metadata: bool,
    /// The document the selection belongs to. An edit, Undo or another
    /// interpretation replaces it, and the outputs may then differ.
    document: Arc<PreparedDocument>,
    selection: ExtractionSelection,
    folders: BTreeSet<String>,
    destination: PathBuf,
    options: ExtractionOptions,
    /// Who made the choice for the macOS metadata in `options`.
    mac_metadata: MacMetadataAnswer,
    /// Of these only what the preset's filter takes (#48).
    filter: Option<ExtractionFilter>,
    /// What follows once everything is extracted (#64).
    after: Option<preset_use::FollowUp>,
}

#[derive(Clone, Copy)]
enum FavoritesRowKind {
    Directory {
        expanded: bool,
        count: Option<usize>,
    },
    Archive,
    Notice,
    LoadMore,
}

#[derive(Clone)]
struct FavoritesRow {
    root_id: egui::Id,
    path: PathBuf,
    label: String,
    depth: usize,
    kind: FavoritesRowKind,
    status: Option<String>,
}

impl FavoritesRow {
    /// A folder or an archive, which the keyboard and screen readers reach as
    /// a tree item. A notice such as "No archives" is text (#707).
    fn is_item(&self) -> bool {
        matches!(
            self.kind,
            FavoritesRowKind::Directory { .. } | FavoritesRowKind::Archive
        )
    }

    fn is_at(&self, cursor: &FilesCursor) -> bool {
        self.is_item()
            && self.root_id == cursor.root_id
            && self.depth == cursor.depth
            && self.path == cursor.path
    }
}

/// The Files item that holds the keyboard inside the Files pane, which is one
/// Tab stop (#707). A rescan can move the item, so it is kept by identity.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FilesCursor {
    root_id: egui::Id,
    path: PathBuf,
    depth: usize,
}

impl FilesCursor {
    fn of(row: &FavoritesRow) -> Self {
        Self {
            root_id: row.root_id,
            path: row.path.clone(),
            depth: row.depth,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewDisplay {
    Switchable,
    Window,
    ImageOrText,
    Hex,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewOrigin {
    Selection,
    Inspector,
    Window,
}

#[derive(Clone, Copy)]
enum PreviewReadKind {
    Whole,
    Page,
    #[cfg(target_os = "macos")]
    SystemPdf,
}

#[derive(Clone, Copy)]
struct PendingPreview {
    ticket: Ticket,
    entry: EntryId,
    origin: PreviewOrigin,
    kind: PreviewReadKind,
    progress: Option<arcforge_core::archive::OpenProgress>,
    show_hex_after_refresh: Option<bool>,
}

/// A view filter shares the worker with automatic previews. Keep the
/// selection's identity across that interruption, never the old result.
#[cfg(target_os = "macos")]
struct PendingLayout {
    ticket: Ticket,
    visit: bool,
    navigation: Option<folder_positions::Movement>,
    preview: Option<(EntryId, egui::Context)>,
    search: Option<egui::Context>,
}

pub struct NativeWorkspaceColors {
    pub list_text: egui::Color32,
    pub selected_background: egui::Color32,
    pub selected_text: egui::Color32,
    pub disclosure: egui::Color32,
    pub separator: egui::Color32,
}

#[derive(Clone, Copy)]
struct ColumnMove {
    column: Column,
    /// From the heading's left edge to the pointer.
    grip: f32,
}

#[derive(Clone, Copy)]
struct ColumnResize {
    column: Column,
    press_x: f32,
    start_width: f32,
    changed: bool,
}

enum WindowOpenRequest {
    Queued(PathBuf),
    Routing(PathBuf),
}

type SidecarFiles = (PathBuf, Vec<(OsString, PathBuf)>);

/// Navigation distinguishes a nested archive from a folder, even when
/// the folder has an archive extension.
#[derive(Debug, Eq, PartialEq)]
pub enum ArchivePathLevel {
    Archive(String),
    Folder(String),
}

pub struct ArchiveWorkspace {
    /// Which edition of the app this is, for a test; `has` and `offers`
    /// read it. Outside the tests it is the variant that was compiled with the
    /// level that the user has.
    #[cfg(test)]
    edition: arcforge_core::Edition,
    /// The highest level since the archive opened: see [`Self::keep_level`].
    kept_level: arcforge_core::Level,
    /// The change of the level that this window has seen.
    seen_level: u64,
    initial_path: Option<PathBuf>,
    managed_windows: bool,
    #[cfg(target_os = "macos")]
    macos_title_depth: usize,
    new_window_requested: bool,
    quit_requested: bool,
    window_open_request: Option<WindowOpenRequest>,
    window_close_canceled: bool,
    /// The window closes while an archive is written.
    stop_writing: Option<new_archive::StopWriting>,
    /// The system ends the session and does not wait for a question.
    session_ending: bool,
    /// What the files of the last new archive have that it does not keep, when
    /// Create did not wait for the answer.
    left_behind: Option<new_archive::LeftBehind>,
    /// Closing this window ends the program.
    #[cfg(target_os = "macos")]
    quits_with_window: bool,
    #[cfg(target_os = "macos")]
    folder_request: Option<PathBuf>,
    /// Files the operating system asked to open, waiting for Open.
    system_open: Option<system_open::SystemOpen>,
    file_manager_action: Option<system_open::PendingFileAction>,
    /// The files a system request left out, named once its first opens.
    not_opened: Option<system_open::NotOpened>,
    worker: Option<Worker>,
    document: Option<Arc<PreparedDocument>>,
    rows: Vec<ViewRow>,
    selected: Option<EntryId>,
    selected_folder: Option<String>,
    selected_entries: BTreeSet<EntryId>,
    marquee: Option<marquee::Marquee>,
    marquee_lanes: Vec<marquee::Lane>,
    selected_folders: BTreeSet<String>,
    /// Selected rows of staged copies, by path.
    selected_staged: BTreeSet<String>,
    selection_anchor: Option<RowKey>,
    /// Where the arrow keys go on from if that is not the row selected last:
    /// the folder that closed over the row they were on, which is not
    /// selected, or the row of a larger selection that a screen reader chose.
    keyboard_row: Option<RowKey>,
    inline_rename: Option<rename::InlineRename>,
    /// Direct Mode is on for the open archive (#102).
    direct_mode: bool,
    /// An edit was staged in Direct Mode and waits for its save.
    direct_save_due: bool,
    /// The paths of the items selected when a Direct Mode save started,
    /// under their new names, to select again in the saved archive.
    direct_reselect: Vec<String>,
    /// The folder shown and the folders open when a Direct Mode save
    /// started, to show again in the saved archive.
    direct_view: Option<(Option<String>, BTreeSet<String>)>,
    /// The next frame lists the saved archive in that view again.
    direct_refilter: bool,
    /// Test and the chosen presets under the drop area of an empty window.
    drop_bar: drop_bar::DropBar,
    /// The files Collect Mode gathered, while it is on.
    collection: Option<collect::Collection>,
    pending_text_history: Option<desktop_menu::PendingTextHistory>,
    inline_rename_ime_discard: bool,
    /// The name an edit job is staging from the inline editor; the editor
    /// opens again with it if the archive refuses it.
    rename_in_flight: Option<rename::InlineRename>,
    /// The row a click chose while ending the editor; selected once the
    /// typed name is staged.
    select_after_rename: Option<(RowKey, egui::Modifiers)>,
    /// A row Show AppleDouble File or Show “name” selects once the list
    /// shows its folder (#554).
    reveal_after_filter: Option<RowKey>,
    /// Extract the entry as soon as it is selected.
    #[cfg(target_os = "macos")]
    extract_revealed: bool,
    /// What the inspector read of the document's AppleDouble files (#554).
    apple_double: apple_double_view::AppleDoubleViews,
    /// The height of the selected item's macOS metadata section last frame,
    /// which the File tab keeps room for under the property card.
    apple_double_section_height: f32,
    /// A command chosen while the inline editor was open; it runs once the
    /// typed name is staged.
    command_after_rename: Option<(WorkspaceCommand, CommandSource)>,
    saved_filters: arcforge_core::settings::saved::SavedList<arcforge_core::archive::FilterRules>,
    /// What Select by Filter chose, until the list shows it.
    selecting: Option<filter_selection::Selecting>,
    #[cfg(target_os = "macos")]
    clear_filter_search: bool,
    /// A folder New Folder just added; the next frame selects it and opens
    /// its name editor.
    created_folder: Option<String>,
    comment_draft: Option<comment::CommentDraft>,
    /// Rows chosen by Cut, moved by the next Paste.
    clipboard: Option<moving::ClipboardItems>,
    /// Items exchanged with other windows and applications (#55).
    transfers: file_transfer::Transfers,
    /// The collapsed folder a drag rests on, which opens after a delay.
    spring: Option<moving::Spring>,
    /// Document windows can share an egui context and generation numbers.
    drag_owner: Arc<()>,
    /// A drop waiting for the list, and whether it copies.
    pending_drop: Option<(Arc<moving::MovePayload>, String, bool)>,
    contents_view_generation: u64,
    visible_rows: std::ops::Range<usize>,
    reveal_keyboard_row: Option<usize>,
    icon_columns: usize,
    /// The shell shows context menus with the platform's own menu.
    native_context_menus: bool,
    /// A context menu for the shell to show, or shown and awaiting the
    /// choice.
    context_menu: Option<row_menu::PendingMenu>,
    /// A context menu egui draws because no shell shows one.
    drawn_menu: Option<row_menu::PendingMenu>,
    /// Where the selected row was last drawn, for Shift+F10.
    selected_row_rect: Option<egui::Rect>,
    /// The rows' visible area, for a keyboard menu with nothing selected.
    list_rect: Option<egui::Rect>,
    #[cfg(feature = "native-capture")]
    capture_entry_menu: Option<(egui::Pos2, egui::Id)>,
    /// Full paths and rectangles of the contents rows drawn this frame.
    #[cfg(feature = "native-capture")]
    capture_rows: Vec<(String, egui::Rect)>,
    /// Full paths of those rows and where each name's text is drawn.
    #[cfg(feature = "native-capture")]
    capture_names: Vec<(String, egui::Rect)>,
    #[cfg(feature = "native-capture")]
    capture_icon_rows: Vec<(String, egui::Rect, bool)>,
    #[cfg(feature = "native-capture")]
    capture_readme_modified: Option<(String, egui::Rect, egui::Rect)>,
    /// The folder that showed drop feedback this frame.
    #[cfg(feature = "native-capture")]
    capture_drop_target: Option<String>,
    /// The rows inside the destination outline, in row order.
    #[cfg(feature = "native-capture")]
    capture_drop_group: Vec<String>,
    #[cfg(feature = "native-capture")]
    capture_filename_control: Option<(egui::Rect, egui::Rect)>,
    #[cfg(feature = "native-capture")]
    capture_filename_disclosure: Option<(egui::Rect, egui::Rect)>,
    /// The File tab's preview, property rows and metadata header this frame.
    #[cfg(feature = "native-capture")]
    capture_file_tab: Option<native_capture::InspectorLayout>,
    /// The macOS metadata section's heading and summary this frame.
    #[cfg(feature = "native-capture")]
    capture_apple_double: native_capture::MetadataLayout,
    /// Frames since a metadata scene asked the inspector to scroll its
    /// summary into view, or `None` before it asks.
    #[cfg(feature = "native-capture")]
    capture_reveal_apple_double: Option<u8>,
    /// The inspector width before scene 102 narrowed it.
    #[cfg(feature = "native-capture")]
    capture_wide_inspector: Option<f32>,
    #[cfg(feature = "native-capture")]
    capture_filename_workflow: native_capture::WorkflowState,
    #[cfg(feature = "native-capture")]
    capture_pane_fractions: Option<[f32; 2]>,
    #[cfg(feature = "native-capture")]
    capture_pane_widths: [f32; 3],
    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    capture_outline_viewport: Option<egui::Rect>,
    view_mode: ViewMode,
    expanded_folders: BTreeSet<String>,
    applied_view_mode: ViewMode,
    /// View > Show Staged Changes: the list shows only the rows the next
    /// save changes.
    show_changes: bool,
    applied_show_changes: bool,
    applied_expanded_folders: BTreeSet<String>,
    /// The folders the current level has shown (#54 keeps one per level).
    history: FolderHistory,
    #[cfg(target_os = "macos")]
    positions: folder_positions::Positions,
    /// The levels behind the current one when it is an archive inside
    /// another, and the child Forward opens again (#54).
    levels: Levels<KeptLevel>,
    recent_archives: Vec<PathBuf>,
    pending_recent_archive: Option<(
        PathBuf,
        Option<arcforge_core::access::RecentArchiveBookmark>,
    )>,
    favorites_query: String,
    files_search_focus_pending: bool,
    pane_focus_requested: Option<pane_focus::Pane>,
    last_workspace_pane: Option<pane_focus::Pane>,
    /// The focused widget at the end of the last frame.
    workspace_focus: Option<egui::Id>,
    /// The headings of the drawn menu bar.
    menu_headings: Vec<egui::Id>,
    #[cfg(any(windows, test))]
    caption: desktop_menu::Caption,
    native_files_search_focused: bool,
    favorite_places: Vec<FavoritePlace>,
    favorite_label_edit: Option<(usize, String)>,
    filesystem: Option<FilesystemBrowser>,
    /// The folders the user lets an edition in the App Sandbox use.
    access: arcforge_core::access::Access,
    /// A command that waits for the user to allow a file or folder.
    file_access: Option<file_access::Waiting>,
    /// The archive that is opened again now that its folder is allowed.
    reopened_with_folder: Option<PathBuf>,
    /// The folder the user opened in Files last, until its listing is here.
    opened_place: Option<PathBuf>,
    filesystem_initialized: bool,
    filesystem_startup_expanded: bool,
    filesystem_error: Option<String>,
    expanded_places: BTreeSet<PathBuf>,
    selected_place: Option<PathBuf>,
    favorites_rows: Vec<FavoritesRow>,
    /// The selected Files row. A screen reader may visit a different row.
    files_cursor: Option<FilesCursor>,
    #[cfg(target_os = "macos")]
    files_reader: Option<FilesCursor>,
    files_scroll_to_cursor: bool,
    /// Whether the Files tree had the focus in the last frame.
    files_had_focus: bool,
    /// A click gave the Files tree its focus and no key was pressed since, so
    /// the item has no focus ring, as in File Explorer and Finder.
    files_focused_by_pointer: bool,
    /// AppKit can keep reporting the same position while tracking a menu.
    #[cfg(target_os = "macos")]
    files_hint_suppressed_at: Option<egui::Pos2>,
    /// The pane of the drawn search field that had the keyboard in the last
    /// frame.
    focused_search: Option<pane_focus::Pane>,
    /// A row asked for the keyboard, which an AppKit control may have (#733).
    render_view_requested: bool,
    show_file_archive_counts: bool,
    favorites_content_width: f32,
    favorites_names_only: bool,
    file_icons: Option<file_icons::FileIcons>,
    /// Started by the first Icons view.
    thumbnails: Option<thumbnails::Thumbnails>,
    show_sidebar: bool,
    /// Favorites and Inspector visibility as last saved.
    saved_panes: (bool, bool),
    /// The settings file exists but could not be read.
    settings_recovery: Option<preferences::SettingsRecovery>,
    settings_from_newer_version: bool,
    settings_notice_deadline: Option<std::time::Instant>,
    /// The view a newly opened archive starts in.
    preferred_view: ViewMode,
    large_list_icons: bool,
    column_mask: u16,
    auto_size_columns: bool,
    column_widths: [u16; arcforge_core::settings::ARCHIVE_COLUMN_SLOTS],
    column_resize: Option<ColumnResize>,
    column_order: columns::ColumnOrder,
    /// The heading being dragged to another place.
    column_move: Option<ColumnMove>,
    list_order: columns::Order,
    applied_list_order: columns::Order,
    saved_folders_first: bool,
    sidebar_width: f32,
    inspector_width: f32,
    #[cfg(target_os = "macos")]
    loaded_pane_sizes: Option<PaneSizes>,
    show_search: bool,
    forms: forms::Forms,
    clear_log: Option<forms::ClearLog>,
    desktop_toolbar_layout: DesktopToolbar,
    show_desktop_toolbar: bool,
    zip_write_profile: arcforge_core::settings::ZipWriteProfile,
    write_limits_dialog: Option<preferences::WriteLimitsDialog>,
    /// What extracting an archive does with its AppleDouble members, or
    /// whether it asks.
    apple_double_policy: AppleDoublePolicy,
    mac_metadata_dialog: Option<preferences::MacMetadataDialog>,
    reset_settings_dialog: Option<preferences::ResetSettingsDialog>,
    windows_workspace: bool,
    compact_files: bool,
    files_collapsed: bool,
    native_toolbar_attached: bool,
    #[cfg(windows)]
    windows_menu_bar_attached: bool,
    #[cfg(windows)]
    windows_full_screen: bool,
    #[cfg(any(windows, test))]
    windows_title_bar: Option<[f32; 3]>,
    #[cfg(any(windows, test))]
    windows_caption_buttons: Option<windows_workspace::CaptionButtons>,
    #[cfg(windows)]
    windows_title_menu_right: f32,
    caption_search: Option<egui::Rect>,
    native_archive_path_bounds: Option<egui::Rect>,
    native_files_controls: Option<egui::Rect>,
    native_preview_control: Option<egui::Rect>,
    #[cfg(target_os = "macos")]
    inspector_hex: macos_hex::InspectorHex,
    #[cfg(target_os = "macos")]
    name_evidence: macos_name_evidence::Disclosure,
    #[cfg(target_os = "macos")]
    quick_look_phase: quick_look::Phase,
    #[cfg(target_os = "macos")]
    embedded_quick_look: Option<EmbeddedQuickLook>,
    #[cfg(target_os = "macos")]
    register_native_preview_window: Option<PreviewWindowRegistration>,
    #[cfg(target_os = "macos")]
    preview_system_requested: bool,
    #[cfg(target_os = "macos")]
    quick_look_anchor: Option<(EntryId, egui::Rect)>,
    #[cfg(target_os = "macos")]
    native_pdf_preview_control: Option<bool>,
    native_startup_controls: [Option<egui::Rect>; 2],
    native_stops: native_stops::NativeStops,
    native_filename_review_attached: bool,
    native_extraction_form_attached: bool,
    native_extraction_conflicts_attached: bool,
    native_extraction_progress_attached: bool,
    extraction_progress_serial: u64,
    #[cfg(feature = "native-capture")]
    capture_extraction_progress: Option<native_capture::ProgressCapture>,
    #[cfg(feature = "native-capture")]
    capture_operations: Option<native_capture::OperationsCapture>,
    #[cfg(feature = "native-capture")]
    capture_earlier_forms: native_capture::EarlierForms,
    extraction_conflict_serial: u64,
    extraction_form_serial: u64,
    #[cfg(target_os = "macos")]
    extraction_space_workers: Vec<std::thread::JoinHandle<()>>,
    native_workspace_colors: Option<NativeWorkspaceColors>,
    increased_contrast: bool,
    system_contrast: Option<SystemContrast>,
    native_text_editing: bool,
    native_pane_scrollbars_always_visible: bool,
    native_disclosure_icons: Option<[egui::TextureHandle; 2]>,
    /// Height, in egui points, obscured by AppKit's full-size titlebar and
    /// toolbar. Only their background continues through this region.
    native_titlebar_inset: f32,
    native_toolbar_width: f32,
    native_favorites_width: f32,
    native_favorites_fraction: f32,
    native_inspector_width: f32,
    native_inspector_fraction: f32,
    native_inspector_in_titlebar: bool,
    inspector_tab: u8,
    /// The shell's own alert dialog, used instead of rfd's when set.
    native_alerts: Option<lifecycle::NativeAlertPresenter>,
    drop_choice: Option<disk_drop::DropChoice>,
    /// How to open a file that is an archive of another program (#1057).
    open_choice: Option<open_choice::OpenChoice>,
    #[cfg(target_os = "macos")]
    external_copy: Option<macos_external_copy::Review>,
    #[cfg(target_os = "macos")]
    missing_recent: Option<missing_recent::MissingRecent>,
    #[cfg(target_os = "macos")]
    recent_route: Option<u64>,
    #[cfg(target_os = "macos")]
    recent_after_job: Option<(Ticket, PathBuf)>,
    document_choice: Option<system_open::DocumentChoice>,
    /// The platform shell could not attach (#664).
    native_shell_failure: Option<shell_failure::ShellFailure>,
    /// Work that stopped for memory, asking whether it may take it.
    memory_prompt: Option<memory_prompt::MemoryPrompt>,
    /// Memory questions that wait for the one asked (#46).
    memory_questions: std::collections::VecDeque<memory_prompt::MemoryPrompt>,
    /// Tests and other operations that run beside the worker (#46).
    operations: operations::Operations,
    deferred_disk_drop: Option<(u64, Vec<PathBuf>)>,
    add_review: Option<add_inputs::AddReview>,
    cleanup_review: Option<portable_cleanup::CleanupReview>,
    new_archive: Option<new_archive::NewArchive>,
    conversion: conversion::Conversion,
    native_input_review: Option<lifecycle::NativeAlertPresenter>,
    /// The alert about a file that did not open (#150).
    open_failure: Option<open_failure::Pending>,
    /// The part of an archive an open panel is choosing a file for.
    /// The store of the app, when the shell has one.
    store: Option<Arc<dyn levels::Store>>,
    sidecar_choice: Option<open_failure::SidecarChoice>,
    /// The files chosen so far for the parts of the archive at the path,
    /// kept for its next open, such as after a password prompt.
    /// Each name is as the file system has it, which need not be UTF-8.
    sidecar_files: Option<SidecarFiles>,
    #[cfg(target_os = "macos")]
    incoming_sidecars: Option<SidecarFiles>,
    /// The platform's password prompt, installed by the desktop shell.
    native_passwords: Option<password_prompt::PasswordPresenter>,
    password_prompt: Option<password_prompt::Pending>,
    /// The system's credential store for remembered passwords (#49).
    credentials: Option<arcforge_core::archive::credentials::RememberedPasswords>,
    /// Store calls whose answers are reported when they come.
    store_jobs: Vec<credentials::StoreJob>,
    /// The replay of the alert inventory shows an alert.
    #[cfg(feature = "native-capture")]
    native_capture_alert: bool,
    /// Archive > Forget All Remembered Passwords is asking to confirm.
    forget_all_dialog: Option<credentials::ForgetAllDialog>,
    /// Archive > Set Password… is asking.
    archive_password: Option<archive_password::Dialog>,
    /// The archive opening with a password, to say where it came from.
    password_open: Option<password_prompt::OpenAttempt>,
    /// Where the password of the document with this token came from, so
    /// a refused one also leaves the store.
    password_source: Option<(u64, password_prompt::Source)>,
    /// The document whose typed password the user chose to remember, while
    /// nothing has checked it yet: a RAR 1.5-4 file has no check value, so
    /// it is remembered once a file decrypts with it.
    remember_when_checked: Option<u64>,
    /// The user's last answer to the choice to remember, kept for the
    /// prompt that asks again.
    remember_checked: bool,
    /// The lookup before this prompt found the store of remembered
    /// passwords unusable.
    password_store_unusable: bool,
    /// The word that a remembered password was used, put before the
    /// resumed action's own status.
    resume_note: Option<String>,
    /// Asks for a frame when a background thread has an answer. Set on
    /// each frame the shell services.
    repaint: Option<egui::Context>,
    /// The unlock the worker is running.
    unlocking: Option<password_prompt::Unlocking>,
    /// The action to repeat on the next frame, now that the session has
    /// the password, with the document it is for.
    resume_after_unlock: Option<(Arc<PreparedDocument>, password_prompt::Resume)>,
    /// Archive > Test Archive: the running test and the last result.
    testing: testing::TestState,
    recovery: recovery::RecoveryState,
    /// Scene 45 has opened its cut-off fixture.
    #[cfg(feature = "native-capture")]
    capture_open_failure_requested: bool,
    /// The scene that has started its extraction.
    #[cfg(feature = "native-capture")]
    capture_extraction_started: Option<native_capture::Scene>,
    /// Scene 46 has started its test.
    #[cfg(feature = "native-capture")]
    capture_test_requested: bool,
    /// Scene 65 has scanned the cut-off fixture.
    #[cfg(feature = "native-capture")]
    capture_scan_requested: bool,
    /// Scene 70 has opened the RAR fixture.
    #[cfg(feature = "native-capture")]
    capture_rar_open_requested: bool,
    /// Scene 74 or 81 and the expected document token after cancellation.
    /// On Windows a failed open leaves the previous document in place.
    #[cfg(feature = "native-capture")]
    capture_password_scene: Option<(native_capture::Scene, Option<u64>)>,
    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    capture_password_owner: Option<String>,
    #[cfg(feature = "native-capture")]
    capture_unlock_prompt_request: Option<password_prompt::PasswordRequest>,
    /// Scene 83 or 84 has asked its alert about temporary copies; the next
    /// scene starts once it is canceled and the capture has undone scene
    /// 83's edit or deleted scene 84's ended session.
    #[cfg(feature = "native-capture")]
    capture_temporary_scene: Option<native_capture::Scene>,
    #[cfg(feature = "native-capture")]
    capture_copy_edit: Option<native_capture::CopyEdit>,
    #[cfg(feature = "native-capture")]
    capture_editor_copy: Option<native_capture::EditorCaptureCopy>,
    /// Scene 153 has put its two files on the system clipboard.
    #[cfg(feature = "native-capture")]
    capture_collect_copied: bool,
    #[cfg(feature = "native-capture")]
    capture_crashed_session: Option<String>,
    /// Scene 75 has opened the RAR it edits.
    #[cfg(feature = "native-capture")]
    capture_rar_edit_open_requested: bool,
    /// Scene 76 has started Save As over the existing RAR.
    #[cfg(feature = "native-capture")]
    capture_rar_review_requested: bool,
    /// Scene 78 has started Save As to a new RAR, and the status its save
    /// reported.
    #[cfg(feature = "native-capture")]
    capture_rar_copy_requested: bool,
    #[cfg(feature = "native-capture")]
    capture_rar_saved_status: Option<String>,
    /// Scene 79 has pinned and expanded the capture folder in Files, and
    /// the scroll position it last asked the sidebar for.
    #[cfg(feature = "native-capture")]
    capture_files_pin_requested: bool,
    #[cfg(feature = "native-capture")]
    capture_files_scroll: Option<f32>,
    /// A scroll position for the Files list to apply on its next frame.
    #[cfg(feature = "native-capture")]
    capture_favorites_offset: Option<f32>,
    /// The Files list's visible area and its folder and archive rows drawn
    /// this frame.
    #[cfg(feature = "native-capture")]
    capture_favorites_viewport: Option<egui::Rect>,
    #[cfg(feature = "native-capture")]
    capture_favorites_rows: Vec<(PathBuf, egui::Rect)>,
    /// The open of scene 105 or 118, held after a report, with its scene.
    #[cfg(feature = "native-capture")]
    capture_status_hold: Option<(native_capture::Scene, Arc<jobs::open_hold::Hold>)>,
    #[cfg(feature = "native-capture")]
    capture_preparation_hold: Option<Arc<jobs::open_hold::Hold>>,
    #[cfg(feature = "native-capture")]
    capture_preparation_first_row: Option<String>,
    /// Scene 115's open of an archive inside another, held during its copy.
    #[cfg(feature = "native-capture")]
    capture_nested_hold: Option<Arc<jobs::open_hold::Hold>>,
    /// The applications of the system while a capture scene has its own.
    #[cfg(feature = "native-capture")]
    capture_applications: native_capture::SetAside,
    #[cfg(feature = "native-capture")]
    capture_memory: native_capture::MemoryCapture,
    /// Scene 80 has opened the self-extracting RAR.
    #[cfg(feature = "native-capture")]
    capture_sfx_open_requested: bool,
    /// Scene 85 has opened the volume set.
    #[cfg(feature = "native-capture")]
    capture_volume_set_open_requested: bool,
    /// Scene 87 has opened the compressed TAR.
    #[cfg(feature = "native-capture")]
    capture_tar_open_requested: bool,
    #[cfg(feature = "native-capture")]
    capture_add_requested: bool,
    #[cfg(feature = "native-capture")]
    capture_copies_paste_requested: bool,
    style_retina: Option<bool>,
    extraction: ExtractionDialog,
    extraction_defaults: extract_into::ExtractionDefaults,
    saving: Option<bool>,
    save_review: Option<save_review::Review>,
    /// A save over the opened file that waits for the user, who has to know
    /// what the change can do to the app the archive belongs to (#1039).
    pending_change: Option<change_warning::PendingSave>,
    /// The document token of the archive for which the user was told so.
    change_warned: Option<u64>,
    exporting_listing: Option<bool>,
    listing: listing::ListingExportState,
    message_export: message_export::State,
    filename_review: filename_review::FilenameReview,
    filename_preferences_path: Option<PathBuf>,
    /// The View > Appearance choice and where it is saved.
    appearance: Appearance,
    settings_path: Option<PathBuf>,
    settings_saver: Option<preferences::SettingsSaver>,
    /// The settings file as this window knows it, with every change it made
    /// since.
    stored: arcforge_core::settings::Settings,
    #[cfg(target_os = "macos")]
    use_system_viewer: Arc<preferences::PreviewChoice>,
    /// The saved presets (#48), as `stored` has them.
    presets: arcforge_core::settings::saved::SavedList<arcforge_core::archive::preset::Preset>,
    preset_work: forms::PresetWork,
    /// The preset the next new archive starts with (#48).
    next_preset: Option<preset_use::Used<arcforge_core::archive::preset::CreatePreset>>,
    /// The preset the next extraction form is filled in with.
    next_extraction_preset: Option<preset_use::Used<arcforge_core::archive::preset::ExtractPreset>>,
    /// Why the default preset was left out of the operation that starts.
    preset_left_out: Option<String>,
    /// The actions after an operation whose result was just applied.
    /// The actions of operations that ended, to start with the next frame.
    /// Several operations can end in one poll (#46).
    actions_ready: Vec<arcforge_core::archive::post_action::PostActions>,
    /// The window had the keyboard in the last frame. When it comes back
    /// the command line may have changed the presets.
    had_focus: bool,
    /// Favorites list hidden entries. Off by default, as in the platform's
    /// file manager.
    show_hidden_files: bool,
    opening_file: Option<open_file::OpeningFile>,
    opening_document: Option<(Ticket, PathBuf)>,
    /// Copies handed to other apps, in this window's private session folder.
    temporary: temporary_copies::TemporaryWork,
    /// Changes when another document opens or the document closes, so a
    /// decrypted copy is released with the document it came from.
    document_token: u64,
    /// The last token given to a document; each level of nested archives
    /// gets one of its own.
    last_document_token: u64,
    /// The nested open in progress and the entry it opens (#54).
    nested_opening: Option<(Ticket, NestedEntry)>,
    /// The platform's applications for Open With, when the shell supplies
    /// them.
    open_with: Option<open_with::OpenWith>,
    preferred_editors: std::collections::BTreeMap<String, String>,
    size_units: arcforge_core::settings::SizeUnits,
    relative_dates: bool,
    leave_out_download_mark: bool,
    /// Extensions of files that hold an archive but open in their own
    /// application, such as `docx`.
    not_archives: Arc<Vec<String>>,
    /// Whether Files lists the second and later volumes of a set too.
    list_every_volume: bool,
    activity: activity_log::ActivityLog,
    /// Open With > Other… for this entry, waiting for the window to prepare
    /// the platform's chooser.
    open_with_chooser: Option<open_with::PendingChooser>,
    /// For Open With lookups to ask for a frame when a list arrives.
    open_with_context: Option<egui::Context>,
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    archive_folders: archive_folders::Folders,
    help: help::Help,
    /// The archive file being moved or trashed.
    relocating: Option<relocation::Relocating>,
    post_actions: post_actions::PostActionRuns,
    /// The folder the Rename and Move save panel opens in.
    move_panel_folder: Option<PathBuf>,
    /// What the status bar says once the moved archive is open again.
    #[cfg(not(target_os = "macos"))]
    relocated_status: Option<String>,
    #[cfg(target_os = "macos")]
    relocated_status: Option<(Ticket, String)>,
    /// The archive file to move to the Trash once the window is at hand.
    trash_request: Option<PathBuf>,
    edit_pending: bool,
    /// The ticket of a pending Reopen revalidation. Only its own reply may
    /// clear the source conflict.
    revalidating: Option<Ticket>,
    /// A pending reload keeps the current document until its own reply succeeds.
    reloading: Option<(Ticket, lifecycle::Reload)>,
    /// The generation at which the unsaved-changes alert could not be shown.
    /// Repeating the transition at that generation discards the edits.
    alert_unavailable: Option<u64>,
    /// A transition (Open, Close, Revert, Close Window) waiting for its
    /// decision or its save.
    transition: Option<PendingTransition>,
    preview: Option<PreparedPreview>,
    range_preview: Option<range_preview::Page>,
    preview_request: Option<PendingPreview>,
    #[cfg(target_os = "macos")]
    pending_layout: Option<PendingLayout>,
    #[cfg(target_os = "macos")]
    after_delete: Option<(Ticket, RowKey, egui::Context)>,
    #[cfg(target_os = "macos")]
    moving_to: Option<(Ticket, String)>,
    #[cfg(target_os = "macos")]
    move_notice: Option<macos_move::Notice>,
    /// The last preview started with a selection and not because the user
    /// asked for it.
    preview_automatic: bool,
    /// The running save, so a wrong password can ask again and repeat it.
    save_request: Option<(Ticket, jobs::SaveDestination, Option<std::time::Duration>)>,
    preview_window: Option<(u64, EntryId)>,
    preview_image_order: Option<Vec<EntryId>>,
    preview_image_view: preview_image_view::ImageView,
    preview_fullscreen_requested: bool,
    preview_all_text_selected: bool,
    preview_select_all_requested: bool,
    preview_copy_requested: bool,
    preview_hex_copy: Option<PendingHexCopy>,
    pdf_preview: Option<Result<preview_pdf::PdfPreview, String>>,
    preview_image_decoder: Option<PreviewImageDecoder>,
    preview_texture: Option<egui::TextureHandle>,
    preview_show_image: bool,
    preview_hex: bool,
    preview_pages: [usize; 2],
    /// Block heights of the Rendered view in the inspector and the window.
    preview_formatted_layouts: [preview_formatted::Layout; 2],
    policy: FilenamePolicy,
    query: String,
    folder: Option<String>,
    applied_query: String,
    applied_folder: Option<String>,
    path_input: OsString,
    show_open_path: bool,
    native_open_path_attached: bool,
    open_path_dialog: open_path::OpenPathDialog,
    native_picker_request: Option<NativePickerPurpose>,
    native_picker: Option<PendingNativePicker>,
    native_picker_presenter: Option<FilePickerPresenter>,
    show_inspector: bool,
    /// Keyboard destination after leaving the narrow Windows Inspector.
    inspector_return: Option<egui::Id>,
    generation: u64,
    request: u64,
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    native_archive_drag_attached: bool,
    #[cfg(target_os = "macos")]
    drag_file_urls: moving::outbound::file_urls::DragFileUrls,
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    archive_drags: Vec<ArchiveDragWork>,
    current: Option<Ticket>,
    /// The open that waits for canceled ones to end, and the status it
    /// shows once it starts.
    waiting_open: Option<(Ticket, String)>,
    /// The time left of the phase the running open is in, from its reports.
    open_estimate: Option<(Ticket, arcforge_core::archive::OpenEstimate)>,
    opening_rows: Option<(Ticket, jobs::OpeningRows)>,
    blocks_selection: bool,
    source_changed: bool,
    status: String,
    status_announcement: status_announcement::StatusAnnouncement,
    /// The archive search query before an input method's candidate.
    search_composition: search_composition::SearchComposition,
    /// Ready-to-render text; escape diagnostics and native paths at their typed
    /// boundary so rendering cannot double-escape a Windows path separator.
    error: Option<String>,
}

impl Default for ArchiveWorkspace {
    fn default() -> Self {
        Self::new(None)
    }
}

impl ArchiveWorkspace {
    pub fn new(initial_path: Option<PathBuf>) -> Self {
        Self {
            initial_path,
            managed_windows: false,
            #[cfg(target_os = "macos")]
            macos_title_depth: 0,
            new_window_requested: false,
            quit_requested: false,
            window_open_request: None,
            window_close_canceled: false,
            stop_writing: None,
            session_ending: false,
            left_behind: None,
            #[cfg(target_os = "macos")]
            quits_with_window: false,
            #[cfg(target_os = "macos")]
            folder_request: None,
            system_open: None,
            file_manager_action: None,
            #[cfg(test)]
            edition: arcforge_core::BuildVariant::Full.into(),
            kept_level: arcforge_core::Level::Free,
            seen_level: arcforge_core::level::revision(),
            not_opened: None,
            worker: None,
            document: None,
            rows: Vec::new(),
            selected: None,
            selected_folder: None,
            selected_entries: BTreeSet::new(),
            marquee: None,
            marquee_lanes: Vec::new(),
            selected_folders: BTreeSet::new(),
            selected_staged: BTreeSet::new(),
            selection_anchor: None,
            keyboard_row: None,
            inline_rename: None,
            direct_mode: false,
            direct_save_due: false,
            direct_reselect: Vec::new(),
            direct_view: None,
            direct_refilter: false,
            drop_bar: drop_bar::DropBar::default(),
            collection: None,
            pending_text_history: None,
            inline_rename_ime_discard: false,
            rename_in_flight: None,
            select_after_rename: None,
            reveal_after_filter: None,
            #[cfg(target_os = "macos")]
            extract_revealed: false,
            apple_double: apple_double_view::AppleDoubleViews::default(),
            apple_double_section_height: 0.0,
            command_after_rename: None,
            saved_filters: Settings::default().saved(),
            selecting: None,
            #[cfg(target_os = "macos")]
            clear_filter_search: false,
            created_folder: None,
            comment_draft: None,
            clipboard: None,
            transfers: file_transfer::Transfers::default(),
            spring: None,
            drag_owner: Arc::new(()),
            pending_drop: None,
            contents_view_generation: 0,
            visible_rows: 0..0,
            reveal_keyboard_row: None,
            icon_columns: 1,
            native_context_menus: false,
            context_menu: None,
            drawn_menu: None,
            selected_row_rect: None,
            list_rect: None,
            #[cfg(feature = "native-capture")]
            capture_entry_menu: None,
            #[cfg(feature = "native-capture")]
            capture_rows: Vec::new(),
            #[cfg(feature = "native-capture")]
            capture_names: Vec::new(),
            #[cfg(feature = "native-capture")]
            capture_icon_rows: Vec::new(),
            #[cfg(feature = "native-capture")]
            capture_readme_modified: None,
            #[cfg(feature = "native-capture")]
            capture_drop_target: None,
            #[cfg(feature = "native-capture")]
            capture_drop_group: Vec::new(),
            #[cfg(feature = "native-capture")]
            capture_filename_control: None,
            #[cfg(feature = "native-capture")]
            capture_filename_disclosure: None,
            #[cfg(feature = "native-capture")]
            capture_file_tab: None,
            #[cfg(feature = "native-capture")]
            capture_apple_double: native_capture::MetadataLayout::default(),
            #[cfg(feature = "native-capture")]
            capture_reveal_apple_double: None,
            #[cfg(feature = "native-capture")]
            capture_wide_inspector: None,
            #[cfg(feature = "native-capture")]
            capture_filename_workflow: native_capture::WorkflowState::default(),
            #[cfg(feature = "native-capture")]
            capture_pane_fractions: None,
            #[cfg(feature = "native-capture")]
            capture_pane_widths: [0.0; 3],
            #[cfg(all(feature = "native-capture", target_os = "macos"))]
            capture_outline_viewport: None,
            view_mode: ViewMode::Outline,
            expanded_folders: BTreeSet::new(),
            applied_view_mode: ViewMode::Outline,
            show_changes: false,
            applied_show_changes: false,
            applied_expanded_folders: BTreeSet::new(),
            history: FolderHistory::default(),
            #[cfg(target_os = "macos")]
            positions: folder_positions::Positions::default(),
            levels: Levels::default(),
            nested_opening: None,
            last_document_token: 0,
            recent_archives: Vec::new(),
            pending_recent_archive: None,
            favorites_query: String::new(),
            files_search_focus_pending: false,
            pane_focus_requested: None,
            last_workspace_pane: None,
            workspace_focus: None,
            menu_headings: Vec::new(),
            #[cfg(any(windows, test))]
            caption: desktop_menu::Caption::default(),
            native_files_search_focused: false,
            favorite_places: Vec::new(),
            favorite_label_edit: None,
            filesystem: None,
            access: arcforge_core::access::Access::default(),
            file_access: None,
            reopened_with_folder: None,
            opened_place: None,
            filesystem_initialized: false,
            filesystem_startup_expanded: false,
            filesystem_error: None,
            expanded_places: BTreeSet::new(),
            selected_place: None,
            favorites_rows: Vec::new(),
            files_cursor: None,
            #[cfg(target_os = "macos")]
            files_reader: None,
            files_scroll_to_cursor: false,
            files_had_focus: false,
            files_focused_by_pointer: false,
            #[cfg(target_os = "macos")]
            files_hint_suppressed_at: None,
            focused_search: None,
            render_view_requested: false,
            show_file_archive_counts: true,
            favorites_content_width: 0.0,
            favorites_names_only: false,
            file_icons: None,
            thumbnails: None,
            show_sidebar: true,
            saved_panes: (true, true),
            settings_recovery: None,
            settings_from_newer_version: false,
            settings_notice_deadline: None,
            preferred_view: ViewMode::Outline,
            large_list_icons: false,
            column_mask: Column::initial_mask(),
            auto_size_columns: true,
            column_widths: [0; arcforge_core::settings::ARCHIVE_COLUMN_SLOTS],
            column_resize: None,
            column_order: columns::ColumnOrder::default(),
            column_move: None,
            list_order: columns::Order::default(),
            applied_list_order: columns::Order::default(),
            saved_folders_first: false,
            sidebar_width: 0.0,
            inspector_width: 0.0,
            #[cfg(target_os = "macos")]
            loaded_pane_sizes: None,
            show_search: false,
            forms: forms::Forms::default(),
            clear_log: None,
            desktop_toolbar_layout: DesktopToolbar::default(),
            show_desktop_toolbar: true,
            zip_write_profile: arcforge_core::settings::ZipWriteProfile::default(),
            write_limits_dialog: None,
            apple_double_policy: AppleDoublePolicy::default(),
            mac_metadata_dialog: None,
            reset_settings_dialog: None,
            windows_workspace: false,
            compact_files: false,
            files_collapsed: false,
            native_toolbar_attached: false,
            #[cfg(windows)]
            windows_menu_bar_attached: false,
            #[cfg(windows)]
            windows_full_screen: false,
            #[cfg(any(windows, test))]
            windows_title_bar: None,
            #[cfg(any(windows, test))]
            windows_caption_buttons: None,
            #[cfg(windows)]
            windows_title_menu_right: 0.0,
            caption_search: None,
            native_archive_path_bounds: None,
            native_files_controls: None,
            native_preview_control: None,
            #[cfg(target_os = "macos")]
            inspector_hex: Default::default(),
            #[cfg(target_os = "macos")]
            name_evidence: Default::default(),
            #[cfg(target_os = "macos")]
            quick_look_phase: quick_look::Phase::default(),
            #[cfg(target_os = "macos")]
            embedded_quick_look: None,
            #[cfg(target_os = "macos")]
            register_native_preview_window: None,
            #[cfg(target_os = "macos")]
            preview_system_requested: false,
            #[cfg(target_os = "macos")]
            quick_look_anchor: None,
            #[cfg(target_os = "macos")]
            native_pdf_preview_control: None,
            native_startup_controls: [None; 2],
            native_stops: native_stops::NativeStops::default(),
            native_filename_review_attached: false,
            native_extraction_form_attached: false,
            native_extraction_conflicts_attached: false,
            native_extraction_progress_attached: false,
            extraction_progress_serial: 0,
            #[cfg(feature = "native-capture")]
            capture_extraction_progress: None,
            #[cfg(feature = "native-capture")]
            capture_operations: None,
            #[cfg(feature = "native-capture")]
            capture_earlier_forms: Default::default(),
            extraction_conflict_serial: 0,
            extraction_form_serial: 0,
            #[cfg(target_os = "macos")]
            extraction_space_workers: Vec::new(),
            native_workspace_colors: None,
            increased_contrast: false,
            system_contrast: None,
            native_text_editing: false,
            native_pane_scrollbars_always_visible: false,
            native_disclosure_icons: None,
            native_titlebar_inset: 0.0,
            native_toolbar_width: 0.0,
            native_favorites_width: 0.0,
            native_favorites_fraction: 0.0,
            native_inspector_width: 0.0,
            native_inspector_fraction: 0.0,
            native_inspector_in_titlebar: true,
            inspector_tab: 0,
            native_alerts: None,
            drop_choice: None,
            open_choice: None,
            #[cfg(target_os = "macos")]
            external_copy: None,
            #[cfg(target_os = "macos")]
            missing_recent: None,
            #[cfg(target_os = "macos")]
            recent_route: None,
            #[cfg(target_os = "macos")]
            recent_after_job: None,
            document_choice: None,
            native_shell_failure: None,
            memory_prompt: None,
            memory_questions: Default::default(),
            operations: Default::default(),
            deferred_disk_drop: None,
            add_review: None,
            cleanup_review: None,
            new_archive: None,
            conversion: conversion::Conversion::default(),
            native_input_review: None,
            open_failure: None,
            store: None,
            sidecar_choice: None,
            sidecar_files: None,
            #[cfg(target_os = "macos")]
            incoming_sidecars: None,
            native_passwords: None,
            password_prompt: None,
            credentials: None,
            store_jobs: Vec::new(),
            #[cfg(feature = "native-capture")]
            native_capture_alert: false,
            forget_all_dialog: None,
            archive_password: None,
            password_open: None,
            password_source: None,
            remember_when_checked: None,
            remember_checked: false,
            password_store_unusable: false,
            resume_note: None,
            repaint: None,
            unlocking: None,
            resume_after_unlock: None,
            testing: testing::TestState::default(),
            recovery: recovery::RecoveryState::default(),
            #[cfg(feature = "native-capture")]
            capture_open_failure_requested: false,
            #[cfg(feature = "native-capture")]
            capture_extraction_started: None,
            #[cfg(feature = "native-capture")]
            capture_test_requested: false,
            #[cfg(feature = "native-capture")]
            capture_scan_requested: false,
            #[cfg(feature = "native-capture")]
            capture_rar_open_requested: false,
            #[cfg(feature = "native-capture")]
            capture_password_scene: None,
            #[cfg(all(feature = "native-capture", target_os = "macos"))]
            capture_password_owner: None,
            #[cfg(feature = "native-capture")]
            capture_unlock_prompt_request: None,
            #[cfg(feature = "native-capture")]
            capture_temporary_scene: None,
            #[cfg(feature = "native-capture")]
            capture_copy_edit: None,
            #[cfg(feature = "native-capture")]
            capture_editor_copy: None,
            #[cfg(feature = "native-capture")]
            capture_collect_copied: false,
            #[cfg(feature = "native-capture")]
            capture_crashed_session: None,
            #[cfg(feature = "native-capture")]
            capture_rar_edit_open_requested: false,
            #[cfg(feature = "native-capture")]
            capture_rar_review_requested: false,
            #[cfg(feature = "native-capture")]
            capture_rar_copy_requested: false,
            #[cfg(feature = "native-capture")]
            capture_rar_saved_status: None,
            #[cfg(feature = "native-capture")]
            capture_files_pin_requested: false,
            #[cfg(feature = "native-capture")]
            capture_files_scroll: None,
            #[cfg(feature = "native-capture")]
            capture_favorites_offset: None,
            #[cfg(feature = "native-capture")]
            capture_favorites_viewport: None,
            #[cfg(feature = "native-capture")]
            capture_favorites_rows: Vec::new(),
            #[cfg(feature = "native-capture")]
            capture_status_hold: None,
            #[cfg(feature = "native-capture")]
            capture_preparation_hold: None,
            #[cfg(feature = "native-capture")]
            capture_preparation_first_row: None,
            #[cfg(feature = "native-capture")]
            capture_nested_hold: None,
            #[cfg(feature = "native-capture")]
            capture_applications: None,
            #[cfg(feature = "native-capture")]
            capture_memory: Default::default(),
            #[cfg(feature = "native-capture")]
            capture_sfx_open_requested: false,
            #[cfg(feature = "native-capture")]
            capture_volume_set_open_requested: false,
            #[cfg(feature = "native-capture")]
            capture_tar_open_requested: false,
            #[cfg(feature = "native-capture")]
            capture_add_requested: false,
            #[cfg(feature = "native-capture")]
            capture_copies_paste_requested: false,
            style_retina: None,
            extraction: ExtractionDialog::default(),
            extraction_defaults: extract_into::ExtractionDefaults::default(),
            saving: None,
            save_review: None,
            pending_change: None,
            change_warned: None,
            exporting_listing: None,
            listing: listing::ListingExportState::default(),
            message_export: message_export::State::default(),
            filename_review: filename_review::FilenameReview::default(),
            filename_preferences_path: None,
            appearance: Appearance::System,
            settings_path: None,
            settings_saver: None,
            stored: arcforge_core::settings::Settings::default(),
            #[cfg(target_os = "macos")]
            use_system_viewer: Arc::new(preferences::PreviewChoice::new()),
            presets: Settings::default().presets(),
            preset_work: forms::PresetWork::default(),
            next_preset: None,
            next_extraction_preset: None,
            preset_left_out: None,
            actions_ready: Vec::new(),
            had_focus: true,
            show_hidden_files: false,
            opening_file: None,
            opening_document: None,
            temporary: temporary_copies::TemporaryWork::default(),
            document_token: 0,
            open_with: None,
            preferred_editors: std::collections::BTreeMap::new(),
            size_units: arcforge_core::settings::SizeUnits::default(),
            relative_dates: false,
            leave_out_download_mark: false,
            not_archives: Arc::new(arcforge_core::settings::Settings::default().not_archives()),
            list_every_volume: false,
            activity: activity_log::ActivityLog::default(),
            open_with_chooser: None,
            open_with_context: None,
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            archive_folders: archive_folders::Folders::default(),
            help: help::Help::default(),
            relocating: None,
            post_actions: post_actions::PostActionRuns::default(),
            move_panel_folder: None,
            relocated_status: None,
            trash_request: None,
            edit_pending: false,
            revalidating: None,
            reloading: None,
            alert_unavailable: None,
            transition: None,
            preview: None,
            preview_request: None,
            #[cfg(target_os = "macos")]
            pending_layout: None,
            #[cfg(target_os = "macos")]
            after_delete: None,
            #[cfg(target_os = "macos")]
            moving_to: None,
            #[cfg(target_os = "macos")]
            move_notice: None,
            range_preview: None,
            preview_automatic: false,
            save_request: None,
            preview_window: None,
            preview_image_order: None,
            preview_image_view: preview_image_view::ImageView::default(),
            preview_fullscreen_requested: false,
            preview_all_text_selected: false,
            preview_select_all_requested: false,
            preview_copy_requested: false,
            preview_hex_copy: None,
            pdf_preview: None,
            preview_image_decoder: None,
            preview_texture: None,
            preview_show_image: false,
            preview_hex: false,
            preview_pages: [0; 2],
            preview_formatted_layouts: Default::default(),
            policy: FilenamePolicy::default(),
            query: String::new(),
            folder: None,
            applied_query: String::new(),
            applied_folder: None,
            path_input: OsString::new(),
            show_open_path: false,
            native_open_path_attached: false,
            open_path_dialog: open_path::OpenPathDialog::default(),
            native_picker_request: None,
            native_picker: None,
            native_picker_presenter: None,
            show_inspector: true,
            inspector_return: None,
            generation: 0,
            request: 0,
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            native_archive_drag_attached: false,
            #[cfg(target_os = "macos")]
            drag_file_urls: Default::default(),
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            archive_drags: Vec::new(),
            current: None,
            waiting_open: None,
            open_estimate: None,
            opening_rows: None,
            blocks_selection: false,
            source_changed: false,
            status: "Open an archive or drop one file into the workspace.".into(),
            status_announcement: Default::default(),
            search_composition: Default::default(),
            error: None,
        }
    }

    /// Drain worker results, including the actions they started, even when
    /// eframe skips the interface of a minimized or covered window. Other
    /// windows may also be waiting for rows cut or copied here (#55).
    pub fn poll_background(&mut self, context: &egui::Context) {
        self.keep_level();
        self.follow_level(context);
        self.poll();
        #[cfg(target_os = "macos")]
        self.refresh_archive_visibility(context);
        #[cfg(target_os = "macos")]
        self.poll_extraction_filter(context);
        #[cfg(target_os = "macos")]
        self.poll_extraction_space(context);
        #[cfg(target_os = "macos")]
        self.poll_inspector_hex_copy(context);
        // A minimized window gets only this pass, and the user who hid it
        // waits for the notification of the actions (#785).
        for actions in std::mem::take(&mut self.actions_ready) {
            self.run_post_actions(actions, context);
        }
        self.service_file_manager_action(context);
        self.save_opened_recent_archive(context);
        self.poll_transfers(context);
        self.poll_post_actions(context);
        self.poll_closed_icon_change(context);
        // The native viewer may outlive the last frame of a minimized
        // document. Retire its bytes as soon as a worker detects a change.
        #[cfg(target_os = "macos")]
        if self.source_changed {
            self.thumbnails = None;
            if self.preview_window.is_some()
                || self.preview.is_some()
                || self.range_preview.is_some()
                || self.preview_request.is_some()
            {
                self.clear_preview();
            }
        }
    }

    /// The window title for Windows and Linux, where the title bar is the
    /// document's edited indicator: `*name.zip - ArcForge` while edits are
    /// staged. macOS shows the archive name and the close button's edited dot
    /// through AppKit instead.
    pub fn portable_window_title(&self) -> String {
        if self.new_archive_is_alone() {
            return new_archive::platform_case("New Archive");
        }
        let separator = if cfg!(windows) { " - " } else { " — " };
        match &self.document {
            None => "ArcForge".into(),
            // An archive inside another names its chain, innermost first:
            // `inner.zip - outer.zip - ArcForge` (#54).
            Some(document) => self.chain_title(document, separator),
        }
    }

    pub fn toolbar_state(&self) -> ToolbarState {
        let idle = self.workspace_idle();
        let has_archive = self.document.is_some();
        let ready = has_archive && !self.blocks_selection && !self.source_changed && idle;
        let can_history = has_archive && idle && !self.blocks_selection;
        // Direct Mode has saved each change already; there is no staged
        // step to take back (#102).
        let can_undo_redo = can_history && !self.direct_mode;
        // A nested ZIP can still save its private child copy even when the
        // enclosing archive changed. Save-back rechecks the enclosing file.
        let can_save_copy = ready || (can_history && self.levels.is_nested());
        let supports = |operation| self.supports(operation);
        let can_extract = ready && supports(ArchiveCapability::Extract);
        let can_preview = ready
            && supports(ArchiveCapability::Preview)
            && self
                .selected
                .and_then(|id| self.document.as_ref()?.entry(id))
                .is_some_and(|entry| !entry.is_directory);
        let can_open_preview_window =
            can_preview && self.archive_selection_count() == 1 && self.selected_folder.is_none();
        let dirty = self.has_unsaved_changes();
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        let mounting = self.archive_folders.can_cancel();
        #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
        let mounting = false;
        ToolbarState {
            title: self.document.as_ref().map_or_else(
                || "Untitled".into(),
                |document| {
                    let name = level_label(&document.snapshot);
                    #[cfg(target_os = "macos")]
                    if self.macos_title_depth != 0
                        && let Some(parent) = self.macos_title_source().and_then(Path::parent)
                        && !parent.as_os_str().is_empty()
                    {
                        let context = parent
                            .ancestors()
                            .nth(self.macos_title_depth)
                            .and_then(|prefix| parent.strip_prefix(prefix).ok())
                            .unwrap_or(parent);
                        return format!("{name} — {}", native_path::display(context));
                    }
                    name
                },
            ),
            subtitle: if self.direct_mode {
                direct_mode::ACTIVE.into()
            } else if let Some(collecting) = self.collect_indicator() {
                collecting
            } else {
                self.chain_subtitle()
            },
            dirty,
            can_delete: (ready
                && supports(ArchiveCapability::Delete)
                && self.selection_count() > 0)
                || self.can_remove_from_collection(),
            can_rename: ready
                && supports(ArchiveCapability::Rename)
                && self.rename_selection_available(),
            can_edit_comment: ready && supports(ArchiveCapability::EditComment),
            can_move: ready && supports(ArchiveCapability::Rename),
            can_copy: ready && supports(ArchiveCapability::CopyEntries),
            can_new_folder: ready && supports(ArchiveCapability::NewFolder),
            can_add: ready && supports(ArchiveCapability::AddFiles),
            can_undo: can_undo_redo
                && self
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.edits.can_undo()),
            can_redo: can_undo_redo
                && self
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.edits.can_redo()),
            can_save: ready
                && dirty
                && supports(ArchiveCapability::SaveCopy)
                && supports(ArchiveCapability::ReplaceArchive),
            can_save_as: can_save_copy && dirty && supports(ArchiveCapability::SaveCopy),
            can_convert_archive: self.can_convert_archive(),
            can_reopen: has_archive && idle && (dirty || self.source_changed),
            #[cfg(target_os = "macos")]
            can_open_as_folder: self.can_open_as_folder(),
            #[cfg(target_os = "macos")]
            can_use_folders: idle && !self.blocks_selection,
            can_open_as: has_archive
                && idle
                && !dirty
                && self.can_read_entry_again()
                && self.document.as_ref().is_some_and(|document| {
                    document.snapshot.location.as_ref().is_some_and(|location| {
                        !location.alternatives(self.edition().level).is_empty()
                    })
                }),
            can_filename_encoding: ready && supports(ArchiveCapability::ReinterpretNames),
            can_cleanup: ready
                && supports(ArchiveCapability::Delete)
                && supports(ArchiveCapability::SaveCopy)
                && supports(ArchiveCapability::Extract),
            can_convert_filenames: ready && supports(ArchiveCapability::ConvertFilenames),
            can_change_password: self.can_change_password(ready),
            can_export_listing: ready && supports(ArchiveCapability::Info),
            can_export_listing_selection: ready
                && supports(ArchiveCapability::Info)
                && self.archive_selection_count() > 0,
            can_export_messages: can_extract && self.selection_exports_messages(),
            can_open: self.can_open_archive(),
            can_open_settings: self.can_open_settings(),
            can_open_by_path: self.can_open_by_path(),
            can_choose_write_limits: self.can_choose_write_limits(),
            can_choose_mac_metadata: self.can_choose_write_limits(),
            can_close: has_archive && idle,
            can_extract_all: can_extract
                && self
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.totals.entries != 0 || !dirty),
            can_extract_selected: can_extract && self.archive_selection_count() > 0,
            can_test: self.can_test(ready),
            remembers_passwords: self.credentials.is_some(),
            can_forget_password: self.can_forget_remembered_password(),
            can_forget_all_passwords: self.can_forget_all_passwords(),
            can_repair: self.can_use_recovery(ready, |data| data.record),
            can_rebuild_volumes: self.can_use_recovery(ready, |data| data.volume_set),
            can_preview,
            can_open_preview_window,
            can_browse_images: can_open_preview_window && self.selected_is_preview_image(),
            can_select_all: has_archive && !self.blocks_selection && idle,
            can_clear_selection: self.selection_count() != 0 && !self.blocks_selection && idle,
            can_select_by_filter: has_archive && self.can_open_settings(),
            can_cancel: mounting
                || self.can_stop_presented_operation()
                || self.can_stop_archive_drag()
                || (self.add_review.is_some() && !self.add_confirmation_open())
                || self
                    .cleanup_review
                    .as_ref()
                    .is_some_and(|review| !review.alert_open())
                || self.relocating.is_some()
                || self.post_actions.can_stop()
                || (self.current.is_some()
                    && !self.native_picker_pending()
                    && self.saving != Some(true)
                    && !self.conversion.cancel_requested()
                    && !self
                        .new_archive
                        .as_ref()
                        .is_some_and(|creation| creation.cancel_requested)
                    && !self.opening_file.as_ref().is_some_and(|file| file.stopped)
                    && self.testing.running != Some(true)
                    && !self.recovery.cancel_requested()
                    && !matches!(
                        self.extraction.state,
                        ExtractionState::Running {
                            cancel_requested: true,
                            ..
                        }
                    )),
            can_search: has_archive && !self.source_changed && idle,
            can_search_files: idle && self.files_search_available(),
            can_refresh_files: self.show_sidebar && self.selected_place.is_some(),
            can_cycle_panes: self.can_cycle_panes(),
            search_visible: self.show_search || !self.query.is_empty(),
            can_change_view: has_archive && !self.source_changed && idle,
            can_go_back: idle && self.can_step(true),
            can_go_forward: idle && self.can_step(false),
            can_open_selected_folder: self.can_open_selected(),
            can_go_to_enclosing_folder: self.can_go_up(),
            favorites_visible: self.show_sidebar && !self.files_collapsed,
            inspector_visible: self.show_inspector,
            window_width: self
                .native_toolbar_width
                .round()
                .clamp(0.0, f32::from(u16::MAX)) as u16,
            favorites_width: self
                .native_favorites_width
                .round()
                .clamp(0.0, f32::from(u16::MAX)) as u16,
            favorites_fraction_per_mille: (self.native_favorites_fraction * 1_000.0)
                .round()
                .clamp(0.0, 1_000.0) as u16,
            inspector_width: self
                .native_inspector_width
                .round()
                .clamp(0.0, f32::from(u16::MAX)) as u16,
            inspector_fraction_per_mille: (self.native_inspector_fraction * 1_000.0)
                .round()
                .clamp(0.0, 1_000.0) as u16,
            inspector_in_titlebar: self.native_inspector_in_titlebar,
            inspector_has_archive: has_archive,
            inspector_tab: self.inspector_tab,
            archive_view: self.view_mode,
            large_list_icons: self.large_list_icons,
            can_change_folder_order: self.can_change_folder_order(),
            folders_first: self.applied_list_order.folders_first,
            sort: self
                .applied_list_order
                .sort
                .map(|sort| (sort.column, sort.descending)),
            column_mask: self.column_mask,
            auto_size_columns: self.auto_size_columns,
            can_show_changes: idle
                && self
                    .document
                    .as_ref()
                    .is_some_and(|document| self.show_changes || document.has_row_changes()),
            showing_changes: self.show_changes,
            can_toggle_direct_mode: self.can_toggle_direct_mode(),
            direct_mode: self.direct_mode,
            can_toggle_collect: self.can_toggle_collect(),
            collecting: self.collecting(),
            can_create_from_collection: self.can_create_from_collection(),
            can_clear_collection: self.can_clear_collection(),
            search_query: self.query.clone(),
            appearance: self.appearance,
            hidden_files_visible: self.show_hidden_files,
            can_reveal_settings: self.help_item_enabled(HelpItem::RevealSettings),
            can_move_archive: self.can_move_archive(),
            can_trash_archive: self.can_trash_archive(),
            move_places: self.move_places(),
            create_presets: self.preset_menu(arcforge_core::archive::preset::PresetKind::Create),
            extract_presets: self.preset_menu(arcforge_core::archive::preset::PresetKind::Extract),
        }
    }

    /// Opt in from a real desktop host. Rendering alone never scans local folders.
    pub fn enable_filesystem_favorites(&mut self, context: &egui::Context) {
        if self.filesystem_initialized {
            return;
        }
        self.filesystem_initialized = true;
        if self.filename_preferences_path.is_none() {
            self.filename_preferences_path = dirs::config_dir()
                .map(|path| path.join("ArcForge").join("filename-decisions.json"));
        }
        match FilesystemBrowser::new(context.clone()) {
            Ok(mut browser) => {
                browser.set_show_hidden(self.show_hidden_files);
                browser.set_list_every_volume(self.list_every_volume);
                browser.set_not_archives(self.not_archives.clone());
                browser.set_access(self.access.clone());
                if let Err(error) = browser.set_custom_places(&self.favorite_places) {
                    self.filesystem_error = Some(error);
                }
                if let Err(error) = browser.watch(&self.expanded_places) {
                    self.filesystem_error = Some(error);
                }
                self.filesystem = Some(browser);
            }
            Err(error) => self.filesystem_error = Some(format!("Could not load Files: {error}")),
        }
    }

    /// Capture only after discovery and the one initial place scan have settled.
    pub fn filesystem_favorites_ready(&self) -> bool {
        self.filesystem_startup_expanded
            && self.filesystem.as_ref().is_some_and(|browser| {
                !browser.roots_pending()
                    && self
                        .expanded_places
                        .iter()
                        .all(|path| !browser.pending(path))
            })
    }

    pub fn filesystem_favorites_startup_error(&self) -> Option<&str> {
        self.filesystem
            .is_none()
            .then_some(self.filesystem_error.as_deref())
            .flatten()
    }

    fn poll_filesystem_favorites(&mut self) {
        self.poll_filesystem_favorites_with(filesystem::startup_place);
    }

    /// `startup_place` picks the place Files selects at start and says
    /// whether to list it, so a test can apply the macOS rule anywhere.
    fn poll_filesystem_favorites_with(
        &mut self,
        startup_place: impl FnOnce(&[filesystem::Place]) -> Option<filesystem::StartupPlace>,
    ) {
        let Some(browser) = &mut self.filesystem else {
            return;
        };
        let mut changed = browser.poll();
        if !self.filesystem_startup_expanded && !browser.roots_pending() {
            self.filesystem_startup_expanded = true;
            // A protected place stays closed until the user opens it (#671).
            if let Some(place) = startup_place(browser.roots()) {
                // Unless the user has chosen an item by now.
                if self.files_cursor.is_none() {
                    self.selected_place = Some(place.path.clone());
                }
                // Windows keeps the selected root available to Tab without
                // opening an unsolicited tree over the recent archives.
                if place.list && !self.windows_workspace {
                    self.expanded_places.insert(place.path.clone());
                    if let Err(error) = browser.request(place.path) {
                        self.filesystem_error = Some(error);
                    }
                    if let Err(error) = browser.watch(&self.expanded_places) {
                        self.filesystem_error = Some(error);
                    }
                }
            }
            changed = true;
        }
        if changed {
            if let Some(icons) = &mut self.file_icons {
                icons.invalidate_disk_icons();
            }
            self.rebuild_favorites_rows();
        }
        self.ask_for_opened_place();
    }

    /// Ask for the folder that the user opened in Files and the App Sandbox
    /// refuses. A folder that was open before is not asked for: it says why
    /// it is empty, and opening or refreshing it asks.
    fn ask_for_opened_place(&mut self) {
        let (Some(path), Some(browser)) = (&self.opened_place, &self.filesystem) else {
            return;
        };
        if browser.pending(path) || self.native_picker_pending() {
            return;
        }
        let refused = browser.listing(path).is_some_and(|listing| listing.refused);
        let path = self.opened_place.take().expect("checked above");
        if !refused {
            return;
        }
        let need = Need::read_folder(&path, "show the archives in it");
        self.ask_access([need], None, move |workspace, allowed, _| {
            if allowed {
                workspace.refresh_place(path);
            } else if workspace.expanded_places.remove(&path) {
                if let Some(browser) = &mut workspace.filesystem {
                    workspace.filesystem_error = browser.watch(&workspace.expanded_places).err();
                }
                workspace.rebuild_favorites_rows();
            }
        });
    }

    fn rebuild_favorites_rows(&mut self) {
        self.favorites_rows = self.filesystem.as_ref().map_or_else(Vec::new, |browser| {
            build_favorites_rows(browser, &self.expanded_places, &self.favorites_query)
        });
        self.favorites_content_width = 0.0;
    }

    fn toggle_place(&mut self, path: PathBuf) {
        if self.filesystem.is_some() {
            self.select_files_folder(path.clone());
        }
        let Some(browser) = &mut self.filesystem else {
            return;
        };
        if !self.expanded_places.remove(&path) {
            if self.expanded_places.len() == 32 {
                self.filesystem_error = Some("Close a folder before opening another.".into());
                return;
            }
            // Keep expanded cached folders recent without requesting evicted ones.
            // This lets the bounded cache evict a closed folder first.
            for expanded in &self.expanded_places {
                if browser.listing(expanded).is_some() || browser.pending(expanded) {
                    let _ = browser.request(expanded.clone());
                }
            }
            let refused = browser
                .listing(&path)
                .is_some_and(|listing| listing.refused);
            let requested = if refused {
                browser.refresh(path.clone())
            } else {
                browser.request(path.clone())
            };
            match requested {
                Ok(()) => {
                    self.opened_place = Some(path.clone());
                    self.expanded_places.insert(path);
                    self.filesystem_error = None;
                }
                Err(error) => self.filesystem_error = Some(error),
            }
        }
        if let Err(error) = browser.watch(&self.expanded_places) {
            self.filesystem_error = Some(error);
        }
        self.rebuild_favorites_rows();
    }

    fn files_cursor_index(&self) -> Option<usize> {
        let cursor = self.files_cursor.as_ref()?;
        self.favorites_rows.iter().position(|row| row.is_at(cursor))
    }

    /// The one selected item of the Files tree (#727). Without one that
    /// is shown, it is the selected folder.
    fn files_selected_index(&self) -> Option<usize> {
        self.files_cursor_index().or_else(|| {
            let place = self.selected_place.as_ref()?;
            let rows = &self.favorites_rows;
            let is_place = |row: &FavoritesRow| {
                matches!(row.kind, FavoritesRowKind::Directory { .. }) && &row.path == place
            };
            // A pinned folder can also be shown inside another location.
            rows.iter()
                .position(|row| row.depth == 0 && is_place(row))
                .or_else(|| rows.iter().position(is_place))
        })
    }

    /// A reader's focus is the starting point for the next key, without
    /// changing the folder that commands act on (#1203, M16).
    fn files_focus(&self) -> Option<&FilesCursor> {
        #[cfg(target_os = "macos")]
        if let Some(reader) = &self.files_reader {
            return Some(reader);
        }
        self.files_cursor.as_ref()
    }

    fn files_focus_index(&self) -> Option<usize> {
        let cursor = self.files_focus()?;
        self.favorites_rows.iter().position(|row| row.is_at(cursor))
    }

    /// Where the keyboard enters the Files tree without a focused row.
    fn files_keyboard_index(&self) -> Option<usize> {
        let rows = &self.favorites_rows;
        self.files_selected_index()
            .or_else(|| {
                let current = self.document.as_ref()?.snapshot.path();
                rows.iter().position(|row| {
                    matches!(row.kind, FavoritesRowKind::Archive) && row.path == current
                })
            })
            .or_else(|| rows.iter().position(FavoritesRow::is_item))
    }

    /// AppKit can move focus without a click. This includes entering the
    /// tree or finding a new focus location after a rescan removes a row.
    fn focus_files_item(&mut self, index: usize) {
        #[cfg(target_os = "macos")]
        {
            self.files_reader = Some(FilesCursor::of(&self.favorites_rows[index]));
        }
        #[cfg(not(target_os = "macos"))]
        self.select_files_item(index);
    }

    /// Selects a Files item and gives it the keyboard, as in File Explorer's
    /// navigation pane. That lists nothing, so no protected folder is read
    /// until the user opens it (#671). Commands that need a folder work on the
    /// one that holds a selected archive.
    fn select_files_item(&mut self, index: usize) {
        #[cfg(target_os = "macos")]
        {
            self.files_reader = None;
        }
        let row = &self.favorites_rows[index];
        self.selected_place = match row.kind {
            FavoritesRowKind::Archive => row.path.parent().map(Path::to_path_buf),
            _ => Some(row.path.clone()),
        };
        self.files_cursor = Some(FilesCursor::of(row));
    }

    /// Selects a folder that a command names without its item.
    fn select_files_folder(&mut self, path: PathBuf) {
        if self
            .files_cursor
            .as_ref()
            .is_some_and(|cursor| cursor.path != path)
        {
            self.files_cursor = None;
        }
        self.selected_place = Some(path);
    }

    /// Selects nothing if the selected item is in a location that goes away.
    fn deselect_files_under(&mut self, root: &Path) {
        if self
            .selected_place
            .as_ref()
            .is_some_and(|place| place.starts_with(root))
        {
            self.selected_place = None;
            self.files_cursor = None;
        }
    }

    /// The keys of the focused Files tree, as in a native tree view: Up,
    /// Down, Home and End move; Right opens a folder or moves to its first
    /// item; Left closes it or moves to its parent; Return opens an archive
    /// or opens or closes a folder.
    fn files_tree_keys(&mut self, context: &egui::Context) {
        use egui::{Key, Modifiers};

        if self.native_picker_pending()
            || self.drawn_menu_open()
            || egui::Popup::is_any_open(context)
        {
            return;
        }
        let current = if let Some(index) = self.files_focus_index() {
            index
        } else {
            let Some(index) = self.files_keyboard_index() else {
                return;
            };
            self.focus_files_item(index);
            index
        };
        let pressed = |key| {
            let handled = context.input_mut(|input| keys::consume(input, Modifiers::NONE, key));
            // egui queues spatial navigation before the first frame in
            // which the tree can lock the arrows after an AX focus change.
            #[cfg(target_os = "macos")]
            if handled
                && matches!(
                    key,
                    Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
                )
            {
                context.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            }
            handled
        };
        let row = &self.favorites_rows[current];
        let (kind, path, depth, root_id) = (row.kind, row.path.clone(), row.depth, row.root_id);
        let rows = &self.favorites_rows;
        let target = if pressed(Key::ArrowDown) {
            (current + 1..rows.len()).find(|&index| rows[index].is_item())
        } else if pressed(Key::ArrowUp) {
            (0..current).rev().find(|&index| rows[index].is_item())
        } else if pressed(Key::Home) {
            rows.iter().position(FavoritesRow::is_item)
        } else if pressed(Key::End) {
            rows.iter().rposition(FavoritesRow::is_item)
        } else if pressed(Key::ArrowRight) {
            match kind {
                FavoritesRowKind::Directory {
                    expanded: false, ..
                } => {
                    #[cfg(target_os = "macos")]
                    self.select_files_item(current);
                    self.toggle_place(path);
                    None
                }
                FavoritesRowKind::Directory { expanded: true, .. } => rows
                    .get(current + 1)
                    .filter(|child| child.is_item() && child.depth == depth + 1)
                    .map(|_| current + 1),
                _ => None,
            }
        } else if pressed(Key::ArrowLeft) {
            if let FavoritesRowKind::Directory { expanded: true, .. } = kind {
                #[cfg(target_os = "macos")]
                self.select_files_item(current);
                self.toggle_place(path);
                None
            } else {
                rows[..current].iter().rposition(|parent| {
                    matches!(parent.kind, FavoritesRowKind::Directory { .. })
                        && parent.root_id == root_id
                        && parent.depth + 1 == depth
                })
            }
        } else if pressed(Key::Enter) {
            #[cfg(target_os = "macos")]
            self.select_files_item(current);
            match kind {
                FavoritesRowKind::Directory { .. } => self.toggle_place(path),
                FavoritesRowKind::Archive if self.workspace_idle() => {
                    self.open_files_archive(path, context);
                }
                _ => {}
            }
            None
        } else {
            None
        };
        if let Some(target) = target {
            self.select_files_item(target);
            self.files_scroll_to_cursor = true;
        }
    }

    fn refresh_place(&mut self, path: PathBuf) {
        if let Some(browser) = &mut self.filesystem {
            self.opened_place = Some(path.clone());
            self.filesystem_error = browser.refresh(path).err();
            self.rebuild_favorites_rows();
        }
    }

    fn favorite_index(&self, path: &Path) -> Option<usize> {
        self.favorite_places
            .iter()
            .position(|place| place.path == path)
    }

    /// The pinned folder that Unpin, Rename and Move change. With an archive
    /// selected there is none: its folder is not the selected item (#727).
    fn selected_favorite_index(&self) -> Option<usize> {
        let row = &self.favorites_rows[self.files_selected_index()?];
        match row.kind {
            FavoritesRowKind::Directory { .. } => self.favorite_index(&row.path),
            _ => None,
        }
    }

    fn request_add_favorite(&mut self) {
        if self.favorite_places.len() == arcforge_core::settings::MAX_FAVORITE_PLACES {
            self.filesystem_error = Some("Files has reached its 32-location limit.".into());
            return;
        }
        self.native_picker_request = Some(NativePickerPurpose::Favorite);
    }

    fn add_favorite(&mut self, path: PathBuf, context: &egui::Context) {
        if path.starts_with(std::env::temp_dir()) {
            self.filesystem_error =
                Some("Temporary and recovery locations are not added to Files.".into());
            return;
        }
        if self.favorite_places.iter().any(|place| place.path == path)
            || self
                .filesystem
                .as_ref()
                .is_some_and(|browser| browser.roots().iter().any(|place| place.path == path))
        {
            self.filesystem_error = Some("That location is already in Files.".into());
            return;
        }
        if self.favorite_places.len() == arcforge_core::settings::MAX_FAVORITE_PLACES {
            self.filesystem_error = Some("Files has reached its 32-location limit.".into());
            return;
        }
        let label = path.file_name().map_or_else(
            || native_path::display(&path),
            |name| native_path::display(Path::new(name)),
        );
        self.favorite_places.push(FavoritePlace {
            path: path.clone(),
            label,
        });
        self.keep_folder(path.clone());
        self.select_files_folder(path);
        self.persist_favorites(context);
        // The same directory can also appear inside another root. Reveal
        // the newly added top-level item, even below an expanded subtree.
        if self.windows_workspace {
            self.files_cursor = None;
            if let Some(index) = self.files_selected_index() {
                self.select_files_item(index);
                self.files_scroll_to_cursor = true;
            }
        }
    }

    fn remove_selected_favorite(&mut self, context: &egui::Context) {
        if let Some(index) = self.selected_favorite_index() {
            self.remove_favorite(index, context);
        }
    }

    fn remove_favorite(&mut self, index: usize, context: &egui::Context) {
        let removed = self.favorite_places.remove(index).path;
        self.forget_folder(removed.clone());
        self.favorite_label_edit = None;
        self.expanded_places
            .retain(|path| !path.starts_with(&removed));
        self.deselect_files_under(&removed);
        self.persist_favorites(context);
    }

    fn move_selected_favorite(&mut self, direction: isize, context: &egui::Context) {
        let Some(index) = self.selected_favorite_index() else {
            return;
        };
        let destination = index.saturating_add_signed(direction);
        if destination >= self.favorite_places.len() || destination == index {
            return;
        }
        self.favorite_places.swap(index, destination);
        self.persist_favorites(context);
    }

    fn begin_favorite_label_edit(&mut self) {
        if let Some(index) = self.selected_favorite_index() {
            self.favorite_label_edit = Some((index, self.favorite_places[index].label.clone()));
        }
    }

    fn apply_favorite_label(&mut self, context: &egui::Context) {
        let Some((index, label)) = self.favorite_label_edit.take() else {
            return;
        };
        let label = label.trim();
        if label.is_empty() || label.len() > 256 {
            self.filesystem_error = Some("A location name must be 1–256 bytes.".into());
            return;
        }
        if let Some(place) = self.favorite_places.get_mut(index) {
            place.label = label.to_owned();
            self.persist_favorites(context);
        }
    }

    fn refresh_favorite_places(&mut self) {
        if let Some(browser) = &mut self.filesystem {
            if let Err(error) = browser.set_custom_places(&self.favorite_places) {
                self.filesystem_error = Some(error);
            }
            if let Err(error) = browser.watch(&self.expanded_places) {
                self.filesystem_error = Some(error);
            }
            self.rebuild_favorites_rows();
        }
    }

    fn persist_favorites(&mut self, context: &egui::Context) {
        self.refresh_favorite_places();
        self.save_setting(
            preferences::Change::Favorites(self.favorite_places.clone()),
            context,
        );
    }

    /// Ask document questions with the shell's own dialog, such as AppKit's
    /// `NSAlert` or the Windows task dialog, instead of rfd's.
    pub fn set_native_alerts(&mut self, presenter: lifecycle::NativeAlertPresenter) {
        self.native_alerts = Some(presenter);
    }

    /// Install the platform's password prompt (#49). Without one, an
    /// encrypted archive's window says it needs a password the desktop
    /// cannot ask for.
    pub fn set_native_password_prompt(&mut self, presenter: password_prompt::PasswordPresenter) {
        self.native_passwords = Some(presenter);
    }

    /// Resolve file artwork from a suffix, or folder artwork for `None`.
    /// The worker expects a square bitmap in premultiplied RGBA order.
    pub fn set_file_type_icon_resolver(
        &mut self,
        context: &egui::Context,
        resolve: impl Fn(Option<&str>, u16) -> Option<FileIconArtwork> + Send + 'static,
    ) {
        self.file_icons =
            file_icons::FileIcons::start(context, false, move |source, pixels| match source {
                FileIconSource::Folder => resolve(None, pixels),
                FileIconSource::Extension(extension) => resolve(Some(extension), pixels),
                _ => None,
            });
    }

    /// Install a resolver that supports item-specific disk icons and a system
    /// fallback for generic files and folders.
    pub fn set_native_file_icon_resolver(
        &mut self,
        context: &egui::Context,
        resolve: impl Fn(FileIconSource<'_>, u16) -> Option<Vec<u8>> + Send + 'static,
    ) {
        self.file_icons = file_icons::FileIcons::start(context, true, move |source, pixels| {
            resolve(source, pixels).map(FileIconArtwork::Color)
        });
    }

    /// Install the platform's scrolling input review. Other hosts use
    /// paged system dialogs.
    pub fn set_native_input_review(&mut self, presenter: lifecycle::NativeAlertPresenter) {
        self.native_input_review = Some(presenter);
    }

    /// Change the table's row and icon size without changing text size.
    pub fn set_large_list_icons(&mut self, large: bool, context: &egui::Context) {
        if self.large_list_icons != large {
            #[cfg(target_os = "macos")]
            if self.applied_view_mode != ViewMode::Icons
                && (self.applied_view_mode != ViewMode::Columns
                    || !self.applied_query.is_empty()
                    || self.applied_show_changes)
                && let Some(document) = &self.document
                && let Some(key) = self.keyboard_row_key()
                && let Some(index) = self.visible_rows.clone().find(|&index| {
                    self.rows
                        .get(index)
                        .is_some_and(|&row| row_is(document, row, &key))
                })
            {
                // The old visible range used the previous row height. Let
                // the table reveal the lead again, even at the last row.
                self.visible_rows = 0..0;
                self.reveal_keyboard_row = Some(index);
            }
            self.large_list_icons = large;
            self.save_setting(preferences::Change::LargeListIcons(large), context);
            context.request_repaint();
        }
    }

    fn save_archive_columns(&mut self, context: &egui::Context) {
        self.save_setting(
            preferences::Change::ArchiveColumns {
                mask: self.column_mask,
                auto_size: self.auto_size_columns,
                widths: self.column_widths,
                order: self.column_order.saved(),
            },
            context,
        );
        context.request_repaint();
    }

    fn resize_archive_column(
        &mut self,
        column: Column,
        width: f32,
        columns: &[(Column, f32)],
        response: &egui::Response,
    ) {
        let (press, pointer, down) = response.ctx.input(|input| {
            let press = input
                .pointer
                .button_pressed(egui::PointerButton::Primary)
                .then(|| input.pointer.press_origin())
                .flatten();
            (
                press,
                input.pointer.latest_pos(),
                input.pointer.primary_down(),
            )
        });
        if response.is_pointer_button_down_on()
            && let Some(press) = press
        {
            self.column_resize = Some(ColumnResize {
                column,
                press_x: press.x,
                start_width: width,
                changed: false,
            });
        }
        let Some(mut resize) = self.column_resize.filter(|resize| resize.column == column) else {
            return;
        };
        if let Some(pointer) = pointer {
            let delta = pointer.x - resize.press_x;
            if resize.changed || delta.abs() >= 3.0 {
                if !resize.changed {
                    for &(visible, width) in columns {
                        self.column_widths[visible as usize] =
                            columns::manual_width(visible, width);
                    }
                    self.auto_size_columns = false;
                    resize.changed = true;
                }
                self.column_widths[column as usize] =
                    columns::manual_width(column, resize.start_width + delta);
            }
        }
        self.column_resize = down.then_some(resize);
        if resize.changed {
            if down {
                response.ctx.request_repaint();
            } else {
                self.save_archive_columns(&response.ctx);
            }
        }
    }

    pub(crate) fn set_auto_size_columns(&mut self, on: bool, context: &egui::Context) {
        self.column_resize = None;
        self.auto_size_columns = on;
        self.save_archive_columns(context);
    }

    /// Move the heading that is dragged. `headings` are those on screen, from
    /// left to right. Name stays the first.
    fn drag_archive_column(
        &mut self,
        ui: &egui::Ui,
        header: egui::Rect,
        headings: &[(Column, egui::Rect)],
    ) {
        let Some(dragged) = self.column_move else {
            return;
        };
        let Some((_, rect)) = headings
            .iter()
            .find(|(column, _)| *column == dragged.column)
        else {
            self.column_move = None;
            return;
        };
        let (pointer, down) =
            ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
        let Some(pointer) = pointer else {
            return;
        };
        let before = headings
            .iter()
            .skip(1)
            .find(|(_, rect)| pointer.x < rect.center().x);
        if !down {
            self.column_move = None;
            if self
                .column_order
                .move_before(dragged.column, before.map(|(column, _)| *column))
            {
                self.save_archive_columns(ui.ctx());
            }
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let clip = ui.clip_rect();
        if !clip.x_range().contains(pointer.x) {
            let edge = egui::Rect::from_center_size(
                egui::pos2(pointer.x, header.center().y),
                egui::vec2(24.0, header.height()),
            );
            ui.scroll_to_rect_animation(edge, None, egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        let ghost = egui::Rect::from_min_size(
            egui::pos2(pointer.x - dragged.grip, header.top()),
            rect.size(),
        );
        // The heading below must not show through the text of this one.
        ui.painter().rect_filled(ghost, 3, ui.visuals().window_fill);
        ui.painter()
            .rect_filled(ghost, 3, workspace_selection_color(ui).gamma_multiply(0.25));
        let padding = archive_cell_padding(self.windows_workspace, self.column_mask);
        paint_header_cell(
            ui,
            ghost.shrink2(egui::vec2(padding, 0.)),
            dragged.column,
            None,
        );
        let gap = before.map_or_else(
            || {
                headings
                    .last()
                    .map_or(header.right(), |(_, rect)| rect.right())
            },
            |(_, rect)| rect.left(),
        );
        ui.painter().vline(
            gap,
            header.y_range(),
            egui::Stroke::new(2.0, workspace_selection_color(ui)),
        );
    }

    fn can_change_folder_order(&self) -> bool {
        self.document.is_some()
            && self.workspace_idle()
            && !self.blocks_selection
            && !self.edit_pending
            && self.transition.is_none()
            && self.reloading.is_none()
            && !self.native_picker_pending()
    }

    fn sort_archive_rows(&mut self, column: Column, context: &egui::Context) {
        let descending = self
            .list_order
            .sort
            .is_some_and(|sort| sort.column == column && !sort.descending);
        self.list_order.sort = Some(columns::Sort { column, descending });
        self.filter(context);
    }

    #[cfg(windows)]
    pub fn set_windows_menu_bar_attached(&mut self, menu_bar_attached: bool) {
        self.windows_workspace = true;
        self.windows_menu_bar_attached = menu_bar_attached;
    }

    #[cfg(windows)]
    /// Title band height, system controls width and system controls height, in points.
    pub fn set_windows_title_bar(&mut self, metrics: Option<[f32; 3]>) {
        self.windows_workspace = true;
        self.windows_title_bar = metrics;
        self.windows_caption_buttons = None;
        self.caption_search = None;
    }

    /// Draw Windows 11 window controls with the full document band height.
    /// The native adapter continues to manage their input and commands.
    #[cfg(windows)]
    pub fn set_windows_caption_buttons(
        &mut self,
        maximized: bool,
        hovered: Option<usize>,
        pressed: bool,
    ) {
        self.windows_caption_buttons = Some(windows_workspace::CaptionButtons {
            maximized,
            hovered,
            pressed,
        });
    }

    #[cfg(windows)]
    pub fn windows_title_inputs(&self) -> (f32, Option<[f32; 2]>) {
        (
            self.windows_title_menu_right,
            self.caption_search.map(|rect| [rect.left(), rect.right()]),
        )
    }

    #[cfg(all(windows, feature = "native-capture"))]
    pub fn capture_windows_integrated_title_bar(&self) -> bool {
        self.windows_title_bar.is_some()
    }

    pub fn set_native_toolbar_attached(&mut self, attached: bool) {
        self.native_toolbar_attached = attached;
    }

    /// Keep workspace content below AppKit's toolbar while allowing the
    /// source-list material to continue behind the native titlebar controls.
    pub fn set_native_filename_review_attached(&mut self, attached: bool) {
        self.native_filename_review_attached = attached;
    }

    pub fn set_native_text_editing(&mut self, editing: bool) {
        self.native_text_editing = editing;
    }

    pub fn set_native_files_search_focused(&mut self, focused: bool) {
        self.native_files_search_focused = focused;
    }

    pub fn set_native_workspace_colors(&mut self, colors: Option<NativeWorkspaceColors>) {
        self.native_workspace_colors = colors;
    }

    pub fn set_native_disclosure_icons(
        &mut self,
        context: &egui::Context,
        side: usize,
        images: [Vec<u8>; 2],
    ) {
        self.native_disclosure_icons = Some(images.map(|image| {
            context.load_texture(
                "macOS disclosure symbol",
                egui::ColorImage::from_rgba_premultiplied([side, side], &image),
                egui::TextureOptions::LINEAR,
            )
        }));
    }

    pub fn set_native_titlebar_inset(&mut self, inset: f32) {
        self.native_titlebar_inset = inset.max(0.0);
    }

    /// Choose the macOS Inspector chrome used for an A/B comparison. The
    /// default integrates Search with the full-height Inspector; `false`
    /// keeps Preview's restrained break below the native toolbar.
    pub fn set_native_inspector_in_titlebar(&mut self, integrated: bool) {
        self.native_inspector_in_titlebar = integrated;
    }

    /// Hand New Window and application Quit to the desktop window host.
    pub fn set_managed_windows(&mut self) {
        self.managed_windows = true;
    }

    /// Only the committed file can name a document window. A pending
    /// replacement may fail and a nested level has a private working path.
    #[cfg(target_os = "macos")]
    pub fn macos_title_source(&self) -> Option<&Path> {
        if self.levels.is_nested() {
            return None;
        }
        Some(self.document.as_ref()?.source.path())
    }

    /// AppKit derives the Window menu item from the document title.
    #[cfg(target_os = "macos")]
    pub fn set_macos_title_depth(&mut self, depth: usize) -> bool {
        std::mem::replace(&mut self.macos_title_depth, depth) != depth
    }

    pub fn take_new_window_request(&mut self) -> bool {
        std::mem::take(&mut self.new_window_requested)
    }

    pub fn take_window_open_request(&mut self) -> Option<PathBuf> {
        let Some(WindowOpenRequest::Queued(path)) = self
            .window_open_request
            .take_if(|request| matches!(request, WindowOpenRequest::Queued(_)))
        else {
            return None;
        };
        self.window_open_request = Some(WindowOpenRequest::Routing(path.clone()));
        Some(path)
    }

    /// Finish the exact request before opening its archive or focusing another owner.
    pub fn finish_window_open_request(&mut self, path: &Path) -> bool {
        if !self.is_routing_window_open(path) {
            return false;
        }
        self.window_open_request = None;
        #[cfg(target_os = "macos")]
        {
            self.recent_route = None;
        }
        true
    }

    /// No other window owns this source. Only now can a recent path be missing.
    pub fn open_window_request(&mut self, path: PathBuf, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        let recent = self.recent_route;
        if !self.finish_window_open_request(&path) {
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(generation) = recent {
            if self.generation == generation {
                self.check_recent(path, context);
            }
            return;
        }
        self.open_routed_archive(path, context);
    }

    pub fn is_routing_window_open(&self, path: &Path) -> bool {
        matches!(&self.window_open_request, Some(WindowOpenRequest::Routing(source)) if source == path)
    }

    fn waiting_for_window_open(&self, path: &Path) -> bool {
        match &self.window_open_request {
            Some(WindowOpenRequest::Queued(source) | WindowOpenRequest::Routing(source)) => {
                source == path
            }
            None => false,
        }
    }

    pub fn take_quit_request(&mut self) -> bool {
        std::mem::take(&mut self.quit_requested)
    }

    pub fn take_window_close_canceled(&mut self) -> bool {
        #[cfg(target_os = "macos")]
        if self.window_close_canceled {
            self.archive_folders.forget_quit();
        }
        std::mem::take(&mut self.window_close_canceled)
    }

    pub fn dispatch_command(&mut self, command: WorkspaceCommand, context: &egui::Context) {
        self.dispatch_command_from(command, CommandSource::Workspace, context);
    }

    fn dispatch_command_from(
        &mut self,
        command: WorkspaceCommand,
        source: CommandSource,
        context: &egui::Context,
    ) {
        if !self.offers(&command) {
            return;
        }
        self.forms.forget_question();
        // Closing the window withdraws a password prompt; an alert waits for
        // its answer.
        let under_dialog = if matches!(
            command,
            WorkspaceCommand::CloseWindow | WorkspaceCommand::QuitApplication
        ) {
            self.native_alert_pending()
        } else {
            self.modal_archive_alert_pending()
        };
        if under_dialog {
            return;
        }
        if self.inspector_return.is_some()
            && matches!(
                command,
                WorkspaceCommand::FocusSearch
                    | WorkspaceCommand::FocusFilesSearch
                    | WorkspaceCommand::ToggleFavorites
            )
        {
            self.back_from_inspector(context);
        }
        if matches!(
            command,
            WorkspaceCommand::FocusPreviousPane | WorkspaceCommand::FocusNextPane
        ) {
            self.cycle_pane_focus(command == WorkspaceCommand::FocusNextPane, context);
            return;
        }
        if matches!(
            command,
            WorkspaceCommand::OpenSelectedFolder | WorkspaceCommand::GoToEnclosingFolder
        ) && (!self.can_browse_folders()
            || self.forms_block_workspace(context)
            || self.preview_window_focused(context))
        {
            return;
        }
        if self.inline_rename.is_some() {
            use WorkspaceCommand::{Copy, Cut, Paste, Redo, SelectAll, Undo};
            let edits_text = context.text_edit_focused()
                && matches!(command, Undo | Redo | SelectAll | Cut | Copy | Paste);
            match command {
                // These go to the name field itself.
                _ if edits_text => {}
                // Neither touches the list or the editor.
                WorkspaceCommand::Appearance(_) | WorkspaceCommand::RenameSelected => {}
                // A command ends the editor as a click elsewhere does, and
                // runs once the typed name is staged.
                _ if self.end_inline_rename_elsewhere(context) => {
                    self.command_after_rename = Some((command, source));
                    return;
                }
                _ => {}
            }
        }
        match command {
            WorkspaceCommand::NewArchive if self.workspace_idle() => {
                self.request_new_archive(None, context);
            }
            WorkspaceCommand::NewArchiveWith(choice) if self.workspace_idle() => {
                self.request_new_archive(Some(choice), context);
            }
            WorkspaceCommand::ExtractWith(choice) => {
                self.open_extraction_with(ExtractionScope::All, Some(choice), source);
            }
            WorkspaceCommand::ShowLevels => self.show_levels(),
            WorkspaceCommand::OpenPresetSettings => {
                self.open_settings(Some(SettingsPage::Presets));
            }
            WorkspaceCommand::OpenArchive => self.request_open_archive(),
            #[cfg(target_os = "macos")]
            WorkspaceCommand::OpenRecentArchive(path)
                if self.can_open_archive()
                    && self.recent_archives.contains(&path)
                    && self.inline_rename.is_none() =>
            {
                if self.managed_windows {
                    self.open(path, context);
                    self.recent_route = Some(self.generation);
                } else {
                    self.check_recent(path, context);
                }
            }
            WorkspaceCommand::OpenByPath if self.can_open_by_path() => {
                self.context_menu = None;
                self.drawn_menu = None;
                self.open_path_dialog.fallback = false;
                self.show_open_path = true;
            }
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            action @ (WorkspaceCommand::OpenAsFolder
            | WorkspaceCommand::OpenMountedFolder(_)
            | WorkspaceCommand::UnmountArchive(_)) => self.archive_folder_command(action, context),
            #[cfg(target_os = "macos")]
            action @ WorkspaceCommand::EjectArchiveByForce(_) => {
                self.archive_folder_command(action, context)
            }
            #[cfg(target_os = "macos")]
            WorkspaceCommand::StopFolderRead(key, entry) => self.stop_folder_read(&key, entry),
            WorkspaceCommand::OpenAs => self.offer_open_as(),
            WorkspaceCommand::OpenAsInterpretation(id) => {
                if let Some(path) = self
                    .document
                    .as_ref()
                    .map(|document| document.snapshot.path().to_owned())
                {
                    self.reopen_as(&path, self.generation, id, context);
                }
            }
            WorkspaceCommand::OpenSettings if self.can_open_settings() => {
                self.open_settings(None);
            }
            WorkspaceCommand::OpenToolbarSettings if self.can_open_settings() => {
                self.open_settings(Some(SettingsPage::Toolbar));
            }
            WorkspaceCommand::OpenPlacesSettings if self.can_open_settings() => {
                self.open_settings(Some(SettingsPage::Places));
            }
            WorkspaceCommand::ShowActivity => self.open_activity(None),
            WorkspaceCommand::FindCommand if self.can_open_settings() => {
                #[cfg(target_os = "linux")]
                self.archive_folders.menu(true, context);
                self.open_command_search();
            }
            WorkspaceCommand::ReviewSettingsFilenameFallback { generation, choice }
                if generation == self.generation
                    && self.can_change_settings_filename_fallback() =>
            {
                self.preview_filename_choice(
                    filename_review::ReviewScope::Archive,
                    choice,
                    context,
                );
            }
            WorkspaceCommand::ResetWorkspaceSettings
                if self.toolbar_state().can_open && self.can_reset_preferences() =>
            {
                self.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
                context.request_repaint();
            }
            WorkspaceCommand::ZipWriteLimits if self.can_choose_write_limits() => {
                self.write_limits_dialog = Some(preferences::WriteLimitsDialog::default());
                context.request_repaint();
            }
            WorkspaceCommand::MacMetadata if self.can_choose_write_limits() => {
                self.mac_metadata_dialog = Some(preferences::MacMetadataDialog::default());
                context.request_repaint();
            }
            WorkspaceCommand::CloseArchive if !self.native_picker_pending() => self.close(context),
            WorkspaceCommand::NewWindow if self.managed_windows => {
                self.new_window_requested = true;
                context.request_repaint();
            }
            WorkspaceCommand::QuitApplication if self.managed_windows => {
                self.quit_requested = true;
                context.request_repaint();
            }
            WorkspaceCommand::CloseWindow | WorkspaceCommand::QuitApplication => {
                if !self.hold_window_close() {
                    context.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            WorkspaceCommand::DeleteSelected => self.delete_selection(context),
            WorkspaceCommand::PortableCleanup => self.request_cleanup(context),
            WorkspaceCommand::RenameSelected => self.begin_inline_rename(context),
            WorkspaceCommand::NewFolder => self.new_folder(context),
            WorkspaceCommand::AddFiles(mode) => self.request_add(mode, false),
            WorkspaceCommand::AddFolder(mode) => self.request_add(mode, true),
            WorkspaceCommand::Appearance(appearance) => self.set_appearance(appearance, context),
            WorkspaceCommand::Undo | WorkspaceCommand::Redo if context.text_edit_focused() => {
                self.queue_text_history(context, command == WorkspaceCommand::Redo);
            }
            WorkspaceCommand::Undo if self.toolbar_state().can_undo => {
                self.edit(EditAction::Undo, context)
            }
            WorkspaceCommand::Redo if self.toolbar_state().can_redo => {
                self.edit(EditAction::Redo, context)
            }
            WorkspaceCommand::Save => self.save(context),
            WorkspaceCommand::SaveAs => self.request_save_as(),
            WorkspaceCommand::ConvertArchive => self.choose_conversion_destination(context),
            WorkspaceCommand::ReopenArchive => {
                self.reopen(context);
            }
            WorkspaceCommand::FilenameEncoding if self.toolbar_state().can_filename_encoding => {
                self.begin_filename_review(
                    filename_review::ReviewPurpose::Interpretation,
                    filename_review::ReviewScope::Archive,
                    context,
                );
            }
            WorkspaceCommand::ConvertFilenamesToUtf8
                if self.toolbar_state().can_convert_filenames =>
            {
                let scope = if self.archive_selection_count() == 0 {
                    filename_review::ReviewScope::Archive
                } else {
                    filename_review::ReviewScope::Selection
                };
                self.begin_filename_review(
                    filename_review::ReviewPurpose::Conversion,
                    scope,
                    context,
                );
            }
            WorkspaceCommand::ExportListing { scope, format } => {
                self.open_listing(scope, format, context)
            }
            WorkspaceCommand::ExportMessages => self.open_message_export(context),
            WorkspaceCommand::ExtractAll => {
                self.open_extraction_with(ExtractionScope::All, None, source)
            }
            WorkspaceCommand::ExtractSelected => self.open_extraction(ExtractionScope::Selected),
            WorkspaceCommand::TestArchive => self.start_test(context),
            WorkspaceCommand::ArchivePassword => self.request_archive_password(),
            WorkspaceCommand::ForgetRememberedPassword => self.forget_remembered_password(),
            WorkspaceCommand::ForgetAllRememberedPasswords => self.request_forget_all_passwords(),
            WorkspaceCommand::RepairArchive if self.toolbar_state().can_repair => {
                if let Some(document) = &self.document {
                    self.start_repair(document.snapshot.path().to_owned());
                }
            }
            WorkspaceCommand::RebuildVolumes if self.toolbar_state().can_rebuild_volumes => {
                if let Some(document) = &self.document {
                    let path = document.snapshot.path().to_owned();
                    self.start_rebuild(path, context);
                }
            }
            WorkspaceCommand::PreviewSelected if self.toolbar_state().can_preview => {
                self.open_inspector(context);
                if self.uses_inspector_tabs() {
                    self.inspector_tab = 0;
                }
                self.preview_requested(context);
            }
            WorkspaceCommand::OpenPreviewWindow => self.open_preview_window(context),
            #[cfg(target_os = "macos")]
            WorkspaceCommand::CopyInspectorHex => self.copy_inspector_hex(context),
            #[cfg(target_os = "macos")]
            WorkspaceCommand::ToggleInspectorMetadata => self.toggle_name_evidence(context),
            WorkspaceCommand::BrowseImagesFullScreen if self.toolbar_state().can_browse_images => {
                self.open_preview_window(context);
                #[cfg(target_os = "macos")]
                {
                    self.restore_before_hex();
                    self.preview_system_requested = false;
                    self.quick_look_phase = quick_look::Phase::ArcForge;
                }
                self.preview_show_image = self
                    .preview
                    .as_ref()
                    .is_some_and(|preview| preview.image.is_some());
                self.preview_fullscreen_requested = true;
                context.request_repaint();
            }
            WorkspaceCommand::SelectAllPreview if self.preview_window.is_some() => {
                self.select_all_in_preview(context)
            }
            WorkspaceCommand::CopyPreview if self.preview_window.is_some() => {
                self.preview_copy_requested = true;
                context.request_repaint();
            }
            WorkspaceCommand::ViewOutline if !self.native_picker_pending() => {
                self.set_view(ViewMode::Outline, context);
            }
            WorkspaceCommand::ToggleLargeListIcons => {
                self.set_large_list_icons(!self.large_list_icons, context);
            }
            WorkspaceCommand::ViewFlat if !self.native_picker_pending() => {
                self.set_view(ViewMode::List, context);
            }
            WorkspaceCommand::ViewColumns if !self.native_picker_pending() => {
                self.set_view(ViewMode::Columns, context);
            }
            WorkspaceCommand::ViewIcons if !self.native_picker_pending() => {
                self.set_view(ViewMode::Icons, context);
            }
            WorkspaceCommand::ViewFlatList if !self.native_picker_pending() => {
                self.set_view(ViewMode::FlatList, context);
            }
            WorkspaceCommand::ToggleFoldersFirst if self.can_change_folder_order() => {
                self.list_order.folders_first = !self.list_order.folders_first;
                self.filter(context);
            }
            WorkspaceCommand::SortBy(column) if self.can_change_folder_order() => {
                let sort = column.map(|column| columns::Sort {
                    column,
                    // Another column starts ascending, as a header click does.
                    descending: self
                        .list_order
                        .sort
                        .is_some_and(|sort| sort.column == column && sort.descending),
                });
                if sort != self.list_order.sort {
                    self.list_order.sort = sort;
                    self.filter(context);
                }
            }
            WorkspaceCommand::SortDescending(descending) if self.can_change_folder_order() => {
                if let Some(sort) = &mut self.list_order.sort
                    && sort.descending != descending
                {
                    sort.descending = descending;
                    self.filter(context);
                }
            }
            WorkspaceCommand::ToggleColumn(column) if column != Column::Name => {
                self.column_mask ^= column.bit();
                self.save_archive_columns(context);
            }
            WorkspaceCommand::MoveColumn { column, left } => {
                if let Some(before) = self.column_order.step(column, left, self.column_mask)
                    && self.column_order.move_before(column, before)
                {
                    self.save_archive_columns(context);
                }
            }
            WorkspaceCommand::ToggleAutoSizeColumns => {
                self.set_auto_size_columns(!self.auto_size_columns, context);
            }
            WorkspaceCommand::ToggleStagedChanges if self.toolbar_state().can_show_changes => {
                self.show_changes = !self.show_changes;
                self.filter(context);
            }
            WorkspaceCommand::ToggleDirectMode => self.toggle_direct_mode(context),
            WorkspaceCommand::ToggleCollectMode => self.toggle_collect(),
            WorkspaceCommand::NewArchiveFromCollection => self.create_from_collection(context),
            WorkspaceCommand::ClearCollection => self.clear_collection(),
            WorkspaceCommand::GoBack if self.toolbar_state().can_go_back => {
                self.step_history(true, context)
            }
            WorkspaceCommand::GoForward if self.toolbar_state().can_go_forward => {
                self.step_history(false, context)
            }
            WorkspaceCommand::OpenSelectedFolder => {
                if let Some(folder) = self.selected_folder_to_open().map(str::to_owned) {
                    #[cfg(not(target_os = "macos"))]
                    self.clear_selection();
                    self.navigate(Some(folder), context);
                } else if self.can_browse_folders()
                    && let Some(entry) = self.selected_file_to_open()
                {
                    self.open_file(entry, context);
                }
            }
            WorkspaceCommand::GoToEnclosingFolder => {
                if let Some(parent) = self.folder.as_deref().map(enclosing_archive_folder) {
                    #[cfg(not(target_os = "macos"))]
                    self.clear_selection();
                    self.navigate(parent, context);
                } else if self.can_browse_folders() {
                    // At the root of an archive inside another, the
                    // enclosing folder is the one that holds it.
                    self.leave_at_root(context);
                }
            }
            WorkspaceCommand::ToggleFavorites => {
                if self.files_collapsed || self.compact_files {
                    self.compact_files = !self.compact_files;
                    if self.compact_files {
                        self.show_sidebar = true;
                    }
                } else {
                    self.show_sidebar = !self.show_sidebar;
                }
            }
            WorkspaceCommand::ToggleInspector => {
                if self.inspector_return.is_some() {
                    self.back_from_inspector(context);
                } else if self.show_inspector {
                    self.show_inspector = false;
                } else {
                    self.open_inspector(context);
                }
            }
            #[cfg(windows)]
            WorkspaceCommand::ToggleDocumentFullScreen if self.workspace_idle() => {
                let active = context.input(|i| i.viewport().fullscreen.unwrap_or(false));
                context.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!active));
            }
            WorkspaceCommand::ToggleDesktopToolbar => {
                self.change_toolbar_shown(!self.show_desktop_toolbar, context);
            }
            WorkspaceCommand::SelectInspectorTab(tab) => {
                self.inspector_tab = tab.min(2);
                self.open_inspector(context);
            }
            WorkspaceCommand::ToggleHiddenFiles => {
                self.change_hidden_files_shown(!self.show_hidden_files, context);
            }
            WorkspaceCommand::Help(item) => self.run_help(item, context),
            WorkspaceCommand::MoveArchive(target) => self.request_move(target, context),
            WorkspaceCommand::FocusSearch
                if !self.native_toolbar_attached && self.toolbar_state().can_search =>
            {
                self.show_search = true;
                context
                    .memory_mut(|memory| memory.request_focus(egui::Id::unique("archive_search")));
            }
            WorkspaceCommand::FocusFilesSearch
                if self.workspace_idle()
                    && self.files_search_available()
                    && !self.preview_window_focused(context) =>
            {
                self.show_sidebar = true;
                self.files_search_focus_pending = true;
                if !self.native_toolbar_attached {
                    context.memory_mut(|memory| {
                        memory.request_focus(egui::Id::unique("files_search"))
                    });
                }
                context.request_repaint();
            }
            WorkspaceCommand::ToggleSearch if !self.native_toolbar_attached => {
                self.toggle_archive_search(context);
            }
            WorkspaceCommand::SearchQuery(query)
                if self.toolbar_state().can_search && query != self.query =>
            {
                self.query = query;
                self.filter(context);
            }
            WorkspaceCommand::FilesSearchQuery(query) if self.favorites_query != query => {
                self.favorites_query = query;
                self.rebuild_favorites_rows();
            }
            WorkspaceCommand::RefreshSelectedPlace => {
                if let Some(path) = self.selected_place.clone() {
                    self.refresh_place(path);
                }
            }
            WorkspaceCommand::ClearSelection if !self.blocks_selection && self.workspace_idle() => {
                self.clear_selection();
            }
            // Settings opens a filter to edit it, which needs no archive.
            WorkspaceCommand::SelectByFilter(start)
                if self.can_open_settings()
                    && (self.document.is_some() || start != FilterStart::Last) =>
            {
                self.open_filter(start);
            }
            WorkspaceCommand::SelectAll if self.preview_window_focused(context) => {
                self.select_all_in_preview(context)
            }
            WorkspaceCommand::SelectAll if context.text_edit_focused() => {
                // The native responder chain already handled AppKit text editors.
                // Forward Select All to an active egui path/other text field.
                context.input_mut(|input| {
                    input.events.push(egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    })
                });
            }
            WorkspaceCommand::SelectAll if !self.native_picker_pending() => {
                self.select_all_visible(context)
            }
            WorkspaceCommand::CancelOperation if self.filename_review.open => {
                self.cancel_filename_review()
            }
            WorkspaceCommand::CancelOperation if self.add_review.is_some() => {
                self.cancel_add_review()
            }
            WorkspaceCommand::CancelOperation if self.cleanup_review.is_some() => {
                self.cancel_cleanup_review()
            }
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            WorkspaceCommand::CancelOperation if self.archive_folders.cancel() => {}
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            WorkspaceCommand::CancelOperation if self.stop_archive_drag() => {}
            WorkspaceCommand::CancelOperation if self.extraction_active() => {
                self.cancel_extraction_job();
            }
            WorkspaceCommand::CancelOperation if self.cancel_creation_job() => {}
            WorkspaceCommand::CancelOperation if self.current.is_some() => self.cancel(),
            WorkspaceCommand::CancelOperation if self.cancel_test_job() => {}
            WorkspaceCommand::CancelOperation if self.cancel_conversion_job() => {}
            WorkspaceCommand::CancelOperation if self.relocating.is_some() => {
                self.cancel_relocation()
            }
            WorkspaceCommand::CancelOperation if self.post_actions.can_stop() => {
                self.stop_post_actions()
            }
            // Outside a text field, Cut, Copy and Paste move and copy archive
            // items.
            WorkspaceCommand::Cut | WorkspaceCommand::Paste
                if self.preview_window_focused(context) => {}
            WorkspaceCommand::Cut if !context.text_edit_focused() && self.document.is_some() => {
                self.cut_selection(context)
            }
            // Selected label text, such as a preview or an inspector value,
            // is copied as text.
            WorkspaceCommand::Copy if self.preview_window_focused(context) => {
                self.preview_copy_requested = true;
                context.request_repaint();
            }
            WorkspaceCommand::Copy
                if !context.text_edit_focused()
                    && !label_text_selected(context)
                    && self.document.is_some() =>
            {
                self.copy_selection(context)
            }
            WorkspaceCommand::Cut => context.send_viewport_cmd(egui::ViewportCommand::RequestCut),
            WorkspaceCommand::Copy => context.send_viewport_cmd(egui::ViewportCommand::RequestCopy),
            // Outside a text field Paste reads the clipboard's files and
            // text itself: the window layer delivers a paste only when the
            // clipboard holds text.
            WorkspaceCommand::Paste
                if !context.text_edit_focused()
                    && !self.native_text_editing
                    && self.has_file_clipboard() =>
            {
                self.paste_into_workspace(None, context)
            }
            WorkspaceCommand::Paste => {
                context.send_viewport_cmd(egui::ViewportCommand::RequestPaste)
            }
            _ => {}
        }
    }

    pub fn set_native_file_picker(&mut self, presenter: FilePickerPresenter) {
        self.native_picker_presenter = Some(presenter);
    }

    fn can_open_archive(&self) -> bool {
        self.workspace_idle() && !self.extraction.open
    }

    /// Queue the same native Open action used by menus, toolbar and shortcuts.
    /// The desktop host starts the dialog with its real parent window after `show`.
    pub fn request_open_archive(&mut self) {
        if !self.can_open_archive() {
            return;
        }
        self.show_open_path = false;
        self.native_picker_request = Some(NativePickerPurpose::OpenArchive);
    }

    /// Start and poll one native file chooser on the window's UI thread.
    /// macOS requires a running native event loop to present an asynchronous sheet.
    pub fn service_native_picker<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        self.service_transition_alert(parent, context);
        self.service_shell_failure(parent, context);
        self.service_drop_choice(parent, context);
        self.service_open_choice(parent, context);
        #[cfg(target_os = "macos")]
        self.service_external_copy(parent, context);
        #[cfg(target_os = "macos")]
        self.service_move_notice(parent, context);
        #[cfg(target_os = "macos")]
        self.service_missing_recent(parent, context);
        self.service_drop_test_report(parent, context);
        #[cfg(target_os = "macos")]
        self.service_finder_drop_conflict(parent, context);
        self.service_document_choice(parent, context);
        self.service_memory_prompt(parent, context);
        self.service_change_alert(parent, context);
        self.service_save_review(parent, context);
        self.service_open_failure_alert(parent, context);
        self.repaint = Some(context.clone());
        self.service_password_prompt(parent, context);
        self.service_store_jobs();
        self.service_forget_all(parent, context);
        self.service_archive_password(parent, context);
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        self.service_folder_consent(parent, context);
        #[cfg(target_os = "macos")]
        self.service_folder_eject(parent, context);
        self.service_preset_password(parent, context);
        #[cfg(target_os = "macos")]
        self.service_preset_import(parent, context);
        self.service_test_alert(parent, context);
        self.service_help_dialog(parent, context);
        self.service_post_action_alert(parent, context);
        self.service_recovery_alert(parent, context);
        self.service_message_export(parent, context);
        self.service_add_alert(parent, context);
        self.service_cleanup_review(parent, context);
        self.service_creation(parent, context);
        self.service_stop_writing(parent, context);
        self.service_conversion_review(parent, context);
        self.service_write_limits(parent, context);
        self.service_mac_metadata(parent, context);
        self.service_reset_settings(parent, context);
        self.service_clear_log(parent, context);
        self.service_extraction_metadata(parent, context);
        for actions in std::mem::take(&mut self.actions_ready) {
            self.run_post_actions(actions, context);
        }
        self.service_extraction_report(parent, context);
        self.service_temporary_work(parent, context);
        self.service_file_access(parent, context);
        self.present_native_picker(parent, context);
        let window = AlertParent::of(parent);
        self.service_open_path_dialog(window, context);
        self.service_open_with_chooser(window, context);
        if self.trash_request.is_some() {
            let window = parent.window_handle().ok().map(|handle| handle.as_raw());
            self.service_trash(window, context);
        }
        self.settle_transition_save();
    }

    fn present_native_picker<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if self.native_picker.is_none()
            && !self.file_access_pending()
            && let Some(purpose) = self.native_picker_request.take()
        {
            if self.file_job_active()
                || self.modal_archive_alert_pending()
                || self.edit_pending
                || self
                    .transition
                    .as_ref()
                    .is_some_and(|pending| !pending.saving())
            {
                if purpose == NativePickerPurpose::ExportListing {
                    self.listing = listing::ListingExportState::default();
                }
                if purpose == NativePickerPurpose::ExportMessages {
                    self.message_export.forget();
                }
                return;
            }
            if let Err(error) = parent
                .window_handle()
                .map(|_| ())
                .and_then(|()| parent.display_handle().map(|_| ()))
            {
                if purpose == NativePickerPurpose::ExportListing {
                    self.listing = listing::ListingExportState::default();
                }
                if purpose == NativePickerPurpose::ExportMessages {
                    self.message_export.forget();
                }
                self.report_native_picker_failure(&error.to_string());
                return;
            }
            let save_format = self
                .document
                .as_ref()
                .map(|doc| &doc.snapshot.capabilities().format);
            let archive_name = self
                .document
                .as_ref()
                .and_then(|doc| doc.snapshot.path().file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let title = match purpose {
                NativePickerPurpose::OpenArchive => "Open archive".to_owned(),
                NativePickerPurpose::Favorite => "Add Folder to Files".to_owned(),
                NativePickerPurpose::CreateSources { folders: false } => {
                    "Choose Files for New Archive".into()
                }
                NativePickerPurpose::CreateSources { folders: true } => {
                    "Choose Folders for New Archive".into()
                }
                NativePickerPurpose::CreateFolder => "Choose Folder for New Archive".into(),
                NativePickerPurpose::Add(ref target) => match (target.mode, target.folder_picker) {
                    (UpdateMode::AddReplace, false) => "Add Files",
                    (UpdateMode::AddReplace, true) => "Add Folder",
                    (UpdateMode::UpdateNewer, false) => "Choose Files to Update",
                    (UpdateMode::UpdateNewer, true) => "Choose Folder to Update From",
                    (UpdateMode::Freshen, false) => "Choose Files to Freshen",
                    (UpdateMode::Freshen, true) => "Choose Folder to Freshen From",
                    (UpdateMode::Synchronize, _) => "Choose Folder to Synchronize From",
                }
                .to_owned(),
                NativePickerPurpose::Application(_) => "Choose Application".to_owned(),
                NativePickerPurpose::SaveAs if self.levels.is_nested() => {
                    "Save Edited Child Copy".to_owned()
                }
                NativePickerPurpose::SaveAs => {
                    format!(
                        "Save {} As",
                        save_format.map_or("Archive", |format| format.label.as_str())
                    )
                }
                NativePickerPurpose::ConvertArchive => {
                    new_archive::platform_case("Save Converted Archive")
                }
                NativePickerPurpose::ExportListing => self.listing_picker_title(),
                NativePickerPurpose::ExportMessages => {
                    new_archive::platform_case(match self.message_export.requested() {
                        Some((1, _)) => "Export Message",
                        _ => "Choose Folder for Messages",
                    })
                }
                NativePickerPurpose::ExtractionParent { .. } => {
                    "Choose a folder for extraction".to_owned()
                }
                NativePickerPurpose::MoveFolder => {
                    format!("Move “{archive_name}” To")
                }
                NativePickerPurpose::MoveAs => format!("Rename “{archive_name}”"),
                NativePickerPurpose::Sidecar => self.sidecar_choice.as_ref().map_or_else(
                    || "Choose File".to_owned(),
                    open_failure::SidecarChoice::panel_title,
                ),
                NativePickerPurpose::RebuildFolder | NativePickerPurpose::RepairDestination => {
                    self.recovery_panel(&purpose).0
                }
                NativePickerPurpose::ExportAppleDoubleValue => {
                    new_archive::platform_case("Export Value")
                }
                NativePickerPurpose::Preset { purpose, .. } => {
                    new_archive::platform_case(purpose.title())
                }
            };
            let recovery_folder = match purpose {
                NativePickerPurpose::RebuildFolder | NativePickerPurpose::RepairDestination => {
                    self.recovery_panel(&purpose).1
                }
                _ => None,
            };
            let archive_directory = self
                .document
                .as_ref()
                .map(|document| document.snapshot.path())
                .or_else(|| self.recent_archives.first().map(PathBuf::as_path))
                .and_then(Path::parent);
            let directory = match purpose {
                NativePickerPurpose::Application(_) => Some(Path::new("/Applications")),
                NativePickerPurpose::ExtractionParent {
                    keep_name: true, ..
                } => self.extraction.destination.parent().or(archive_directory),
                NativePickerPurpose::MoveAs => {
                    self.move_panel_folder.as_deref().or(archive_directory)
                }
                NativePickerPurpose::Sidecar => self
                    .sidecar_choice
                    .as_ref()
                    .and_then(|choice| choice.path.parent()),
                NativePickerPurpose::RebuildFolder | NativePickerPurpose::RepairDestination => {
                    recovery_folder.as_deref()
                }
                _ => archive_directory,
            };
            use FilePickerMode::{Files, Folders, Save};
            let mut filter = None;
            let mut formats = None;
            let mode = match &purpose {
                NativePickerPurpose::OpenArchive | NativePickerPurpose::Sidecar => {
                    Files { multiple: false }
                }
                NativePickerPurpose::Favorite
                | NativePickerPurpose::ExtractionParent { .. }
                | NativePickerPurpose::MoveFolder
                | NativePickerPurpose::RebuildFolder
                | NativePickerPurpose::CreateFolder => Folders { multiple: false },
                NativePickerPurpose::ExportMessages => match self.message_export.requested() {
                    None => return,
                    Some((1, name)) => {
                        filter = Some(("Mail message".into(), "eml".into()));
                        Save {
                            name: name.unwrap_or_else(|| "Message.eml".into()),
                        }
                    }
                    Some(_) => Folders { multiple: false },
                },
                NativePickerPurpose::RepairDestination => {
                    let Some(source) = &self.recovery.repair_source else {
                        return;
                    };
                    filter = Some(("RAR archive".into(), "rar".into()));
                    recovery::repair_destination_mode(source)
                }
                NativePickerPurpose::Add(target) if target.folder_picker => {
                    Folders { multiple: false }
                }
                NativePickerPurpose::Add(_)
                | NativePickerPurpose::CreateSources { folders: false } => Files { multiple: true },
                NativePickerPurpose::CreateSources { folders: true } => Folders { multiple: true },
                NativePickerPurpose::Application(_) => {
                    filter = Some(("Applications".into(), "app".into()));
                    Files { multiple: false }
                }
                NativePickerPurpose::SaveAs => {
                    let (Some(document), Some(format)) = (&self.document, save_format) else {
                        return;
                    };
                    let name = nested::extraction_name(&document.snapshot);
                    let path = &name;
                    // A TAR is saved in the compression it was read in, so
                    // the copy keeps the source's suffix, .tar.gz or .tgz
                    // included; the panel filters by its last part.
                    let (stem, suffix) = if format.id.starts_with("tar-") {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let (stem, suffix) = arcforge_core::archive::tar::split_name(&name);
                        (stem.to_owned(), suffix.to_owned())
                    } else {
                        let stem = path.file_stem().unwrap_or(OsStr::new("Archive"));
                        (
                            stem.to_string_lossy().into_owned(),
                            format.extension.clone(),
                        )
                    };
                    let filtered = suffix.rsplit('.').next().unwrap_or_default().to_owned();
                    filter = Some((format!("{} archive", format.label), filtered));
                    Save {
                        name: format!("{stem} edited.{suffix}"),
                    }
                }
                NativePickerPurpose::ConvertArchive => {
                    let Some((name, types)) = self.conversion_picker_request() else {
                        return;
                    };
                    formats = Some(types);
                    Save { name }
                }
                NativePickerPurpose::ExportListing => {
                    let Some(prepared) = &self.listing.prepared else {
                        return;
                    };
                    let extension = self.listing.format.extension();
                    let label = match self.listing.format {
                        ListingFormat::Csv => "CSV archive listing",
                        ListingFormat::Text => "Escaped text archive listing",
                    };
                    let scope = match self.listing.scope {
                        ListingScope::Archive => "full archive",
                        ListingScope::CurrentView => "current view",
                        ListingScope::Selection => "selection",
                    };
                    let stem = prepared
                        .document
                        .snapshot
                        .path()
                        .file_stem()
                        .unwrap_or(OsStr::new("Archive"));
                    filter = Some((label.into(), extension.into()));
                    Save {
                        name: format!("{} {scope} listing.{extension}", stem.to_string_lossy()),
                    }
                }
                NativePickerPurpose::MoveAs => {
                    filter = save_format
                        .filter(|_| cfg!(windows))
                        .and_then(|format| relocation::panel_type(&format.label, &archive_name));
                    Save { name: archive_name }
                }
                NativePickerPurpose::ExportAppleDoubleValue => {
                    let Some(export) = &self.apple_double.export else {
                        return;
                    };
                    Save {
                        name: export.name.clone(),
                    }
                }
                NativePickerPurpose::Preset { purpose, id } => match purpose {
                    forms::PresetPath::Destination | forms::PresetPath::Sources => {
                        Folders { multiple: false }
                    }
                    forms::PresetPath::Program => Files { multiple: false },
                    forms::PresetPath::Import => {
                        filter = Some(("Presets".into(), "json".into()));
                        Files { multiple: false }
                    }
                    forms::PresetPath::Export => {
                        filter = Some(("Presets".into(), "json".into()));
                        Save {
                            name: self.preset_file_name(id),
                        }
                    }
                },
            };
            let request = FilePickerRequest {
                title,
                directory: directory.map(Path::to_path_buf),
                mode,
                filter,
                formats,
                access: None,
            };
            let future = self
                .native_picker_presenter
                .and_then(|present| present(&request, AlertParent::of(parent)))
                .unwrap_or_else(|| request.present(parent));
            self.native_picker = Some(PendingNativePicker {
                generation: self.generation,
                purpose,
                future,
                waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
            });
        }
        self.poll_native_picker(context);
    }

    fn report_native_picker_failure(&mut self, reason: &str) {
        let message = escape_display(&format!("Could not open the file chooser: {reason}"));
        if self.error.as_deref() == Some(message.as_str()) {
            self.status_announcement.repeat_error();
        }
        self.error = Some(message);
    }

    fn native_picker_pending(&self) -> bool {
        self.native_picker_request.is_some()
            || self.native_picker.is_some()
            || self.file_access_pending()
            || self.open_with_chooser.is_some()
    }

    fn poll_native_picker(&mut self, context: &egui::Context) {
        let completed = self.native_picker.as_mut().and_then(|pending| {
            let mut task_context = TaskContext::from_waker(&pending.waker);
            match pending.future.as_mut().poll(&mut task_context) {
                Poll::Pending => None,
                Poll::Ready(paths) => Some((pending.generation, pending.purpose.clone(), paths)),
            }
        });
        if let Some((generation, purpose, paths)) = completed {
            self.native_picker = None;
            if matches!(self.open_failure, Some(open_failure::Pending::Ask(_))) {
                context.request_repaint();
            }
            // A later drop/open/close takes precedence over an older chooser.
            // Cancellation leaves the document, selection, preview and worker untouched.
            if generation == self.generation && !self.file_job_active() {
                let (paths, format) = match paths {
                    Ok(picked) => match picked {
                        Some(picked) => (Some(picked.paths), picked.format),
                        None => (None, None),
                    },
                    Err(error) => {
                        #[cfg(target_os = "macos")]
                        self.recovery.dismiss_picker(&purpose);
                        if purpose == NativePickerPurpose::ExportListing {
                            self.listing = listing::ListingExportState::default();
                        }
                        if purpose == NativePickerPurpose::ExportMessages {
                            self.message_export.forget();
                        }
                        self.report_native_picker_failure(&error);
                        return;
                    }
                };
                if let NativePickerPurpose::Add(target) = purpose {
                    if let Some(paths) = paths {
                        self.plan_add_inputs(target, paths, false, context);
                    }
                    return;
                }
                if matches!(purpose, NativePickerPurpose::CreateSources { .. }) {
                    self.creation_sources_picked(paths);
                    return;
                }
                let path = paths.and_then(|paths| paths.into_iter().next());
                match (purpose, path) {
                    (NativePickerPurpose::OpenArchive, Some(path)) => self.open(path, context),
                    (NativePickerPurpose::Favorite, Some(path)) => self.add_favorite(path, context),
                    (NativePickerPurpose::CreateFolder, path) => self.creation_folder_picked(path),
                    (NativePickerPurpose::Application(entry), Some(path)) => {
                        self.open_with_picked(entry, &path, context)
                    }
                    (NativePickerPurpose::SaveAs, Some(path)) => self.start_save_as(path, context),
                    (NativePickerPurpose::ConvertArchive, path) => {
                        self.conversion_destination_picked(path, format, context);
                    }
                    (NativePickerPurpose::ExportListing, Some(path)) => {
                        self.start_listing_export(path, context)
                    }
                    (NativePickerPurpose::ExportMessages, path) => {
                        self.message_destination_picked(path, context);
                    }
                    (NativePickerPurpose::ExportListing, None) => {
                        self.listing = listing::ListingExportState::default();
                        self.status = "Listing export canceled.".into();
                    }
                    (NativePickerPurpose::ExtractionParent { scope, keep_name }, Some(path)) => {
                        self.present_extraction(scope, path, keep_name);
                    }
                    (NativePickerPurpose::MoveFolder, Some(path)) => self.move_into(path, context),
                    (NativePickerPurpose::MoveAs, Some(path)) => self.move_as(path, context),
                    (NativePickerPurpose::Sidecar, chosen) => self.sidecar_chosen(chosen, context),
                    (NativePickerPurpose::RebuildFolder, chosen) => {
                        self.rebuild_folder_chosen(chosen, context);
                    }
                    (NativePickerPurpose::RepairDestination, chosen) => {
                        self.repair_destination_chosen(chosen, context);
                    }
                    (NativePickerPurpose::ExportAppleDoubleValue, Some(path)) => {
                        self.export_apple_double_value(path, context);
                    }
                    (NativePickerPurpose::ExportAppleDoubleValue, None) => {
                        self.apple_double.export = None;
                    }
                    (NativePickerPurpose::Preset { purpose, id }, Some(path)) => {
                        self.preset_path_picked(purpose, &id, path, context);
                    }
                    (_, None)
                    | (
                        NativePickerPurpose::Add(_) | NativePickerPurpose::CreateSources { .. },
                        Some(_),
                    ) => {}
                }
            } else {
                #[cfg(target_os = "macos")]
                self.recovery.dismiss_picker(&purpose);
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        #[cfg(windows)]
        {
            self.windows_full_screen =
                ui.input(|input| input.viewport().fullscreen.unwrap_or(false));
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        self.update_archive_drag();
        // X11 gives the key to this window while the button is held, so
        // Escape cancels the drag here, before it writes anything.
        #[cfg(target_os = "linux")]
        if let Some(cursor) = self.archive_drag_cursor() {
            ui.ctx().set_cursor_icon(cursor);
            if ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.cancel_pending_archive_drags();
            }
        }
        self.native_archive_path_bounds = None;
        self.native_files_controls = None;
        self.native_preview_control = None;
        #[cfg(target_os = "macos")]
        {
            self.inspector_hex.control = None;
            self.name_evidence.clear_controls();
        }
        #[cfg(target_os = "macos")]
        {
            self.quick_look_anchor = None;
        }
        self.native_startup_controls = [None; 2];
        accessible_bounds::name_window(ui.ctx(), &self.portable_window_title());
        let retina = typography::uses_retina_text(ui.ctx());
        match self.style_retina.replace(retina) {
            None => {
                ui.ctx().add_plugin(accessible_bounds::VisibleBounds);
                ui.ctx()
                    .add_plugin(keys_after_click::KeysAfterClick::default());
                configure_style(ui.ctx());
                appearance::apply(ui.ctx(), self.appearance);
            }
            Some(previous) if previous != retina => {
                ui.ctx()
                    .all_styles_mut(|style| typography::apply_transfer(style, retina));
                ui.ctx().request_repaint();
            }
            Some(_) => {}
        }
        // The Settings portal reports to the document's input hook. Immediate
        // windows such as Settings get no system theme of their own from
        // winit. Keep the last report as their fallback for Follow System Style.
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(theme) = ui.ctx().system_theme() {
            ui.ctx()
                .options_mut(|options| options.fallback_theme = theme);
        }
        appearance::synchronize_contrast(ui, self.system_contrast);
        if let Some(colors) = &self.native_workspace_colors {
            let width = side_pane::hairline_width(ui.ctx().pixels_per_point());
            let titlebar_surface = if ui.visuals().dark_mode {
                chrome_color(ui)
            } else {
                content_color(ui)
            };
            // Resolve the color on the titlebar's backing once. Painting the
            // translucent system color on a sidebar would darken the join.
            let separator = titlebar_surface.blend(colors.separator);
            ui.visuals_mut().widgets.noninteractive.bg_stroke = egui::Stroke::new(width, separator);
        }
        let native_titlebar = self.reserve_native_titlebar(ui);
        self.poll_background(ui.ctx());
        self.report_clipboard_failures(ui.ctx());
        self.poll_settings(ui.ctx());
        self.poll_presets(ui.ctx());
        let focused = ui.input(|input| input.focused);
        if std::mem::replace(&mut self.had_focus, focused) != focused && focused {
            self.refresh_shared_settings(ui.ctx());
        }
        self.save_folder_order(ui.ctx());
        self.poll_open_with(ui.ctx());
        if let Some(icons) = &mut self.file_icons {
            icons.poll(ui.ctx());
        }
        if let Some(thumbnails) = &mut self.thumbnails {
            thumbnails.poll(self.document.as_deref(), ui.ctx());
        }
        self.poll_help();
        self.poll_desktop_setup();
        self.poll_relocation(ui.ctx());
        // The click that ended the inline editor selects its row once the
        // typed name is staged.
        if self.rename_in_flight.is_none()
            && self.workspace_idle()
            && let Some((key, modifiers)) = self.select_after_rename.take()
        {
            self.select_row_key(&key, modifiers, ui.ctx());
        }
        if self.rename_in_flight.is_none()
            && self.workspace_idle()
            && let Some((command, source)) = self.command_after_rename.take()
        {
            self.dispatch_command_from(command, source, ui.ctx());
        }
        self.finish_filter_selection(ui.ctx());
        self.finish_reveal(ui.ctx());
        self.poll_apple_double(ui.ctx());
        if let Some(folder) = self.created_folder.take() {
            self.name_created_folder(&folder, ui.ctx());
        }
        self.pump_filename_review(ui.ctx());
        self.poll_filesystem_favorites();
        self.resume_transition(ui.ctx());
        self.service_direct_save(ui.ctx());
        self.service_collect(ui.ctx());
        if let Some(path) = self.initial_path.take() {
            self.open_routed_from_outside(path, ui.ctx());
        }
        self.service_system_open(ui.ctx());
        if self.show_new_archive_alone(ui) {
            return;
        }
        if self.windows_workspace && self.form_window_open(FormWindow::Settings) {
            if ui.input(|input| input.viewport().close_requested()) && self.hold_window_close() {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            #[cfg(windows)]
            if let Some([height, buttons, _]) = self.windows_title_bar {
                self.windows_title_menu_right = self.show_windows_title_bar(ui, height, buttons);
            }
            self.show_settings_page(ui);
            self.show_preview_window(ui.ctx(), None);
            return;
        }
        self.track_drop_bar_pointer(ui.ctx());
        let dropped = ui.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if !dropped.is_empty() {
            self.receive_files(
                dropped
                    .iter()
                    .map(|file| file.path().to_path_buf())
                    .collect(),
                file_transfer::Arrival::Drop,
                ui.ctx(),
            );
            self.forget_drop_bar_pointer();
        } else {
            self.resume_disk_drop(ui.ctx());
        }
        if ui.input(|input| input.viewport().close_requested()) && self.hold_window_close() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        keys::drop_modified_activation(ui.ctx(), self.filename_review.open);
        let embedded_preview_direction = if ui.ctx().embed_viewports()
            && self.preview_window.is_some()
            && self.preview_image_order.is_some()
        {
            preview_image_view::take_direction(ui.ctx())
        } else {
            None
        };
        if self.can_open_archive()
            && ui.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::O))
        {
            self.request_open_archive();
        }
        if !cfg!(target_os = "macos")
            && self.can_open_settings()
            && !self.drawn_menu_open()
            && ui
                .input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::Comma))
        {
            self.dispatch_command(WorkspaceCommand::OpenSettings, ui.ctx());
        }
        // The AppKit menus have these keys on macOS.
        if !cfg!(target_os = "macos")
            && !self.drawn_menu_open()
            && !self.modal_archive_alert_pending()
            && !self.forms_block_workspace(ui.ctx())
        {
            let command = egui::Modifiers::COMMAND;
            for (modifiers, key, action) in [
                (
                    command | egui::Modifiers::SHIFT,
                    egui::Key::P,
                    WorkspaceCommand::FindCommand,
                ),
                (command, egui::Key::J, WorkspaceCommand::ShowActivity),
                (command, egui::Key::T, WorkspaceCommand::TestArchive),
                // Windows has Alt+F4 for every window.
                #[cfg(not(windows))]
                (command, egui::Key::Q, WorkspaceCommand::QuitApplication),
                (
                    command | egui::Modifiers::ALT,
                    egui::Key::N,
                    WorkspaceCommand::NewWindow,
                ),
                (
                    egui::Modifiers::NONE,
                    egui::Key::F5,
                    WorkspaceCommand::RefreshSelectedPlace,
                ),
            ] {
                if ui.input_mut(|input| keys::consume(input, modifiers, key)) {
                    self.dispatch_command(action, ui.ctx());
                }
            }
        }
        if !self.native_toolbar_attached
            && !self.modal_archive_alert_pending()
            && ui.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::B))
        {
            self.dispatch_command(WorkspaceCommand::ToggleFavorites, ui.ctx());
        }
        if !self.native_toolbar_attached
            && !self.drawn_menu_open()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            self.desktop_search_shortcut(ui);
        }
        if !self.drawn_menu_open() && !egui::Popup::is_any_open(ui.ctx()) {
            self.note_workspace_pointer_focus(ui.ctx());
            self.start_tab_from_archive(ui.ctx());
        }
        if !self.native_toolbar_attached
            && !self.drawn_menu_open()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            self.desktop_pane_focus_shortcut(ui);
        }
        let archive_receives_navigation = self.archive_receives_navigation(ui.ctx());
        #[cfg(target_os = "macos")]
        if self.managed_windows
            && self.rows.len() == 1
            && ui.input(|input| input.key_pressed(egui::Key::ArrowDown))
            && std::env::var_os("ARCFORGE_TRACE_WORKSPACE_KEYS").is_some()
        {
            eprintln!(
                "Single-row Down, focused {}, archive {}, idle {}, native editor {}, editor {}, blocked {}, modifiers {:?}, event {:?}",
                ui.input(|input| input.focused),
                archive_receives_navigation,
                self.workspace_idle(),
                self.native_text_editing,
                ui.ctx().text_edit_focused(),
                self.blocks_selection,
                ui.input(|input| input.modifiers),
                ui.input(|input| input.events.iter().find_map(|event| match event {
                    egui::Event::Key {
                        key: egui::Key::ArrowDown,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some(*modifiers),
                    _ => None,
                })),
            );
        }
        if ui.input(|input| input.pointer.button_released(egui::PointerButton::Extra1)) {
            self.navigate_with_pointer_history(true, ui.ctx());
        } else if ui.input(|input| input.pointer.button_released(egui::PointerButton::Extra2)) {
            self.navigate_with_pointer_history(false, ui.ctx());
        }
        // A drawn menu takes the keyboard while it is open, as GTK's does.
        if self.inline_rename.is_none()
            && self.workspace_idle()
            && !ui.ctx().text_edit_focused()
            && !self.show_open_path
            && (!self.extraction.open || self.inline_extraction())
            && !self.drawn_menu_open()
        {
            if archive_receives_navigation
                && !self.forms_block_workspace(ui.ctx())
                && !self.native_text_editing
                && !egui::Popup::is_any_open(ui.ctx())
                && (!ui.ctx().egui_wants_keyboard_input()
                    || self.focus_archive_pane_anchor(ui.ctx()))
                && self.can_open_preview_window()
                && take_preview_space(ui)
            {
                if self.preview_window.is_some() {
                    self.close_preview_window();
                } else {
                    self.open_preview_window(ui.ctx());
                }
            }
            let rename_key = if ui.ctx().os().is_mac() {
                egui::Key::Enter
            } else {
                egui::Key::F2
            };
            if archive_receives_navigation
                && !egui::Popup::is_any_open(ui.ctx())
                && !self.drawn_menu_open()
                && self.toolbar_state().can_rename
                && !checksum_control_focused(ui.ctx())
                && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, rename_key))
            {
                self.begin_inline_rename(ui.ctx());
            }
            if ui.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::A)) {
                self.dispatch_command(WorkspaceCommand::SelectAll, ui.ctx());
            }
            if archive_receives_navigation
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input_mut(|input| {
                    keys::consume(input, egui::Modifiers::NONE, egui::Key::Backspace)
                        || keys::consume(input, egui::Modifiers::NONE, egui::Key::Delete)
                })
            {
                self.delete_selection(ui.ctx());
            }
            // macOS sends Cut and Copy through the Edit menu commands.
            if !self.native_toolbar_attached {
                let (cut, copy) = ui.input(|input| {
                    let any = |wanted: fn(&egui::Event) -> bool| input.events.iter().any(wanted);
                    (
                        any(|event| matches!(event, egui::Event::Cut)),
                        any(|event| matches!(event, egui::Event::Copy)),
                    )
                });
                if cut {
                    self.cut_selection(ui.ctx());
                }
                if copy && !label_text_selected(ui.ctx()) {
                    self.copy_selection(ui.ctx());
                }
            }
            // Keyboard Paste and RequestPaste from a menu both deliver the
            // current system clipboard through the window integration.
            if !self.native_text_editing
                && !self.forms_block_workspace(ui.ctx())
                && !self.preview_window_focused(ui.ctx())
                && !egui::Popup::is_any_open(ui.ctx())
                && let Some((paste, follows_write)) = ui.input_mut(|input| {
                    let index = input.events.iter().position(|event| {
                        matches!(event, egui::Event::Paste(_) | egui::Event::PasteImage(_))
                    })?;
                    let follows_write = !self.native_toolbar_attached
                        && input
                            .events
                            .iter()
                            .rposition(|event| {
                                matches!(event, egui::Event::Copy | egui::Event::Cut)
                            })
                            .is_some_and(|write_index| write_index < index);
                    Some((input.events.remove(index), follows_write))
                })
            {
                if ui.ctx().output(|output| {
                    output
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
                }) {
                    // This payload was read before our clipboard write reached
                    // the system. Replay only a Paste after the write shortcut.
                    if follows_write {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                } else {
                    let text = match &paste {
                        egui::Event::Paste(text) => Some(text.as_str()),
                        _ => None,
                    };
                    self.paste_into_workspace(text, ui.ctx());
                }
            }
            if !self.native_text_editing
                && self.context_menu.is_none()
                && !egui::Popup::is_any_open(ui.ctx())
                && !self.forms_block_workspace(ui.ctx())
                && !self.blocks_selection
            {
                self.desktop_go_shortcut(ui);
                if archive_receives_navigation {
                    self.archive_arrow_keys(ui);
                }
            }
            for (mode, _, key, _) in entry_views::VIEWS {
                if ui.input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, key)) {
                    self.set_view(mode, ui.ctx());
                }
            }
        }
        if self.workspace_idle() && !self.native_toolbar_attached && !self.drawn_menu_open() {
            self.desktop_window_shortcuts(ui);
            let command_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
            // Shift is matched first: a plain Command pattern also accepts Shift.
            // As commands, so a name being typed is staged first.
            if ui.input_mut(|input| keys::consume(input, command_shift, egui::Key::S)) {
                self.dispatch_command(WorkspaceCommand::SaveAs, ui.ctx());
            } else if ui
                .input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::S))
            {
                self.dispatch_command(WorkspaceCommand::Save, ui.ctx());
            }
            // F1 opens help on Windows and GNOME; macOS has Command-? in
            // its Help menu.
            if cfg!(not(target_os = "macos"))
                && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::F1))
            {
                self.dispatch_command(WorkspaceCommand::Help(HelpItem::Documentation), ui.ctx());
            }
            // GNOME Files' shortcut. Explorer has none; macOS sends Shift-
            // Command-Period through the View menu.
            if cfg!(not(any(windows, target_os = "macos")))
                && !ui.ctx().text_edit_focused()
                && ui
                    .input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::H))
            {
                self.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, ui.ctx());
            }
            if !ui.ctx().text_edit_focused() && !self.show_open_path && !self.extraction.open {
                for (modifiers, key, action) in [
                    (command_shift, egui::Key::N, WorkspaceCommand::NewFolder),
                    (
                        egui::Modifiers::COMMAND,
                        egui::Key::N,
                        WorkspaceCommand::NewArchive,
                    ),
                    (
                        egui::Modifiers::COMMAND,
                        egui::Key::D,
                        WorkspaceCommand::AddFiles(UpdateMode::AddReplace),
                    ),
                    (command_shift, egui::Key::Z, WorkspaceCommand::Redo),
                    (
                        egui::Modifiers::COMMAND,
                        egui::Key::Y,
                        WorkspaceCommand::Redo,
                    ),
                    (
                        egui::Modifiers::COMMAND,
                        egui::Key::Z,
                        WorkspaceCommand::Undo,
                    ),
                ] {
                    if ui.input_mut(|input| keys::consume(input, modifiers, key)) {
                        self.dispatch_command(action, ui.ctx());
                    }
                }
            }
        }
        self.leave_search_with_escape(ui.ctx());
        // Escape still cancels a transition's own save.
        if self
            .transition
            .as_ref()
            .is_none_or(PendingTransition::saving)
            && !self.native_picker_pending()
            && !self.modal_archive_alert_pending()
            && ui.input_mut(|input| {
                keys::consume(input, egui::Modifiers::NONE, egui::Key::Escape)
                    || (cfg!(target_os = "macos")
                        && self.pending_drop.is_some()
                        && keys::consume(input, egui::Modifiers::ALT, egui::Key::Escape))
            })
        {
            if cfg!(target_os = "macos") && self.pending_drop.take().is_some() {
                // The spring-loaded folder can finish listing. Escape
                // withdraws the edit even if its rows just arrived.
                self.status = "Drop canceled.".into();
            } else if self.marquee.is_some() {
                self.cancel_marquee();
            } else if self.column_move.take().is_some() {
            } else if let Some(menu) = self.drawn_menu.take() {
                menu.restore_keyboard_focus(ui.ctx());
            } else if egui::Popup::is_any_open(ui.ctx()) {
                egui::Popup::close_all(ui.ctx());
                desktop_menu::restore_menu_keyboard_focus(ui.ctx());
            } else if self.inline_rename.is_some() {
                self.finish_inline_rename(ui.ctx(), false);
            } else if ui.ctx().embed_viewports() && self.close_drawn_form() {
            } else if self.preview_window.is_some() {
                self.close_preview_window();
            } else if self.filename_review.open {
                self.cancel_filename_review();
            } else if self.add_review.is_some() {
                self.cancel_add_review();
            } else if self.cleanup_review.is_some() {
                self.cancel_cleanup_review();
            } else if self.extraction_active() {
                self.cancel_extraction_job();
            } else if self.file_job_active() {
                self.cancel();
            } else if self.extraction.open {
                if !self.back_from_output_filters() {
                    self.close_extraction_sheet();
                }
            } else if self.show_open_path {
                self.show_open_path = false;
            } else if self.inspector_return.is_some() {
                self.back_from_inspector(ui.ctx());
            } else if self.current.is_some() {
                self.cancel();
            } else if self.cancel_test_job() || self.cancel_conversion_job() {
            }
        }
        #[cfg(windows)]
        let show_menu_bar = if let Some([height, caption_buttons, _]) = self.windows_title_bar {
            self.windows_title_menu_right =
                self.show_windows_title_bar(ui, height, caption_buttons);
            false
        } else {
            !self.windows_menu_bar_attached
        };
        // The AppKit shell supplies the macOS menus. Without it the window
        // draws the same menu bar as Windows and Linux (#664).
        #[cfg(not(windows))]
        let show_menu_bar = !cfg!(target_os = "macos") || self.native_shell_failure.is_some();
        if self.native_shell_failure.is_some() {
            shell_failure::mark_shell_failed(ui.ctx());
        }
        if show_menu_bar {
            self.show_desktop_menu_bar(ui);
        }
        self.apply_pending_text_history(ui.ctx());
        let workspace_width = ui.available_width();
        #[cfg(target_os = "macos")]
        let automatic_panes = self.sidebar_width == 0.0 && self.inspector_width == 0.0;
        let [files_limits, inspector_limits] =
            side_pane::pane_limits(ui, self.sidebar_width, self.inspector_width);
        let files = side_pane::SidePane::Favorites;
        if self.files_search_focus_pending {
            self.files_search_focus_pending = self.show_sidebar
                && self.workspace_idle()
                && self.files_search_available()
                && ui.input(|input| input.focused);
            if self.files_search_focus_pending {
                // A focus command accepts typing immediately. The ordinary
                // pane toggles and divider keep their existing motion.
                files.reveal_immediately(ui);
            }
        }
        let tight = self.windows_workspace && workspace_width < 820.0;
        if !tight {
            self.compact_files = false;
        }
        self.files_collapsed = tight
            && !self.compact_files
            && !self.files_search_focus_pending
            && self.focused_search != Some(pane_focus::Pane::Files);
        let sidebar = if self.files_collapsed {
            0.0
        } else {
            files.fraction(ui, self.show_sidebar)
        };
        if !cfg!(target_os = "macos") {
            self.desktop_toolbar(ui);
        } else if !self.native_toolbar_attached {
            self.toolbar(ui, files_limits.width(self.sidebar_width), sidebar);
        }
        let inspector = if self.inline_extraction() {
            1.0
        } else {
            side_pane::SidePane::Inspector
                .fraction(ui, self.show_inspector && !self.inline_filename_review())
        };
        let quiet = self.status_is_automatic_preview();
        let preview_status = self.preview_status_line();
        self.status_announcement.show(
            ui,
            self.current,
            preview_status.as_deref().unwrap_or(&self.status),
            self.error.as_deref(),
            quiet,
        );
        if self.status_bar_visible() {
            self.status_bar(ui);
        }
        if self.windows_workspace {
            self.pending_changes_bar(ui);
        }
        if self.inspector_return.is_some()
            && (!self.can_expand_inspector(ui.ctx()) || !self.show_inspector)
        {
            self.inspector_return = None;
        }
        if self.inspector_return.is_some()
            && let Some(document) = self.document.clone()
        {
            self.expanded_inspector(ui, &document);
            self.show_drawn_menu(ui.ctx());
        } else if self.inline_extraction() && workspace_width < 600.0 {
            egui::CentralPanel::default().show(ui, |ui| {
                self.register_workspace_pane(ui, pane_focus::Pane::Inspector);
                self.show_extraction_pane(ui);
            });
            self.show_drawn_menu(ui.ctx());
        } else {
            let sidebar = self.favorites(ui, files_limits, sidebar);
            let after_favorites = ui.available_width();
            let inspector = self.inspector(ui, inspector_limits, inspector);
            let archive = ui.available_width();
            // A fresh profile has no pane preferences. Keep the two widths
            // automatic until a divider is resized, then save them together.
            #[cfg(target_os = "macos")]
            if automatic_panes
                && files_limits.is_default(self.sidebar_width, ui)
                && inspector_limits.is_default(self.inspector_width, ui)
            {
                self.sidebar_width = 0.0;
                self.inspector_width = 0.0;
            }
            // A held collapse is provisional until the pointer is released.
            if !(side_pane::SidePane::Favorites.holds_collapsed_drag(ui)
                || side_pane::SidePane::Inspector.holds_collapsed_drag(ui))
            {
                self.save_pane_changes(ui.ctx());
            }
            #[cfg(feature = "native-capture")]
            {
                self.capture_pane_fractions = Some([sidebar, inspector]);
            }
            self.native_favorites_width = workspace_width - after_favorites;
            self.native_inspector_width = after_favorites - archive;
            if let Some(bounds) = native_titlebar {
                self.native_toolbar_width = bounds.width();
                self.native_favorites_fraction = sidebar;
                self.native_inspector_fraction = inspector;
                self.paint_native_titlebar(ui, bounds);
            }
            #[cfg(feature = "native-capture")]
            {
                self.capture_pane_widths = [
                    self.native_favorites_width,
                    archive,
                    self.native_inspector_width,
                ];
            }
            if self.inline_filename_review() {
                // The review's encoding menus are drawn over it, and take their
                // keys before its controls.
                self.show_drawn_menu(ui.ctx());
                self.show_filename_review(ui);
            } else {
                self.filename_banner(ui);
                self.entries(ui);
                self.show_drawn_menu(ui.ctx());
                self.drag_badge(ui.ctx());
            }
        }
        self.finish_native_stops(ui.ctx());
        self.finish_workspace_pane_focus(ui);
        self.open_path_window(ui.ctx());
        self.extraction_window(ui.ctx());
        self.show_form_windows(ui.ctx());
        self.show_preview_window(ui.ctx(), embedded_preview_direction);
        desktop_menu::finish_menu_keyboard_focus(ui.ctx());
    }

    /// The measured Files and Inspector widths of this frame, in egui points.
    pub fn native_side_pane_widths(&self) -> [f32; 2] {
        [self.native_favorites_width, self.native_inspector_width]
    }

    /// Resolve macOS divider motion before egui classifies clicks and drags.
    #[cfg(target_os = "macos")]
    pub fn prepare_macos_pointer_input(context: &egui::Context, input: &egui::RawInput) {
        side_pane::prepare_pointer_input(context, input);
    }

    /// Restore the default click distance before laying out any viewport.
    #[cfg(target_os = "macos")]
    pub fn finish_macos_pointer_input(context: &egui::Context) {
        side_pane::restore_click_distance(context);
    }

    pub fn set_native_pane_scrollbars_always_visible(&mut self, always_visible: bool) {
        self.native_pane_scrollbars_always_visible = always_visible;
    }

    fn inline_filename_review(&self) -> bool {
        self.filename_review.open && !self.native_filename_review_attached
    }

    fn reserve_native_titlebar(&self, ui: &mut egui::Ui) -> Option<egui::Rect> {
        if !cfg!(target_os = "macos")
            || !self.native_toolbar_attached
            || self.native_titlebar_inset <= 0.0
        {
            return None;
        }
        let width = ui.available_width();
        // `allocate_exact_size` normally advances by item_spacing.y. With a
        // transparent full-size window that unused strip reveals the clear
        // compositor as a black seam below the toolbar. Preview's content and
        // source-list material meet the toolbar with no extra layout gap.
        let item_spacing_y = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(width, self.native_titlebar_inset),
            egui::Sense::hover(),
        );
        ui.spacing_mut().item_spacing.y = item_spacing_y;
        Some(rect)
    }

    fn paint_native_titlebar(&self, ui: &egui::Ui, rect: egui::Rect) {
        // The split materials and the titlebar above them follow the pane
        // slots just laid out, including the latest divider drag or cap.
        let [sidebar, inspector] = self.native_side_pane_widths();
        let central = egui::Rect::from_min_max(
            egui::pos2((rect.left() + sidebar).min(rect.right()), rect.top()),
            egui::pos2(
                if self.native_inspector_in_titlebar {
                    (rect.right() - inspector).max(rect.left())
                } else {
                    rect.right()
                },
                rect.bottom(),
            ),
        );
        if central.is_positive() {
            let background = if ui.visuals().dark_mode {
                chrome_color(ui)
            } else {
                content_color(ui)
            };
            ui.painter().rect_filled(central, 0, background);
            // The transparent AppKit titlebar suppresses its own separator.
            // Draw the same semantic color inside the last backing pixel.
            side_pane::paint_horizontal_hairline(ui, central.bottom(), central.x_range(), true);
        }
        if sidebar > 0.0 {
            let source_list = egui::Rect::from_min_max(
                rect.min,
                egui::pos2((rect.left() + sidebar).min(rect.right()), rect.bottom()),
            );
            side_pane::paint_vertical_hairline(ui, source_list.right(), rect.y_range(), true);
        }
        if self.native_inspector_in_titlebar && inspector > 0.0 {
            let inspector_list = egui::Rect::from_min_max(
                egui::pos2((rect.right() - inspector).max(rect.left()), rect.top()),
                rect.max,
            );
            side_pane::paint_vertical_hairline(ui, inspector_list.left(), rect.y_range(), false);
        }
    }

    fn poll(&mut self) {
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        self.poll_archive_folders();
        self.poll_operations();
        if let Some(progress) = self.worker.as_ref().and_then(Worker::take_progress) {
            self.apply_progress(progress);
        }
        let replies = match self.worker.as_mut().map(Worker::poll) {
            Some(Ok(replies)) => replies,
            Some(Err(error)) => {
                self.opening_rows = None;
                if self.saving.take().is_some() {
                    self.finish_save_review();
                    self.status = "Save worker stopped. Check the requested filename; your changes are still staged.".into();
                }
                if self.new_archive.take().is_some() {
                    self.status = "Creation worker stopped. Check the chosen destination.".into();
                }
                self.conversion_worker_stopped();
                if self.exporting_listing.take().is_some() {
                    self.status = "Listing worker stopped; check the requested destination.".into();
                }
                if self.message_export.running.take().is_some() {
                    self.status =
                        "The worker stopped before the export finished. Check the chosen place."
                            .into();
                }
                if self.opening_file.take().is_some() {
                    self.status = "The worker stopped before reporting the file open.".into();
                }
                if let Some((_, entry)) = self.nested_opening.take() {
                    self.status = format!(
                        "The worker stopped before “{}” opened.",
                        bounded_display(entry.file_name())
                    );
                }
                if self.testing.running.take().is_some() {
                    self.status = if self.testing.hash_entry.take().is_some() {
                        "The worker stopped before computing SHA-256."
                    } else {
                        "The worker stopped before the test finished."
                    }
                    .into();
                }
                self.edit_pending = false;
                self.rename_in_flight = None;
                self.select_after_rename = None;
                self.command_after_rename = None;
                self.revalidating = None;
                self.reloading = None;
                self.filename_review.preparing = false;
                self.filename_review.applying = false;
                self.listing = listing::ListingExportState::default();
                self.message_export.forget();
                if let Some(ticket) = self.current.take() {
                    self.finish_recovery_update(ticket, false);
                }
                self.blocks_selection = false;
                self.error = Some(native_path::archive_error(&error));
                self.worker = None;
                if let Some(document) = &self.document {
                    self.policy = document.snapshot.policy.clone();
                }
                self.restore_filter();
                self.record_lost_activity();
                return;
            }
            None => return,
        };
        if let Some((ticket, status)) = self
            .waiting_open
            .take_if(|_| !self.worker.as_ref().is_some_and(Worker::open_waits))
            && self.current == Some(ticket)
        {
            self.status = status;
        }
        let had_selection = self.selection_count() != 0;
        for reply in replies {
            self.apply(reply);
        }
        if had_selection && self.selection_count() == 0 {
            let keyboard_row = self.keyboard_row.take();
            self.clear_selection();
            self.keyboard_row = keyboard_row;
        }
    }

    fn apply(&mut self, reply: Reply) {
        #[cfg(target_os = "macos")]
        let recent = self
            .recent_after_job
            .take_if(|(ticket, _)| *ticket == reply.ticket);
        let finished = self.activity.job_finished(&reply);
        if self.apply_result(reply)
            && let Some(finished) = finished
        {
            self.record_activity(finished);
        }
        #[cfg(target_os = "macos")]
        if let Some((ticket, path)) = recent
            && ticket.generation == self.generation
            && ticket.request == self.request
            && let Some(context) = self.repaint.clone()
        {
            self.check_recent(path, &context);
        }
    }

    /// Whether the operation is over: not when the window asks for a
    /// password or more memory and then runs it again, and not when the
    /// user closed the review before anything was written.
    fn apply_result(&mut self, reply: Reply) -> bool {
        if self.current != Some(reply.ticket) {
            return false;
        }
        #[cfg(target_os = "macos")]
        let replacing = self.reading_replacement();
        #[cfg(target_os = "macos")]
        let layout = self
            .pending_layout
            .take()
            .filter(|change| change.ticket == reply.ticket);
        #[cfg(target_os = "macos")]
        let after_delete = self
            .after_delete
            .take()
            .filter(|(ticket, _, _)| *ticket == reply.ticket);
        #[cfg(target_os = "macos")]
        let moving_to = self
            .moving_to
            .take()
            .filter(|(ticket, _)| *ticket == reply.ticket);
        #[cfg(target_os = "macos")]
        let move_status = self
            .relocated_status
            .take()
            .filter(|(ticket, _)| *ticket == reply.ticket)
            .map(|(_, status)| status);
        let conversion = self.conversion.running.take();
        let saving = self.saving.take().is_some();
        if saving {
            self.finish_save_review();
        }
        let mut opened_file = self.opening_file.take();
        let stopped_file = opened_file.as_ref().is_some_and(|file| file.stopped);
        let opening_file = opened_file.is_some();
        let opening_nested = self.end_nested_open(reply.ticket);
        let exporting_listing = self.exporting_listing.take().is_some();
        #[cfg(target_os = "macos")]
        let stopped_hash = self.testing.running == Some(true) && self.testing.hash_entry.is_some();
        let testing = self.testing.running.take().is_some();
        let recovering = self.recovery.running();
        let hash_entry = self.testing.hash_entry.take();
        let preparing_listing = std::mem::take(&mut self.listing.preparing);
        let exporting_messages = self.message_export.running.take().is_some();
        let preparing_messages = std::mem::take(&mut self.message_export.preparing);
        let preparing_filenames = std::mem::take(&mut self.filename_review.preparing);
        let applying_filenames = std::mem::take(&mut self.filename_review.applying);
        let revalidating = self.revalidating.take() == Some(reply.ticket);
        let reloading = self
            .reloading
            .take()
            .filter(|(ticket, _)| *ticket == reply.ticket)
            .map(|(_, reload)| reload);
        self.edit_pending = false;
        let renamed = self.rename_in_flight.take();
        if renamed.is_none() {
            self.select_after_rename = None;
            self.command_after_rename = None;
        }
        self.current = None;
        self.opening_rows = None;
        self.blocks_selection = false;
        let mut result = Some(reply.result);
        if self.apply_password_reply(reply.ticket, &mut result) {
            return false;
        }
        let Some(result) = result else {
            return false;
        };
        let editor_update =
            self.temporary
                .editors
                .update_finished(reply.ticket, self.document_token, &result);
        let recovered_editor_update = self.finish_recovery_update(
            reply.ticket,
            matches!(&result, Ok(Completed::Edited { .. })),
        );
        let transfer_note = self.transfer_edit_finished(reply.ticket);
        // Work the user started that stopped before decoding for memory
        // asks whether it may take it, after the window shows why it
        // stopped.
        let memory = memory_prompt::needed(&result).and_then(|(needed, limit)| {
            let resume = if let Some(entry) = hash_entry {
                password_prompt::Resume::HashEntry(entry)
            } else if testing {
                password_prompt::Resume::Test
            } else if saving {
                let (_, destination, review_timeout) = self
                    .save_request
                    .take()
                    .filter(|(ticket, ..)| *ticket == reply.ticket)?;
                password_prompt::Resume::Save {
                    destination,
                    review_timeout,
                }
            } else if let Some(resume) = conversion.as_ref().and_then(conversion::Running::resume) {
                resume
            } else if let Some(file) = opened_file.as_mut().filter(|file| !file.stopped) {
                file.again.take()?
            } else {
                let preview = self
                    .preview_request
                    .filter(|preview| preview.ticket == reply.ticket)?;
                match preview.kind {
                    PreviewReadKind::Whole => {
                        password_prompt::Resume::LoadPreview(preview.entry, preview.origin)
                    }
                    PreviewReadKind::Page => {
                        password_prompt::Resume::PrepareHexPreview(preview.entry)
                    }
                    #[cfg(target_os = "macos")]
                    PreviewReadKind::SystemPdf => {
                        password_prompt::Resume::PrepareSystemPdf(preview.entry)
                    }
                }
            };
            Some((needed, limit, resume))
        });
        let runs_again = memory.is_some();
        if let Some((needed, limit, resume)) = memory {
            self.ask_memory(needed, limit, resume);
        }
        match result {
            Ok(Completed::CreationPlanned(inputs, summary, contents)) => {
                self.creation_plan_ready(inputs, summary, *contents)
            }
            Ok(Completed::CreationChecked(found)) => self.creation_checked(found),
            // Creations run as queued operations (#46).
            Ok(Completed::CreatedBatch(_) | Completed::Created { .. }) => {}
            Ok(Completed::Conversion(completed)) => self.finish_conversion(*completed, conversion),
            Ok(Completed::Filenames(completed)) => self.apply_filename_completion(completed),
            Ok(Completed::CleanupPlanned(plan)) => self.cleanup_ready(plan),
            Ok(Completed::DroppedArchive(path)) => self.ask_disk_drop(path),
            #[cfg(target_os = "macos")]
            Ok(Completed::CheckedRecent { path, missing }) => self.recent_checked(path, missing),
            Ok(Completed::InputsPlanned {
                plan,
                summary,
                sync_source,
                write_profile,
                transfer,
            }) => {
                self.input_plan_ready(plan, summary, sync_source, write_profile, transfer);
            }
            Ok(Completed::NothingToPaste) => {
                // Rows cut or copied earlier are no longer on the clipboard.
                self.clipboard = None;
                self.status = "The clipboard holds no files or archive items to paste.".into();
            }
            // Transfers are prepared as queued operations (#55).
            Ok(Completed::TransferPrepared(..)) => {}
            Ok(Completed::ListingDetails(prepared)) => {
                self.status = format!(
                    "Choose a destination for {} listing records.",
                    prepared.record_count(self.listing.scope)
                );
                self.listing.prepared = Some(prepared);
                self.native_picker_request = Some(NativePickerPurpose::ExportListing);
            }
            Ok(Completed::MessagesPrepared(files)) => self.messages_prepared(files),
            Ok(Completed::MessagesExported(report)) => self.messages_exported(*report),
            Ok(Completed::ListingExported(report)) => {
                self.status = format!(
                    "Exported {} records · {} · Source archive unchanged",
                    report.records,
                    format_bytes(report.bytes_written)
                );
                self.listing.report = Some(report);
                self.error = None;
            }
            Ok(Completed::Document {
                document,
                rows,
                query,
                mode,
            }) => match reloading {
                Some(lifecycle::Reload::Revert(revision)) => {
                    self.finish_revert(document, rows, &revision)
                }
                Some(lifecycle::Reload::Source(picked)) => {
                    self.install_with_source(document, rows, picked)
                }
                None => {
                    #[cfg(not(target_os = "macos"))]
                    if self.document.is_some()
                        && self
                            .opening_document
                            .as_ref()
                            .is_some_and(|(ticket, _)| *ticket == reply.ticket)
                    {
                        self.retire_document();
                        self.sidecar_files
                            .take_if(|(path, _)| path != document.snapshot.path());
                    }
                    #[cfg(target_os = "macos")]
                    if replacing {
                        if !self.advance_generation() {
                            return false;
                        }
                        if let Some(attempt) = &mut self.password_open {
                            attempt.generation = self.generation;
                        }
                        self.end_document();
                        self.reset_document_view();
                        self.sidecar_files = self.incoming_sidecars.take();
                        self.path_input = document.snapshot.path().as_os_str().to_owned();
                    }
                    #[cfg(target_os = "macos")]
                    if self.managed_windows
                        && self.native_toolbar_attached
                        && !replacing
                        && !self.native_text_editing
                        && self.last_workspace_pane.is_none()
                    {
                        // The Open panel can return the first responder to a
                        // startup control that disappears with the empty page.
                        // Ask the owning shell for the renderer exactly once.
                        self.render_view_requested = true;
                    }
                    self.install_document(document, rows, query, mode);
                    #[cfg(not(target_os = "macos"))]
                    let move_status = self.relocated_status.take();
                    if let Some(status) = move_status {
                        self.status = status;
                    }
                    if let Some(document) = self.document.clone() {
                        self.report_not_opened(document.snapshot.path());
                    }
                    self.ask_for_files_beside();
                    self.describe_recovered();
                    self.opened_with_password();
                    self.opened_for_file_manager(reply.ticket);
                    self.opening_document = None;
                    self.offer_missing_source();
                }
            },
            Ok(Completed::OpenFailed(failed)) => {
                self.forget_not_opened(None);
                self.report_open_failure(*failed);
            }
            Ok(Completed::NestedOpened {
                document,
                rows,
                entry,
                folder,
                mode,
            }) => self.enter_level(document, rows, entry, folder, mode),
            Ok(Completed::EditorFileChanged) => {
                self.status =
                    "The editor file changed during review. Watching for the next settled save."
                        .into();
            }
            // An unlock replaced by a later request: its answer is not used.
            Ok(Completed::Unlocked) => {}
            Ok(Completed::Edited {
                document,
                rows,
                folder,
                expanded,
                relocation,
                created,
                copies,
                staged_moves,
                changed_only,
            }) => {
                self.show_changes = changed_only;
                self.applied_show_changes = changed_only;
                for (from, to) in staged_moves {
                    self.relocate_staged_clipboard(&from, &to);
                    if self.selected_staged.remove(&from) {
                        self.selected_staged.insert(to);
                    }
                }
                self.apply_edit(document, rows, folder, expanded, relocation);
                if editor_update || recovered_editor_update {
                    self.status = "Staged the edited file. Save to update the archive.".into();
                }
                if let Some(note) = transfer_note {
                    self.status = note;
                }
                self.created_folder = created;
                self.select_copies(copies);
                self.keep_visible_selection();
                // A rename can move the selected row in the sort order and the
                // first pending change takes a row of height from the list.
                // A click that ended the editor is about to select another row.
                if self.windows_workspace && renamed.is_some() && self.select_after_rename.is_none()
                {
                    self.reveal_keyboard_row = self.document.as_ref().and_then(|document| {
                        let key = self.active_row_key()?;
                        self.rows
                            .iter()
                            .position(|row| row_is(document, *row, &key))
                    });
                }
                #[cfg(target_os = "macos")]
                if let Some((_, key, context)) = after_delete
                    && let Some(index) = self.document.as_ref().and_then(|document| {
                        self.rows
                            .iter()
                            .position(|row| row_is(document, *row, &key))
                    })
                {
                    self.keyboard_row = None;
                    // A second Delete must never reach an entire folder
                    // through a focus change, including hidden descendants.
                    if matches!(key, RowKey::Folder(_)) {
                        self.keyboard_row = Some(key);
                    } else {
                        self.select_row_for_browsing(index, egui::Modifiers::NONE, &context);
                    }
                    self.reveal_keyboard_row = Some(index);
                }
                // Direct Mode saves the change once its new name, if any,
                // is typed (#102).
                self.direct_save_due = self.direct_mode && !revalidating;

                if revalidating {
                    self.finish_revalidation(true);
                }
            }
            Err(ArchiveError::SourceChanged) if revalidating => {
                self.restore_filter();
                self.finish_revalidation(false);
            }
            Err(error) if reloading.is_some() => {
                self.restore_filter();
                let chosen = matches!(reloading, Some(lifecycle::Reload::Source(_)));
                self.status = if chosen {
                    "The chosen file could not be used. The archive is still open."
                } else {
                    "The archive was not reverted. Your changes are still staged."
                }
                .into();
                // The alert says why.
                self.error = (!(chosen && self.missing_source_refused(&error)))
                    .then(|| native_path::archive_error(&error));
            }
            Ok(Completed::Saved {
                report,
                path,
                view,
                nested: true,
            }) => self.apply_nested_save(&path, &report, view),
            Ok(Completed::Saved {
                report,
                path,
                view,
                nested: false,
            }) => {
                let moved = self.report_saved_transfers(
                    #[cfg(target_os = "macos")]
                    &path,
                );
                let before = self.document.clone();
                self.apply_save(report, &path, view);
                self.reselect_after_direct_save();
                if let Some((before, saved)) = before.zip(self.document.clone()) {
                    self.temporary
                        .editors
                        .follow_save(self.document_token, &before, &saved);
                }
                if let Some(moved) = moved {
                    self.status = format!("{} {moved}", self.status);
                }
                self.transition_saved();
            }
            Ok(Completed::Filter {
                rows,
                query,
                folder,
                mode,
                expanded,
                changed_only,
                marked,
            }) => {
                if let Some(selecting) = &mut self.selecting {
                    selecting.marked = marked;
                }
                #[cfg(target_os = "macos")]
                let entering_changes = changed_only && !self.applied_show_changes;
                self.show_changes = changed_only;
                self.applied_show_changes = changed_only;
                self.status = view_status(
                    rows.len(),
                    self.document
                        .as_ref()
                        .map_or(0, |document| document.totals.entries as usize),
                    !query.is_empty(),
                );
                self.status_announcement
                    .search_finished(reply.ticket, &self.status);
                #[cfg(target_os = "macos")]
                if let Some(movement) = layout
                    .as_ref()
                    .and_then(|change| change.navigation.as_ref())
                {
                    self.record_departure(movement, &folder);
                }
                self.replace_rows(rows, mode);
                #[cfg(target_os = "macos")]
                if (self.testing.reveal.take() == Some(reply.ticket)
                    || entering_changes
                    || mode != self.applied_view_mode)
                    && let Some(document) = &self.document
                {
                    if entering_changes {
                        // The old visible range belongs to the full list.
                        self.visible_rows = 0..0;
                    }
                    self.reveal_keyboard_row = self.keyboard_row_index(document);
                }
                self.applied_query = query.clone();
                self.query = query;
                #[cfg(target_os = "macos")]
                if !self.list_order.show_hidden && self.applied_list_order.show_hidden {
                    self.history.hide_private_folders();
                    self.positions = folder_positions::Positions::default();
                }
                self.applied_folder = folder.clone();
                self.folder = folder;
                self.view_mode = mode;
                self.applied_view_mode = mode;
                self.applied_list_order = self.list_order;
                self.applied_expanded_folders = expanded.clone();
                self.expanded_folders = expanded;
                #[cfg(target_os = "macos")]
                if let Some(change) = layout {
                    let navigating = change.navigation.is_some();
                    if let Some(movement) = change.navigation {
                        self.restore_visit(movement);
                    }
                    if change.visit {
                        self.positions = folder_positions::Positions::default();
                        self.history.visit(self.folder.clone());
                        self.levels.visited();
                    }
                    if let Some(context) = change.search {
                        self.follow_search_selection(&context);
                    }
                    if !navigating
                        && let Some((entry, context)) = change.preview
                        && self.selected == Some(entry)
                        && self.selected_entries.contains(&entry)
                    {
                        self.preview_selected(&context);
                    }
                }
            }
            Ok(Completed::Preview(preview)) => {
                if self.selected == Some(preview.preview.entry_id) {
                    let raw_refresh = self
                        .preview_request
                        .filter(|pending| pending.ticket == reply.ticket)
                        .and_then(|pending| pending.show_hex_after_refresh);
                    self.preview_hex = raw_refresh.unwrap_or(false) || preview.text_rows.is_none();
                    self.preview_show_image = raw_refresh.is_none()
                        && (preview.pdf || preview.image.is_some() || preview.formatted.is_some());
                    self.preview_texture = None;
                    self.status = preview_status(&preview.preview);
                    self.preview = Some(preview);
                    #[cfg(target_os = "macos")]
                    if raw_refresh.is_none() {
                        self.select_initial_preview_mode();
                    }
                }
            }
            Ok(Completed::PreviewPage(mut page)) => {
                let entry = page.source.entry_id();
                if self.selected == Some(entry)
                    && self.preview_window == Some((reply.ticket.generation, entry))
                {
                    if self.status == READING_PREVIEW {
                        self.status.clear();
                    }
                    if let Some(previous) = &mut self.range_preview
                        && Arc::ptr_eq(&previous.source, &page.source)
                    {
                        page.raster = previous.raster;
                        #[cfg(target_os = "macos")]
                        {
                            page.pdf = previous.pdf;
                        }
                        page.image = previous.image.take();
                    } else {
                        self.preview_hex = true;
                        self.preview_show_image = false;
                        self.preview_texture = None;
                    }
                    self.range_preview = Some(page);
                }
            }
            Ok(Completed::PreviewImage { source, image }) => {
                let entry = source.entry_id();
                if self.selected == Some(entry)
                    && self.preview_window == Some((reply.ticket.generation, entry))
                    && let Some(page) = &mut self.range_preview
                    && Arc::ptr_eq(&page.source, &source)
                {
                    if self.status == READING_PREVIEW {
                        self.status.clear();
                    }
                    page.image = Some(image);
                }
            }
            #[cfg(target_os = "macos")]
            Ok(Completed::PreviewSystemPdf { source, file }) => {
                let entry = source.entry_id();
                if self.selected == Some(entry)
                    && self.preview_window == Some((reply.ticket.generation, entry))
                    && self
                        .range_preview
                        .as_ref()
                        .is_some_and(|page| Arc::ptr_eq(&page.source, &source))
                {
                    if self.status == READING_PREVIEW {
                        self.status.clear();
                    }
                    self.quick_look_phase = quick_look::Phase::Ready {
                        file: Arc::new(file),
                        focus: false,
                        pdf: true,
                    };
                    self.preview_show_image = true;
                }
            }
            // Stop was chosen while the worker looked at the file.
            Ok(Completed::LookedAt { .. }) if stopped_file => {
                self.status = "File open canceled.".into();
                self.error = None;
            }
            #[cfg(target_os = "macos")]
            Ok(Completed::LookedAt {
                entry,
                found: open_choice::Found::Program,
                ..
            }) => {
                self.ask_external_copy(entry, open_file::Handoff::DefaultApp);
            }
            Ok(Completed::LookedAt { entry, copy, found }) => {
                self.file_looked_at(entry, copy, found);
            }
            Ok(Completed::OpenedFile(copy, application)) => {
                let label = archive_label(copy.path());
                #[cfg(target_os = "macos")]
                let label = if copy.sensitivity()
                    == arcforge_core::archive::temporary::Sensitivity::Sensitive
                {
                    "a decrypted copy".into()
                } else {
                    label
                };
                self.error = None;
                self.status = match application {
                    open_file::OpenedIn::Named(name) => {
                        format!("Opened {label} in {name} · Temporary copy")
                    }
                    open_file::OpenedIn::Chosen => {
                        format!("Handed {label} to the chosen app · Temporary copy")
                    }
                    open_file::OpenedIn::Default => {
                        format!("Opened {label} in default app · Temporary copy")
                    }
                    open_file::OpenedIn::Unconfirmed(reason) => {
                        eprintln!("arcforge: desktop application chooser: {reason}");
                        format!("Could not confirm opening {label} · Temporary copy kept")
                    }
                };
                // Nothing is taken over from the copy in an edition without
                // it. One that changed is still offered before it is deleted.
                let watch = self.has(EditionFeature::EditorChanges)
                    && self.document_token == copy.origin().document
                    && self
                        .document
                        .as_ref()
                        .is_some_and(|document| document.entry(copy.entry()).is_some());
                self.temporary.adopt(copy, watch);
            }
            // Extractions run as queued operations (#46).
            Ok(Completed::Extraction(_) | Completed::ExtractionPreview(_)) => {}
            Err(error) if preparing_filenames || applying_filenames => {
                self.source_changed |= error == ArchiveError::SourceChanged;
                self.filename_review.prepared = None;
                // An archive that changed has the word in the error below.
                self.status = if self.source_changed && !self.has_unsaved_changes() {
                    "The filename operation did not complete.".into()
                } else {
                    format!(
                        "The filename operation did not complete. {}",
                        self.unchanged_status()
                    )
                };
                self.error =
                    (error != ArchiveError::Cancelled).then(|| native_path::archive_error(&error));
            }
            #[cfg(target_os = "macos")]
            Ok(Completed::TestSelection(entries)) => {
                if reply.ticket.generation == self.generation
                    && !self.source_changed
                    && let Some(context) = self.repaint.clone()
                {
                    self.reveal_tested(&entries, &context);
                }
            }
            // Stop can arrive after a successful read was queued but before
            // the Inspector showed its digest. Discard only that read.
            #[cfg(target_os = "macos")]
            Ok(Completed::Tested(_)) if stopped_hash => {
                self.entry_hash_failed(&ArchiveError::Cancelled);
            }
            Ok(Completed::Tested(report)) => {
                if let Some(entry) = hash_entry {
                    self.finish_entry_hash(entry, *report);
                } else {
                    self.finish_test(*report);
                }
            }
            Err(error) if hash_entry.is_some() => self.entry_hash_failed(&error),
            Err(error) if testing => self.test_failed(&error),
            Ok(Completed::Recovery(completed)) => self.finish_recovery(Ok(completed)),
            Err(error) if recovering => self.finish_recovery(Err(error)),
            Err(error) if conversion.is_some() => {
                return !runs_again
                    && self.conversion_failed(error, conversion.expect("a conversion is running"));
            }
            Err(error) if exporting_listing => {
                self.source_changed |= error == ArchiveError::SourceChanged;
                self.status =
                    "Listing was not published; source and existing destination are unchanged."
                        .into();
                self.error =
                    (error != ArchiveError::Cancelled).then(|| native_path::archive_error(&error));
            }
            Err(error) if preparing_messages || exporting_messages => {
                self.source_changed |= error == ArchiveError::SourceChanged;
                self.status = if error == ArchiveError::Cancelled {
                    "Export canceled. No message was written.".into()
                } else {
                    "No message was exported.".into()
                };
                self.error =
                    (error != ArchiveError::Cancelled).then(|| native_path::archive_error(&error));
            }
            Err(error) if preparing_listing => {
                self.listing = listing::ListingExportState::default();
                self.source_changed |= error == ArchiveError::SourceChanged;
                self.status = "Listing preparation did not complete.".into();
                self.error = Some(native_path::archive_error(&error));
            }
            Err(error) if saving => {
                // The selection may change before Save is chosen again.
                self.direct_reselect.clear();
                self.direct_view = None;
                if error == ArchiveError::SourceChanged {
                    self.source_changed = true;
                }
                self.status = match error {
                    ArchiveError::Cancelled if self.direct_mode => {
                        format!("Save canceled. {}", direct_mode::NOT_SAVED)
                    }
                    _ if self.direct_mode => direct_mode::NOT_SAVED.into(),
                    ArchiveError::Cancelled => {
                        "Save canceled. Your changes are still staged.".into()
                    }
                    ArchiveError::SaveNotPublished { .. } => {
                        "The archive was not replaced. Your changes are still staged.".into()
                    }
                    _ => "The archive was not saved. Your changes are still staged.".into(),
                };
                self.error = match error {
                    // The source-changed banner explains the conflict and offers Reopen.
                    ArchiveError::Cancelled | ArchiveError::SourceChanged => None,
                    ArchiveError::LimitExceeded(ref reason) if reason == save_review::REVIEW_TIME_LIMIT =>
                        Some("The save review expired. Repeat the original save command.".into()),
                    ArchiveError::DestinationExists(_) => Some(
                        "A file already exists at the selected name. It appeared after the name was chosen; choose it again to replace it."
                            .into(),
                    ),
                    error => Some(preferences::write_limit_error(&error)),
                };
            }
            Err(error) if opening_nested.is_some() => {
                if let Some(entry) = &opening_nested {
                    self.nested_open_failed(entry, &error);
                }
            }
            // The memory alert says why, and the open goes on after it.
            Err(_) if opening_file && runs_again => self.error = None,
            Err(error) if opening_file => {
                self.source_changed |= error == ArchiveError::SourceChanged;
                if error == ArchiveError::Cancelled {
                    self.status = "File open canceled.".into();
                    self.error = None;
                } else {
                    self.status = "The file could not be opened.".into();
                    self.error = Some(native_path::archive_error(&error));
                }
            }
            Err(error)
                if self
                    .new_archive
                    .as_ref()
                    .is_some_and(new_archive::NewArchive::checking) =>
            {
                self.review_creation_problem(&error)
            }
            Err(error)
                if self
                    .new_archive
                    .as_ref()
                    .is_some_and(new_archive::NewArchive::planning) =>
            {
                self.creation_planning_failed(&error);
            }
            #[cfg(target_os = "macos")]
            Err(error) if replacing => {
                // A scan can detect changes to the incoming file. This
                // says nothing about the document still in this window.
                self.status = "The archive could not be opened.".into();
                self.error = Some(native_path::archive_error(&error));
            }
            Err(error) => {
                if matches!(error, ArchiveError::SourceChanged) {
                    self.source_changed = true;
                    self.clear_range_preview();
                } else if let Some(page) = &mut self.range_preview
                    && self
                        .preview_request
                        .is_some_and(|preview| preview.ticket == reply.ticket)
                {
                    page.error = Some(native_path::archive_error(&error));
                    #[cfg(target_os = "macos")]
                    if self
                        .preview_request
                        .is_some_and(|preview| matches!(preview.kind, PreviewReadKind::SystemPdf))
                    {
                        self.preview_show_image = false;
                    }
                }
                if let Some(document) = &self.document {
                    self.policy = document.snapshot.policy.clone();
                }
                self.restore_filter();
                #[cfg(not(target_os = "macos"))]
                let move_status = self.relocated_status.take();
                self.status = move_status.unwrap_or_else(|| "Operation did not complete.".into());
                self.error = Some(native_path::archive_error(&error));
                self.select_after_rename = None;
                self.command_after_rename = None;
                #[cfg(target_os = "macos")]
                if let Some((ticket, destination)) = moving_to
                    && let ArchiveError::PathCollision { path, .. } = &error
                {
                    let conflict = macos_move::Notice::conflict(ticket, &destination, path);
                    self.status = "Nothing was moved.".into();
                    self.error = Some(conflict.detail.clone());
                    self.move_notice = Some(conflict);
                }
                if let Some(rename) = renamed {
                    self.reopen_rename(rename);
                    #[cfg(target_os = "macos")]
                    if let Some(editor) = &mut self.inline_rename {
                        let help = match &error {
                            ArchiveError::PathCollision { path, .. } => {
                                let name = native_path::bounded_label(&escape_display(path));
                                Some(format!(
                                    "\"{name}\" is already in use. Choose a different name."
                                ))
                            }
                            // A new folder has no pair of physical entry IDs.
                            // Keep the planner's reason with the rejected text.
                            ArchiveError::Unsupported(reason) if editor.first_name => {
                                let mut message =
                                    native_path::bounded_label(&escape_display(reason));
                                if let Some(first) = message.get_mut(..1) {
                                    first.make_ascii_uppercase();
                                }
                                Some(message)
                            }
                            _ => None,
                        };
                        if let Some(message) = help {
                            editor.collision = Some(message.clone());
                            self.error = Some(message);
                        }
                    }
                }
            }
        }
        !runs_again
    }

    fn install_document(
        &mut self,
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        query: String,
        mode: ViewMode,
    ) {
        self.policy = document.snapshot.policy.clone();
        if self.selected.is_some_and(|id| document.entry(id).is_none()) {
            self.selected = None;
        }
        self.selected_entries
            .retain(|id| document.entry(*id).is_some());
        self.selected_folders.clear();
        self.selected_staged.clear();
        self.selected_folder = None;
        self.keyboard_row = None;
        // The worker has checked the original and resolved source paths.
        if document.remember_source {
            let (path, bookmark) = document.recent_archive_bookmark.get().cloned().map_or_else(
                || (document.snapshot.path().to_owned(), None),
                |(path, bookmark)| (path, Some(bookmark)),
            );
            RecentArchiveChange::Opened(path.clone()).apply(&mut self.recent_archives);
            self.pending_recent_archive = Some((path, bookmark));
        }
        self.status = view_status(
            rows.len(),
            document.totals.entries as usize,
            !query.is_empty(),
        );
        self.document = Some(document);
        self.keep_level();
        self.rows = rows;
        self.applied_list_order = self.list_order;
        self.applied_query = query.clone();
        self.query = query;
        self.applied_folder = None;
        self.folder = None;
        self.view_mode = mode;
        self.applied_view_mode = mode;
        self.show_changes = false;
        self.applied_show_changes = false;
        self.expanded_folders.clear();
        self.applied_expanded_folders.clear();
        self.history = FolderHistory::default();
        #[cfg(target_os = "macos")]
        {
            self.positions = folder_positions::Positions::default();
        }
        self.error = None;
        self.source_changed = false;
    }

    fn next_generation(&mut self) -> bool {
        if self.reject_during_file_job() {
            return false;
        }
        self.cancel_worker();
        let _ = self.take_inline_rename();
        self.advance_generation()
    }

    fn advance_generation(&mut self) -> bool {
        let Some(next) = self.generation.checked_add(1) else {
            self.error = Some("Document generation limit reached; restart the application.".into());
            return false;
        };
        #[cfg(target_os = "macos")]
        self.drag_file_urls.withdraw();
        self.generation = next;
        self.request = 0;
        true
    }

    fn submit(
        &mut self,
        task: Task,
        blocks_selection: bool,
        status: &str,
        context: &egui::Context,
    ) {
        if self.reject_during_file_job() {
            return;
        }
        let _ = self.take_inline_rename();
        let Some(request) = self.request.checked_add(1) else {
            self.cancel_worker();
            self.error = Some("Request limit reached; close and reopen the archive.".into());
            return;
        };
        self.request = request;
        let ticket = Ticket {
            generation: self.generation,
            request,
        };
        if self.worker.is_none() {
            match Worker::new(context.clone(), self.access.clone()) {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    if let Some(document) = &self.document {
                        self.policy = document.snapshot.policy.clone();
                    }
                    self.restore_filter();
                    self.error = Some(escape_display(&format!(
                        "Could not start archive worker: {error}"
                    )));
                    return;
                }
            }
        }
        let running = activity_log::Running::new(ticket, &task);
        // A retained document keeps the level it earned. A different
        // source can only be opened with today's entitlement.
        let edition = if cfg!(target_os = "macos")
            && self.document.is_some()
            && matches!(
                &task,
                Task::Open {
                    how: jobs::OpenAs::Document | jobs::OpenAs::Scan,
                    ..
                }
            ) {
            self.edition_now()
        } else {
            self.edition()
        };
        let request = Request {
            ticket,
            edition,
            cancel: CancellationToken::new(),
            order: self.list_order,
            zip_write_profile: self.new_archive.as_ref().map_or(
                self.zip_write_profile,
                new_archive::NewArchive::write_profile,
            ),
            task,
        };
        if let Some(worker) = &mut self.worker {
            match worker.submit(request) {
                Ok(()) => {
                    self.activity.running(running);
                    self.current = Some(ticket);
                    self.blocks_selection = blocks_selection;
                    self.status = status.into();
                    self.error = None;
                    if worker.open_waits() {
                        let status = std::mem::replace(&mut self.status, STOPPING_OPENS.into());
                        self.waiting_open = Some((ticket, status));
                    }
                }
                Err(error) => {
                    self.current = None;
                    self.blocks_selection = false;
                    self.error = Some(native_path::archive_error(&error));
                    self.worker = None;
                    if let Some(document) = &self.document {
                        self.policy = document.snapshot.policy.clone();
                    }
                    self.restore_filter();
                }
            }
        }
    }

    fn open(&mut self, path: PathBuf, context: &egui::Context) {
        if self.managed_windows {
            #[cfg(target_os = "macos")]
            {
                self.recent_route = None;
            }
            self.window_open_request = Some(WindowOpenRequest::Queued(path));
            context.request_repaint();
        } else {
            self.open_routed_archive(path, context);
        }
    }

    /// Open a file that the desktop has routed to this document window.
    pub fn open_routed_archive(&mut self, path: PathBuf, context: &egui::Context) {
        if self.edit_pending
            || self.transition.is_some()
            || self.native_open_path_draft().is_some()
            || self.reject_during_file_job()
            || self.new_archive.is_some()
            || self.cleanup_review.is_some()
        {
            return;
        }
        // A file the user opens (the Open panel, a drop, Open by Path, Open
        // Recent) is a later choice than a request still waiting. A system
        // request reaches this point after it has been taken.
        self.system_open = None;
        self.file_manager_action = None;
        self.request_transition(Transition::Open(path), context);
    }

    fn open_document(&mut self, path: PathBuf, context: &egui::Context) {
        self.open_document_with(path, None, None, context);
    }

    // A replacement read has its own request number. The current document
    // keeps its generation, including test and checksum reports, until
    // the worker returns a usable replacement.
    fn begin_open(&mut self, replacing: bool) -> bool {
        if !replacing {
            return self.next_generation();
        }
        if self.reject_during_file_job() {
            return false;
        }
        self.cancel_and_restore_view();
        true
    }

    #[cfg(target_os = "macos")]
    fn reading_replacement(&self) -> bool {
        self.document.is_some()
            && self
                .opening_document
                .as_ref()
                .is_some_and(|(ticket, _)| self.current == Some(*ticket))
    }

    #[cfg(target_os = "macos")]
    fn stop_replacement(&mut self) {
        if self.reading_replacement() {
            self.cancel_worker();
            self.opening_document = None;
            self.incoming_sidecars = None;
            self.status = "Open canceled.".into();
        }
    }

    /// Open `path`, with the password for a file whose list of entries is
    /// encrypted when one was asked for, and as the interpretation the user
    /// chose for a file that can be read in more than one way.
    fn open_document_with(
        &mut self,
        path: PathBuf,
        password: Option<arcforge_core::archive::ArchivePassword>,
        open_as: Option<String>,
        context: &egui::Context,
    ) {
        self.open_document_within(path, password, open_as, None, context);
    }

    /// Open `path`, letting its decoders take the `memory` the user agreed
    /// to after an open of it stopped and named the amount.
    fn open_document_within(
        &mut self,
        path: PathBuf,
        password: Option<arcforge_core::archive::ArchivePassword>,
        open_as: Option<String>,
        memory: Option<u64>,
        context: &egui::Context,
    ) {
        let again = self
            .document
            .as_ref()
            .is_some_and(|document| document.snapshot.path() == path);
        self.open_document_keeping(again, path, password, open_as, memory, context);
    }

    /// `again` is for the archive that is open already, also when ArcForge moved its
    /// file. It keeps the level that it has.
    fn open_document_keeping(
        &mut self,
        again: bool,
        path: PathBuf,
        password: Option<arcforge_core::archive::ArchivePassword>,
        open_as: Option<String>,
        memory: Option<u64>,
        context: &egui::Context,
    ) {
        let replacing = cfg!(target_os = "macos") && !again && self.document.is_some();
        if !self.begin_open(replacing) {
            return;
        }
        if !replacing {
            self.prepare_open(again);
            self.path_input = path.as_os_str().to_owned();
        }
        self.forget_open_failure();
        self.forget_password_prompt();
        self.native_picker_request = None;
        // Files chosen for another archive's parts do not carry over.
        let keep_sidecars = self.windows_workspace && self.document.is_some();
        let chosen = self.sidecars_for_open(&path);
        let sidecars = match chosen {
            Some((chosen_for, files)) if *chosen_for == path => files.clone(),
            _ => {
                if !keep_sidecars {
                    *chosen = None;
                }
                Vec::new()
            }
        };
        self.submit(
            Task::Open {
                path: path.clone(),
                policy: FilenamePolicy::default(),
                preferences: self.filename_preferences_path.clone(),
                how: jobs::OpenAs::Document,
                mode: self.preferred_view,
                password,
                open_as,
                sidecars,
                memory,
            },
            true,
            "Reading archive metadata…",
            context,
        );
        self.opening_document = self.current.map(|ticket| (ticket, path));
    }

    /// On Windows keep the previous view, its temporary copies and its document
    /// token until the matching worker returns a usable replacement. A reload
    /// after a move must still retire the document at the old location.
    fn prepare_open(&mut self, again: bool) {
        if self.windows_workspace && self.document.is_some() && !again {
            self.restore_filter();
            return;
        }
        let kept_level = self.kept_level;
        self.retire_document();
        if again {
            self.kept_level = kept_level;
        }
    }

    fn retire_document(&mut self) {
        self.end_document();
        self.document = None;
        self.rows.clear();
        self.reset_document_view();
    }

    fn sidecars_for_open(&mut self, path: &Path) -> &mut Option<SidecarFiles> {
        #[cfg(target_os = "macos")]
        if self
            .document
            .as_ref()
            .is_some_and(|doc| doc.snapshot.path() != path)
        {
            return &mut self.incoming_sidecars;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = path;
        &mut self.sidecar_files
    }

    /// Retry a password or a recovery choice in exactly the window
    /// where this open failed. A newer job supersedes the attempt.
    fn can_resume_open(&self, generation: u64, path: &Path) -> bool {
        generation == self.generation
            && (self.document.is_none()
                || (self.windows_workspace || cfg!(target_os = "macos"))
                    && self
                        .opening_document
                        .as_ref()
                        .is_some_and(|(ticket, incoming)| {
                            ticket.generation == generation
                                && ticket.request == self.request
                                && incoming == path
                                && (self.windows_workspace
                                    || self
                                        .document
                                        .as_ref()
                                        .is_some_and(|doc| doc.snapshot.path() != path))
                        }))
    }

    /// Reset selection, navigation, scrolling, filters and per-document dialogs for a
    /// newly opened or reverted document.
    fn reset_document_view(&mut self) {
        self.clear_selection();
        self.contents_view_generation = self.generation;
        self.visible_rows = 0..0;
        self.reveal_keyboard_row = None;
        self.view_mode = self.preferred_view;
        self.applied_view_mode = self.preferred_view;
        self.show_changes = false;
        self.applied_show_changes = false;
        self.expanded_folders.clear();
        self.applied_expanded_folders.clear();
        self.history = FolderHistory::default();
        #[cfg(target_os = "macos")]
        {
            self.positions = folder_positions::Positions::default();
        }
        self.forget_extraction_preset();
        if !self.extraction.background_review {
            self.extraction = ExtractionDialog::default();
        }
        self.listing = listing::ListingExportState::default();
        self.message_export.forget();
        self.filename_review = filename_review::FilenameReview::default();
        self.add_review = None;
        self.cleanup_review = None;
        self.clear_preview();
        self.policy = FilenamePolicy::default();
        self.query.clear();
        self.folder = None;
        self.applied_query.clear();
        self.applied_folder = None;
        self.source_changed = false;
        self.leave_inspector_with_document();
    }

    fn contents_scroll_area(
        &self,
        ui: &egui::Ui,
        scroll: egui::ScrollArea,
        widget_key: &'static str,
    ) -> egui::ScrollArea {
        // A short review or a child ZIP can clamp both offsets to zero.
        // Keep separate positions for each open level and its review.
        // Reusing a depth for a new child still resets its generation.
        #[cfg(target_os = "macos")]
        let widget_key = (widget_key, self.applied_show_changes, self.levels.depth());
        // Use the same ID as ScrollArea to reset this widget's state.
        let id = ui.make_persistent_id(egui::IdSalt::new(widget_key));
        let generation_id = id.with("document_generation");
        ui.data_mut(|data| {
            if data.get_temp::<u64>(generation_id) != Some(self.contents_view_generation) {
                // Reset offsets and momentum the first time this view appears in
                // the new archive. Keep the widget IDs stable across archives.
                data.remove::<egui::scroll_area::State>(id);
                data.insert_temp(generation_id, self.contents_view_generation);
            }
        });
        // egui places the content before it applies an animated scroll, so the
        // last step of a selection rectangle would arrive after the button is
        // up and bring in a row that the rectangle never marked.
        scroll
            .id_salt(widget_key)
            .auto_shrink([false, false])
            .animated(self.marquee.is_none())
    }

    fn close(&mut self, context: &egui::Context) {
        if self.edit_pending
            || self.transition.is_some()
            || self.reject_during_file_job()
            || self.new_archive.is_some()
            || self.cleanup_review.is_some()
        {
            return;
        }
        self.request_transition(Transition::CloseArchive, context);
    }

    fn close_document(&mut self) {
        if !self.next_generation() {
            return;
        }
        self.end_document();
        self.window_open_request = None;
        self.file_manager_action = None;
        self.native_picker_request = None;
        self.forget_password_prompt();
        self.document = None;
        self.rows.clear();
        self.selected = None;
        self.selected_entries.clear();
        self.selected_folders.clear();
        self.selected_staged.clear();
        self.selected_folder = None;
        self.selection_anchor = None;
        self.keyboard_row = None;
        self.forget_extraction_preset();
        self.extraction = ExtractionDialog::default();
        self.listing = listing::ListingExportState::default();
        self.message_export.forget();
        self.filename_review = filename_review::FilenameReview::default();
        self.add_review = None;
        self.cleanup_review = None;
        self.clear_preview();
        self.show_search = false;
        self.query.clear();
        self.folder = None;
        self.applied_query.clear();
        self.show_changes = false;
        self.applied_show_changes = false;
        self.applied_folder = None;
        self.history = FolderHistory::default();
        #[cfg(target_os = "macos")]
        {
            self.positions = folder_positions::Positions::default();
        }
        self.expanded_folders.clear();
        self.applied_expanded_folders.clear();
        self.policy = FilenamePolicy::default();
        self.source_changed = false;
        self.error = None;
        self.status = "Archive closed.".into();
    }

    /// The current document is going away: a new number for the next one,
    /// and its decrypted copies are released.
    fn end_document(&mut self) {
        self.inspector_return = None;
        self.kept_level = arcforge_core::Level::Free;
        // An entry of the document that was opening goes with it.
        self.nested_opening = None;
        self.end_direct_mode();
        let closed = self.document_token;
        self.document_token = self.next_document_token();
        self.release_sensitive_copies(closed, temporary_copies::Why::Closed);
        // The levels behind an archive inside another go with it.
        self.release_levels();
    }

    fn cancel_worker(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.recent_after_job = None;
            self.after_delete = None;
            self.moving_to = None;
            self.relocated_status = None;
            self.pending_drop = None;
        }
        self.opening_rows = None;
        if self.file_job_active() {
            self.cancel();
            return;
        }
        if let Some(worker) = &mut self.worker {
            worker.cancel();
        }
        // A nested open ends with its job; Stop has said so already.
        self.nested_opening = None;
        self.new_archive = None;
        if self.listing.preparing || self.listing.prepared.is_some() {
            self.listing = listing::ListingExportState::default();
            if self.native_picker_request == Some(NativePickerPurpose::ExportListing) {
                self.native_picker_request = None;
            }
        }
        if self.message_export.preparing || self.message_export.requested().is_some() {
            self.message_export.forget();
            if self.native_picker_request == Some(NativePickerPurpose::ExportMessages) {
                self.native_picker_request = None;
            }
        }
        if let Some(ticket) = self.current.take() {
            self.finish_recovery_update(ticket, false);
        }
        self.temporary.editors.cancel_update();
        self.unlock_canceled();
        self.edit_pending = false;
        // A cancelled rename stages nothing, so nothing waits for it.
        self.rename_in_flight = None;
        self.select_after_rename = None;
        self.command_after_rename = None;
        self.revalidating = None;
        self.reloading = None;
        self.blocks_selection = false;
        self.filename_review.preparing = false;
        self.filename_review.check_placement = false;
        if !self.filename_review.open {
            self.filename_review.placement = None;
            self.filename_review.resume_placement = false;
        }
    }

    fn cancel(&mut self) {
        #[cfg(target_os = "macos")]
        if self.reading_replacement() {
            self.stop_replacement();
            return;
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_folders.cancel() {
            return;
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_drag_writing() || self.can_stop_archive_drag() {
            // Closing the window may already have canceled the drag. It
            // remains active until the native writer returns.
            self.cancel_pending_archive_drags();
            return;
        }
        if self.stop_preview_read()
            || self.stop_conversion()
            || self.request_test_cancel()
            || self.request_recovery_cancel()
        {
            return;
        }
        if self.filename_review.applying {
            if let Some(worker) = &mut self.worker {
                worker.cancel();
            }
            self.status =
                "Cancellation requested; waiting for the filename preference result…".into();
            return;
        }
        if let Some(requested) = &mut self.exporting_listing {
            if let Some(worker) = &mut self.worker {
                worker.cancel();
            }
            *requested = true;
            self.status = "Cancellation requested; waiting for the listing result…".into();
            return;
        }
        if let Some(requested) = &mut self.message_export.running {
            if let Some(worker) = &mut self.worker {
                worker.cancel();
            }
            *requested = true;
            self.status = "Cancellation requested; waiting for the export to stop…".into();
            return;
        }
        if let Some(file) = &mut self.opening_file {
            if let Some(worker) = &mut self.worker {
                worker.cancel();
            }
            file.stopped = true;
            self.status = "Cancellation requested; waiting for the file open result…".into();
            return;
        }
        if let Some(requested) = &mut self.saving {
            if let Some(worker) = &mut self.worker {
                worker.cancel();
            }
            *requested = true;
            self.finish_save_review();
            self.status = "Cancellation requested; waiting for the save result…".into();
            return;
        }
        if self.cancel_creation_job() {
            return;
        }
        if self.cancel_nested_open() {
            return;
        }
        #[cfg(target_os = "macos")]
        let resume = self
            .pending_layout
            .as_mut()
            .filter(|change| self.current == Some(change.ticket) && change.navigation.is_some())
            .and_then(|change| change.preview.take());
        self.cancel_and_restore_view();
        self.status = "Operation canceled; the archive was not changed.".into();
        #[cfg(target_os = "macos")]
        if let Some((entry, context)) = resume
            && !self.source_changed
            && self.selected == Some(entry)
            && self.selected_entries.contains(&entry)
        {
            self.preview_selected(&context);
        }
    }

    // The superseded worker may have been filtering the visible archive.
    // Keep the controls consistent with the rows it actually installed.
    fn cancel_and_restore_view(&mut self) {
        self.cancel_worker();
        if let Some(document) = &self.document {
            self.policy = document.snapshot.policy.clone();
        }
        self.restore_filter();
    }

    fn filter(&mut self, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        let navigation = self
            .pending_layout
            .as_ref()
            .filter(|change| {
                self.current == Some(change.ticket) && self.folder != self.applied_folder
            })
            .and_then(|change| change.navigation.clone());
        self.filter_and_select(
            None,
            context,
            #[cfg(target_os = "macos")]
            navigation,
        );
    }

    /// Make the list again, and find the rows in it of what a filter takes.
    fn filter_and_select(
        &mut self,
        select: Option<Arc<filter_preview::Preview>>,
        context: &egui::Context,
        #[cfg(target_os = "macos")] navigation: Option<folder_positions::Movement>,
    ) {
        if self.edit_pending
            || self.transition.is_some()
            || self.reloading.is_some()
            || self.reject_during_file_job()
        {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        #[cfg(target_os = "macos")]
        if !self.list_order.show_hidden
            && let Some(path) = self.folder.as_deref()
            && let visible = arcforge_core::archive::visible_archive_prefix(path)
            && visible.len() != path.len()
        {
            // Return to the visible parent instead of leaving an empty
            // hidden folder as the destination of Add or Paste.
            self.folder = (!visible.is_empty()).then(|| visible.to_owned());
        }
        // Expanding or collapsing an outline branch, or a view change, changes the
        // visible rows, not the selected archive entry or its already checked
        // preview. The selection stays, so the Inspector stays with it (#701); an
        // entry the new rows hide leaves both when the rows arrive. Navigation
        // and reinterpretation still reset the Inspector. An input
        // method's uncommitted candidate is not part of the query.
        let query = self.search_composition.committed(&self.query).to_owned();
        let same_folder =
            self.folder == self.applied_folder && self.policy == document.snapshot.policy;
        let same_location = query == self.applied_query && same_folder;
        #[cfg(target_os = "macos")]
        let searching = same_folder
            && select.is_none()
            && (query != self.applied_query
                || self.pending_layout.as_ref().is_some_and(|change| {
                    self.current == Some(change.ticket) && change.search.is_some()
                }));
        // Only Staged Changes narrows this location. On the Mac keep
        // the inspector until the worker tells us which rows survived.
        let layout_only = same_location
            && if self.show_changes != self.applied_show_changes {
                cfg!(target_os = "macos")
            } else {
                self.view_mode != self.applied_view_mode
                    || self.view_mode == ViewMode::Outline
                    || self.list_order != self.applied_list_order
            };
        // A flat listing can select a record deep inside a closed branch.
        // Reveal that record only when changing views. A deliberate collapse
        // in the current outline must still clear the hidden selection.
        #[cfg(target_os = "macos")]
        let selected_parent = if layout_only
            && matches!(
                self.view_mode,
                ViewMode::Outline | ViewMode::Columns | ViewMode::Icons
            )
            && self.applied_view_mode != self.view_mode
            && query.is_empty()
            && !self.show_changes
            && let (Some(parent), Some(_)) = self.archive_path_focus()
        {
            let folder = format!("{parent}/");
            let current = self.folder.as_deref().unwrap_or_default();
            (folder != current
                && self.list_order.filter(false).includes(&folder)
                && folder.starts_with(current)
                && document.folders.binary_search(&folder).is_ok())
            .then_some(folder)
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        let interrupted = self
            .preview_request
            .filter(|read| {
                self.current == Some(read.ticket) && read.origin == PreviewOrigin::Selection
            })
            .map(|read| (read.entry, context.clone()))
            .or_else(|| {
                self.pending_layout
                    .take()
                    .filter(|change| self.current == Some(change.ticket))
                    .and_then(|change| change.preview)
            });
        let folder = self.folder.clone();
        #[cfg(target_os = "macos")]
        let (folder, visit) = match selected_parent {
            Some(parent) if self.view_mode == ViewMode::Outline => {
                for (offset, _) in parent.match_indices('/') {
                    self.expanded_folders.insert(parent[..=offset].to_owned());
                }
                (folder, false)
            }
            Some(parent) => (Some(parent), true),
            None => (folder, false),
        };
        #[cfg(target_os = "macos")]
        let layout_only = layout_only || searching || navigation.is_some();
        let keep_column_folder = self.view_mode == ViewMode::Columns
            && self.applied_view_mode == ViewMode::Columns
            && query.is_empty()
            && self.selected_folder.is_some()
            && self.selected_folder == self.folder;
        self.reveal_keyboard_row = None;
        if !layout_only && !keep_column_folder {
            self.selected = None;
            self.selected_folder = None;
            self.clear_preview();
            self.inspector_tab = 0;
        }
        // A changed search must not replace a pending name reinterpretation with
        // a filter of the previous names while displaying the new encoding policy.
        let task = if self.policy != document.snapshot.policy {
            self.folder = None;
            Task::Reinterpret {
                document,
                policy: self.policy.clone(),
                query,
                mode: self.view_mode,
            }
        } else {
            Task::Filter {
                document,
                query,
                folder,
                mode: self.view_mode,
                expanded: self.expanded_folders.clone(),
                changed_only: self.show_changes,
                select,
            }
        };
        self.submit(task, true, "Filtering entries…", context);
        #[cfg(target_os = "macos")]
        if layout_only && let Some(ticket) = self.current {
            self.pending_layout = Some(PendingLayout {
                ticket,
                visit,
                preview: interrupted,
                navigation,
                search: searching.then(|| context.clone()),
            });
        }
    }

    fn restore_filter(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.pending_layout = None;
            self.pending_drop = None;
        }
        self.query = self.applied_query.clone();
        self.folder = self.applied_folder.clone();
        self.view_mode = self.applied_view_mode;
        self.list_order = self.applied_list_order;
        self.show_changes = self.applied_show_changes;
        self.expanded_folders = self.applied_expanded_folders.clone();
        if !cfg!(target_os = "macos") || self.history.current() != self.folder.as_deref() {
            self.history.seek(&self.folder);
        }
    }

    #[cfg(test)]
    fn change_policy(&mut self, policy: FilenamePolicy, context: &egui::Context) {
        if !self.workspace_idle() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if !document
            .snapshot
            .capabilities()
            .supports(ArchiveCapability::ReinterpretNames)
        {
            return;
        }
        if !self.next_generation() {
            return;
        }
        self.policy = policy.clone();
        self.clear_preview();
        self.folder = None;
        self.submit(
            Task::Reinterpret {
                document,
                policy,
                query: self.query.clone(),
                mode: self.view_mode,
            },
            true,
            "Reinterpreting filenames…",
            context,
        );
    }

    fn choose_name_candidate(
        &mut self,
        entry_id: EntryId,
        candidate_id: NameCandidateId,
        context: &egui::Context,
    ) {
        if self.source_changed
            || !self.document.as_ref().is_some_and(|document| {
                document.entry(entry_id).is_some_and(|entry| {
                    entry
                        .name
                        .candidates
                        .iter()
                        .any(|candidate| candidate.id == candidate_id)
                })
            })
        {
            return;
        }
        self.preview_filename_choice(
            filename_review::ReviewScope::Entry(entry_id),
            FilenameChoice {
                representation: Some(candidate_id),
                ..FilenameChoice::default()
            },
            context,
        );
    }

    fn clear_preview(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.inspector_hex.clear_payload();
            if let Some(change) = &mut self.pending_layout {
                change.preview = None;
            }
            if self.source_changed && self.preview_window.is_some() {
                self.cancel_preview_request();
                self.close_preview_window();
            } else {
                self.release_embedded_quick_look();
            }
            self.quick_look_phase = if self.preview_system_requested {
                quick_look::Phase::Deciding
            } else {
                quick_look::Phase::ArcForge
            };
        }
        self.preview_image_view = preview_image_view::ImageView::default();
        self.range_preview = None;
        self.pdf_preview = None;
        self.preview_hex_copy = None;
        // The status describes the preview until something else replaces it.
        if let Some(preview) = self.preview.take()
            && self.status == preview_status(&preview.preview)
        {
            self.status.clear();
        }
        self.preview_pages = [0; 2];
        self.cancel_preview_request();
        self.preview_texture = None;
        self.preview_show_image = false;
    }

    fn cancel_preview_request(&mut self) -> bool {
        let pending = self.preview_request.take();
        if !pending.is_some_and(|preview| self.current == Some(preview.ticket)) {
            return false;
        }
        if let Some(worker) = &mut self.worker {
            worker.cancel();
        }
        self.current = None;
        if self.status == READING_PREVIEW {
            self.status.clear();
        }
        true
    }

    /// Preview the selection without being asked, as on a selection change:
    /// only within the short background budget.
    fn preview_selected(&mut self, context: &egui::Context) {
        if self.windows_workspace && self.inspector_tab == 0 && self.selection_count() > 1 {
            return;
        }
        self.load_preview(PreviewOrigin::Selection, context);
    }

    /// Preview the selection because the user asked for it: it loads at
    /// once, however large the archive, bound only by the preview size
    /// limit.
    fn preview_requested(&mut self, context: &egui::Context) {
        if self
            .selected
            .is_some_and(|entry| self.choose_entry_source(entry))
        {
            return;
        }
        self.load_preview(PreviewOrigin::Inspector, context);
    }

    pub fn set_preview_image_decoder(&mut self, decoder: PreviewImageDecoder) {
        self.preview_image_decoder = Some(decoder);
    }

    fn load_preview(&mut self, origin: PreviewOrigin, context: &egui::Context) {
        let load = match origin {
            PreviewOrigin::Selection => jobs::PreviewLoad::Automatic,
            PreviewOrigin::Inspector | PreviewOrigin::Window => jobs::PreviewLoad::OnDemand,
        };
        let (Some(document), Some(entry)) = (self.document.clone(), self.selected) else {
            return;
        };
        if origin == PreviewOrigin::Window && self.preview_window != Some((self.generation, entry))
        {
            return;
        }
        if !self.toolbar_state().can_preview || self.preview_is_loading(entry) {
            return;
        }
        let Some(record) = document.entry(entry) else {
            return;
        };
        if origin == PreviewOrigin::Window
            && paged_preview_for_large_file(&document.snapshot, record)
                == Some(PagedPreview::Direct)
        {
            self.load_range_page(document, entry, None, 0, context);
            return;
        }
        if !load.permits(record)
            || !load.permits_archive(&document.snapshot, entry)
            // An encrypted entry waits for Enter Password in the preview.
            || password_prompt::locked(&document, entry)
            || ((self.uses_inspector_tabs() || matches!(load, jobs::PreviewLoad::OnDemand))
                && document
                    .snapshot
                    .check_entry(EntryAccess::Preview, entry)
                    .is_err())
        {
            return;
        }
        let show_hex_after_refresh = (origin == PreviewOrigin::Inspector
            && self.preview_window == Some((self.generation, entry))
            && !self.preview_show_image
            && self
                .preview
                .as_ref()
                .is_some_and(|preview| preview.preview.entry_id == entry))
        .then_some(self.preview_hex);
        self.clear_preview();
        self.submit_preview_read(
            Task::Preview {
                document,
                entry,
                load,
                image_decoder: self.preview_image_decoder,
            },
            entry,
            origin,
            context,
        );
        if let Some(pending) = &mut self.preview_request {
            pending.show_hex_after_refresh = show_hex_after_refresh;
        }
    }

    fn load_range_page(
        &mut self,
        document: Arc<PreparedDocument>,
        entry: EntryId,
        source: Option<Arc<arcforge_core::archive::EntryPreviewRange>>,
        offset: u64,
        context: &egui::Context,
    ) {
        if self.preview_window != Some((self.generation, entry))
            || self.selected != Some(entry)
            || !self.toolbar_state().can_preview
            || self.preview_is_loading(entry)
        {
            return;
        }
        if source.is_none() {
            self.clear_preview();
            #[cfg(target_os = "macos")]
            {
                self.quick_look_phase = quick_look::Phase::ArcForge;
            }
        } else if let Some(page) = &mut self.range_preview {
            page.error = None;
        }
        self.submit_preview_read(
            Task::PreviewPage {
                document,
                entry,
                source,
                offset,
            },
            entry,
            PreviewOrigin::Window,
            context,
        );
    }

    fn submit_preview_read(
        &mut self,
        task: Task,
        entry: EntryId,
        origin: PreviewOrigin,
        context: &egui::Context,
    ) {
        self.preview_automatic = origin == PreviewOrigin::Selection;
        let previous = self.current;
        let kind = match task {
            Task::PreviewPage { .. } => PreviewReadKind::Page,
            #[cfg(target_os = "macos")]
            Task::PreviewSystemPdf { .. } => PreviewReadKind::SystemPdf,
            _ => PreviewReadKind::Whole,
        };
        self.submit(task, false, READING_PREVIEW, context);
        self.preview_request =
            self.current
                .filter(|ticket| Some(*ticket) != previous)
                .map(|ticket| PendingPreview {
                    ticket,
                    entry,
                    origin,
                    kind,
                    progress: None,
                    show_hex_after_refresh: None,
                });
    }

    /// Whether the status is about a preview that came with the selection.
    /// VoiceOver would say it in place of the name of the selected file.
    fn status_is_automatic_preview(&self) -> bool {
        cfg!(target_os = "macos")
            && self.preview_automatic
            && (self
                .selected
                .is_some_and(|entry| self.preview_is_loading(entry))
                || self
                    .preview
                    .as_ref()
                    .is_some_and(|preview| self.status == preview_status(&preview.preview)))
    }

    fn preview_is_loading(&self, entry: EntryId) -> bool {
        self.preview_request
            .is_some_and(|preview| self.current == Some(preview.ticket) && preview.entry == entry)
    }

    #[cfg(target_os = "macos")]
    fn preparing_system_pdf(&self) -> bool {
        self.preview_request.is_some_and(|preview| {
            self.current == Some(preview.ticket)
                && matches!(preview.kind, PreviewReadKind::SystemPdf)
        })
    }

    fn stop_preview_read(&mut self) -> bool {
        if self.preview_automatic {
            return false;
        }
        #[cfg(target_os = "macos")]
        let return_to_page = self.preparing_system_pdf()
            || self.range_preview.as_ref().is_some_and(|page| {
                self.preview_show_image && page.raster.is_some() && page.image.is_none()
            });
        if !self.cancel_preview_request() {
            return false;
        }
        #[cfg(target_os = "macos")]
        if return_to_page {
            // The page and the last Text or Hex choice are still available.
            self.preview_show_image = false;
        }
        self.status = "Preview canceled.".into();
        true
    }

    fn preview_read_progress(&self) -> Option<String> {
        self.preview_request
            .filter(|preview| self.current == Some(preview.ticket))
            .and_then(|preview| preview.progress)
            .as_ref()
            .map(preview_progress_status)
    }

    fn preview_status_line(&self) -> Option<String> {
        (self.status == READING_PREVIEW)
            .then(|| self.preview_read_progress())
            .flatten()
    }

    fn show_preview_loading(&mut self, ui: &mut egui::Ui) {
        let progress = self.preview_read_progress();
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(progress.as_deref().unwrap_or(if self.preview_automatic {
                "Loading preview…"
            } else {
                READING_PREVIEW
            }));
        });
        if !self.preview_automatic {
            let stop = ui.push_id("stop-preview", |ui| ui.button("Stop")).inner;
            if stop.clicked() {
                self.stop_preview_read();
            }
        }
    }

    fn can_open_preview_window(&self) -> bool {
        self.toolbar_state().can_open_preview_window
    }

    fn select_all_in_preview(&mut self, context: &egui::Context) {
        if self.range_preview.is_some() {
            self.preview_select_all_requested = true;
        } else {
            self.preview_all_text_selected = true;
        }
        context.request_repaint();
    }

    fn open_preview_window(&mut self, context: &egui::Context) {
        if !self.can_open_preview_window() {
            return;
        }
        let Some(entry) = self.selected else {
            return;
        };
        if self.choose_entry_source(entry) {
            return;
        }
        let selection = (self.generation, entry);
        if self.preview_window == Some(selection) {
            #[cfg(target_os = "macos")]
            if self.embedded_quick_look.is_none()
                && let quick_look::Phase::Ready { focus, .. } = &mut self.quick_look_phase
            {
                *focus = true;
                context.request_repaint();
                return;
            }
            context.send_viewport_cmd_to(
                preview_window_id(context.viewport_id()),
                egui::ViewportCommand::Focus,
            );
            return;
        }
        self.preview_window = Some(selection);
        self.preview_image_order = None;
        self.preview_image_view = preview_image_view::ImageView::default();
        self.preview_fullscreen_requested = false;
        #[cfg(target_os = "macos")]
        {
            self.preview_system_requested = self.use_system_viewer_for_previews();
            self.quick_look_phase = if self.preview_system_requested {
                quick_look::Phase::Deciding
            } else {
                quick_look::Phase::ArcForge
            };
            self.begin_inspector_preview();
            self.select_initial_preview_mode();
        }
        self.preview_all_text_selected = false;
        self.preview_select_all_requested = false;
        self.preview_copy_requested = false;
        if self.preview.is_none()
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .check_entry(EntryAccess::Preview, entry)
                    .is_ok()
            })
        {
            self.load_preview(PreviewOrigin::Window, context);
        }
    }

    fn close_preview_window(&mut self) {
        if self
            .preview_request
            .is_some_and(|preview| preview.origin == PreviewOrigin::Window)
        {
            self.stop_preview_read();
        }
        self.preview_window = None;
        self.preview_image_order = None;
        self.preview_image_view = preview_image_view::ImageView::default();
        self.preview_fullscreen_requested = false;
        self.clear_range_preview();
        self.preview_hex_copy = None;
        #[cfg(target_os = "macos")]
        {
            self.release_embedded_quick_look();
            self.restore_before_hex();
            self.preview_system_requested = false;
            self.quick_look_phase = quick_look::Phase::default();
        }
    }

    fn clear_range_preview(&mut self) {
        if self.range_preview.take().is_some() {
            self.preview_texture = None;
        }
    }

    fn preview_window_focused(&self, context: &egui::Context) -> bool {
        if self.preview_window.is_none() {
            return false;
        }
        if context.embed_viewports() {
            return true;
        }
        // Both viewport_id and input lock the context. A worker waiting to
        // repaint can block a nested read while the first read is still held.
        let preview = preview_window_id(context.viewport_id());
        context.input(|input| {
            input
                .raw
                .viewports
                .get(&preview)
                .and_then(|viewport| viewport.focused)
                .unwrap_or(false)
        })
    }

    fn selected_is_preview_image(&self) -> bool {
        self.selected.is_some_and(|id| {
            self.preview
                .as_ref()
                .is_some_and(|preview| preview.preview.entry_id == id && preview.image.is_some())
                || self
                    .document
                    .as_ref()
                    .and_then(|document| document.entry(id))
                    .is_some_and(|entry| preview_image::has_image_name(&entry.name.display))
        })
    }

    fn preview_images_in_view(
        &self,
        document: &PreparedDocument,
        current: EntryId,
    ) -> Vec<EntryId> {
        self.rows
            .iter()
            .filter_map(|row| {
                if row.folder.is_some() {
                    return None;
                }
                let entry = document.snapshot.entries.get(row.entry?)?;
                (entry.id == current || preview_image::has_image_name(&entry.name.display))
                    .then_some(entry.id)
            })
            .collect()
    }

    fn show_preview_window(
        &mut self,
        context: &egui::Context,
        embedded_direction: Option<preview_image_view::Direction>,
    ) {
        #[cfg(target_os = "macos")]
        {
            self.native_pdf_preview_control = None;
        }
        let Some((generation, entry_id)) = self.preview_window else {
            return;
        };
        let Some(document) = self.document.clone().filter(|_| {
            generation == self.generation
                && self.selected == Some(entry_id)
                && self.archive_selection_count() == 1
                && self.selected_folder.is_none()
                && !self.source_changed
        }) else {
            self.close_preview_window();
            return;
        };
        let Some(entry) = document.entry(entry_id) else {
            self.close_preview_window();
            return;
        };
        #[cfg(target_os = "macos")]
        if self.prepare_quick_look(context, &document, entry) && self.embedded_quick_look.is_none()
        {
            return;
        }
        if self.preview_image_order.is_none() && self.selected_is_preview_image() {
            self.preview_image_order = Some(self.preview_images_in_view(&document, entry_id));
        }
        let (previous_image, next_image) = self
            .preview_image_order
            .as_ref()
            .and_then(|images| {
                let index = images.iter().position(|id| *id == entry_id)?;
                Some((
                    index.checked_sub(1).map(|previous| images[previous]),
                    images.get(index + 1).copied(),
                ))
            })
            .unwrap_or_default();
        let mut navigate_to = None;
        let title = self.preview_window_title().expect("selected preview entry");
        let builder = egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([780.0, 540.0])
            .with_min_inner_size([320.0, 240.0])
            .with_transparent(false)
            .with_app_id("org.stokaro.arcforge")
            .with_active(true);
        let close = context.show_viewport_immediate(
            preview_window_id(context.viewport_id()),
            builder,
            |ui, class| {
                keys::drop_modified_activation(ui.ctx(), false);
                let native = class == egui::ViewportClass::Immediate;
                if native {
                    accessible_bounds::name_window(ui.ctx(), &title);
                    #[cfg(target_os = "macos")]
                    if let Some(register) = &self.register_native_preview_window {
                        register(ui.ctx());
                    }
                    if std::mem::take(&mut self.preview_fullscreen_requested) {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                    }
                }
                let escape = ui.input_mut(|input| {
                    keys::consume(input, egui::Modifiers::NONE, egui::Key::Escape)
                });
                let fullscreen =
                    native && ui.input(|input| input.viewport().fullscreen == Some(true));
                if escape && fullscreen {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    return false;
                }
                let close = (native && ui.input(|input| input.viewport().close_requested()))
                    || escape
                    || (native && take_preview_space(ui));
                if close {
                    if native {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    return true;
                }
                let mut contents = |ui: &mut egui::Ui| {
                    if self.preview_image_order.is_some() {
                        use preview_image_view::Direction;
                        let direction = embedded_direction
                            .or_else(|| preview_image_view::take_direction(ui.ctx()));
                        ui.horizontal(|ui| {
                            if previous_image.is_some() || next_image.is_some() {
                                let previous_clicked = ui
                                    .add_enabled(
                                        previous_image.is_some(),
                                        egui::Button::new("Previous Image"),
                                    )
                                    .clicked();
                                let next_clicked = ui
                                    .add_enabled(
                                        next_image.is_some(),
                                        egui::Button::new("Next Image"),
                                    )
                                    .clicked();
                                if previous_clicked
                                    || matches!(direction, Some(Direction::Previous))
                                {
                                    navigate_to = previous_image;
                                } else if next_clicked || matches!(direction, Some(Direction::Next))
                                {
                                    navigate_to = next_image;
                                }
                            }
                            if native && !cfg!(target_os = "macos") {
                                let button = if fullscreen {
                                    "Exit Full Screen"
                                } else {
                                    "Full Screen"
                                };
                                if ui.button(button).clicked() {
                                    ui.ctx()
                                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                            !fullscreen,
                                        ));
                                }
                            }
                        });
                    }
                    if let Err(error) = document
                        .snapshot
                        .check_entry(EntryAccess::Preview, entry_id)
                    {
                        self.preview_unavailable(ui, &error, entry_id);
                    } else if self.range_preview.is_some() {
                        self.show_range_preview(ui, &document, entry_id);
                    } else if self
                        .preview
                        .as_ref()
                        .is_some_and(|p| p.preview.entry_id == entry_id)
                    {
                        self.preview_view(ui, PreviewDisplay::Window);
                    } else if preview_exceeds_limit(&document.snapshot, entry) {
                        self.large_preview_controls(ui, entry, PreviewOrigin::Window);
                    } else if self.preview_is_loading(entry_id) {
                        self.show_preview_loading(ui);
                    } else {
                        if let Some(error) = &self.error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        if ui
                            .add_enabled(
                                self.toolbar_state().can_preview,
                                egui::Button::new("Load preview"),
                            )
                            .clicked()
                        {
                            self.load_preview(PreviewOrigin::Window, ui.ctx());
                        }
                    }
                };
                if native {
                    egui::CentralPanel::default().show(ui, contents);
                    false
                } else {
                    let close = ui.button("Close Preview").clicked();
                    contents(ui);
                    close
                }
            },
        );
        if close {
            self.close_preview_window();
            if !context.embed_viewports() {
                context.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        } else if let Some(next) = navigate_to
            && let Some(index) = self
                .rows
                .iter()
                .position(|row| row_is(&document, *row, &RowKey::Entry(next)))
        {
            self.select_row(index, egui::Modifiers::NONE);
            if self.selected == Some(next) {
                self.keyboard_row = None;
                self.preview_all_text_selected = false;
                self.preview_copy_requested = false;
                self.preview_window = Some((generation, next));
                self.load_preview(PreviewOrigin::Window, context);
                context.request_repaint();
            }
        }
    }

    pub fn preview_window_title(&self) -> Option<String> {
        let (_, id) = self.preview_window?;
        let entry = self.document.as_ref()?.entry(id)?;
        Some(format!(
            "{} — Preview",
            bounded_display(&display_basename(entry))
        ))
    }

    fn show_range_preview(
        &mut self,
        ui: &mut egui::Ui,
        document: &Arc<PreparedDocument>,
        entry: EntryId,
    ) {
        let loading = self.preview_is_loading(entry);
        if loading {
            self.show_preview_loading(ui);
        }
        let Some(page) = &self.range_preview else {
            return;
        };
        let visual = page.raster.is_some().then_some("Image");
        #[cfg(target_os = "macos")]
        let visual = if self.embedded_quick_look.is_some()
            && page.pdf
            && document.snapshot.supports_quick_look_pdf(entry)
        {
            let preparing = self.preparing_system_pdf();
            let ready = matches!(
                self.quick_look_phase,
                quick_look::Phase::Ready { pdf: true, .. }
            );
            let enabled = !loading && self.toolbar_state().can_preview;
            if self.native_toolbar_attached {
                self.native_pdf_preview_control = Some(enabled);
            } else if !ready
                && ui
                    .add_enabled(enabled, egui::Button::new("Load PDF"))
                    .clicked()
            {
                self.load_quick_look_pdf(document, entry, ui.ctx());
            }
            (ready || preparing).then_some("PDF").or(visual)
        } else {
            visual
        };
        let requested_image = range_preview::Page::show_tabs(
            ui,
            visual,
            &mut self.preview_show_image,
            &mut self.preview_hex,
        );
        #[cfg(target_os = "macos")]
        {
            if self.preview_show_image {
                if let quick_look::Phase::Ready {
                    file, pdf: true, ..
                } = &self.quick_look_phase
                    && let Some(host) = &mut self.embedded_quick_look
                {
                    ui.small("Data verified");
                    if host.show(ui, file) {
                        self.preview_all_text_selected = false;
                        self.preview_select_all_requested = false;
                        self.preview_copy_requested = false;
                        return;
                    }
                    self.preview_show_image = false;
                    self.native_quick_look_unavailable(ui.ctx());
                }
            } else if self.preparing_system_pdf() {
                self.stop_preview_read();
            }
            if let Some(host) = &mut self.embedded_quick_look {
                (host.update)(
                    if matches!(self.quick_look_phase, quick_look::Phase::Ready { .. }) {
                        EmbeddedQuickLookRequest::Hide
                    } else {
                        EmbeddedQuickLookRequest::Release
                    },
                );
            }
            if self.preparing_system_pdf() {
                return;
            }
        }
        if let Some(page) = &self.range_preview {
            page.show_status(ui);
            if self.preview_show_image
                && let Some(raster) = page.raster
            {
                self.preview_all_text_selected = false;
                self.preview_select_all_requested = false;
                self.preview_copy_requested = false;
                match &page.image {
                    Some(Ok(decoded)) => {
                        let texture = self.preview_texture.get_or_insert_with(|| {
                            ui.ctx().load_texture(
                                format!("archive-image-{}-{entry}", self.generation),
                                Arc::clone(&decoded.image),
                                egui::TextureOptions::LINEAR,
                            )
                        });
                        if let Some(note) = &decoded.note {
                            ui.colored_label(ui.visuals().warn_fg_color, note);
                        }
                        show_preview_texture(ui, texture, false);
                    }
                    Some(Err(error)) => {
                        ui.colored_label(ui.visuals().warn_fg_color, error);
                    }
                    None if !loading
                        && self.toolbar_state().can_preview
                        && (requested_image || ui.button("Load Image").clicked()) =>
                    {
                        let source = Arc::clone(&page.source);
                        self.submit_preview_read(
                            Task::PreviewImage {
                                document: Arc::clone(document),
                                source,
                                raster,
                            },
                            entry,
                            PreviewOrigin::Window,
                            ui.ctx(),
                        );
                    }
                    None => {}
                }
                return;
            }

            let editing_page = ui.ctx().text_edit_focused();
            let select_all = std::mem::take(&mut self.preview_select_all_requested);
            if editing_page {
                self.preview_all_text_selected = false;
                if select_all {
                    ui.input_mut(|input| {
                        input.events.push(egui::Event::Key {
                            key: egui::Key::A,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::COMMAND,
                        });
                    });
                }
            } else {
                if ui.input(|input| input.pointer.any_pressed()) {
                    self.preview_all_text_selected = false;
                }
                if select_all
                    || ui.input_mut(|input| {
                        keys::consume(input, egui::Modifiers::COMMAND, egui::Key::A)
                    })
                {
                    self.preview_all_text_selected = true;
                }
            }
            let forwarded_copy = std::mem::take(&mut self.preview_copy_requested);
            let copy = self.preview_all_text_selected
                && (forwarded_copy || ui.input(|input| input.events.contains(&egui::Event::Copy)));
            if copy {
                ui.input_mut(|input| input.events.retain(|event| *event != egui::Event::Copy));
            } else if forwarded_copy {
                ui.input_mut(|input| input.events.push(egui::Event::Copy));
            }
            let can_read = !loading && self.toolbar_state().can_preview;
            if let Some(offset) = page.show_bytes(
                ui,
                can_read,
                self.preview_hex,
                self.preview_all_text_selected,
                copy,
            ) {
                let source = Some(Arc::clone(&page.source));
                self.preview_all_text_selected = false;
                self.load_range_page(document.clone(), entry, source, offset, ui.ctx());
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub fn native_pdf_preview_control(&self) -> Option<bool> {
        self.native_pdf_preview_control
    }

    #[cfg(target_os = "macos")]
    pub fn showing_prepared_pdf(&self) -> bool {
        self.preview_show_image
            && matches!(
                self.quick_look_phase,
                quick_look::Phase::Ready { pdf: true, .. }
            )
    }

    #[cfg(target_os = "macos")]
    pub fn open_pdf_in_quick_look(&mut self, context: &egui::Context) {
        if let Some((_, entry)) = self.preview_window
            && let Some(document) = self.document.clone()
        {
            self.load_quick_look_pdf(&document, entry, context);
        }
    }

    #[cfg(target_os = "macos")]
    fn load_quick_look_pdf(
        &mut self,
        document: &Arc<PreparedDocument>,
        entry: EntryId,
        context: &egui::Context,
    ) {
        if self.preview_window != Some((self.generation, entry))
            || self.selected != Some(entry)
            || !self.toolbar_state().can_preview
            || self.preview_is_loading(entry)
            || !document.snapshot.supports_quick_look_pdf(entry)
        {
            return;
        }
        let Some(host) = &self.embedded_quick_look else {
            return;
        };
        if matches!(
            self.quick_look_phase,
            quick_look::Phase::Ready { pdf: true, .. }
        ) {
            // Quick Look can stall after the worker verified the entire PDF.
            // Reload starts a fresh view. Returning from a byte tab reuses it.
            if self.preview_show_image {
                self.release_embedded_quick_look();
            }
            self.preview_show_image = true;
            context.request_repaint();
            return;
        }
        let allows_preview = host.allows_pdf;
        let Some(member) = document.entry(entry) else {
            return;
        };
        let Some(page) = self.range_preview.as_mut().filter(|page| page.pdf) else {
            return;
        };
        page.error = None;
        let source = Arc::clone(&page.source);
        self.submit_preview_read(
            Task::PreviewSystemPdf {
                document: Arc::clone(document),
                source,
                title: bounded_display(&display_basename(member)),
                allows_preview,
            },
            entry,
            PreviewOrigin::Window,
            context,
        );
        self.preview_show_image = self.preparing_system_pdf();
    }

    #[cfg(target_os = "macos")]
    fn select_initial_preview_mode(&mut self) {
        if self.apply_inspector_hex() {
            return;
        }
        if self.preview_system_requested
            && self.embedded_quick_look.is_some()
            && let Some((_, entry)) = self.preview_window
            && self
                .preview
                .as_ref()
                .is_some_and(|preview| preview.preview.entry_id == entry && preview.rich_text)
        {
            self.preview_show_image = true;
        }
    }

    #[cfg(target_os = "macos")]
    fn prepare_quick_look(
        &mut self,
        context: &egui::Context,
        document: &PreparedDocument,
        entry: &arcforge_core::archive::ArchiveEntry,
    ) -> bool {
        use quick_look::Phase;

        if context.embed_viewports()
            || (!self.native_toolbar_attached && self.embedded_quick_look.is_none())
        {
            return false;
        }
        match &self.quick_look_phase {
            Phase::Deciding => {
                // Use the worker's resolved-path check for recovery copies
                // and archives opened inside encrypted layers (#54).
                if !document.remember_source
                    || !quick_look::eligible(&document.properties, entry, document.snapshot.path())
                {
                    #[cfg(feature = "native-capture")]
                    eprintln!("arcforge quick look: source is ineligible");
                    self.quick_look_phase = Phase::ArcForge;
                    return false;
                }
                if self.preview_is_loading(entry.id)
                    && (self.embedded_quick_look.is_some()
                        || preview_image::has_image_name(&entry.name.display))
                {
                    return true;
                }
                if !self.preview_show_image && self.preview.is_some() {
                    // Switching from Hex or Text can still start the system viewer.
                    return false;
                }
                let document_content = self.embedded_quick_look.as_ref().and_then(|host| {
                    let preview = self.preview.as_ref()?;
                    if preview.preview.entry_id != entry.id || !preview.preview.crc32_verified {
                        return None;
                    }
                    let bytes = &preview.preview.bytes;
                    if preview.pdf {
                        Some(quick_look::Content::Pdf {
                            bytes: Arc::clone(bytes),
                            allows_preview: host.allows_pdf,
                        })
                    } else if preview.rich_text {
                        Some(quick_look::Content::RichText(Arc::clone(bytes)))
                    } else {
                        None
                    }
                });
                let content = document_content.or_else(|| {
                    self.quick_look_raster(entry.id)
                        .map(|image| quick_look::Content::Image(Arc::clone(image)))
                });
                let job = content.map(|content| {
                    quick_look::start(context, content, bounded_display(&display_basename(entry)))
                });
                self.quick_look_phase = match job {
                    Some(Ok(job)) => Phase::Preparing(job),
                    Some(Err(quick_look::StartError::Busy)) => {
                        // A canceled native check may still be returning.
                        context.request_repaint_after(std::time::Duration::from_millis(32));
                        Phase::Deciding
                    }
                    Some(Err(quick_look::StartError::Unavailable)) | None => Phase::ArcForge,
                };
            }
            Phase::Preparing(job) => match job.result.try_recv() {
                Ok(Some(file)) => {
                    self.quick_look_phase = Phase::Ready {
                        file: Arc::new(file),
                        focus: false,
                        pdf: false,
                    };
                }
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    #[cfg(feature = "native-capture")]
                    eprintln!("arcforge quick look: file preparation failed");
                    self.quick_look_phase = Phase::ArcForge;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => (),
            },
            Phase::Ready { .. } | Phase::ArcForge => (),
        }
        !matches!(
            self.quick_look_phase,
            Phase::ArcForge | Phase::Ready { pdf: true, .. }
        )
    }

    #[cfg(target_os = "macos")]
    fn quick_look_raster(&self, entry: EntryId) -> Option<&Arc<egui::ColorImage>> {
        self.preview.as_ref().and_then(|preview| {
            // Only ArcForge's own view says that a part of the picture is missing.
            (preview.preview.entry_id == entry
                && preview.preview.crc32_verified
                && preview.image_note.is_none()
                && self.preview_show_image)
                .then_some(preview.image.as_ref())
                .flatten()
        })
    }

    /// Register the actual native preview viewport with its document shell.
    #[cfg(target_os = "macos")]
    pub fn set_native_preview_window(&mut self, register: impl Fn(&egui::Context) + 'static) {
        self.register_native_preview_window = Some(Box::new(register));
    }

    /// Install a native surface for visual representations in detached previews.
    /// A release request closes the surface before the file lease is dropped.
    #[cfg(target_os = "macos")]
    pub fn set_embedded_quick_look(
        &mut self,
        allows_pdf: fn(&Path, usize) -> bool,
        update: impl FnMut(EmbeddedQuickLookRequest<'_>) -> bool + 'static,
    ) {
        self.embedded_quick_look = Some(EmbeddedQuickLook {
            allows_pdf,
            update: Box::new(update),
        });
    }

    #[cfg(target_os = "macos")]
    fn release_embedded_quick_look(&mut self) {
        if let Some(host) = &mut self.embedded_quick_look {
            (host.update)(EmbeddedQuickLookRequest::Release);
        }
    }

    /// The current Quick Look image and its visible archive-row icon.
    #[cfg(target_os = "macos")]
    pub fn native_quick_look(&mut self) -> Option<QuickLookPresentation<'_>> {
        if self.embedded_quick_look.is_some() {
            return None;
        }
        let (_, entry) = self.preview_window?;
        let quick_look::Phase::Ready { file, focus, pdf } = &mut self.quick_look_phase else {
            return None;
        };
        let anchor = self
            .quick_look_anchor
            .filter(|(id, _)| !*pdf && *id == entry)
            .map(|(_, rect)| rect);
        Some(QuickLookPresentation {
            file,
            anchor,
            focus: std::mem::take(focus),
            from_preview_window: *pdf,
        })
    }

    #[cfg(target_os = "macos")]
    pub fn native_quick_look_closed(&mut self, context: &egui::Context) {
        if matches!(
            self.quick_look_phase,
            quick_look::Phase::Ready { pdf: true, .. }
        ) {
            self.quick_look_phase = quick_look::Phase::ArcForge;
        } else {
            self.close_preview_window();
        }
        context.request_repaint();
    }

    #[cfg(target_os = "macos")]
    pub fn native_quick_look_unavailable(&mut self, context: &egui::Context) {
        if matches!(
            self.quick_look_phase,
            quick_look::Phase::Ready { pdf: true, .. }
        ) && let Some(page) = &mut self.range_preview
        {
            page.error = Some("Quick Look could not open this PDF.".into());
        }
        self.quick_look_phase = quick_look::Phase::ArcForge;
        context.request_repaint();
    }

    #[cfg(target_os = "macos")]
    fn track_quick_look_anchor(
        &mut self,
        entry: Option<&arcforge_core::archive::ArchiveEntry>,
        icon: egui::Rect,
        ui: &egui::Ui,
    ) {
        if let Some(entry) = entry
            && self.selected == Some(entry.id)
            && ui.clip_rect().contains_rect(icon)
        {
            self.quick_look_anchor = Some((entry.id, icon));
        }
    }

    pub fn native_preview_control(&self) -> Option<egui::Rect> {
        self.native_preview_control
    }

    /// The places of the native Open Archive and New Archive buttons.
    pub fn native_startup_controls(&self) -> [Option<egui::Rect>; 2] {
        self.native_startup_controls
    }

    fn preview_window_button(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(
                self.can_open_preview_window(),
                egui::Button::new("Open Preview Window"),
            )
            .on_hover_text("Space")
            .clicked()
        {
            self.open_preview_window(ui.ctx());
        }
    }

    fn inspector_file_heading(
        &mut self,
        ui: &mut egui::Ui,
        entry: &ArchiveEntry,
        can_preview: bool,
    ) {
        let title = display_basename(entry);
        let native = self.uses_native_inspector_tabs();
        let width = ui.available_width();
        if can_preview && native && width < 112.0 {
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&title)
                            .font(typography::semibold(typography::INSPECTOR_HEADING)),
                    )
                    .truncate(),
                )
                .on_hover_text(&title);
                self.reserve_native_preview_control(ui, egui::vec2(28.0, 24.0));
            });
        } else if can_preview && !native && width < 175.0 {
            ui.horizontal(|ui| {
                let name_width = (width - 29.0 - ui.spacing().item_spacing.x).max(0.0);
                ui.add_sized(
                    [name_width, 27.0],
                    egui::Label::new(
                        egui::RichText::new(&title)
                            .font(typography::semibold(typography::INSPECTOR_HEADING)),
                    )
                    .truncate(),
                )
                .on_hover_text(&title);
                if icon_button(
                    ui,
                    LineIcon::OpenPreview,
                    "Open Preview Window (Space)",
                    self.can_open_preview_window(),
                    false,
                )
                .clicked()
                {
                    self.open_preview_window(ui.ctx());
                }
            });
        } else if can_preview && width >= 112.0 {
            let control_size = if native {
                egui::vec2(28.0, 24.0)
            } else {
                egui::vec2(29.0, 27.0)
            };
            let name_width =
                ui.available_width() - 2.0 * (control_size.x + ui.spacing().item_spacing.x);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), control_size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(control_size.x);
                    ui.allocate_ui_with_layout(
                        egui::vec2(name_width, 0.0),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.set_width(name_width);
                            centered_heading(ui, &title);
                        },
                    );
                    if native {
                        self.reserve_native_preview_control(ui, control_size);
                    } else if icon_button(
                        ui,
                        LineIcon::OpenPreview,
                        "Open Preview Window (Space)",
                        self.can_open_preview_window(),
                        false,
                    )
                    .clicked()
                    {
                        self.open_preview_window(ui.ctx());
                    }
                },
            );
        } else {
            centered_heading(ui, &title);
            if can_preview {
                self.preview_window_button(ui);
            }
        }
    }

    fn reserve_native_preview_control(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let (bounds, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        if self.can_open_preview_window() && ui.clip_rect().contains_rect(bounds) {
            self.native_preview_control = Some(bounds);
            self.native_stop(ui, NativeControl::InspectorPreview, bounds);
        }
    }

    /// A double-click on a file: a plain archive opens in this window (#54),
    /// unless an editor was chosen for its kind. Any other file goes to its
    /// preferred editor or the default app, after a question when it is an
    /// archive as well (#1057).
    fn open_file(&mut self, entry: EntryId, context: &egui::Context) {
        if self.double_click(entry) == open_choice::DoubleClick::Window {
            self.open_entry_as_archive(entry, context);
            return;
        }
        self.open_file_in(entry, open_file::OpenTarget::DoubleClick, context);
    }

    /// Open `entry` from a temporary copy in the default app, a chosen
    /// application, or the platform's chooser.
    fn open_file_in(
        &mut self,
        entry: EntryId,
        target: open_file::OpenTarget,
        context: &egui::Context,
    ) {
        if self.source_changed || self.blocks_selection || !self.workspace_idle() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if !document
            .entry(entry)
            .is_some_and(|entry| !entry.is_directory)
        {
            return;
        }
        if document
            .entry(entry)
            .is_some_and(|entry| entry.name.state != NameState::Resolved)
        {
            self.queue_filename_placement(filename_review::PlacementAction::OpenFile(
                entry, target,
            ));
            self.pump_filename_review(context);
            return;
        }
        if self.choose_entry_source(entry) {
            return;
        }
        if let Err(error) = password_prompt::check_file(&document, entry) {
            self.error = Some(native_path::archive_error(&error));
            return;
        }
        let (handoff, status) = match target {
            open_file::OpenTarget::DefaultApp => (
                open_file::Handoff::DefaultApp,
                "Preparing a temporary copy for the default app…".to_owned(),
            ),
            open_file::OpenTarget::DoubleClick if let Some(look) = self.look_first(entry) => {
                let name = document.entry(entry).map(|entry| &entry.name.display);
                let name = name.map_or("", |name| name.rsplit('/').next().unwrap_or(name));
                (look, format!("Opening “{}”…", bounded_display(name)))
            }
            open_file::OpenTarget::PreferredEditor | open_file::OpenTarget::DoubleClick => {
                let preferred = document
                    .entry(entry)
                    .and_then(|entry| self.preferred_editor(&entry.name.display));
                match (preferred, self.open_with.as_ref()) {
                    (Some(id), Some(open_with)) => (
                        open_file::Handoff::PreferredEditor(
                            open_with.provider.clone(),
                            id.to_owned(),
                        ),
                        if self.has(EditionFeature::EditorChanges) {
                            "Preparing a temporary copy for the preferred editor…".to_owned()
                        } else {
                            "Preparing a temporary copy for the preferred app…".to_owned()
                        },
                    ),
                    _ => (
                        open_file::Handoff::DefaultApp,
                        "Preparing a temporary copy for the default app…".to_owned(),
                    ),
                }
            }
            open_file::OpenTarget::Application(application) => {
                let Some(open_with) = &self.open_with else {
                    return;
                };
                let status = format!("Preparing a temporary copy for {}…", application.name);
                (
                    open_file::Handoff::Application(open_with.provider.clone(), application),
                    status,
                )
            }
            open_file::OpenTarget::Chooser => {
                // The window prepares the platform's chooser first.
                if cfg!(target_os = "macos") {
                    self.native_picker_request = Some(NativePickerPurpose::Application(entry));
                } else {
                    self.open_with_chooser = Some(open_with::PendingChooser::new(
                        entry,
                        self.generation,
                        context,
                    ));
                }
                return;
            }
        };
        #[cfg(target_os = "macos")]
        if !self.windows_workspace && macos_external_copy::protected(&document, entry) {
            if matches!(handoff, open_file::Handoff::Look(_)) {
                // First decide whether this opens inside ArcForge. The worker
                // returns here for consent before a default application runs.
                self.submit_open_file(
                    document,
                    entry,
                    Arc::new(handoff),
                    "Inspecting the protected file…",
                    context,
                );
            } else {
                self.ask_external_copy(entry, handoff);
                context.request_repaint();
            }
            return;
        }
        self.submit_open_file(document, entry, Arc::new(handoff), &status, context);
    }

    fn submit_open_file(
        &mut self,
        document: Arc<PreparedDocument>,
        entry: EntryId,
        handoff: Arc<open_file::Handoff>,
        status: &str,
        context: &egui::Context,
    ) {
        if password_prompt::needed_for(&document, entry) {
            self.ask_password(
                password_prompt::Purpose::Unlock {
                    document,
                    entry: Some(entry),
                    resume: password_prompt::Resume::OpenFile {
                        entry,
                        handoff,
                        status: status.to_owned(),
                    },
                },
                None,
            );
            return;
        }
        let session = match self.temporary.session() {
            Ok(session) => session,
            Err(error) => {
                self.error = Some(escape_display(&format!(
                    "Could not open the file in another app. {error}"
                )));
                return;
            }
        };
        let origin = arcforge_core::archive::temporary::CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        self.submit(
            Task::OpenFile {
                document,
                entry,
                handoff: handoff.clone(),
                confirm_decrypted: self.windows_workspace,
                session,
                origin,
            },
            true,
            status,
            context,
        );
        if self.current.is_some() {
            self.opening_file = Some(open_file::OpeningFile {
                stopped: false,
                again: Some(password_prompt::Resume::OpenFile {
                    entry,
                    handoff,
                    status: status.to_owned(),
                }),
            });
        }
    }

    fn extraction_active(&self) -> bool {
        matches!(self.extraction.state, ExtractionState::Running { .. })
    }

    /// Whether the worker runs a file operation. Extractions and tests run
    /// as queued operations beside it (#46).
    fn file_job_active(&self) -> bool {
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_folders.busy() {
            return true;
        }
        self.archive_drag_writing()
            || self.conversion.running.is_some()
            || self.saving.is_some()
            || self.save_review.is_some()
            || self
                .new_archive
                .as_ref()
                .is_some_and(new_archive::NewArchive::writing)
            || self.opening_file.is_some()
            || self.exporting_listing.is_some()
            || self.message_export.running.is_some()
            || self.filename_review.applying
            || self.relocating.is_some()
            || self.trash_request.is_some()
            || self.testing.running.is_some()
            || self.recovery.running()
            // The parent holds still while an entry copies to open as an
            // archive in the window (#54).
            || self.nested_opening.is_some()
    }

    fn can_choose_write_limits(&self) -> bool {
        self.workspace_idle() && !self.blocks_selection
    }

    /// A native dialog is over the window. X11 and some compositors still
    /// send the window input then, so it takes none and its commands look
    /// unavailable.
    fn modal_archive_alert_pending(&self) -> bool {
        self.native_alert_pending() || self.password_on_screen()
    }

    /// Take the clicks, the wheel and the keys out of `input` while a native
    /// dialog or New Archive is over the window. For the X11 desktops, where only the
    /// toolkit of a window keeps input from it under a modal dialog.
    pub fn hold_input_under_a_dialog(&self, input: &mut egui::RawInput) {
        if self.modal_archive_alert_pending()
            || (self.native_extraction_progress_attached && self.extraction_active())
            || self.new_archive_window_open()
                && (!self.new_archive_is_alone() || self.new_archive_asks())
        {
            input.events.retain(|event| !is_held(event));
        }
    }

    /// An alert waits for its answer. Unlike the password prompt, which a
    /// file opened from outside withdraws, it keeps the document and the
    /// window as they are.
    fn native_alert_pending(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.preset_work.reviewing_import() {
            return true;
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_folders.asking() {
            return true;
        }
        #[cfg(target_os = "macos")]
        if self.finder_drop_alert_open()
            || self.missing_recent.is_some()
            || self.external_copy.is_some()
            || self.move_notice.is_some()
        {
            return true;
        }
        #[cfg(feature = "native-capture")]
        if self.native_capture_alert {
            return true;
        }
        self.alert_pending()
            || self.asks_to_stop_writing()
            || self.pending_change.is_some()
            || self.write_limits_dialog.is_some()
            || self.mac_metadata_dialog.is_some()
            || self.reset_settings_dialog.is_some()
            || self.clear_log.is_some()
            || self.forget_all_dialog.is_some()
            || self.archive_password.is_some()
            || self.save_review.is_some()
            || self.conversion.reviewing()
            || self.extraction.metadata_review.is_some()
            || self.add_confirmation_open()
            || self
                .cleanup_review
                .as_ref()
                .is_some_and(portable_cleanup::CleanupReview::alert_open)
            || self
                .new_archive
                .as_ref()
                .is_some_and(new_archive::NewArchive::alert_open)
            || self.drop_choice.is_some()
            || self.open_choice.is_some()
            || self.document_choice.is_some()
            || self.memory_prompt_on_screen()
            || self.open_failure_on_screen()
            || self.test_alert_on_screen()
            || self.help_dialog_on_screen()
            || self.post_actions.alert_on_screen()
            || self.extraction_native_report_pending()
            || self.recovery_alert_on_screen()
            || self.message_export.alert_on_screen()
            || self.native_open_path_draft().is_some()
            || self.forms.modal_open()
            || self.temporary.on_screen()
    }

    fn workspace_idle(&self) -> bool {
        let replacing = self.document.is_some()
            && self
                .opening_document
                .as_ref()
                .is_some_and(|(ticket, _)| self.current == Some(*ticket));
        !self.file_job_active()
            && !replacing
            && !self.modal_archive_alert_pending()
            && !self.edit_pending
            // A transition's save or Save panel is busy on its own account.
            && self
                .transition
                .as_ref()
                .is_none_or(PendingTransition::saving)
            // Revert keeps the old document visible until its reload returns.
            && self.reloading.is_none()
            && !self.native_picker_pending()
            && !self.listing.preparing
            && !self.filename_review.open
            && self.add_review.is_none()
            && self.cleanup_review.is_none()
            // The job holding its decoder for the review still runs.
            && self.extraction.held.is_none()
            && self.new_archive.is_none()
            && !self.filename_review.preparing
            && !self.filename_review.check_placement
    }

    fn reject_during_file_job(&mut self) -> bool {
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_folders.busy() {
            self.error = Some("Wait for the archive folder operation to finish.".into());
            return true;
        }
        if self.native_alert_pending() {
            true
        } else if let Some(held) = &self.extraction.held {
            self.error = Some(if held.waiting() {
                "Choose what to do with the items that exist, or cancel the extraction.".into()
            } else {
                "Wait for the extraction to end.".into()
            });
            true
        } else if self.filename_review.applying {
            self.error =
                Some("Wait for the filename decision result, or request cancellation.".into());
            true
        } else if self.extraction_active() {
            self.error = Some("Wait for the extraction result, or request cancellation.".into());
            true
        } else if self.saving.is_some() {
            self.error = Some("Wait for the save result, or request cancellation.".into());
            true
        } else if self
            .new_archive
            .as_ref()
            .is_some_and(new_archive::NewArchive::writing)
        {
            self.error = Some("Wait for the creation result, or request cancellation.".into());
            true
        } else if self.conversion.running.is_some() {
            self.error = Some("Wait for the conversion result, or request cancellation.".into());
            true
        } else if self.exporting_listing.is_some() {
            self.error = Some("Wait for the listing result, or request cancellation.".into());
            true
        } else if self.message_export.running.is_some() {
            self.error = Some("Wait for the exported messages, or request cancellation.".into());
            true
        } else if self.opening_file.is_some() {
            self.error = Some("Wait for the file open result, or request cancellation.".into());
            true
        } else if self.testing.running.is_some() {
            self.error = Some("Wait for the test result, or request cancellation.".into());
            true
        } else {
            self.refuse_during_nested_open()
        }
    }

    fn open_extraction(&mut self, scope: ExtractionScope) {
        self.open_extraction_with(scope, None, CommandSource::Workspace);
    }

    /// Extract with the preset of `choice`, or with the default one.
    fn open_extraction_with(
        &mut self,
        scope: ExtractionScope,
        choice: Option<PresetChoice>,
        source: CommandSource,
    ) {
        self.open_extraction_by(scope, choice, source, |_| {});
    }

    /// The same, with the preset as `change` leaves it for this extraction.
    fn open_extraction_by(
        &mut self,
        scope: ExtractionScope,
        choice: Option<PresetChoice>,
        source: CommandSource,
        change: impl FnOnce(&mut arcforge_core::archive::preset::ExtractPreset),
    ) {
        if !self.can_open_extraction(scope) {
            return;
        }
        // The running extraction goes on in the background (#46).
        if self.extraction_active() && !self.detach_extraction() {
            return;
        }
        self.preset_left_out = None;
        let Ok(mut preset) = self.extraction_preset(choice) else {
            return;
        };
        if let Some(preset) = &mut preset {
            change(&mut preset.values);
        }
        self.next_extraction_preset = preset;
        self.request_extraction_parent(scope, ExtractionParent::Initial(source));
    }

    fn can_open_extraction(&self, scope: ExtractionScope) -> bool {
        self.workspace_idle()
            && !self.blocks_selection
            && !self.source_changed
            && self.document.as_ref().is_some_and(|doc| {
                doc.snapshot
                    .capabilities()
                    .supports(ArchiveCapability::Extract)
            })
            && (scope == ExtractionScope::Selected || self.toolbar_state().can_extract_all)
    }

    fn request_extraction_parent(&mut self, scope: ExtractionScope, request: ExtractionParent) {
        if !self.can_open_extraction(scope) {
            return;
        }
        if self.selected_entries.is_empty()
            && self.selected_folders.is_empty()
            && let Some(entry) = self.selected
        {
            self.selected_entries.insert(entry);
        }
        if scope == ExtractionScope::Selected && self.archive_selection_count() == 0 {
            return;
        }
        // A destination chosen by a preset wins on both routes. Explorer's
        // Extract verb otherwise starts with the owned system picker. Only
        // the in-app pane suggests the archive's folder automatically.
        if let ExtractionParent::Initial(source) = request {
            let parent = self.extraction_preset_parent().or_else(|| {
                if source == CommandSource::FileManager
                    || !self.windows_workspace
                    || self.levels.is_nested()
                {
                    return None;
                }
                let parent = self.document.as_ref()?.source.path().parent()?;
                (!parent.as_os_str().is_empty()).then(|| parent.to_owned())
            });
            if let Some(parent) = parent {
                self.present_extraction(scope, parent, false);
                return;
            }
        }
        self.native_picker_request = Some(NativePickerPurpose::ExtractionParent {
            scope,
            keep_name: matches!(request, ExtractionParent::Browse),
        });
    }

    fn present_extraction(&mut self, scope: ExtractionScope, parent: PathBuf, keep_name: bool) {
        self.review_extraction_parent(scope, parent, keep_name);
        if self.windows_workspace && !keep_name && self.document.is_some() {
            self.extraction.pane = Some(extraction_pane::Draft::new(self, scope));
        }
    }

    fn review_extraction_parent(
        &mut self,
        scope: ExtractionScope,
        parent: PathBuf,
        keep_name: bool,
    ) {
        let Some(document) = &self.document else {
            return;
        };
        let default = default_extraction_destination(&nested::extraction_name(&document.snapshot));
        let name = if keep_name {
            self.extraction
                .destination
                .file_name()
                .or_else(|| default.file_name())
        } else {
            default.file_name()
        }
        .unwrap_or(OsStr::new("Archive-extracted"))
        .to_os_string();
        let destination = parent.join(&name);
        if !keep_name {
            self.forget_extraction_preset();
            self.extraction_defaults.forget_replacing();
            self.extraction.preset = self.fill_in_extraction_preset();
        }
        let top_level = self.extraction_top_level(scope);
        let preset = self.extraction.preset.take();
        // Choosing another folder keeps a placement the user picked.
        let chosen = preset
            .as_ref()
            .and_then(|preset| preset.used.values.placement);
        let (placement, placement_chosen) = match chosen {
            _ if keep_name => (self.extraction.placement, self.extraction.placement_chosen),
            Some(placement) => (placement, true),
            None => (top_level.placement(self.extraction_defaults.flatten), false),
        };
        self.dismiss_extraction_options_menu();
        self.extraction_form_serial = self.extraction_form_serial.wrapping_add(1);
        #[cfg(target_os = "macos")]
        let mut preset = preset;
        let pane = if keep_name {
            self.extraction.pane.take()
        } else {
            None
        };
        self.extraction = ExtractionDialog {
            pane,
            expanded: if keep_name {
                self.extraction.expanded
            } else {
                (self.windows_workspace
                    || !cfg!(target_os = "macos")
                    || self.native_extraction_form_attached)
                    && self.stored.extraction_options()
            },
            open: true,
            #[cfg(target_os = "macos")]
            space: extraction_space::Disclosure::new(keep_name && self.extraction.space.visible()),
            #[cfg(target_os = "macos")]
            keep_download_mark: keep_name
                .then_some(self.extraction.keep_download_mark)
                .flatten(),
            #[cfg(target_os = "macos")]
            after: if keep_name {
                std::mem::take(&mut self.extraction.after)
            } else {
                Default::default()
            },
            #[cfg(target_os = "macos")]
            filters: if keep_name {
                std::mem::take(&mut self.extraction.filters)
            } else if self.native_extraction_form_attached {
                extraction_filter::Filters::from_preset(
                    preset
                        .as_mut()
                        .and_then(|preset| preset.take_filter())
                        .as_ref(),
                )
            } else {
                Default::default()
            },
            preset,
            scope,
            name_input: name.to_string_lossy().into_owned(),
            destination,
            placement,
            placement_chosen,
            top_level,
            proposed_for: Some(self.extraction_proposal_key(scope)),
            state: ExtractionState::Editing,
            ..Default::default()
        };
    }

    /// A hash of what the proposed placement depends on.
    fn extraction_proposal_key(&self, scope: ExtractionScope) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        self.document.as_ref().map(Arc::as_ptr).hash(&mut hasher);
        std::mem::discriminant(&scope).hash(&mut hasher);
        if scope == ExtractionScope::Selected {
            self.selected_entries.hash(&mut hasher);
            self.selected_folders.hash(&mut hasher);
        }
        self.extraction_defaults.flatten.hash(&mut hasher);
        self.apple_double_policy.hash(&mut hasher);
        hasher.finish()
    }

    /// Propose the placement again after the scope, selection, document or
    /// flat layout changed, unless the user picked one.
    fn refresh_extraction_proposal(&mut self) {
        if !matches!(self.extraction.state, ExtractionState::Editing) {
            return;
        }
        let key = self.extraction_proposal_key(self.extraction.scope);
        if self.extraction.proposed_for == Some(key) {
            return;
        }
        self.extraction.proposed_for = Some(key);
        self.extraction.top_level = self.extraction_top_level(self.extraction.scope);
        if !self.extraction.placement_chosen {
            self.extraction.placement = self
                .extraction
                .top_level
                .placement(self.extraction_defaults.flatten);
        }
    }

    /// Whether an extraction or its check can start now.
    fn can_run_extraction(&self) -> bool {
        #[cfg(target_os = "macos")]
        if matches!(self.extraction.state, ExtractionState::Editing)
            && (self.extraction.after.draft.is_some()
                || self.extraction.filters.editing()
                || self.empty_extraction_layout().is_some()
                || (self.extraction.filters.active()
                    && (!self.has(EditionFeature::Automation)
                        || self
                            .extraction
                            .filters
                            .ids(self)
                            .is_none_or(|ids| ids.is_empty()))))
        {
            return false;
        }
        if self.extraction.background_review {
            return self.extraction.job.is_some_and(|(id, _)| {
                self.operations.state(id) == Some(arcforge_core::jobs::JobState::WaitingForInput)
            });
        }
        // A job holding its decoder for the review takes the answer itself.
        let waiting = self
            .extraction
            .held
            .as_ref()
            .is_some_and(held_extraction::Held::waiting);
        (waiting || (self.workspace_idle() && !self.blocks_selection)) && !self.source_changed
    }

    /// Close the sheet. A conflict list closed this way is cancelled.
    fn close_extraction_sheet(&mut self) {
        if self.extraction.metadata_review.is_some() {
            return;
        }
        self.dismiss_extraction_options_menu();
        if self.extraction.background_review {
            self.cancel_background_review();
            return;
        }
        self.extraction.pane = None;
        self.extraction.open = false;
        #[cfg(target_os = "macos")]
        {
            self.extraction.filters = Default::default();
            self.extraction.space = Default::default();
        }
        self.extraction.report_presentation = extraction_report::Presentation::default();
        if matches!(self.extraction.state, ExtractionState::Conflicts(_)) {
            self.release_held_extraction();
            self.extraction.state = ExtractionState::Editing;
            self.extraction.request = None;
            self.status = "Extraction canceled. Nothing was written.".into();
        }
    }

    /// The top-level outputs of extracting `scope`, for the placement.
    fn extraction_top_level(&self, scope: ExtractionScope) -> extract_into::TopLevel {
        // Result IDs are available only after the preview worker has run
        // the search and any preset filter. Never substitute selected rows.
        if scope == ExtractionScope::Results {
            return extract_into::TopLevel::Nothing;
        }
        let apple_double = self.extraction_apple_double().without_asking();
        let Some(document) = &self.document else {
            return extract_into::TopLevel::Nothing;
        };
        let metadata = if scope == ExtractionScope::All {
            BTreeSet::new()
        } else {
            extract_into::metadata_folders(document, apple_double)
        };
        let entries = self
            .selected_entries
            .iter()
            .filter(|id| !metadata.contains(id))
            .filter_map(|id| document.entry(*id))
            .filter(|entry| extract_into::is_output(document, entry, apple_double))
            .map(|entry| entry.name.display.as_str());
        let folders = self.selected_folders.iter().map(String::as_str);
        extract_into::top_level(
            document,
            entries.chain(folders),
            scope == ExtractionScope::All,
            apple_double,
        )
    }

    /// Extract, once ArcForge may use the folder the output goes into and
    /// the one the archive moves to afterward.
    fn start_extraction(&mut self, context: &egui::Context) {
        if !self.can_run_extraction() {
            return;
        }
        let mut needs = vec![Need::change_folder(
            &self.extraction.parent(),
            "extract the files there",
        )];
        #[cfg(target_os = "macos")]
        let move_source = self.extraction_plan().sources;
        #[cfg(not(target_os = "macos"))]
        let move_source = self
            .extraction
            .preset
            .as_ref()
            .map(|preset| preset.plan().sources)
            .unwrap_or_default();
        if let SourceAction::Move { folder } = &move_source {
            needs.push(Need::change_folder(folder, "move the archive there"));
        }
        self.with_access(needs, context, |workspace, allowed, context| {
            if allowed {
                workspace.start_allowed_extraction(context);
            }
        });
    }

    fn start_allowed_extraction(&mut self, context: &egui::Context) {
        if !self.can_run_extraction() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if let Some(error) = self.extraction.input_error(self.archive_selection_count()) {
            self.error = Some(error.into());
            return;
        }
        let Some(selection) = self.confirmed_selection() else {
            self.status = "Review the current selection before extracting.".into();
            return;
        };
        let filter = self
            .extraction
            .preset
            .as_ref()
            .and_then(|preset| preset.used.values.filter.clone())
            .map(ExtractionFilter::Rules);
        #[cfg(target_os = "macos")]
        let (selection, filter) = if self.extraction.filters.active() {
            let Some((ids, undecided)) = self
                .extraction
                .filters
                .reviewed(self)
                .filter(|(ids, _)| !ids.is_empty())
            else {
                return;
            };
            (
                ExtractionSelection::ExactEntries(ids.to_vec()),
                Some(ExtractionFilter::Reviewed { undecided }),
            )
        } else {
            (selection, filter)
        };
        self.dismiss_extraction_options_menu();
        // A selected folder holds entries the selection does not list, so
        // any encrypted entry then asks, as extracting everything does.
        let encrypted = match &selection {
            ExtractionSelection::ExactEntries(ids) => {
                password_prompt::needed(&document, ids.iter().filter_map(|id| document.entry(*id)))
            }
            ExtractionSelection::Entries(ids)
                if self.selected_folders.is_empty()
                    && ids
                        .iter()
                        .all(|id| document.entry(*id).is_some_and(|entry| !entry.is_directory)) =>
            {
                password_prompt::needed(&document, ids.iter().filter_map(|id| document.entry(*id)))
            }
            _ => password_prompt::needed(&document, document.snapshot.entries.iter()),
        };
        if encrypted {
            let entry = match &selection {
                ExtractionSelection::ExactEntries(ids) => ids
                    .iter()
                    .copied()
                    .find(|&id| password_prompt::needed_for(&document, id)),
                ExtractionSelection::Entries(ids) => ids.first().copied(),
                _ => None,
            };
            self.ask_password(
                password_prompt::Purpose::Unlock {
                    document,
                    entry,
                    resume: password_prompt::Resume::Extract,
                },
                None,
            );
            return;
        }
        self.error = None;
        let preset = self.extraction.preset.as_ref();
        let apple_double = self.extraction_apple_double();
        let choices = preset.map(|preset| &preset.used.values);
        let preserve = choices.and_then(|values| values.preserve_metadata);
        let mut options = self.effective_extraction_options();
        // The Inspector previews paths as the user edits them. Only a submitted
        // extraction can retry a stale password, before the first output.
        options.check_password = true;
        #[cfg(target_os = "macos")]
        {
            options.list_outputs = self.extraction.show_all;
            options.remember_files = !document.hide_progress_names;
        }
        // Pin the evaluated IDs, including relative-date filters. The queued
        // writer must not reevaluate them against a later system clock.
        let filter = if let Some(pane) = &self.extraction.pane {
            options.selected_by_rule = pane.filtered()
                || self.extraction.scope == ExtractionScope::Results
                || choices.is_some_and(|values| values.filter.is_some());
            None
        } else {
            filter
        };
        let actions = match &self.extraction.pane {
            Some(pane) => pane.after.clone(),
            #[cfg(target_os = "macos")]
            None => self.extraction_plan(),
            #[cfg(not(target_os = "macos"))]
            None => preset.map(|preset| preset.plan()).unwrap_or_default(),
        };
        let after = match self.follow_up(&actions, &[]) {
            Ok(after) => after,
            Err(reason) => {
                self.error = Some(reason);
                return;
            }
        };
        let policy = options.metadata_policy(&document.snapshot);
        let mac_metadata = if apple_double == AppleDoublePolicy::Ask {
            MacMetadataAnswer::Wanted
        } else {
            MacMetadataAnswer::Given
        };
        // An archive from a Mac: say what happens to its `._` members and
        // where that is chosen.
        let mac_metadata_line = document
            .snapshot
            .has_apple_double()
            .then(|| preferences::mac_metadata_line(apple_double));
        self.extraction.request = Some(ExtractionRequest {
            #[cfg(target_os = "macos")]
            choose_metadata: self.extraction.show_all
                && !self.extraction.use_defaults
                && !self.extraction.metadata_review_unavailable
                && preserve.is_none(),
            document,
            selection,
            folders: self.selected_folders.clone(),
            destination: self.extraction.target(),
            options,
            mac_metadata,
            filter,
            after,
        });
        #[cfg(target_os = "macos")]
        if self.extraction.show_all {
            self.run_extraction(true, context);
            return;
        }
        if self
            .extraction
            .pane
            .as_ref()
            .is_some_and(extraction_pane::Draft::needs_review)
        {
            // A review action never grants write permission, even when the
            // last collision disappeared between preview and revalidation.
            self.run_extraction(true, context);
        } else if self.extraction.metadata_review_unavailable {
            self.run_extraction(false, context);
        } else if let Some(preserve) = preserve {
            // The preset answered what the review asks first.
            self.run_extraction(preserve, context);
        } else if self.extraction.use_defaults {
            self.run_extraction(false, context);
        } else {
            self.extraction.metadata_review = Some(extraction_metadata::Review::choose(
                policy,
                mac_metadata_line,
            ));
            context.request_repaint();
        }
    }

    /// Submit the kept extraction request, or a check of its destination.
    /// Returns whether the worker took it.
    fn run_extraction(&mut self, check: bool, context: &egui::Context) -> bool {
        if self.extraction.background_review {
            return self.run_background_extraction(check, context);
        }
        // A job waiting on the review goes on with the answer.
        if self.answer_held_extraction(check) {
            context.request_repaint();
            return true;
        }
        let (Some(document), Some(request)) =
            (self.document.clone(), self.extraction.request.clone())
        else {
            return false;
        };
        // Another task may have started while the list was open; cancelling
        // it here would lose a save, an export or a staged edit.
        if !self.can_run_extraction() {
            self.error = Some("Wait for the current task to finish, then extract.".into());
            return false;
        }
        if !Arc::ptr_eq(&document, &request.document) {
            self.extraction.state = ExtractionState::Editing;
            self.extraction.request = None;
            self.extraction.checking = false;
            self.status =
                "The archive changed while the extraction waited. Check the options and extract again."
                    .into();
            return false;
        }
        let checking_metadata = check && request.options.preserve_metadata;
        let status = if checking_metadata {
            "Preparing the extraction review…"
        } else if check {
            "Checking which items already exist…"
        } else {
            "Checking extraction names and destination…"
        };
        // It reads the archive and writes its outputs: another job that
        // writes either, or reads an output, waits for it (#46). A single
        // item that goes directly into an existing folder under its own
        // name claims only that name and the folder of macOS metadata
        // beside it, so that two extractions into one folder run at once.
        // Flattened files, new names chosen for conflicts and a name that
        // the folder may not hold land beside it, so those claim the folder.
        let renames = request.options.files == arcforge_core::archive::ConflictChoice::KeepBoth
            || request.options.folders == arcforge_core::archive::ConflictChoice::KeepBoth
            || request
                .options
                .choices
                .values()
                .any(|choice| *choice == arcforge_core::archive::ConflictChoice::KeepBoth);
        let mut claims = arcforge_core::jobs::Claims::default().read(document.source.path());
        claims = match (&self.extraction.placement, &self.extraction.top_level) {
            (Placement::ExistingDirectory, extract_into::TopLevel::One { name, .. })
                if arcforge_core::archive::is_local_file_name(name)
                    && !request.options.flatten
                    && !renames
                    && !document.snapshot.has_apple_double() =>
            {
                claims
                    .write(&request.destination.join(name))
                    .write(&request.destination.join("__MACOSX"))
            }
            _ => claims.write(&request.destination),
        };
        let label = nested::chain_label(&document.snapshot);
        let operation = operations::Operation::Extract {
            #[cfg(target_os = "macos")]
            keychain: operations::ExtractionKeychain::new(self),
            label: label.clone(),
            request: Box::new(request),
            check,
            background: false,
            #[cfg(feature = "native-capture")]
            capture_checkpoint: self
                .capture_extraction_progress
                .as_ref()
                .and_then(|capture| {
                    capture
                        .checkpoint
                        .pending()
                        .then(|| Arc::clone(&capture.checkpoint))
                }),
        };
        match self.submit_operation(operation, &format!("Extract “{label}”"), claims, context) {
            Ok((id, ticket)) => {
                self.extraction.job = Some((id, ticket));
                self.status =
                    if self.operations.state(id) == Some(arcforge_core::jobs::JobState::Queued) {
                        format!("The extraction of “{label}” waits for the operations before it.")
                    } else {
                        status.into()
                    };
                self.error = None;
                self.begin_extraction_progress(check);
                true
            }
            Err(reason) => {
                self.error = Some(reason);
                false
            }
        }
    }

    /// Act on a button of the conflict list. Back returns to the options,
    /// whose changes can change the outputs, so the choices are dropped.
    fn apply_conflict_step(&mut self, step: extract_into::ConflictStep, context: &egui::Context) {
        if !matches!(self.extraction.state, ExtractionState::Conflicts(_)) {
            return;
        }
        match step {
            extract_into::ConflictStep::Stay => {}
            extract_into::ConflictStep::ShowChoices {
                row,
                anchor,
                button,
            } => {
                if self.extraction.open
                    && !self.menu_open()
                    && let ExtractionState::Conflicts(conflicts) = &self.extraction.state
                    && row < conflicts.rows.len()
                {
                    let current = conflicts.choice(row);
                    let entries = extract_into::allowed(conflicts.item(row))
                        .iter()
                        .map(|&choice| MenuEntry::Item {
                            title: extract_into::choice_label(choice).into(),
                            enabled: true,
                            checked: Some(current == Some(choice)),
                            radio: true,
                            shortcut: None,
                            command: MenuCommand::ChooseExtractionConflict {
                                serial: self.extraction_conflict_serial,
                                row,
                                choice,
                            },
                        })
                        .collect();
                    self.open_choice_menu_in(context.viewport_id(), entries, anchor, button);
                }
            }
            extract_into::ConflictStep::Extract => self.extract_with_choices(context),
            extract_into::ConflictStep::Back if self.extraction.background_review => {
                self.return_background_conflicts_to_activity();
            }
            extract_into::ConflictStep::Back => {
                self.release_held_extraction();
                self.extraction.state = ExtractionState::Editing;
                self.extraction.request = None;
            }
            extract_into::ConflictStep::Dismiss => self.close_extraction_sheet(),
        }
    }

    /// Extract with the choices made in the conflict list.
    fn extract_with_choices(&mut self, context: &egui::Context) {
        let ExtractionState::Conflicts(conflicts) = &self.extraction.state else {
            return;
        };
        if !conflicts.complete() {
            return;
        }
        let choices = conflicts.selected_choices();
        let Some(request) = &mut self.extraction.request else {
            return;
        };
        let kept = request.options.choices.clone();
        #[cfg(target_os = "macos")]
        let previous_targets = {
            let kept = Arc::clone(&request.options.reviewed_targets);
            let targets = Arc::make_mut(&mut request.options.reviewed_targets);
            for &index in conflicts.rows.iter() {
                let item = &conflicts.preview.items[index];
                if let Some(observed) = item.observed
                    && choices.contains_key(&item.path)
                {
                    targets.insert(item.path.clone(), (item.entry_id, observed));
                }
            }
            kept
        };
        request.options.choices.extend(choices);
        let check = request.options.preserve_metadata || request.options.list_outputs;
        let state = std::mem::take(&mut self.extraction.state);
        if self.run_extraction(check, context) {
            return;
        }
        // Nothing was submitted. Keep the list and its choices, unless the
        // request was dropped because the archive changed.
        if let Some(request) = &mut self.extraction.request {
            request.options.choices = kept;
            #[cfg(target_os = "macos")]
            {
                request.options.reviewed_targets = previous_targets;
            }
            self.extraction.state = state;
        }
    }

    /// Show how far the open `ticket` has come with `sample`, which came at
    /// `now`, and about how long its phase still takes once that can be said.
    fn show_open_progress(
        &mut self,
        ticket: Ticket,
        sample: &arcforge_core::archive::OpenProgress,
        now: std::time::Instant,
    ) {
        if self.status.starts_with("Cancellation requested") {
            return;
        }
        let mut estimate = match self.open_estimate.take() {
            Some((measured, estimate)) if measured == ticket => estimate,
            _ => Default::default(),
        };
        self.status = open_progress_status(sample);
        if let Some(left) = estimate.update(sample, now) {
            self.status.push_str(&format!(" · {left}"));
        }
        self.open_estimate = Some((ticket, estimate));
    }

    fn apply_progress(&mut self, reply: ProgressReply) {
        if self.current != Some(reply.ticket) {
            return;
        }
        let sample = match reply.progress {
            jobs::JobProgress::SaveReview(request) => {
                self.receive_save_review(reply.ticket, *request);
                return;
            }
            jobs::JobProgress::ExtractionReview(request) => {
                self.receive_extraction_review(reply.ticket, *request);
                return;
            }
            jobs::JobProgress::Conversion(sample) => {
                self.show_conversion_progress(sample);
                return;
            }
            jobs::JobProgress::Creation(sample) => {
                self.show_creation_progress(sample, None);
                return;
            }
            jobs::JobProgress::CreationBatch(sample) => {
                self.show_creation_progress(sample.current, Some((sample.archive, sample.total)));
                return;
            }
            jobs::JobProgress::Open(sample, rows) => {
                self.opening_rows = rows.map(|rows| (reply.ticket, rows));
                self.show_open_progress(reply.ticket, &sample, std::time::Instant::now());
                return;
            }
            jobs::JobProgress::Preview(sample) => {
                if let Some(preview) = &mut self.preview_request
                    && preview.ticket == reply.ticket
                    && self.selected == Some(preview.entry)
                {
                    preview.progress = Some(sample);
                }
                return;
            }
            jobs::JobProgress::Recovery(sample) => {
                self.show_recovery_progress(&sample);
                return;
            }
            jobs::JobProgress::Work { action, progress } => {
                // A report sent before Stop must not hide that the job is
                // stopping.
                if !self.status.starts_with("Cancellation requested") {
                    self.status = work_progress_status(action, &progress);
                }
                return;
            }
            jobs::JobProgress::Extraction(sample) => sample,
        };
        if self.testing.running.is_some() {
            self.show_test_progress(arcforge_core::archive::TestProgress {
                entries_done: sample.completed_entries as usize,
                entries_total: sample.total_entries as usize,
                bytes_done: sample.bytes_written,
            });
        }
    }

    fn selection_count(&self) -> usize {
        self.selected_entries.len() + self.selected_folders.len() + self.selected_staged.len()
    }

    /// The selected items that exist in the opened archive: staged copies
    /// are written by the next save, so extraction, listings and filename
    /// reviews leave them out.
    fn archive_selection_count(&self) -> usize {
        self.selected_entries.len() + self.selected_folders.len()
    }

    fn row_selected(&self, key: &RowKey) -> bool {
        match key {
            RowKey::Entry(id) => self.selected_entries.contains(id),
            RowKey::Folder(path) => self.selected_folders.contains(path),
            RowKey::Staged(path) => self.selected_staged.contains(path),
        }
    }

    /// Drop selected items that have no row now. A command must never act on
    /// an item the user cannot see as selected.
    fn keep_visible_selection(&mut self) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if self.selection_count() == 0 {
            return;
        }
        let mut entries = BTreeSet::new();
        let mut folders = BTreeSet::new();
        let mut staged = BTreeSet::new();
        let mut selected_listed = false;
        for row in &self.rows {
            // A folder row also stands for the folder's own entry.
            selected_listed |= row
                .entry
                .and_then(|index| document.snapshot.entries.get(index))
                .is_some_and(|entry| Some(entry.id) == self.selected);
            let key = row_key(&document, *row);
            if self.row_selected(&key) {
                match key {
                    RowKey::Entry(id) => entries.insert(id),
                    RowKey::Folder(path) => folders.insert(path),
                    RowKey::Staged(path) => staged.insert(path),
                };
            }
        }
        if self.selected.is_some() && !selected_listed {
            self.selected = None;
            self.clear_preview();
        }
        if self
            .selected_folder
            .as_ref()
            .is_some_and(|path| !folders.contains(path))
        {
            self.selected_folder = None;
        }
        self.selected_entries = entries;
        self.selected_folders = folders;
        self.selected_staged = staged;
        if self.selection_count() == 0 {
            self.clear_selection();
        }
    }

    /// A search can remove either end of a range. The Inspector and
    /// Shift selection follow the same remaining row, never a new match.
    #[cfg(target_os = "macos")]
    fn follow_search_selection(&mut self, context: &egui::Context) {
        if self.selection_count() != 1 {
            return;
        }
        self.keyboard_row = None;
        if let Some(&id) = self.selected_entries.first() {
            self.selection_anchor = Some(RowKey::Entry(id));
            if self.selected != Some(id) {
                self.selected = Some(id);
                self.preview_selected(context);
            }
        } else if let Some(folder) = self.selected_folders.first() {
            let key = RowKey::Folder(folder.clone());
            if let Some(document) = &self.document {
                self.selected = self
                    .rows
                    .iter()
                    .find(|row| row_is(document, **row, &key))
                    .and_then(|row| row.entry)
                    .and_then(|index| document.snapshot.entries.get(index))
                    .map(|entry| entry.id);
            }
            self.selected_folder = Some(folder.clone());
            self.selection_anchor = Some(key);
        } else {
            self.selection_anchor = self.selected_staged.first().cloned().map(RowKey::Staged);
        }
    }

    /// The row the arrow keys start from and the folder rows around it, the
    /// nearest first.
    fn keyboard_row_and_parents(&self, document: &PreparedDocument) -> Vec<RowKey> {
        let Some(index) = self.keyboard_row_index(document) else {
            return Vec::new();
        };
        let mut depth = self.rows[index].depth;
        let parents = self.rows[..index].iter().rev().filter(|row| {
            let parent = row.depth < depth;
            if parent {
                depth = row.depth;
            }
            parent
        });
        std::iter::once(&self.rows[index])
            .chain(parents)
            .map(|row| row_key(document, *row))
            .collect()
    }

    /// Show new rows and keep the selection and the keyboard on rows that are
    /// still listed. When a folder closes over the row the arrow keys start
    /// from, they go on from the folder, which is not selected: Delete would
    /// otherwise act on everything in it.
    fn replace_rows(&mut self, rows: Vec<ViewRow>, mode: ViewMode) {
        #[cfg(target_os = "macos")]
        self.positions.reset_table();
        let document = self
            .document
            .clone()
            .filter(|_| mode == ViewMode::Outline && self.applied_view_mode == ViewMode::Outline);
        let start = document
            .as_ref()
            .map(|document| self.keyboard_row_and_parents(document))
            .unwrap_or_default();
        self.rows = rows;
        self.preview_image_order = None;
        self.keep_visible_selection();
        self.keyboard_row = None;
        if let Some(document) = document {
            let row = start
                .into_iter()
                .find(|key| self.rows.iter().any(|row| row_is(&document, *row, key)));
            if row != self.active_row_key() {
                self.keyboard_row = row;
            }
        }
    }

    /// Deselect every row, as a click on the empty area does.
    fn clear_selection(&mut self) {
        self.selected_entries.clear();
        self.selected_folders.clear();
        self.selected_staged.clear();
        self.selection_anchor = None;
        self.keyboard_row = None;
        self.selected_folder = None;
        self.selected = None;
        self.clear_preview();
        self.inspector_tab = 0;
    }

    /// Search results and the staged-changes list show every folder open,
    /// so disclosure triangles and spring-loading leave the expanded set
    /// alone.
    fn outline_all_open(&self) -> bool {
        !self.query.is_empty() || self.applied_show_changes
    }

    /// A folder row whose contents the outline hides. Search results and
    /// the staged-changes list show every match, so nothing there is
    /// collapsed.
    fn row_collapsed(&self, document: &PreparedDocument, row: ViewRow) -> bool {
        self.view_mode == ViewMode::Outline
            && self.applied_query.is_empty()
            && !self.applied_show_changes
            && row
                .folder
                .is_some_and(|folder| !self.expanded_folders.contains(&document.folders[folder]))
    }

    fn mark_row(&mut self, key: &RowKey, marked: bool) {
        self.keyboard_row = None;
        match key {
            RowKey::Entry(id) => {
                if marked {
                    self.selected_entries.insert(*id);
                } else {
                    self.selected_entries.remove(id);
                }
            }
            RowKey::Folder(path) => {
                if marked {
                    self.selected_folders.insert(path.clone());
                } else {
                    self.selected_folders.remove(path);
                }
            }
            RowKey::Staged(path) => {
                if marked {
                    self.selected_staged.insert(path.clone());
                } else {
                    self.selected_staged.remove(path);
                }
            }
        }
    }

    /// Select the row with `key` as a click with `modifiers` would, if it is
    /// listed, and preview it when it is a file.
    fn select_row_key(
        &mut self,
        key: &RowKey,
        modifiers: egui::Modifiers,
        context: &egui::Context,
    ) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(index) = self
            .rows
            .iter()
            .position(|row| row_key(&document, *row) == *key)
        else {
            return;
        };
        self.select_row(index, modifiers);
        if self
            .selected
            .and_then(|id| document.entry(id))
            .is_some_and(|entry| !entry.is_directory)
        {
            self.preview_selected(context);
        }
    }

    fn select_row(&mut self, index: usize, modifiers: egui::Modifiers) {
        if self.blocks_selection || !self.workspace_idle() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(row) = self.rows.get(index).copied() else {
            return;
        };
        let _ = self.take_inline_rename();
        let key = row_key(&document, row);
        let additive = modifiers.command || modifiers.ctrl;
        let anchor = self.selection_anchor.as_ref().and_then(|anchor| {
            self.rows
                .iter()
                .position(|row| row_key(&document, *row) == *anchor)
        });
        if !additive {
            self.selected_entries.clear();
            self.selected_folders.clear();
            self.selected_staged.clear();
        }
        if modifiers.shift {
            let anchor = anchor.unwrap_or(index);
            for position in anchor.min(index)..=anchor.max(index) {
                let key = row_key(&document, self.rows[position]);
                self.mark_row(&key, true);
            }
        } else {
            let marked = !additive || !self.row_selected(&key);
            self.mark_row(&key, marked);
            self.selection_anchor = Some(key.clone());
        }
        self.cancel_worker();
        self.clear_preview();
        self.selected_folder = None;
        self.selected = None;
        if self.row_selected(&key) {
            match key {
                RowKey::Entry(id) => self.selected = Some(id),
                RowKey::Folder(path) => {
                    self.selected_folder = Some(path);
                    self.selected = row.entry.map(|index| document.snapshot.entries[index].id);
                }
                RowKey::Staged(_) => {}
            }
        }
        if self.selection_count() == 0 {
            self.clear_selection();
        }
    }

    /// Select the items a paste or copy-drop created, as file managers do,
    /// so the next command acts on the copies.
    fn select_copies(&mut self, copies: Vec<RowKey>) {
        let Some(first) = copies.first().cloned() else {
            return;
        };
        self.selected_entries.clear();
        self.selected_folders.clear();
        self.selected_staged.clear();
        for key in &copies {
            self.mark_row(key, true);
        }
        self.selection_anchor = Some(first);
        self.clear_preview();
        self.selected_folder = None;
        self.selected = None;
        self.remember_pasted(&copies);
    }

    /// The one selected row when it is a staged copy: its path and entry.
    fn selected_staged_item<'a>(
        &self,
        document: &'a PreparedDocument,
    ) -> Option<(&'a str, &'a ArchiveEntry)> {
        if self.selection_count() != 1 {
            return None;
        }
        let path = self.selected_staged.first()?;
        // The prepared staged rows are sorted by path.
        let index = document
            .staged
            .binary_search_by(|entry| entry.name.display.as_str().cmp(path))
            .ok()?;
        let entry = &document.staged[index];
        Some((entry.name.display.as_str(), entry))
    }

    fn select_all_visible(&mut self, context: &egui::Context) {
        if self.blocks_selection || !self.workspace_idle() {
            return;
        }
        if self.rows.len() == 1 {
            self.select_row_for_browsing(0, egui::Modifiers::NONE, context);
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        self.selected_entries.clear();
        self.selected_folders.clear();
        self.selected_staged.clear();
        for index in 0..self.rows.len() {
            self.mark_row(&row_key(&document, self.rows[index]), true);
        }
    }

    fn set_view(&mut self, mode: ViewMode, context: &egui::Context) {
        if self.view_mode != mode && self.workspace_idle() {
            self.view_mode = mode;
            self.filter(context);
            // The next archive opens in the view chosen last, as Finder
            // keeps a window's view.
            if self.preferred_view != mode {
                self.preferred_view = mode;
                self.save_setting(preferences::Change::ListView(mode), context);
            }
        }
    }

    fn toggle_folder(&mut self, path: String, context: &egui::Context) {
        // Search results and the staged-changes list draw every folder
        // open; a click there must not change what the outline opens later.
        if !self.workspace_idle() || self.outline_all_open() {
            return;
        }
        if !self.expanded_folders.remove(&path) {
            self.expanded_folders.insert(path);
        }
        self.filter(context);
    }

    fn can_browse_folders(&self) -> bool {
        self.document.is_some()
            && self.workspace_idle()
            && !self.source_changed
            && !self.blocks_selection
            && !self.native_text_editing
            && self.inline_rename.is_none()
            && !self.show_open_path
            && (!self.extraction.open || self.inline_extraction())
    }

    fn selected_folder_to_open(&self) -> Option<&str> {
        let folder = self.selected_folder.as_deref()?;
        if self.selection_count() != 1 || Some(folder) == self.folder.as_deref() {
            return None;
        }
        if self.applied_view_mode == ViewMode::Outline && !self.outline_all_open() {
            // This command opens only a folder that the outline shows.
            let base = self.applied_folder.as_deref().unwrap_or("");
            let relative = folder.strip_prefix(base)?.trim_end_matches('/');
            if relative.match_indices('/').any(|(index, _)| {
                !self
                    .applied_expanded_folders
                    .contains(&folder[..base.len() + index + 1])
            }) {
                return None;
            }
        }
        Some(folder)
    }

    fn navigate(&mut self, folder: Option<String>, context: &egui::Context) {
        if self.folder == folder || !self.workspace_idle() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            self.folder = folder;
            self.filter_and_select(None, context, Some(folder_positions::Movement::Visit));
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.history.visit(folder.clone());
            self.levels.visited();
            self.folder = folder;
            self.filter(context);
        }
    }

    /// Go > Open has a folder to show or a file to open.
    fn can_open_selected(&self) -> bool {
        self.can_browse_folders()
            && (self.selected_folder_to_open().is_some() || self.selected_file_to_open().is_some())
    }

    /// Enclosing Folder leads to a parent folder, or from the root of an
    /// archive inside another to the folder that holds it.
    fn can_go_up(&self) -> bool {
        self.can_browse_folders() && (self.folder.is_some() || self.levels.is_nested())
    }

    fn opening_list(&mut self, ui: &mut egui::Ui, entries: &[ArchiveEntry]) {
        ui.label(
            egui::RichText::new("Entries indexed so far").font(typography::semibold(METRICS.body)),
        );
        ui.label(
            egui::RichText::new(&self.status)
                .font(typography::regular(METRICS.small))
                .color(quiet_color(ui)),
        );
        horizontal_hairline(ui);

        let row_height = METRICS.list_row;
        let page_height = ui.available_height().max(row_height);
        let keyboard_delta = if self.archive_focus_holder(ui.ctx()).is_some()
            && !self.native_picker_pending()
            && !self.drawn_menu_open()
        {
            let extent = entries.len() as f32 * row_height;
            ui.input_mut(|input| {
                [
                    (egui::Key::ArrowUp, row_height),
                    (egui::Key::ArrowDown, -row_height),
                    (egui::Key::PageUp, page_height),
                    (egui::Key::PageDown, -page_height),
                    (egui::Key::Home, extent),
                    (egui::Key::End, -extent),
                ]
                .into_iter()
                .find_map(|(key, delta)| {
                    keys::consume(input, egui::Modifiers::NONE, key).then_some(delta)
                })
            })
        } else {
            None
        };
        let background = ui.painter().add(egui::Shape::Noop);
        let mut origin_y = ui.cursor().top();
        ui.spacing_mut().item_spacing.y = 0.0;
        let scrolling = self
            .contents_scroll_area(ui, egui::ScrollArea::vertical(), "opening_archive_rows")
            .show_rows_contrasted(ui, row_height, entries.len(), |ui, range| {
                if let Some(delta) = keyboard_delta {
                    ui.scroll_with_delta_animation(
                        egui::vec2(0.0, delta),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                origin_y = ui.max_rect().top() - range.start as f32 * row_height;
                for entry in &entries[range] {
                    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), row_height));
                    let name = bounded_display(&entry.name.display);
                    #[cfg(feature = "native-capture")]
                    if self.capture_preparation_hold.is_some() && rect.intersects(ui.clip_rect()) {
                        self.capture_preparation_first_row
                            .get_or_insert_with(|| name.clone());
                    }
                    ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(egui::vec2(CELL_HORIZONTAL_INSET, 0.0)))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    )
                    .add(
                        egui::Label::new(
                            egui::RichText::new(name).font(typography::regular(METRICS.body)),
                        )
                        .truncate()
                        .selectable(false),
                    );
                }
            });
        ui.painter().set(
            background,
            table_stripes(ui, scrolling.inner_rect, origin_y, row_height),
        );
    }

    fn empty_workspace(&mut self, ui: &mut egui::Ui) {
        #[cfg(feature = "native-capture")]
        {
            self.capture_preparation_first_row = None;
        }
        if let Some((ticket, rows)) = &self.opening_rows
            && self.current == Some(*ticket)
            && let Some(snapshot) = rows.snapshot.upgrade()
        {
            let available = rows.indexed.min(snapshot.entries.len());
            let pane = pane_focus::Pane::Archive.id();
            let mut contents = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("opening archive contents")
                    .accessibility_parent(pane),
            );
            accessible_bounds::set(
                &contents,
                pane,
                contents.max_rect().intersect(contents.clip_rect()),
            );
            self.opening_list(&mut contents, &snapshot.entries[..available]);
            return;
        }
        let native_startup = cfg!(target_os = "macos") && self.native_toolbar_attached;
        if self.collection.is_some() && self.current.is_none() {
            self.drop_bar_hidden();
            self.collection_view(ui, native_startup);
            return;
        }
        let arcforge_line = (self.current.is_none() && self.points_to_arcforge())
            .then(|| self.measure_arcforge_line(ui));
        // A parent may already have allocated the entire workspace.
        // set_max_height cannot shrink that minimum, so subtract the measured
        // footer explicitly in both the centering and the drop target.
        let footer = arcforge_line
            .as_ref()
            .map_or(0.0, arcforge_page::Footer::height);
        let available = (ui.available_height() - footer).max(0.0);
        let mut content_height = if native_startup || arcforge_line.is_some() {
            270.0
        } else {
            235.0
        };
        // The Drop Bar goes under the buttons where the window has room for
        // all of it; a drop then lands on the window's own area.
        let drop_bar_height = drop_bar::height(self.drop_bar_targets().len(), ui.available_width());
        let show_drop_bar = self.current.is_none()
            && drop_bar_height > 0.0
            && available >= content_height + drop_bar_height;
        if show_drop_bar {
            content_height += drop_bar_height;
        } else {
            self.drop_bar_hidden();
        }
        let compact_startup = available < content_height;
        let minimum_top = if compact_startup { 8.0 } else { 24.0 };
        ui.add_space(((available - content_height) / 2.0).max(minimum_top));
        ui.vertical_centered(|ui| {
            if self.current.is_some() {
                ui.spinner();
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(if self.new_archive.is_some() {
                        &self.status
                    } else {
                        "Opening archive…"
                    })
                    .font(typography::semibold(METRICS.title)),
                );
                // How far the open has come, under the title. The status bar
                // repeats it beside Stop.
                if self.new_archive.is_none() && !self.status.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(&self.status)
                            .font(typography::regular(METRICS.small))
                            .color(quiet_color(ui)),
                    );
                }
                return;
            }
            let drop_size = if compact_startup {
                (ui.available_height() - footer - 112.0).clamp(0.0, 132.0)
            } else {
                132.0
            };
            let size = ui.available_width().min(drop_size);
            let (target, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            let hovering = ui.input(|input| !input.raw.hovered_files.is_empty());
            let highlight = hovering && !self.drag_over_drop_bar();
            let color = if highlight {
                workspace_selection_color(ui)
            } else {
                quiet_color(ui)
            };
            let mut outline = Vec::with_capacity(25);
            let radius = (size / 2.0).min(10.0);
            for (center, first_angle) in [
                (
                    target.left_top() + egui::vec2(radius, radius),
                    std::f32::consts::PI,
                ),
                (
                    target.right_top() + egui::vec2(-radius, radius),
                    -std::f32::consts::FRAC_PI_2,
                ),
                (target.right_bottom() - egui::vec2(radius, radius), 0.0),
                (
                    target.left_bottom() + egui::vec2(radius, -radius),
                    std::f32::consts::FRAC_PI_2,
                ),
            ] {
                for step in 0..=5 {
                    let angle = first_angle + step as f32 * std::f32::consts::FRAC_PI_2 / 5.0;
                    outline.push(center + egui::vec2(angle.cos(), angle.sin()) * radius);
                }
            }
            outline.push(outline[0]);
            ui.painter().extend(egui::Shape::dashed_line(
                &outline,
                egui::Stroke::new(1.2, color),
                7.0,
                4.0,
            ));
            ui.add_space(if compact_startup { 4.0 } else { 12.0 });
            ui.label(egui::RichText::new("Drop an archive here to open").color(quiet_color(ui)));
            ui.add_space(if compact_startup { 6.0 } else { 16.0 });
            let open_size = egui::vec2(150.0, 32.0);
            if native_startup {
                let can_focus = self.workspace_idle() && !self.show_open_path;
                let button_size = egui::vec2(open_size.x.min(ui.available_width()), open_size.y);
                let buttons = [NativeControl::OpenArchive, NativeControl::NewArchive];
                // An edition that creates no archive has no New Archive button.
                let shown = if self.has(arcforge_core::EditionFeature::Creating) {
                    2
                } else {
                    1
                };
                for (index, button) in buttons.into_iter().enumerate().take(shown) {
                    let (_, bounds) = ui.allocate_space(button_size);
                    if ui.clip_rect().contains_rect(bounds) {
                        // A clipped AppKit button has no native focus target.
                        if can_focus {
                            self.native_stop(ui, button, bounds);
                        }
                        self.native_startup_controls[index] = Some(bounds);
                    }
                }
            } else if ui
                .add_enabled(
                    self.workspace_idle(),
                    egui::Button::new(STARTUP_ACTIONS[0]).min_size(open_size),
                )
                .clicked()
            {
                self.request_open_archive();
            }
            if !self.native_toolbar_attached
                && self.has(arcforge_core::EditionFeature::Creating)
                && ui
                    .add_enabled(
                        self.workspace_idle(),
                        egui::Button::new(STARTUP_ACTIONS[1]).min_size(open_size),
                    )
                    .clicked()
            {
                self.dispatch_command(WorkspaceCommand::NewArchive, ui.ctx());
            }
            if show_drop_bar {
                ui.add_space(drop_bar::GAP);
                self.drop_bar(ui, hovering);
            }
        });
        if let Some(place) = arcforge_line {
            self.arcforge_line(ui, place);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, files_width: f32, sidebar: f32) {
        let idle = self.workspace_idle();
        let ready =
            self.document.is_some() && !self.blocks_selection && !self.source_changed && idle;
        let title = self
            .document
            .as_ref()
            .map(|document| level_label(&document.snapshot))
            .unwrap_or_else(|| "Untitled".into());
        let margins = egui::Margin::symmetric(12, if cfg!(target_os = "macos") { 10 } else { 4 });
        let width = ui.available_width() - margins.sum().x;
        let wide = width >= 1100.0;
        let full = width >= 1560.0;
        // The window controls share the toolbar's row, except below a drawn
        // menu bar after a failed shell attach (#664).
        let native_inset = if cfg!(target_os = "macos") && self.native_shell_failure.is_none() {
            80.0
        } else {
            0.0
        };
        let full_sidebar_span = files_width - 12.0;
        let normal_sidebar =
            egui::lerp((native_inset + 42.0)..=full_sidebar_span, sidebar).max(native_inset + 36.0);
        let normal_controls = if full {
            760.0
        } else if wide {
            610.0
        } else {
            450.0
        };
        let regular_width = normal_sidebar + 110.0 + normal_controls;
        let compact = width < regular_width;
        let searching = self.show_search || !self.query.is_empty();
        let search_row = searching && width < regular_width + 180.0;
        let mut panel = egui::Panel::top("toolbar");
        if search_row {
            // Reserve the search row before the panel sets its frame clip.
            panel = panel.min_size(100.0);
        }
        panel
            .frame(
                egui::Frame::NONE
                    .fill(chrome_color(ui))
                    .inner_margin(margins),
            )
            .show(ui, |ui| {
                let width = ui.available_width();
                let sidebar_span = if compact {
                    native_inset + 36.0
                } else {
                    normal_sidebar
                };
                let controls_width = if compact { 260.0 } else { normal_controls }
                    + if searching && !search_row { 180.0 } else { 0.0 };
                let title_width = (width - sidebar_span - controls_width)
                    .clamp(if compact { 42.0 } else { 110.0 }, 340.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(sidebar_span.max(native_inset + 36.0), 40.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(sidebar_span.max(native_inset + 36.0));
                            ui.add_space(native_inset);
                            if toolbar_icon(
                                ui,
                                LineIcon::Sidebar,
                                "Show Files (Ctrl/Cmd+B)",
                                true,
                                self.show_sidebar,
                            )
                            .clicked()
                            {
                                self.show_sidebar = !self.show_sidebar;
                            }
                        },
                    );
                    // Native window dragging starts only in this caption region,
                    // never over a toolbar button or a simulated window control.
                    let (caption, drag) =
                        ui.allocate_exact_size(egui::vec2(title_width, 40.0), egui::Sense::drag());
                    paint_archive_icon(
                        ui.painter(),
                        egui::Rect::from_min_size(
                            caption.left_center() + egui::vec2(0.0, -10.0),
                            egui::vec2(19.0, 20.0),
                        ),
                        false,
                    );
                    let color = appearance::strong_color(ui);
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        title.clone(),
                        typography::semibold(METRICS.section),
                        color,
                    );
                    job.wrap.max_width = (caption.width() - 27.0).max(0.0);
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let text = ui.painter().layout_job(job);
                    ui.painter()
                        .with_clip_rect(caption.intersect(ui.clip_rect()))
                        .galley(
                            caption.left_center() + egui::vec2(27.0, -text.size().y / 2.0),
                            text,
                            color,
                        );
                    if drag.drag_started() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    drag.on_hover_text(&title);
                    toolbar_group(ui, !compact, |ui| {
                        toolbar_menu(ui, LineIcon::Extract, "Extract", ready, |ui| {
                            self.extract_menu(ui)
                        });
                        let state = self.toolbar_state();
                        if toolbar_icon(
                            ui,
                            LineIcon::Save,
                            if state.can_save {
                                "Save changes to this archive"
                            } else {
                                "Save changes to a new archive"
                            },
                            state.can_save || state.can_save_as,
                            false,
                        )
                        .clicked()
                        {
                            self.dispatch_command(WorkspaceCommand::Save, ui.ctx());
                        }
                        if !compact {
                            toolbar_icon(ui, LineIcon::Check, "Test — planned", false, false);
                        }
                        if wide && !compact {
                            let response = toolbar_icon(
                                ui,
                                LineIcon::Move,
                                "Move this archive",
                                state.can_move_archive,
                                false,
                            );
                            if response.clicked() {
                                // The platform's own menu where it has one.
                                let entries = self.move_menu();
                                self.open_context_menu(entries, response.rect.left_bottom());
                            }
                        }
                    });
                    if !compact {
                        toolbar_group(ui, true, |ui| {
                            if wide
                                && toolbar_icon(
                                    ui,
                                    LineIcon::Add,
                                    "Add files…",
                                    self.can_add(),
                                    false,
                                )
                                .clicked()
                            {
                                self.dispatch_command(
                                    WorkspaceCommand::AddFiles(UpdateMode::AddReplace),
                                    ui.ctx(),
                                );
                            }
                            if toolbar_icon(
                                ui,
                                LineIcon::Preview,
                                "View selected item",
                                self.toolbar_state().can_preview,
                                false,
                            )
                            .clicked()
                            {
                                self.dispatch_command(WorkspaceCommand::PreviewSelected, ui.ctx());
                            }
                            if toolbar_icon(
                                ui,
                                LineIcon::Delete,
                                "Delete selected items",
                                self.toolbar_state().can_delete,
                                false,
                            )
                            .clicked()
                            {
                                self.dispatch_command(WorkspaceCommand::DeleteSelected, ui.ctx());
                            }
                            if wide
                                && toolbar_icon(
                                    ui,
                                    LineIcon::NewFolder,
                                    "New folder",
                                    self.toolbar_state().can_new_folder,
                                    false,
                                )
                                .clicked()
                            {
                                self.dispatch_command(WorkspaceCommand::NewFolder, ui.ctx());
                            }
                        });
                    }
                    let modes = self.offers(&WorkspaceCommand::ToggleCollectMode)
                        || self.offers(&WorkspaceCommand::ToggleDirectMode);
                    if full && !compact {
                        toolbar_group(ui, modes, |ui| {
                            if self.offers(&WorkspaceCommand::ToggleCollectMode) {
                                let state = self.toolbar_state();
                                let label = if state.collecting {
                                    "Collect Mode is on: copied files are collected"
                                } else {
                                    "Collect copied files for a new archive"
                                };
                                if toolbar_icon(
                                    ui,
                                    LineIcon::Collect,
                                    label,
                                    state.can_toggle_collect,
                                    state.collecting,
                                )
                                .clicked()
                                {
                                    self.dispatch_command(
                                        WorkspaceCommand::ToggleCollectMode,
                                        ui.ctx(),
                                    );
                                }
                            }
                            if self.offers(&WorkspaceCommand::ToggleDirectMode) {
                                let state = self.toolbar_state();
                                let label = if state.direct_mode {
                                    "Direct Mode is on: each change is saved at once"
                                } else {
                                    "Direct Mode: save each change at once"
                                };
                                if toolbar_icon(
                                    ui,
                                    LineIcon::DirectMode,
                                    label,
                                    state.can_toggle_direct_mode,
                                    state.direct_mode,
                                )
                                .clicked()
                                {
                                    self.dispatch_command(
                                        WorkspaceCommand::ToggleDirectMode,
                                        ui.ctx(),
                                    );
                                }
                            }
                        });
                        toolbar_group(ui, true, |ui| {
                            toolbar_icon(ui, LineIcon::Share, "Share — planned", false, false);
                        });
                    }
                    toolbar_group(ui, !compact, |ui| {
                        toolbar_menu(
                            ui,
                            LineIcon::More,
                            "Archive actions and settings",
                            true,
                            |ui| {
                                let available = ui.ctx().content_rect().height() - 70.0;
                                egui::ScrollArea::vertical()
                                    .max_height(available.max(40.0))
                                    .show(ui, |ui| self.archive_menu(ui, compact));
                            },
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toolbar_icon(
                            ui,
                            LineIcon::SidebarRight,
                            "Show Info and Preview",
                            true,
                            self.show_inspector,
                        )
                        .clicked()
                        {
                            self.show_inspector = !self.show_inspector;
                        }
                        if searching && !search_row {
                            self.archive_search_field(ui, idle, 170.0);
                        }
                        toolbar_group(ui, !compact, |ui| {
                            if toolbar_icon(
                                ui,
                                LineIcon::Search,
                                "Search archive (Ctrl/Cmd+F)",
                                idle,
                                searching,
                            )
                            .clicked()
                            {
                                self.toggle_archive_search(ui.ctx());
                            }
                        });
                    });
                });
                if search_row {
                    self.archive_search_field(ui, idle, ui.available_width());
                }
            });
    }

    fn toggle_archive_search(&mut self, context: &egui::Context) {
        self.show_search = !self.show_search;
        if self.show_search {
            context.memory_mut(|memory| memory.request_focus(egui::Id::unique("archive_search")));
        }
    }

    fn archive_search_field(&mut self, ui: &mut egui::Ui, idle: bool, width: f32) {
        let id = egui::Id::unique("archive_search");
        let frame = self
            .search_composition
            .before_edit(ui.ctx(), id, &self.query);
        let styled = self.windows_workspace
            && self.caption_search.is_some()
            && !ui.visuals().dark_mode
            && appearance::system_contrast(ui.ctx()).is_none();
        let enabled = self.document.is_some() && idle && !self.source_changed;
        let editor = egui::TextEdit::singleline(&mut self.query)
            .text_color_opt(appearance::editor_color(ui))
            .id(id)
            .font(typography::regular(METRICS.body))
            .hint_text("Search archive")
            .desired_width(width)
            // Return may confirm an input method candidate; see below.
            .return_key(None);
        let editor = if styled {
            editor
                .min_size(egui::vec2(0., 31_f32.min(ui.available_height())))
                .frame(windows_workspace::search_frame())
        } else if self.caption_search.is_some() {
            editor.margin(egui::Margin {
                left: 10,
                right: 28,
                top: 5,
                bottom: 5,
            })
        } else {
            editor.margin(egui::Margin::symmetric(4, 2))
        };
        let edit = ui.add_enabled(enabled, editor);
        if styled {
            windows_workspace::field_edge(ui, &edit, egui::Color32::from_rgb(163, 165, 167));
        }
        // The hint is not exposed to screen readers (#676).
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_label("Search archive"));
        appearance::editor_outline(ui, &edit);
        if self
            .search_composition
            .after_edit(ui.ctx(), id, &mut self.query, &frame, edit.changed())
        {
            let previous = self.current;
            self.filter(ui.ctx());
            if self.windows_workspace
                && let Some(ticket) = self.current
                && Some(ticket) != previous
            {
                self.status_announcement
                    .search_edited(ticket, ui.input(|input| input.time));
            }
        }
        if edit.has_focus() {
            self.focused_search = Some(pane_focus::Pane::Archive);
            if self.search_composition.consume_return(ui.ctx(), &frame) {
                edit.surrender_focus();
                self.leave_search(ui.ctx());
            }
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui) {
        for (mode, caption, key, _) in entry_views::VIEWS {
            let label = format!("{caption}   Ctrl/Cmd+{}", key.name());
            if ui.selectable_label(self.view_mode == mode, label).clicked() {
                self.set_view(mode, ui.ctx());
                ui.close();
            }
        }
        ui.separator();
        let state = self.toolbar_state();
        let mut folders_first = self.applied_list_order.folders_first;
        if ui
            .add_enabled(
                self.can_change_folder_order(),
                egui::Checkbox::new(&mut folders_first, "Folders First"),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::ToggleFoldersFirst, ui.ctx());
            ui.close();
        }
        let mut showing = state.showing_changes;
        if ui
            .add_enabled(
                state.can_show_changes,
                egui::Checkbox::new(&mut showing, "Only Staged Changes"),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::ToggleStagedChanges, ui.ctx());
            ui.close();
        }
        ui.separator();
        ui.checkbox(&mut self.show_sidebar, appearance::window_text(ui, "Files"));
        ui.checkbox(
            &mut self.show_inspector,
            appearance::window_text(ui, "Info and Preview"),
        );
        // Explorer's View > Show > Hidden items; GNOME Files' Show Hidden
        // Files with Ctrl+H.
        let mut hidden = self.show_hidden_files;
        let label = if cfg!(windows) {
            egui::Checkbox::new(&mut hidden, "Hidden Items")
        } else {
            egui::Checkbox::new(&mut hidden, "Show Hidden Files")
        };
        if ui.add(label).clicked() {
            self.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, ui.ctx());
            ui.close();
        }
        ui.separator();
        disabled_action(ui, "Columns");
        disabled_action(ui, "Icons");
        ui.separator();
        ui.menu_button("Appearance", |ui| {
            for choice in Appearance::ALL {
                if ui
                    .selectable_label(self.appearance == choice, appearance::label(choice))
                    .clicked()
                {
                    self.set_appearance(choice, ui.ctx());
                    ui.close();
                }
            }
        });
    }

    fn extract_menu(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(
                self.archive_selection_count() > 0,
                egui::Button::new("Extract Selected…"),
            )
            .clicked()
        {
            self.open_extraction(ExtractionScope::Selected);
            ui.close();
        }
        if ui.button("Extract All…").clicked() {
            self.open_extraction(ExtractionScope::All);
            ui.close();
        }
    }

    /// The native paths and display names of the recent documents menu.
    pub fn recent_archive_items(&self) -> impl Iterator<Item = (PathBuf, String)> + '_ {
        self.recent_archives
            .iter()
            .map(|path| (path.clone(), self.recent_archive_name(path)))
    }

    /// Run a recent documents menu action from the native shell.
    pub fn open_recent_archive(&mut self, path: PathBuf, context: &egui::Context) {
        if self.can_open_archive() && self.recent_archives.contains(&path) {
            #[cfg(target_os = "macos")]
            self.dispatch_command(WorkspaceCommand::OpenRecentArchive(path), context);
            #[cfg(not(target_os = "macos"))]
            self.open_files_archive(path, context);
        }
    }

    fn recent_archive_name(&self, path: &Path) -> String {
        if self
            .recent_archives
            .iter()
            .any(|recent| recent != path && recent.file_name() == path.file_name())
        {
            return native_path::bounded(path);
        }
        native_path::bounded(Path::new(path.file_name().unwrap_or(path.as_os_str())))
    }

    fn archive_menu(&mut self, ui: &mut egui::Ui, compact: bool) {
        let idle = self.workspace_idle();
        if compact
            && ui
                .add_enabled(
                    self.toolbar_state().can_preview,
                    egui::Button::new(new_archive::platform_case("View Selected Item")),
                )
                .clicked()
        {
            self.dispatch_command(WorkspaceCommand::PreviewSelected, ui.ctx());
            ui.close();
        }
        if ui
            .add_enabled(
                idle,
                egui::Button::new(new_archive::platform_case("Open Archive…")),
            )
            .clicked()
        {
            self.request_open_archive();
            ui.close();
        }
        ui.add_enabled_ui(idle && !self.recent_archives.is_empty(), |ui| {
            ui.menu_button("Open Recent", |ui| {
                let mut open = None;
                for path in &self.recent_archives {
                    let name = self.recent_archive_name(path);
                    if ui
                        .button(name)
                        .on_hover_text(native_path::display(path))
                        .clicked()
                    {
                        open = Some(path.clone());
                        ui.close();
                    }
                }
                if let Some(path) = open {
                    self.open(path, ui.ctx());
                }
                ui.separator();
                let mut change = None;
                ui.menu_button(new_archive::platform_case("Remove from Recents"), |ui| {
                    for path in &self.recent_archives {
                        if ui
                            .button(self.recent_archive_name(path))
                            .on_hover_text(native_path::display(path))
                            .clicked()
                        {
                            change = Some(RecentArchiveChange::Removed(path.clone()));
                            ui.close();
                        }
                    }
                });
                if ui
                    .button(new_archive::platform_case("Clear Recent Archives"))
                    .clicked()
                {
                    change = Some(RecentArchiveChange::Cleared);
                    ui.close();
                }
                if let Some(change) = change {
                    self.change_recent_archives(change, ui.ctx());
                }
            });
        });
        if ui
            .add_enabled(
                self.toolbar_state().can_open_as,
                egui::Button::new(new_archive::platform_case("Open As…")),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::OpenAs, ui.ctx());
            ui.close();
        }
        if ui
            .add_enabled(
                self.toolbar_state().can_reopen,
                egui::Button::new("Revert to Saved"),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::ReopenArchive, ui.ctx());
            ui.close();
        }
        if ui
            .add_enabled(
                self.document.is_some() && idle,
                egui::Button::new(new_archive::platform_case("Close Archive")),
            )
            .clicked()
        {
            self.close(ui.ctx());
            ui.close();
        }
        for (label, target) in relocation::ARCHIVE_FILE_ITEMS {
            if ui
                .add_enabled(self.can_move_archive(), egui::Button::new(label))
                .clicked()
            {
                self.dispatch_command(WorkspaceCommand::MoveArchive(target), ui.ctx());
                ui.close();
            }
        }
        ui.separator();
        let test = if cfg!(windows) {
            "Test archive"
        } else {
            "Test Archive"
        };
        if ui
            .add_enabled(self.toolbar_state().can_test, egui::Button::new(test))
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::TestArchive, ui.ctx());
            ui.close();
        }
        let state = self.toolbar_state();
        for (enabled, label, command) in [
            (
                state.can_repair,
                recovery::repair_title(),
                WorkspaceCommand::RepairArchive,
            ),
            (
                state.can_rebuild_volumes,
                recovery::rebuild_title(),
                WorkspaceCommand::RebuildVolumes,
            ),
        ] {
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                self.dispatch_command(command, ui.ctx());
                ui.close();
            }
        }
        ui.separator();
        ui.menu_button("View", |ui| self.view_menu(ui));
        ui.separator();
        let state = self.toolbar_state();
        for (enabled, label, command) in [
            (
                state.can_filename_encoding,
                "Filename Encoding…",
                WorkspaceCommand::FilenameEncoding,
            ),
            (
                state.can_convert_filenames,
                "Convert Filenames to UTF-8…",
                WorkspaceCommand::ConvertFilenamesToUtf8,
            ),
        ] {
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                self.dispatch_command(command, ui.ctx());
                ui.close();
            }
        }
        let save_shortcut = if cfg!(target_os = "macos") {
            ("⌘S", "⇧⌘S")
        } else {
            ("Ctrl+S", "Ctrl+Shift+S")
        };
        if ui
            .add_enabled(
                state.can_save,
                egui::Button::new("Save").shortcut_text(save_shortcut.0),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::Save, ui.ctx());
            ui.close();
        }
        if ui
            .add_enabled(
                state.can_save_as,
                egui::Button::new("Save As…").shortcut_text(save_shortcut.1),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::SaveAs, ui.ctx());
            ui.close();
        }
        ui.add_enabled_ui(state.can_export_listing, |ui| {
            ui.menu_button("Export Listing", |ui| {
                for (scope, label) in [
                    (ListingScope::Archive, "Full Archive"),
                    (ListingScope::CurrentView, "Current View"),
                    (ListingScope::Selection, "Selection"),
                ] {
                    ui.add_enabled_ui(
                        scope != ListingScope::Selection || state.can_export_listing_selection,
                        |ui| {
                            ui.menu_button(label, |ui| {
                                for (format, label) in
                                    [(ListingFormat::Csv, "CSV…"), (ListingFormat::Text, "Text…")]
                                {
                                    if ui.button(label).clicked() {
                                        self.dispatch_command(
                                            WorkspaceCommand::ExportListing { scope, format },
                                            ui.ctx(),
                                        );
                                        ui.close();
                                    }
                                }
                            });
                        },
                    );
                }
            });
        });
        for (enabled, label, command) in [
            (
                state.can_delete,
                "Delete Selected",
                WorkspaceCommand::DeleteSelected,
            ),
            (
                state.can_rename,
                "Rename…",
                WorkspaceCommand::RenameSelected,
            ),
            (
                state.can_new_folder,
                "New Folder",
                WorkspaceCommand::NewFolder,
            ),
            (state.can_undo, "Undo", WorkspaceCommand::Undo),
            (state.can_redo, "Redo", WorkspaceCommand::Redo),
        ] {
            if !self.offers(&command) {
                continue;
            }
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                self.dispatch_command(command, ui.ctx());
                ui.close();
            }
        }
        ui.separator();
        // Test Archive and Add files… are real items elsewhere in the menus.
        if self.offers(&WorkspaceCommand::ToggleCollectMode) {
            let state = self.toolbar_state();
            let mut collecting = state.collecting;
            let response = ui.add_enabled(
                state.can_toggle_collect,
                egui::Checkbox::new(&mut collecting, "Collect Copied Files"),
            );
            let response = match self.collect_unavailable() {
                Some(reason) => response.on_disabled_hover_text(reason),
                None => response,
            };
            if response.clicked() {
                self.dispatch_command(WorkspaceCommand::ToggleCollectMode, ui.ctx());
                ui.close();
            }
        }
        if self.offers(&WorkspaceCommand::ToggleDirectMode) {
            let state = self.toolbar_state();
            let mut direct = state.direct_mode;
            let response = ui.add_enabled(
                state.can_toggle_direct_mode,
                egui::Checkbox::new(&mut direct, "Direct Mode"),
            );
            let response = match self.direct_mode_unavailable() {
                Some(reason) if !state.direct_mode => response.on_disabled_hover_text(reason),
                _ => response.on_hover_text(direct_mode::EXPLANATION),
            };
            if response.clicked() {
                self.dispatch_command(WorkspaceCommand::ToggleDirectMode, ui.ctx());
                ui.close();
            }
        }
        disabled_action(ui, "Share");
        ui.separator();
        if ui
            .add_enabled(
                self.can_choose_write_limits(),
                egui::Button::new(preferences::ZIP_WRITE_LIMITS),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::ZipWriteLimits, ui.ctx());
            ui.close();
        }
        if ui
            .add_enabled(
                self.can_choose_write_limits(),
                egui::Button::new(preferences::MAC_METADATA),
            )
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::MacMetadata, ui.ctx());
            ui.close();
        }
        if ui
            .add_enabled(self.can_open_settings(), egui::Button::new("Settings…"))
            .clicked()
        {
            self.dispatch_command(WorkspaceCommand::OpenSettings, ui.ctx());
            ui.close();
        }
        ui.menu_button("Advanced", |ui| {
            if ui
                .add_enabled(
                    state.can_open_by_path,
                    egui::Button::new(new_archive::platform_case("Open by Path…")),
                )
                .clicked()
            {
                self.dispatch_command(WorkspaceCommand::OpenByPath, ui.ctx());
                ui.close();
            }
        });
        for (title, command) in [
            ("Activity", WorkspaceCommand::ShowActivity),
            ("Find a Command…", WorkspaceCommand::FindCommand),
        ] {
            if ui.button(new_archive::platform_case(title)).clicked() {
                self.dispatch_command(command, ui.ctx());
                ui.close();
            }
        }
        ui.separator();
        // The Help menu of Windows and the help items of a GNOME primary
        // menu; macOS has its own Help menu in the menu bar.
        ui.menu_button("Help", |ui| {
            for (item, separated) in HelpItem::MENU {
                if !WorkspaceCommand::Help(item).offered_in(self.edition()) {
                    continue;
                }
                if separated {
                    ui.separator();
                }
                if ui
                    .add_enabled(
                        self.help_item_enabled(item),
                        egui::Button::new(item.title()),
                    )
                    .clicked()
                {
                    self.dispatch_command(WorkspaceCommand::Help(item), ui.ctx());
                    ui.close();
                }
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .show_separator_line(!self.windows_workspace)
            .frame(
                egui::Frame::NONE
                    .fill(chrome_color(ui))
                    .inner_margin(if self.windows_workspace {egui::Margin{left:15,right:15,top:5,bottom:6}}else{egui::Margin::symmetric(10,5)}),
            )
            .show(ui, |ui| {
                if self.windows_workspace {
                    let rect=ui.max_rect().expand2(egui::vec2(15.,5.));
                    side_pane::paint_horizontal_hairline(ui, rect.top(), rect.x_range(), false);
                }
                if self.newer_settings_notice_visible() {
                    let now = std::time::Instant::now();
                    let deadline = self.settings_notice_deadline.get_or_insert_with(|| {
                        now + std::time::Duration::from_secs(8)
                    });
                    ui.ctx().request_repaint_after(deadline.saturating_duration_since(now));
                    ui.label(preferences::NEWER_SETTINGS_NOTICE);
                }
                if let Some(error) = &self.error {
                    let label = ui.colored_label(ui.visuals().error_fg_color, error);
                    status_announcement::hide_duplicate(&label);
                }
                if let Some(warning) = self.damage_warning() {
                    ui.colored_label(ui.visuals().error_fg_color, warning);
                }
                if let Some(snapshot) = self.recovered_listing() {
                    // The first notice explains every recovered listing. Keep a
                    // specific early stop visible even with the Inspector hidden.
                    for warning in snapshot.warnings.iter().skip(1) {
                        ui.label(escape_display(warning));
                    }
                }
                if let Some(waiting) = self.system_open_waiting() {
                    ui.label(waiting);
                }
                if self.source_changed {
                    ui.horizontal(|ui| {
                        ui.label(
                            "The archive changed on disk after it was opened. ArcForge did not overwrite it.",
                        );
                        if ui
                            .add_enabled(
                                self.toolbar_state().can_reopen,
                                egui::Button::new("Reopen").small(),
                            )
                            .on_hover_text(
                                "Keep staged changes if the archive's entries are unchanged; otherwise open the current file after a discard decision.",
                            )
                            .clicked()
                        {
                            self.dispatch_command(WorkspaceCommand::ReopenArchive, ui.ctx());
                        }
                    });
                }
                // Bound the row before placing its vertical separators. A bottom panel
                // can offer the remaining window height during layout.
                let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                let layout = egui::Layout::right_to_left(egui::Align::Center);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    // Reserve trailing controls before measuring the status label.
                    let version = format!("ArcForge {VERSION}");
                    let version_width = ui
                        .painter()
                        .layout_no_wrap(
                            version.clone(),
                            egui::TextStyle::Small.resolve(ui.style()),
                            ui.visuals().weak_text_color(),
                        )
                        .size()
                        .x;
                    if !self.windows_workspace && ui.available_width() >= 2.0 * version_width {
                        ui.label(egui::RichText::new(version).small().weak());
                    }
                    if self.extraction_active() && ui.small_button("Progress…").clicked() {
                        self.extraction.open = true;
                    }
                    if matches!(
                        self.extraction.state,
                        ExtractionState::Finished(_) | ExtractionState::Interrupted(_)
                    ) {
                        if ui.small_button("Details…").clicked() {
                            self.extraction.open = true;
                        }
                    } else if !(self.windows_workspace && self.inline_extraction())
                        && let Some(entry) = self.activity.linked(&self.status)
                        && ui
                            .small_button("Details…")
                            .on_hover_text("Show this operation in the activity log.")
                            .clicked()
                    {
                        self.open_activity(Some(entry));
                    }
                    ui.with_layout(
                        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                        |ui| {
                            if self.windows_workspace && self.windows_footer(ui) {
                                return;
                            }
                            self.status_message_row(ui)
                        },
                    );
                });
            });
    }

    fn status_message_row(&mut self, ui: &mut egui::Ui) {
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        self.archive_drag_progress(ui);
        if self.current.is_some() {
            ui.spinner();
            if ui
                .add_enabled(
                    self.toolbar_state().can_cancel,
                    egui::Button::new("Stop").small(),
                )
                .clicked()
            {
                self.cancel();
            }
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_folders.can_cancel() {
            ui.spinner();
            if ui.small_button("Stop").clicked() {
                self.archive_folders.cancel();
            }
        }
        #[cfg(target_os = "macos")]
        self.folder_rows(ui);
        self.post_action_row(ui);
        self.operations_row(ui);
        let mut toggle_changes = false;
        // A separator goes between two items, never after the
        // last one: the status may be empty.
        let mut items = 0_usize;
        let mut separate = |ui: &mut egui::Ui| {
            if items > 0 {
                ui.separator();
            }
            items += 1;
        };
        // macOS says so in the window's subtitle (#103).
        if let Some(collecting) = self.collect_indicator()
            && !cfg!(target_os = "macos")
        {
            separate(ui);
            ui.add(egui::Label::new(appearance::strong(
                ui,
                egui::RichText::new(collecting).small(),
            )));
        }
        // macOS says so in the window's subtitle (#102).
        if self.direct_mode && !cfg!(target_os = "macos") {
            separate(ui);
            ui.add(egui::Label::new(appearance::strong(
                ui,
                egui::RichText::new(direct_mode::ACTIVE).small(),
            )))
            .on_hover_text(direct_mode::EXPLANATION);
        }
        if let Some(document) = &self.document {
            // Counts of changes that rows show open the list of
            // them, as View > Show Staged Changes does.
            for (count, singular, plural, rows) in [
                (
                    document.renamed_count,
                    "rename or move",
                    "renames or moves",
                    true,
                ),
                (document.edits.removed.len(), "deletion", "deletions", false),
                (
                    document.edits.new_folders().len(),
                    "new folder",
                    "new folders",
                    true,
                ),
                (document.edits.files().copied.len(), "copy", "copies", true),
                (
                    document.changes.converted,
                    "UTF-8 conversion",
                    "UTF-8 conversions",
                    false,
                ),
            ] {
                if count != 0 {
                    let text = format!(
                        "{count} pending {}",
                        if count == 1 { singular } else { plural }
                    );
                    separate(ui);
                    if rows {
                        let response = ui
                            .add(
                                egui::Label::new(egui::RichText::new(text).small())
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(if self.show_changes {
                                "Show all items"
                            } else {
                                "Show only the items with staged changes"
                            });
                        toggle_changes |= response.clicked();
                    } else {
                        ui.small(text);
                    }
                }
            }
            if document.edits.archive_comment().is_some() {
                separate(ui);
                ui.small("Comment changed");
            }
        }
        if toggle_changes {
            self.dispatch_command(WorkspaceCommand::ToggleStagedChanges, ui.ctx());
        }
        let selection = self.selection_count();
        if selection > 0 && !self.shows_native_archive_path() {
            separate(ui);
            ui.small(format!("{selection} selected"));
        }
        let preview_status = self.preview_status_line();
        let status = preview_status.as_deref().unwrap_or(&self.status);
        if !status.is_empty() {
            separate(ui);
            let remaining = ui.available_size_before_wrap().x;
            let width = if remaining < ui.spacing().interact_size.x {
                // With a row full of counts, give the message a new line.
                ui.available_width()
            } else {
                remaining
            };
            let size = egui::vec2(width, ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let label = ui
                        .add(egui::Label::new(egui::RichText::new(status).small()).truncate())
                        .on_hover_text(status);
                    if self.error.is_none() {
                        status_announcement::hide_duplicate(&label);
                    }
                },
            );
        }
    }

    fn status_bar_visible(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.has_folder_rows()
            || (self.copy_notice().is_some() && self.native_copy_notice().is_none())
        {
            return true;
        }
        self.archive_drag_writing()
            || !cfg!(target_os = "macos")
            || self.newer_settings_notice_visible()
            || self.recovered_listing().is_some()
            || self.error.is_some()
            || self.system_open.is_some()
            || self.source_changed
            || self.testing.running.is_some()
            || self.post_actions.progress_shown()
            || !self.operations.is_idle()
            // A preview request is deliberately non-blocking and must not
            // make the client area jump when the first click starts it. Show
            // transient progress only for work that actually blocks the
            // archive view; extraction has its own explicit state below.
            || (self.current.is_some() && self.blocks_selection)
            || self.has_unsaved_changes()
            || self.extraction_active()
            || matches!(
                self.extraction.state,
                ExtractionState::Finished(_) | ExtractionState::Interrupted(_)
            )
    }

    fn newer_settings_notice_visible(&self) -> bool {
        self.settings_from_newer_version
            && self
                .settings_notice_deadline
                .is_none_or(|deadline| std::time::Instant::now() < deadline)
    }

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    fn can_begin_archive_drag(&self) -> bool {
        false
    }

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    fn archive_drag_writing(&self) -> bool {
        false
    }

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    fn can_stop_archive_drag(&self) -> bool {
        false
    }

    fn files_search_available(&self) -> bool {
        !self.show_open_path
            && (!self.extraction.open || self.inline_extraction())
            && self.favorite_label_edit.is_none()
    }

    /// The native host calls this after laying out the Files controls.
    pub fn try_focus_native_files_search(
        &mut self,
        context: &egui::Context,
        focus: impl FnOnce() -> bool,
    ) {
        if self.files_search_focus_pending && self.native_files_controls.is_some() && focus() {
            self.files_search_focus_pending = false;
            self.native_files_search_focused = true;
            self.native_text_editing = true;
            context.memory_mut(|memory| {
                if let Some(previous) = memory.focused() {
                    memory.surrender_focus(previous);
                }
            });
            context.request_repaint();
        }
    }

    /// The keyboard goes from the archive's search field to the list, also
    /// when nothing is selected there (#711, #728).
    pub fn leave_search(&mut self, context: &egui::Context) {
        self.files_search_focus_pending = false;
        self.native_stops.forget_overflow();
        self.last_workspace_pane = Some(pane_focus::Pane::Archive);
        self.pane_focus_requested = Some(pane_focus::Pane::Archive);
        context.request_repaint();
    }

    /// Rectangle reserved by Files for the native search and refresh controls.
    pub fn native_files_controls(&self) -> Option<(egui::Rect, &str, bool)> {
        if self.write_limits_dialog.is_some()
            || self.mac_metadata_dialog.is_some()
            || self.reset_settings_dialog.is_some()
            || self.clear_log.is_some()
        {
            return None;
        }
        let bounds = self.native_files_controls?;
        Some((bounds, &self.favorites_query, self.selected_place.is_some()))
    }

    fn list_text_color(&self, ui: &egui::Ui) -> egui::Color32 {
        self.native_workspace_colors
            .as_ref()
            .map_or_else(|| ui.visuals().text_color(), |colors| colors.list_text)
    }

    fn favorites(
        &mut self,
        ui: &mut egui::Ui,
        limits: side_pane::PaneLimits,
        fraction: f32,
    ) -> f32 {
        #[cfg(feature = "native-capture")]
        {
            self.capture_favorites_viewport = None;
            self.capture_favorites_rows.clear();
        }
        let current = self
            .document
            .as_ref()
            .map(|document| document.snapshot.path().to_path_buf());
        let can_open = self.workspace_idle();
        let sidebar = side_pane::SidePane::Favorites;
        // Larger system text can leave less room for a folder name than a
        // narrow pane at normal size. Keep the disclosure and name first.
        let decorated_width = if self.windows_workspace {
            (7.0 * ui.text_style_height(&egui::TextStyle::Body)).max(100.0)
        } else {
            100.0
        };
        let prioritize_names = limits.width(self.sidebar_width) < decorated_width;
        let changed_density = self.favorites_names_only != prioritize_names;
        if changed_density {
            self.favorites_content_width = 0.0;
            self.favorites_names_only = prioritize_names;
        }
        let horizontal_margin = if prioritize_names { 2 } else { 9 };
        let native_footer = cfg!(target_os = "macos") && self.native_toolbar_attached;
        let mut sidebar_margin = egui::Margin::symmetric(horizontal_margin, 9);
        let mut footer_margin = egui::Margin::symmetric(0, 6);
        if native_footer {
            // The pane provides the window-edge inset for the Files controls.
            // A second bottom margin leaves a visibly oversized gutter.
            sidebar_margin.bottom = 7;
            footer_margin.bottom = 0;
        }
        let (width, visibility) = sidebar.show(
            ui,
            limits,
            self.sidebar_width,
            fraction,
            egui::Frame::NONE
                .fill(sidebar_color(ui))
                .inner_margin(sidebar_margin),
            |ui| {
                let pane_rect = ui.max_rect().intersect(ui.clip_rect());
                let compact = ui.available_width() < 5.0 * ICON_BUTTON_WIDTH;
                let footer = egui::Panel::bottom(if compact {
                    "compact_favorites_filter"
                } else {
                    "favorites_filter"
                })
                .frame(
                    egui::Frame::NONE
                        .fill(sidebar_color(ui))
                        .inner_margin(footer_margin),
                );
                let mut add_favorite = false;
                let mut remove_favorite = false;
                let mut rename_favorite = false;
                let mut move_favorite = 0;
                let mut apply_label = false;
                let mut cancel_label = false;
                // When the toolbar would displace recent documents, keep it
                // behind the Files heading. Tab and Search Files reveal it
                // before tab stops are registered. Retain the tools throughout
                // a keyboard visit, text edit, context menu or pin operation.
                let tools_id = ui.make_persistent_id("files-tools");
                let tab_visit = tools_id.with("tab");
                if ui.memory(|m| m.has_focus(pane_focus::Pane::Archive.id())) {
                    ui.data_mut(|d| d.remove::<bool>(tab_visit));
                }
                let collapse_tools = self.windows_workspace
                    && self.document.is_some()
                    && appearance::system_contrast(ui.ctx()).is_none()
                    && !prioritize_names
                    && !self.recent_archives.is_empty()
                    && self.filesystem_error.is_none()
                    && self.favorites_rows.len() <= 6
                    && ui.available_height()
                        < 182.
                            + 33.
                                * (self.favorites_rows.len() + self.recent_archives.len().min(5))
                                    as f32;
                let show_tools = !collapse_tools
                    || self.selected_favorite_index().is_some()
                    || self.favorite_label_edit.is_some()
                    || self.files_search_focus_pending
                    || !self.favorites_query.is_empty()
                    || self.files_scroll_to_cursor
                    || self.native_picker_pending()
                    || ui.memory(|m| {
                        m.has_focus(pane_focus::Pane::Files.id())
                            || m.has_focus(egui::Id::unique("files_search"))
                    })
                    || ui.data(|d| {
                        d.get_temp::<bool>(tools_id).unwrap_or_default()
                            || d.get_temp::<bool>(tab_visit).unwrap_or_default()
                    });
                let tab_pressed = ui.input(|i| i.key_pressed(egui::Key::Tab));
                if collapse_tools && tab_pressed {
                    ui.data_mut(|d| d.insert_temp(tab_visit, true));
                }
                if show_tools || tab_pressed {
                    footer.show(ui, |ui| {
                        if let Some((_, label)) = &mut self.favorite_label_edit {
                            ui.label("Location name");
                            let edit = ui.add(
                                egui::TextEdit::singleline(label)
                                    .text_color_opt(appearance::editor_color(ui))
                                    .font(typography::regular(METRICS.body))
                                    .desired_width(ui.available_width()),
                            );
                            appearance::editor_outline(ui, &edit);
                            if edit.lost_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                            {
                                apply_label = true;
                            }
                            ui.horizontal_wrapped(|ui| {
                                apply_label |= ui.small_button("Save").clicked();
                                cancel_label |= ui.small_button("Cancel").clicked();
                            });
                            return;
                        }
                        if native_footer {
                            let (bounds, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 26.0),
                                egui::Sense::hover(),
                            );
                            // The AppKit controls are outside egui's clip. Place
                            // them only once the slide exposes their full hit area.
                            if ui.clip_rect().contains_rect(bounds) {
                                self.native_files_controls = Some(bounds);
                                if self.reaches_native_stop(ui, NativeControl::FilesSearch, bounds)
                                {
                                    self.files_search_focus_pending = true;
                                }
                                if self.selected_place.is_some() {
                                    self.native_stop(ui, NativeControl::FilesRefresh, bounds);
                                }
                            }
                        } else {
                            let controls = |ui: &mut egui::Ui| {
                                let available =
                                    ui.available_width() - if compact { 0.0 } else { 38.0 };
                                let edit = ui
                                    .add_sized(
                                        [available, 0.0],
                                        egui::TextEdit::singleline(&mut self.favorites_query)
                                            .id(egui::Id::unique("files_search"))
                                            .text_color_opt(appearance::editor_color(ui))
                                            .hint_text(if compact {
                                                "Search"
                                            } else {
                                                "Search Files"
                                            })
                                            .font(typography::regular(METRICS.body))
                                            .desired_width(available),
                                    )
                                    .on_hover_text("Search Files");
                                ui.ctx().accesskit_node_builder(edit.id, |node| {
                                    node.set_label("Search Files");
                                });
                                appearance::editor_outline(ui, &edit);
                                if self.files_search_focus_pending
                                    && ui.clip_rect().contains_rect(edit.rect)
                                {
                                    edit.request_focus();
                                    self.files_search_focus_pending = false;
                                }
                                if edit.changed() {
                                    self.rebuild_favorites_rows();
                                }
                                if edit.has_focus() {
                                    self.focused_search = Some(pane_focus::Pane::Files);
                                }
                                if !compact
                                    && icon_button(
                                        ui,
                                        LineIcon::Refresh,
                                        "Refresh folder",
                                        self.selected_place.is_some(),
                                        false,
                                    )
                                    .clicked()
                                    && let Some(path) = self.selected_place.clone()
                                {
                                    self.refresh_place(path);
                                }
                            };
                            if compact {
                                ui.vertical(controls);
                            } else {
                                ui.horizontal(controls);
                            }
                        }
                        let selected = self.selected_favorite_index();
                        let can_manage = self.workspace_idle() && !self.native_picker_pending();
                        let search = self.native_files_controls;
                        if compact {
                            let actions = files_footer_button(
                                ui,
                                LineIcon::More,
                                "Files actions",
                                can_manage || self.selected_place.is_some(),
                                None,
                                search,
                            );
                            if actions.clicked() {
                                self.open_compact_files_menu(actions.rect.left_bottom());
                            }
                            return;
                        }
                        // A busy window turns all of them off and needs no reason.
                        let needs_pin = (can_manage && selected.is_none())
                            .then_some("Select a pinned folder first.");
                        let action = |ui: &mut egui::Ui, icon, label, enabled| {
                            files_footer_button(ui, icon, label, enabled, needs_pin, search)
                        };
                        let spacing = ui.spacing().item_spacing.x;
                        let compact_spacing = ((ui.available_width() - 5.0 * ICON_BUTTON_WIDTH)
                            / 4.0)
                            .clamp(0.0, spacing);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = compact_spacing;
                            add_favorite |= action(
                                ui,
                                LineIcon::NewFolder,
                                "Pin Folder to Sidebar",
                                can_manage,
                            )
                            .clicked();
                            remove_favorite |= action(
                                ui,
                                LineIcon::Delete,
                                "Unpin Folder",
                                can_manage && selected.is_some(),
                            )
                            .clicked();
                            rename_favorite |= action(
                                ui,
                                LineIcon::Edit,
                                "Rename Pinned Folder",
                                can_manage && selected.is_some(),
                            )
                            .clicked();
                            if action(
                                ui,
                                LineIcon::Up,
                                "Move Location Up",
                                can_manage && selected.is_some_and(|index| index > 0),
                            )
                            .clicked()
                            {
                                move_favorite = -1;
                            }
                            if action(
                                ui,
                                LineIcon::Down,
                                "Move Location Down",
                                can_manage
                                    && selected.is_some_and(|index| {
                                        index + 1 < self.favorite_places.len()
                                    }),
                            )
                            .clicked()
                            {
                                move_favorite = 1;
                            }
                        });
                    });
                }
                if add_favorite {
                    self.request_add_favorite();
                }
                if remove_favorite {
                    self.remove_selected_favorite(ui.ctx());
                }
                if rename_favorite {
                    self.begin_favorite_label_edit();
                }
                if move_favorite != 0 {
                    self.move_selected_favorite(move_favorite, ui.ctx());
                }
                if apply_label {
                    self.apply_favorite_label(ui.ctx());
                }
                if cancel_label {
                    self.favorite_label_edit = None;
                }
                // The folders and archives are one Tab stop after the
                // footer's controls, as a native tree view is (#707).
                self.register_workspace_pane_in(ui, pane_focus::Pane::Files, pane_rect);
                let files_focused =
                    ui.memory(|memory| memory.has_focus(pane_focus::Pane::Files.id()));
                // Before the tree takes its keys: any key brings back the focus
                // ring that a click hides (#725).
                self.files_focused_by_pointer &= files_focused
                    && !ui.input(|input| {
                        input
                            .events
                            .iter()
                            .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
                    });
                if files_focused {
                    self.files_tree_keys(ui.ctx());
                }
                #[cfg(target_os = "macos")]
                if !files_focused {
                    self.files_reader = None;
                }
                // The item the keyboard comes back to may be scrolled out of
                // view, where it has neither a ring nor an accessible row.
                if files_focused && !self.files_had_focus && !self.files_focused_by_pointer {
                    self.files_scroll_to_cursor = true;
                }
                self.files_had_focus = files_focused;
                let keyboard_item = files_focused.then(|| self.files_focus().cloned()).flatten();
                let item_count = self
                    .favorites_rows
                    .iter()
                    .filter(|row| row.is_item())
                    .count();
                let mut focus_item = None;
                let native_titlebar = native_footer && self.native_titlebar_inset > 0.0;
                let heading_start = native_titlebar.then(|| side_pane::next_paint_shape(ui));
                ui.add_space(if self.windows_workspace { 3. } else { 6. });
                if self.windows_workspace {
                    ui.horizontal(|ui| {
                        ui.add_space(8.);
                        let heading = egui::RichText::new("Pinned folders")
                            .font(typography::semibold(13.))
                            .color(quiet_color(ui));
                        if collapse_tools {
                            let button = ui.add(egui::Button::new(heading).frame(false).truncate());
                            let tip = if show_tools {
                                "Hide Files tools"
                            } else {
                                "Show Files tools (Ctrl+Shift+F to search)"
                            };
                            if button.on_hover_text(tip).clicked() {
                                ui.data_mut(|d| {
                                    d.remove::<bool>(tab_visit);
                                    d.insert_temp(tools_id, !show_tools);
                                });
                                ui.ctx().request_discard("Files toolbar visibility");
                            }
                        } else {
                            ui.add(egui::Label::new(heading).truncate());
                        }
                    });
                    if !self.recent_archives.is_empty() {
                        self.windows_recents(ui, self.favorites_rows.len());
                    }
                } else {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Files")
                                .font(typography::regular(METRICS.small))
                                .color(quiet_color(ui)),
                        )
                        .truncate(),
                    );
                }
                if !self.windows_workspace {
                    ui.add_space(8.0);
                }
                if let Some(error) = self.filesystem_error.as_deref().or_else(|| {
                    self.filesystem
                        .as_ref()
                        .and_then(FilesystemBrowser::roots_error)
                }) {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(bounded_display(error))
                                .color(ui.visuals().error_fg_color),
                        )
                        .wrap(),
                    );
                }
                if self
                    .filesystem
                    .as_ref()
                    .is_some_and(FilesystemBrowser::roots_pending)
                {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Loading Files…");
                    });
                }
                let heading_end = native_titlebar.then(|| side_pane::next_paint_shape(ui));
                let mut extract_here = None;
                let mut row_menu = None;
                #[cfg(target_os = "macos")]
                {
                    let pointer = ui.input(|input| input.pointer.hover_pos());
                    if self.menu_open()
                        || self.native_alert_pending()
                        || self.native_picker_pending()
                        || ui.input(|input| {
                            input.key_pressed(egui::Key::Menu)
                                || (input.modifiers.shift && input.key_pressed(egui::Key::F10))
                        })
                    {
                        self.files_hint_suppressed_at = pointer;
                    } else if pointer != self.files_hint_suppressed_at {
                        self.files_hint_suppressed_at = None;
                    }
                }
                let mut toggle = None;
                let mut open = None;
                let mut refresh = None;
                let mut load_more = None;
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_style = cfg!(target_os = "macos").then(|| {
                    side_pane::macos_pane_scroll_style(
                        ui,
                        self.native_pane_scrollbars_always_visible,
                    )
                });
                let scroll = egui::ScrollArea::both()
                    .id_salt("filesystem_favorites")
                    .min_scrolled_height(0.0);
                let scroll = if changed_density && prioritize_names {
                    scroll.horizontal_scroll_offset(0.0)
                } else {
                    scroll
                };
                #[cfg(feature = "native-capture")]
                let scroll = match self.capture_favorites_offset.take() {
                    Some(offset) => scroll.vertical_scroll_offset(offset),
                    None => scroll,
                };
                let layout_right = ui.max_rect().right();
                let mut tree = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("files tree")
                        .accessibility_parent(pane_focus::Pane::Files.id()),
                );
                if item_count > 0 {
                    ui.ctx()
                        .accesskit_node_builder(pane_focus::Pane::Files.id(), |node| {
                            node.set_role(egui::accesskit::Role::Tree);
                            // Readers count the shown items of every level, as
                            // in the archive's outline (#698).
                            node.set_size_of_set(item_count);
                        });
                    // Not over the controls below the rows (#738).
                    accessible_bounds::set(
                        &tree,
                        pane_focus::Pane::Files.id(),
                        tree.max_rect().intersect(tree.clip_rect()),
                    );
                }
                let sidebar_row = if self.windows_workspace {
                    // Expanded directory listings use the denser Explorer
                    // spacing. Never compress enlarged text to make it fit.
                    let preferred =
                        if self.favorites_rows.len() > 9 && !self.expanded_places.is_empty() {
                            METRICS.sidebar_row.min(28.)
                        } else {
                            METRICS.sidebar_row
                        };
                    preferred.max(tree.text_style_height(&egui::TextStyle::Body) + 6.0)
                } else {
                    METRICS.sidebar_row
                };
                side_pane::show_files_rows(
                    scroll,
                    &mut tree,
                    sidebar_row,
                    self.favorites_rows.len(),
                    native_titlebar,
                    |ui, range, input_clip, scroll_edge| {
                        if let Some(style) = row_style {
                            ui.set_style(style);
                        }
                        #[cfg(feature = "native-capture")]
                        {
                            self.capture_favorites_viewport = Some(input_clip);
                        }
                        // The slide clips the full-width row without reflowing its label.
                        let row_viewport_right = if fraction < 1.0 {
                            layout_right
                        } else {
                            ui.clip_rect().right()
                        };
                        // Shape only the virtualized rows. Keep the widest known
                        // row so vertical scrolling cannot pull the horizontal
                        // position back when a long name leaves the viewport.
                        for row in &self.favorites_rows[range.clone()] {
                            let open_here = matches!(row.kind, FavoritesRowKind::Archive)
                                && current.as_ref() == Some(&row.path);
                            self.favorites_content_width = self
                                .favorites_content_width
                                .max(favorites_row_width(ui, row, prioritize_names, open_here));
                        }
                        let selected_item = self.files_selected_index();
                        let content_width = self.favorites_content_width.max(ui.available_width());
                        if std::mem::take(&mut self.files_scroll_to_cursor)
                            && let Some(cursor) = self.files_focus_index()
                        {
                            // Rows are virtualized, so the keyboard's item may
                            // not be laid out; its place follows from its index.
                            let top = ui.cursor().top()
                                + (cursor as f32 - range.start as f32) * sidebar_row;
                            ui.scroll_to_rect(
                                egui::Rect::from_min_size(
                                    egui::pos2(ui.cursor().left(), top),
                                    egui::vec2(1.0, sidebar_row),
                                ),
                                None,
                            );
                        }
                        let mut position = self.favorites_rows[..range.start]
                            .iter()
                            .filter(|row| row.is_item())
                            .count();
                        for index in range {
                            let row = &self.favorites_rows[index];
                            if matches!(row.kind, FavoritesRowKind::LoadMore) {
                                let (_, rect) =
                                    ui.allocate_space(egui::vec2(content_width, sidebar_row));
                                if (scroll_edge.is_none() || rect.bottom() > input_clip.top())
                                    && load_more.is_none()
                                    && self
                                        .filesystem
                                        .as_ref()
                                        .is_some_and(|browser| !browser.pending(&row.path))
                                {
                                    load_more = Some(row.path.clone());
                                }
                                continue;
                            }
                            let (_, rect) =
                                ui.allocate_space(egui::vec2(content_width, sidebar_row));
                            let edge = scroll_edge
                                .as_ref()
                                .filter(|edge| rect.top() < edge.end && rect.bottom() > edge.start);
                            let paint_start = edge.map(|_| side_pane::next_paint_shape(ui));
                            // Scroll virtualization and an arriving directory scan can move
                            // a row. Its keyboard focus follows the path, not its index.
                            let id = ui.make_persistent_id((
                                row.root_id,
                                &row.path,
                                row.depth,
                                std::mem::discriminant(&row.kind),
                            ));
                            let input_bounds = rect.intersect(input_clip);
                            // A row takes clicks; the pane takes Tab (#707).
                            let response = if scroll_edge.is_some() {
                                input_bounds
                                    .is_positive()
                                    .then(|| ui.interact(input_bounds, id, egui::Sense::CLICK))
                            } else {
                                Some(ui.interact(rect, id, egui::Sense::CLICK))
                            };
                            let keyboard_row = keyboard_item
                                .as_ref()
                                .is_some_and(|cursor| row.is_at(cursor));
                            #[cfg(feature = "native-capture")]
                            if response.is_some()
                                && matches!(
                                    row.kind,
                                    FavoritesRowKind::Directory { .. } | FavoritesRowKind::Archive
                                )
                            {
                                self.capture_favorites_rows.push((row.path.clone(), rect));
                            }
                            let selected = selected_item == Some(index);
                            // The archive in this window has a bolder name.
                            let open_here = matches!(row.kind, FavoritesRowKind::Archive)
                                && current.as_ref() == Some(&row.path);
                            let name_font = if open_here {
                                typography::semibold(METRICS.body)
                            } else {
                                typography::regular(METRICS.body)
                            };
                            if selected
                                && (!self.windows_workspace
                                    || files_focused
                                    || self.document.is_none()
                                    || self.favorite_index(&row.path).is_some()
                                    || appearance::system_contrast(ui.ctx()).is_some())
                            {
                                ui.painter()
                                    .rect_filled(rect, 6, sidebar_selection_color(ui));
                            }
                            let left = rect.left() + favorites_indent(row.depth, prioritize_names);
                            let icon_size = METRICS.sidebar_icon;
                            // A flat list saves the tree gutter. As soon as the
                            // tree has focus or is expanded, leave the chevrons
                            // clear of the row outline and the folder icons.
                            let root_location = self.windows_workspace
                                && !files_focused
                                && self.expanded_places.is_empty()
                                && row.depth == 0
                                && !prioritize_names
                                && appearance::system_contrast(ui.ctx()).is_none();
                            let icon_left =
                                left + if root_location { 7. } else { DISCLOSURE_WIDTH };
                            // Deep folders may widen the scrollable content, but
                            // counts belong to the visible row's trailing edge.
                            let trailing_inset = if prioritize_names { 2.0 } else { 6.0 };
                            let row_right = rect.right().min(row_viewport_right) - trailing_inset;
                            let mut label_right = row_right;
                            let enabled = !self.native_picker_pending()
                                && (!matches!(row.kind, FavoritesRowKind::Archive) || can_open);
                            let contrast = appearance::system_contrast(ui.ctx());
                            let focus_rect = input_bounds.shrink(1.0);
                            if enabled
                                && keyboard_row
                                && !self.files_focused_by_pointer
                                && focus_rect.is_positive()
                            {
                                let color = contrast.map_or_else(selection_color, |colors| {
                                    if selected {
                                        colors.selected_text
                                    } else {
                                        colors.window_text
                                    }
                                });
                                ui.painter().rect_stroke(
                                    focus_rect,
                                    5,
                                    egui::Stroke::new(1.0, color),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let color = if let Some(colors) = contrast {
                                if selected {
                                    colors.selected_text
                                } else if !enabled {
                                    colors.disabled_text
                                } else {
                                    colors.window_text
                                }
                            } else if matches!(row.kind, FavoritesRowKind::Notice) || !enabled {
                                quiet_color(ui)
                            } else {
                                self.list_text_color(ui)
                            };
                            let icon_rect = egui::Rect::from_min_size(
                                egui::pos2(icon_left, rect.center().y - icon_size / 2.0),
                                egui::vec2(icon_size, icon_size),
                            );
                            match row.kind {
                                FavoritesRowKind::Directory { expanded, count } => {
                                    if !root_location
                                        || expanded
                                        || files_focused
                                        || ui.rect_contains_pointer(rect)
                                    {
                                        paint_disclosure(
                                            ui.painter(),
                                            egui::Rect::from_center_size(
                                                egui::pos2(
                                                    if root_location {
                                                        left + 4.
                                                    } else {
                                                        left + DISCLOSURE_WIDTH / 2.0
                                                    },
                                                    rect.center().y,
                                                ),
                                                egui::vec2(DISCLOSURE_WIDTH, DISCLOSURE_WIDTH),
                                            ),
                                            expanded,
                                            self.native_workspace_colors
                                                .as_ref()
                                                .map_or(color, |colors| colors.disclosure),
                                            self.native_disclosure_icons.as_ref(),
                                        );
                                    }
                                    let known_location = !prioritize_names
                                        && self.windows_workspace
                                        && row.depth == 0
                                        && contrast.is_none()
                                        && self.favorite_index(&row.path).is_none()
                                        && windows_workspace::location_icon(
                                            ui, icon_rect, &row.label,
                                        );
                                    if !prioritize_names && !known_location {
                                        paint_file_type_icon(
                                            &mut self.file_icons,
                                            ui,
                                            icon_rect,
                                            None,
                                            Some(&row.path),
                                            false,
                                            color,
                                        );
                                    }
                                    if self.show_file_archive_counts
                                        && (!self.windows_workspace || count != Some(0))
                                        && !prioritize_names
                                        && row.status.is_none()
                                        && let Some((count, badge_size)) = count
                                            .map(|n| (n, favorites_badge_size(ui, n)))
                                            .filter(|(_, size)| {
                                                icon_left + icon_size + LABEL_GAP
                                                    < row_right - size.x
                                            })
                                    {
                                        let badge = egui::Rect::from_min_size(
                                            egui::pos2(
                                                row_right - badge_size.x,
                                                (rect.center().y - badge_size.y / 2.0).round(),
                                            ),
                                            badge_size,
                                        );
                                        ui.painter().rect_filled(
                                            badge,
                                            badge_size.y / 2.0,
                                            contrast.map_or(
                                                egui::Color32::from_rgb(166, 184, 210),
                                                |colors| colors.control,
                                            ),
                                        );
                                        ui.painter().text(
                                            badge.center(),
                                            egui::Align2::CENTER_CENTER,
                                            count.to_string(),
                                            typography::semibold(METRICS.small),
                                            contrast.map_or(egui::Color32::WHITE, |colors| {
                                                colors.control_text
                                            }),
                                        );
                                        label_right = badge.left() - 3.0;
                                    }
                                    if !prioritize_names && let Some(status) = &row.status {
                                        let clip = rect.intersect(ui.clip_rect());
                                        let status_right = row_right.min(clip.right());
                                        let name_left = (icon_rect.right() + CELL_HORIZONTAL_INSET)
                                            .max(clip.left());
                                        // The name comes first, and the status gets the rest of
                                        // the visible row. The tooltip has both in full.
                                        let name_width = ui.fonts_mut(|fonts| {
                                            fonts
                                                .layout_no_wrap(
                                                    favorites_display_label(row),
                                                    typography::regular(METRICS.body),
                                                    color,
                                                )
                                                .size()
                                                .x
                                        });
                                        let status_max_width = status_right
                                            - name_left
                                            - name_width.ceil()
                                            - STATUS_GAP;
                                        if status_max_width >= 2.0 * METRICS.small {
                                            let status_color = if contrast.is_some() {
                                                color
                                            } else {
                                                quiet_color(ui)
                                            };
                                            let mut job = egui::text::LayoutJob::simple_singleline(
                                                bounded_display(status),
                                                typography::regular(METRICS.small),
                                                status_color,
                                            );
                                            job.wrap.max_width = status_max_width;
                                            job.wrap.max_rows = 1;
                                            job.wrap.break_anywhere = true;
                                            let galley = ui.painter().layout_job(job);
                                            let position = egui::pos2(
                                                status_right - galley.size().x,
                                                rect.center().y - galley.size().y / 2.0,
                                            );
                                            ui.painter().with_clip_rect(clip).galley(
                                                position,
                                                galley,
                                                status_color,
                                            );
                                            // The name's cell has an inset at this end too.
                                            label_right =
                                                position.x - STATUS_GAP + CELL_HORIZONTAL_INSET;
                                        }
                                    }
                                }
                                FavoritesRowKind::Archive if !prioritize_names => {
                                    let name = row.path.file_name().map(OsStr::to_string_lossy);
                                    paint_file_type_icon(
                                        &mut self.file_icons,
                                        ui,
                                        icon_rect,
                                        Some(name.as_deref().unwrap_or(&row.label)),
                                        Some(&row.path),
                                        false,
                                        color,
                                    );
                                }
                                FavoritesRowKind::Archive
                                | FavoritesRowKind::Notice
                                | FavoritesRowKind::LoadMore => {}
                            }
                            let label_left = if prioritize_names {
                                if matches!(row.kind, FavoritesRowKind::Directory { .. }) {
                                    icon_left
                                } else {
                                    left + 2.0
                                }
                            } else if matches!(row.kind, FavoritesRowKind::Notice) {
                                icon_left
                            } else {
                                icon_left + icon_size + if root_location { 4. } else { 0. }
                            };
                            let text_rect = egui::Rect::from_min_max(
                                egui::pos2(label_left, rect.top()),
                                egui::pos2(label_right.max(label_left), rect.bottom()),
                            );
                            let label = favorites_display_label(row);
                            if cfg!(target_os = "macos") {
                                let inset = if prioritize_names {
                                    0.0
                                } else {
                                    CELL_HORIZONTAL_INSET
                                };
                                paint_sidebar_name(
                                    ui,
                                    text_rect.shrink2(egui::vec2(inset, 0.0)),
                                    &label,
                                    name_font,
                                    color,
                                );
                            } else if prioritize_names {
                                let mut job = egui::text::LayoutJob::simple_singleline(
                                    label.to_string(),
                                    name_font,
                                    color,
                                );
                                job.wrap.max_width = text_rect.width();
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                let galley = ui.painter().layout_job(job);
                                let position = text_rect.left_center()
                                    - egui::vec2(0.0, galley.size().y / 2.0);
                                ui.painter()
                                    .with_clip_rect(text_rect.intersect(ui.clip_rect()))
                                    .galley(position, galley, color);
                            } else {
                                // The sidebar's width moves as the pane opens and
                                // closes. An ellipsis cut again on every frame
                                // would flicker, so the text is clipped, as in
                                // Explorer's navigation pane.
                                let rect =
                                    text_rect.shrink2(egui::vec2(CELL_HORIZONTAL_INSET, 0.0));
                                ui.painter()
                                    .with_clip_rect(rect.intersect(ui.clip_rect()))
                                    .text(
                                        rect.left_center(),
                                        egui::Align2::LEFT_CENTER,
                                        label.as_str(),
                                        name_font,
                                        color,
                                    );
                            }
                            if let Some((edge, start)) = edge.zip(paint_start) {
                                side_pane::fade_scroll_edge(ui, start, edge.clone());
                            }
                            let Some(response) = response else {
                                position += usize::from(row.is_item());
                                continue;
                            };
                            if !row.is_item() {
                                // Refresh Folder in the folder's menu does what
                                // a click here does.
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Label,
                                        enabled,
                                        label.as_str(),
                                    )
                                });
                                ui.ctx().accesskit_node_builder(response.id, |node| {
                                    node.remove_action(egui::accesskit::Action::Click);
                                });
                            } else {
                                use egui::accesskit::Action;
                                // Folders and archives are the items of a tree,
                                // as in File Explorer's navigation pane and the
                                // GTK and AppKit sidebars (#707).
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TreeItem,
                                        enabled,
                                        label.as_str(),
                                    )
                                });
                                let expanded = match row.kind {
                                    FavoritesRowKind::Directory { expanded, .. } => Some(expanded),
                                    _ => None,
                                };
                                ui.ctx().accesskit_node_builder(response.id, |node| {
                                    // AppKit turns a reader's selection into a
                                    // click, which would open an archive or a
                                    // folder as VoiceOver moves.
                                    if !cfg!(target_os = "macos") {
                                        node.set_selected(selected);
                                    }
                                    node.set_level(row.depth);
                                    node.set_position_in_set(position);
                                    node.add_action(Action::Focus);
                                    if open_here {
                                        node.set_description("Open in this window");
                                    }
                                    if let Some(expanded) = expanded {
                                        // The pinned AT-SPI bridge does not export the
                                        // expanded state.
                                        #[cfg(target_os = "linux")]
                                        node.set_description(if expanded {
                                            "Expanded"
                                        } else {
                                            "Collapsed"
                                        });
                                        node.set_expanded(expanded);
                                        // As in the archive's outline (#739).
                                        #[cfg(target_os = "macos")]
                                        if expanded {
                                            let enclosed = self.favorites_rows[index + 1..]
                                                .iter()
                                                .take_while(|child| child.depth > row.depth)
                                                .filter(|child| {
                                                    child.depth == row.depth + 1 && child.is_item()
                                                })
                                                .count();
                                            node.set_size_of_set(enclosed);
                                        }
                                        node.add_action(if expanded {
                                            Action::Collapse
                                        } else {
                                            Action::Expand
                                        });
                                    }
                                });
                                position += 1;
                                if keyboard_row {
                                    let item = response.id.accesskit_id();
                                    ui.ctx().accesskit_node_builder(
                                        pane_focus::Pane::Files.id(),
                                        |node| node.set_active_descendant(item),
                                    );
                                }
                                let (focus, disclose) = ui.input(|input| {
                                    (
                                        input.has_accesskit_action_request(
                                            response.id,
                                            Action::Focus,
                                        ),
                                        expanded.is_some_and(|expanded| {
                                            input.has_accesskit_action_request(
                                                response.id,
                                                if expanded {
                                                    Action::Collapse
                                                } else {
                                                    Action::Expand
                                                },
                                            )
                                        }),
                                    )
                                });
                                if focus {
                                    focus_item = Some((index, true));
                                }
                                if disclose && enabled {
                                    toggle = Some(index);
                                }
                            }
                            let tip = if let Some(status) = &row.status {
                                format!(
                                    "{}\n{}",
                                    native_path::display(&row.path),
                                    bounded_display(status)
                                )
                            } else {
                                match row.kind {
                                    FavoritesRowKind::Directory {
                                        count: Some(count), ..
                                    } => {
                                        format!(
                                            "{}\n{} in this folder",
                                            native_path::display(&row.path),
                                            counted(count as u64, "archive", "archives")
                                        )
                                    }
                                    FavoritesRowKind::Directory { count: None, .. }
                                        if self.filesystem.as_ref().is_some_and(|browser| {
                                            browser
                                                .listing(&row.path)
                                                .is_some_and(|listing| listing.truncated)
                                                && !browser.can_load_more(&row.path)
                                        }) =>
                                    {
                                        format!(
                                            "{}\nFolder listing is incomplete.",
                                            native_path::display(&row.path)
                                        )
                                    }
                                    FavoritesRowKind::Notice | FavoritesRowKind::LoadMore => {
                                        format!(
                                            "{}\nClick to refresh this folder.",
                                            escape_display(&row.label)
                                        )
                                    }
                                    _ => native_path::display(&row.path),
                                }
                            };
                            if self.windows_workspace
                                && !self.extraction.open
                                && matches!(row.kind, FavoritesRowKind::Directory { .. })
                                && let Some(payload) =
                                    response.dnd_hover_payload::<moving::MovePayload>()
                                && payload.matches_selection(self)
                                && self.primary_extraction().enabled
                                && response.contains_pointer()
                            {
                                ui.painter().rect_stroke(
                                    input_bounds,
                                    4.,
                                    ui.visuals().selection.stroke,
                                    egui::StrokeKind::Inside,
                                );
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
                                if response
                                    .dnd_release_payload::<moving::MovePayload>()
                                    .is_some()
                                {
                                    extract_here = Some(row.path.clone());
                                }
                            }
                            let (context_click, control_release) =
                                row_menu::row_context_click(&response);
                            if matches!(
                                row.kind,
                                FavoritesRowKind::Archive | FavoritesRowKind::Directory { .. }
                            ) {
                                if context_click
                                    && self.workspace_idle()
                                    && !self.native_picker_pending()
                                {
                                    let anchor = ui
                                        .ctx()
                                        .pointer_interact_pos()
                                        .unwrap_or(response.rect.left_bottom());
                                    row_menu = Some((row.clone(), anchor, None));
                                } else if enabled
                                    && keyboard_row
                                    && focus_rect.is_positive()
                                    && self.keyboard_context_menu_pressed(ui.ctx())
                                {
                                    row_menu = Some((
                                        row.clone(),
                                        focus_rect.left_bottom(),
                                        Some(pane_focus::Pane::Files.id()),
                                    ));
                                }
                            }
                            // A menu starts on the press. Suppress the hint on
                            // that frame too, before handing tracking to AppKit.
                            #[cfg(target_os = "macos")]
                            let hide_hint = {
                                if row_menu.is_some() {
                                    self.files_hint_suppressed_at =
                                        ui.input(|input| input.pointer.hover_pos());
                                }
                                self.files_hint_suppressed_at.is_some()
                            };
                            #[cfg(not(target_os = "macos"))]
                            let hide_hint = false;
                            let response = if hide_hint {
                                response
                            } else if row.is_item() {
                                response.on_hover_text(tip)
                            } else {
                                // The hint is for the pointer. A reader finds no
                                // action here, so it does not get the hint (#729).
                                response.on_hover_ui(|ui| {
                                    ui.set_max_width(ui.spacing().tooltip_width);
                                    ui.label(tip);
                                })
                            };
                            if response.clicked()
                                && enabled
                                && !context_click
                                && !control_release
                                && !self.drawn_menu_open()
                                && row_menu.is_none()
                            {
                                if row.is_item() {
                                    focus_item = Some((index, false));
                                }
                                match row.kind {
                                    FavoritesRowKind::Directory { .. } => toggle = Some(index),
                                    FavoritesRowKind::Archive => open = Some(row.path.clone()),
                                    FavoritesRowKind::Notice | FavoritesRowKind::LoadMore => {
                                        refresh = Some(row.path.clone())
                                    }
                                }
                            }
                        }
                    },
                );
                if let Some(path) = extract_here {
                    self.review_at_place(path);
                }
                if let Some((start, end)) = heading_start.zip(heading_end) {
                    side_pane::raise_files_heading(ui, start, end);
                }
                // A click or a screen reader's focus moves the keyboard to
                // the item, and the pane takes the focus, as a tree does.
                if let Some((index, reader)) = focus_item {
                    self.files_focused_by_pointer = ui.input(|input| input.pointer.any_click());
                    if reader {
                        self.focus_files_item(index);
                    } else {
                        self.select_files_item(index);
                    }
                    self.focus_pane_from_row(pane_focus::Pane::Files, ui.ctx());
                }
                if let Some((row, anchor, focus)) = row_menu {
                    self.open_files_context_menu(row, anchor, ui.ctx(), focus);
                }
                if let Some(index) = toggle {
                    self.select_files_item(index);
                    self.toggle_place(self.favorites_rows[index].path.clone());
                }
                if let Some(path) = refresh {
                    self.refresh_place(path);
                } else if let Some(path) = load_more
                    && self
                        .filesystem
                        .as_mut()
                        .is_some_and(|browser| browser.load_more(path))
                {
                    ui.ctx().request_repaint();
                }
                if let Some(path) = open {
                    self.open_files_archive(path, ui.ctx());
                }
            },
        );
        self.sidebar_width = width;
        if let Some(visible) = visibility {
            self.show_sidebar = visible;
        }
        if visibility == Some(true) {
            1.0
        } else {
            fraction
        }
    }

    fn open_files_archive(&mut self, path: PathBuf, context: &egui::Context) {
        if !self.workspace_idle() {
            // The sidebar is not dimmed while an entry opens as an archive.
            self.refuse_during_nested_open();
            return;
        }
        if self
            .files_cursor
            .as_ref()
            .is_none_or(|cursor| cursor.path != path)
        {
            let item = self
                .favorites_rows
                .iter()
                .position(|row| matches!(row.kind, FavoritesRowKind::Archive) && row.path == path);
            if let Some(item) = item {
                self.select_files_item(item);
            } else if let Some(folder) = path.parent() {
                self.select_files_folder(folder.to_path_buf());
            }
        }
        if self
            .document
            .as_ref()
            .is_some_and(|doc| doc.snapshot.path() == path)
        {
            self.clear_selection();
            self.show_inspector = true;
        } else {
            self.open(path, context);
        }
    }

    fn history_input_available(&self, context: &egui::Context) -> bool {
        self.workspace_idle()
            && !self.native_picker_pending()
            && !self.blocks_selection
            && self.inline_rename.is_none()
            && !self.show_open_path
            && !self.forms_block_workspace(context)
            && (!self.extraction.open || self.inline_extraction())
            && !self.drawn_menu_open()
            && !egui::Popup::is_any_open(context)
            && !self.preview_window_focused(context)
    }

    /// Handle history input from hardware buttons or the native window shell.
    pub fn navigate_with_pointer_history(&mut self, back: bool, context: &egui::Context) {
        if self.history_input_available(context) {
            let command = if back {
                WorkspaceCommand::GoBack
            } else {
                WorkspaceCommand::GoForward
            };
            self.dispatch_command(command, context);
        }
    }

    fn archive_line_height(&self, ui: &egui::Ui) -> f32 {
        if self.windows_workspace {
            (ui.text_style_height(&egui::TextStyle::Body) + 6.0).max(27.0)
        } else {
            27.0
        }
    }

    fn navigation_bar(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        const ACTION_DIVIDER_WIDTH: f32 = 6.0;
        let row_height = self.archive_line_height(ui);
        // Two history buttons, the root and folder ellipses, and their gaps.
        const MINIMUM_BREADCRUMB_WIDTH: f32 = 122.0;
        #[cfg(not(target_os = "macos"))]
        let view = entry_views::caption(self.view_mode);
        #[cfg(target_os = "macos")]
        let view = entry_views::caption(self.applied_view_mode);
        let gap = ui.spacing().item_spacing.x;
        let mut trailing_width = navigation_text_width(ui, view);
        let mut show_filter_caption = false;
        if self.applied_show_changes {
            trailing_width +=
                navigation_text_width(ui, "Show All") + ACTION_DIVIDER_WIDTH + gap * 2.0;
            show_filter_caption = ui.available_width() - trailing_width >= 270.0;
            if show_filter_caption {
                trailing_width += navigation_text_width(ui, "Only staged changes") + gap;
            }
        }
        let breadcrumb_width = ui.available_width() - trailing_width - gap;
        let separate_rows = breadcrumb_width < MINIMUM_BREADCRUMB_WIDTH;
        if separate_rows {
            // Both panes can leave very little width at the smallest window
            // size. Keep the root target usable by giving it its own line.
            ui.horizontal(|ui| {
                ui.set_height(row_height);
                self.navigation_breadcrumbs(ui, document);
            });
        }
        let show_all = ui
            .horizontal(|ui| {
                if !separate_rows {
                    ui.set_height(row_height);
                    // Reserve the trailing controls' width while laying out
                    // the navigation first for left-to-right Tab order.
                    let (_, bounds) = ui.allocate_space(egui::vec2(breadcrumb_width, row_height));
                    let mut breadcrumbs = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
                    breadcrumbs.set_clip_rect(ui.clip_rect().intersect(bounds));
                    self.navigation_breadcrumbs(&mut breadcrumbs, document);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(view);
                    if !self.applied_show_changes {
                        return false;
                    }
                    ui.add(egui::Separator::default().spacing(ACTION_DIVIDER_WIDTH));
                    let show_all = ui
                        .link("Show All")
                        .on_hover_text("Only staged changes are shown. Show every item again.")
                        .clicked();
                    if show_filter_caption {
                        ui.weak("Only staged changes");
                    }
                    show_all
                })
                .inner
            })
            .inner;
        if show_all {
            self.dispatch_command(WorkspaceCommand::ToggleStagedChanges, ui.ctx());
        }
    }

    fn navigation_breadcrumbs(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        if ui.available_width() < 180.0 {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding.x = 4.0;
        }
        let name = level_label(&document.snapshot);
        for (back, icon, label) in [
            (true, LineIcon::Back, "Back"),
            (false, LineIcon::Forward, "Forward"),
        ] {
            let button = icon_button(
                ui,
                icon,
                label,
                self.can_step(back) && self.workspace_idle(),
                false,
            );
            if button.clicked() {
                self.step_history(back, ui.ctx());
            } else {
                self.windows_history_menu(&button, back, &name, &document.snapshot);
            }
        }
        ui.separator();
        let root = ui
            .scope(|ui| {
                if let Some(folder) = self.folder.as_deref() {
                    let folder_width =
                        navigation_text_width(ui, &bounded_display(folder.trim_end_matches('/')))
                            + navigation_text_width(ui, "/")
                            + ui.spacing().item_spacing.x * 2.0;
                    let available = ui.available_width();
                    ui.set_max_width(available - folder_width.min(available * 0.5));
                }
                // It leads to the root as Back leads back: not while a
                // file operation, such as the copy of an entry opening as
                // an archive, holds the window (#54).
                ui.add_enabled(
                    self.workspace_idle(),
                    egui::Button::new(&name).frame(false).truncate(),
                )
            })
            .inner
            .on_hover_text(name);
        if root.clicked() {
            self.navigate(None, ui.ctx());
        }
        // The navigation bar is a drop target, as in BetterZip: the
        // archive name for the root and the open folder for itself.
        let mut dropped = self.folder_drop(ui, &root, "");
        if let Some(folder) = self.folder.clone() {
            ui.weak("/");
            let label = ui
                .add(
                    egui::Label::new(bounded_display(folder.trim_end_matches('/')))
                        .truncate()
                        .sense(egui::Sense::hover()),
                )
                .on_hover_text(escape_display(&folder));
            dropped = dropped.or_else(|| self.folder_drop(ui, &label, &folder));
        }
        if let Some((payload, folder)) = dropped {
            self.drop_payload(payload, folder, moving::copy_modifier(ui.ctx()), ui.ctx());
        }
    }

    const MAX_DISPLAYED_ARCHIVE_FOLDERS: usize = 64;

    fn archive_path_focus(&self) -> (Option<&str>, Option<&str>) {
        if self.selection_count() == 1 {
            if let Some(folder) = self.selected_folders.first() {
                return (Some(folder), None);
            }
            let path = self
                .selected_staged
                .first()
                .map(String::as_str)
                .or_else(|| {
                    self.document
                        .as_ref()?
                        .entry(*self.selected_entries.first()?)
                        .map(|entry| entry.name.display.as_str())
                });
            if let Some(path) = path {
                return match path.rsplit_once('/') {
                    Some((folder, file)) => (Some(folder), Some(file)),
                    None => (None, Some(path)),
                };
            }
        }
        (self.folder.as_deref(), None)
    }

    /// The archive root, folder components and, when selected, the file.
    /// No component is a filesystem URL.
    /// An archive inside another lists the levels behind it first: the
    /// file, the folders that hold the next archive, that archive, down to
    /// the focused folder (#54).
    pub fn native_archive_path(
        &self,
    ) -> Option<(egui::Rect, Vec<ArchivePathLevel>, Option<String>)> {
        let bounds = self.native_archive_path_bounds?;
        let (items, leaf) = self.path_items(Self::MAX_DISPLAYED_ARCHIVE_FOLDERS)?;
        let parts = items
            .into_iter()
            .map(|item| {
                if item.folder.is_some() {
                    ArchivePathLevel::Folder(item.label)
                } else {
                    ArchivePathLevel::Archive(item.label)
                }
            })
            .collect();
        Some((bounds, parts, leaf))
    }

    /// Selection next to the Mac path control. Never scan an unbounded
    /// selection during layout. Large ranges and rows without a trustworthy
    /// recorded size still get their exact count.
    #[cfg(target_os = "macos")]
    pub fn native_archive_selection(&self) -> Option<(usize, Option<String>)> {
        if let Some(drag) = &self.marquee {
            return drag.path_bar_selection.clone();
        }
        self.current_selection_summary()
    }

    #[cfg(target_os = "macos")]
    fn current_selection_summary(&self) -> Option<(usize, Option<String>)> {
        let document = self.document.as_ref()?;
        let count = self.selection_count();
        if count == 0 {
            return None;
        }
        let size = if count <= Self::MAX_SELECTION_SUMMARY {
            document
                .selected_bytes(
                    &self.selected_entries,
                    &self.selected_folders,
                    &self.selected_staged,
                )
                .map(format_bytes)
        } else {
            None
        };
        Some((count, size))
    }

    /// The same premultiplied RGBA icon as in the file list, when ready.
    /// No name means a folder. A supplied name contributes only its suffix.
    #[cfg(target_os = "macos")]
    pub fn native_path_artwork(&mut self, name: Option<&str>) -> Option<Arc<[u8]>> {
        self.file_icons.as_mut()?.path_artwork(name)
    }

    pub fn open_archive_path_level(&mut self, level: usize, context: &egui::Context) {
        if self.native_archive_path_bounds.is_none() {
            return;
        }
        // The final path item may be a file, with no folder to navigate to.
        let Some(item) = self
            .path_items(Self::MAX_DISPLAYED_ARCHIVE_FOLDERS)
            .and_then(|(items, _)| items.into_iter().nth(level))
        else {
            return;
        };
        #[cfg(target_os = "macos")]
        let before = (self.levels.depth(), self.folder.clone());
        self.go_to_path(item.depth, item.folder, context);
        #[cfg(target_os = "macos")]
        if self.levels.depth() != before.0 || self.folder != before.1 {
            // Return keyboard navigation to the archive after using NSPathControl.
            self.focus_pane_from_row(pane_focus::Pane::Archive, context);
        }
    }

    fn portable_archive_path(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        let (folder, leaf) = self.archive_path_focus();
        let focus_id = ui.make_persistent_id("archive_path_focus");
        let focus = focus_id.with((self.generation, folder, leaf));
        let reveal_tail = ui.data_mut(|data| {
            if data.get_temp::<egui::Id>(focus_id) == Some(focus) {
                return false;
            }
            data.insert_temp(focus_id, focus);
            true
        });
        let folder = folder.unwrap_or_default().trim_end_matches('/').to_owned();
        let leaf = leaf.map(bounded_display);
        let name = level_label(&document.snapshot);
        let outer = self.outer_path_items(Self::MAX_DISPLAYED_ARCHIVE_FOLDERS);
        let max_crumb_width = (ui.available_width() * 0.65).clamp(60.0, 248.0);
        let can_navigate = self.workspace_idle();
        let windows = self.windows_workspace && appearance::system_contrast(ui.ctx()).is_none();
        let separator = |ui: &mut egui::Ui| {
            if windows {
                windows_workspace::path_separator(ui);
            } else {
                ui.weak("›");
            }
        };
        let button = |ui: &mut egui::Ui, label: &str| {
            ui.scope(|ui| {
                ui.set_max_width(max_crumb_width);
                // The location bar above the list is the keyboard's
                // breadcrumb; this path is not a second Tab stop (#703).
                ui.add_enabled(
                    can_navigate,
                    egui::Button::new(egui::RichText::new(label).small())
                        .frame(false)
                        .truncate()
                        .sense(egui::Sense::CLICK),
                )
            })
            .inner
            .on_hover_text(label)
        };
        egui::ScrollArea::horizontal()
            .id_salt("archive_path_scroll")
            .stick_to_right(true)
            .animated(false)
            .auto_shrink([false, true])
            .show_contrasted(ui, |ui| {
                ui.horizontal(|ui| {
                    // The levels behind an archive inside another come
                    // first; a click returns to that level and folder.
                    for item in &outer {
                        if item.folder.is_some() || item.depth > 0 {
                            separator(ui);
                        }
                        if button(ui, &item.label).clicked() {
                            self.go_to_path(item.depth, item.folder.clone(), ui.ctx());
                        }
                    }
                    if !outer.is_empty() {
                        separator(ui);
                    }
                    let root = button(ui, &name);
                    let mut tail = root.rect;
                    let mut dropped = self.folder_drop(ui, &root, "");
                    if root.clicked() {
                        self.navigate(None, ui.ctx());
                    }
                    let mut start = 0;
                    if !folder.is_empty() {
                        let ends = folder
                            .match_indices('/')
                            .map(|(index, _)| index)
                            .chain(std::iter::once(folder.len()));
                        for (index, mut end) in
                            ends.take(Self::MAX_DISPLAYED_ARCHIVE_FOLDERS).enumerate()
                        {
                            if index + 1 == Self::MAX_DISPLAYED_ARCHIVE_FOLDERS
                                && end < folder.len()
                            {
                                ui.weak("› …")
                                    .on_hover_text(escape_display(&folder[start..]));
                                start = folder.rfind('/').map_or(start, |slash| slash + 1);
                                end = folder.len();
                            }
                            separator(ui);
                            let response = button(ui, &bounded_display(&folder[start..end]));
                            tail = response.rect;
                            dropped =
                                dropped.or_else(|| self.folder_drop(ui, &response, &folder[..end]));
                            if response.clicked() {
                                self.navigate(Some(format!("{}/", &folder[..end])), ui.ctx());
                            }
                            start = end + 1;
                        }
                    }
                    if let Some(leaf) = &leaf {
                        separator(ui);
                        tail = ui
                            .scope(|ui| {
                                ui.set_max_width(max_crumb_width);
                                ui.add(
                                    egui::Label::new(egui::RichText::new(leaf).small()).truncate(),
                                )
                                .on_hover_text(leaf)
                            })
                            .inner
                            .rect;
                    }
                    ui.add_space(3.0);
                    if reveal_tail {
                        ui.scroll_to_rect(
                            tail.expand2(egui::vec2(2.0, 0.0)),
                            Some(egui::Align::RIGHT),
                        );
                    }
                    if let Some((payload, folder)) = dropped {
                        self.drop_payload(
                            payload,
                            folder,
                            moving::copy_modifier(ui.ctx()),
                            ui.ctx(),
                        );
                    }
                });
            });
    }

    fn shows_native_archive_path(&self) -> bool {
        cfg!(target_os = "macos")
            && self.native_toolbar_attached
            && self.document.is_some()
            && !self.extraction.open
            && !self.inline_filename_review()
    }

    fn entries(&mut self, ui: &mut egui::Ui) {
        self.marquee_lanes.clear();
        if self.shows_native_archive_path() {
            let height = 27.0 / ui.ctx().zoom_factor().max(0.01);
            egui::Panel::bottom("native_archive_path")
                .exact_size(height)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.fill(content_color(ui)))
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    ui.set_min_height(height);
                    side_pane::paint_horizontal_hairline(ui, rect.top(), rect.x_range(), false);
                    self.native_archive_path_bounds = Some(rect);
                });
        }
        self.finish_pending_drop(ui.ctx());
        let mut focused_column_header = None;
        #[cfg(all(feature = "native-capture", target_os = "macos"))]
        {
            self.capture_outline_viewport = None;
        }
        #[cfg(feature = "native-capture")]
        {
            self.capture_entry_menu = None;
            self.capture_rows.clear();
            self.capture_names.clear();
            self.capture_icon_rows.clear();
            self.capture_readme_modified = None;
            self.capture_drop_target = None;
            self.capture_drop_group.clear();
        }
        let document = self.document.clone();
        if !cfg!(target_os = "macos")
            && !self.path_in_windows_footer(ui.ctx())
            && (!self.extraction.open || self.inline_extraction())
            && let Some(document) = &document
        {
            egui::Panel::bottom("archive_path")
                .exact_size(self.archive_line_height(ui))
                .show_separator_line(false)
                .frame(egui::Frame::NONE.fill(content_color(ui)))
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    side_pane::paint_horizontal_hairline(ui, rect.top(), rect.x_range(), false);
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| self.portable_archive_path(ui, document));
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(content_color(ui))
                    .inner_margin(egui::Margin {
                        top: if self.windows_workspace {
                            0
                        } else {
                            pane_focus::ARCHIVE_MARGIN
                        },
                        ..egui::Margin::same(pane_focus::ARCHIVE_MARGIN)
                    }),
            )
            .show(ui, |ui| {
                let Some(document) = document else {
                    self.register_workspace_pane(ui, pane_focus::Pane::Archive);
                    self.marquee = None;
                    self.empty_workspace(ui);
                    return;
                };
                let (row_height, icon_size) = if self.large_list_icons {
                    (self.archive_line_height(ui).max(36.0), 32.0)
                } else if self.windows_workspace {
                    let body = ui.text_style_height(&egui::TextStyle::Body);
                    (
                        (body + 10.0).max(if ui.available_width() < 460.0 {
                            25.0
                        } else {
                            31.0
                        }),
                        METRICS.list_icon,
                    )
                } else {
                    (METRICS.list_row, METRICS.list_icon)
                };
                let row_scope = ui.make_persistent_id("archive-table-rows");
                if !self.windows_workspace
                    || self.folder.is_some()
                    || self.can_step(true)
                    || self.can_step(false)
                    || self.applied_show_changes
                    || !self.outer_path_items(1).is_empty()
                {
                    self.navigation_bar(ui, &document);
                    horizontal_hairline(ui);
                }
                self.toolbar_overflow_stop(ui);
                // The list is one Tab stop, after the location bar (#703).
                self.register_workspace_pane(ui, pane_focus::Pane::Archive);
                // The element that takes the focus also holds the rows. As an
                // empty sibling of the same name it hid them from a client that
                // looks the list up by name.
                let mut contents = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("archive contents")
                        .accessibility_parent(pane_focus::Pane::Archive.id()),
                );
                // The pane also holds the location bar, whose buttons readers
                // would not find under the list (#738).
                accessible_bounds::set(
                    &contents,
                    pane_focus::Pane::Archive.id(),
                    contents.max_rect().intersect(contents.clip_rect()),
                );
                let ui = &mut contents;
                if self.applied_view_mode == ViewMode::Icons
                    || (self.applied_view_mode == ViewMode::Columns
                        && self.applied_query.is_empty()
                        && !self.applied_show_changes)
                {
                    self.spatial_entries(ui, &document);
                    self.finish_marquee_frame(ui, &document);
                    return;
                }
                let display_mode = if self.applied_view_mode == ViewMode::Columns {
                    ViewMode::List
                } else {
                    self.applied_view_mode
                };
                let mut clicked = None;
                let mut disclosed = None;
                let mut entered = None;
                let mut opened = None;
                let mut dropped = None;
                // Drop feedback: the folder a drag would drop into, the hovered
                // row, the visible rows with their paths, and a collapsed folder
                // the drag rests on.
                let mut drop_target: Option<String> = None;
                let mut hovered_row: Option<egui::Rect> = None;
                let mut row_paths: Vec<(egui::Rect, String)> = Vec::new();
                let mut spring_hover: Option<String> = None;
                let mut spring_open = None;
                let mut sort_click = None;
                let mut columns_menu = None;
                let mut clicked_empty = false;
                // Trackpad momentum ends at the outline's last row (or column).
                ui.spacing_mut().scroll.kinetic.rubber_band = false;
                self.contents_scroll_area(
                    ui,
                    egui::ScrollArea::horizontal(),
                    "contents_horizontal",
                )
                .show_contrasted(ui, |ui| {
                    let table_id = pane_focus::Pane::Archive.id();
                    let (table_role, row_role) =
                        archive_list_roles(display_mode == ViewMode::Outline);
                    let row_count = self.rows.len();
                    ui.ctx().accesskit_node_builder(table_id, |node| {
                        node.set_role(table_role);
                        node.set_label("Archive contents");
                        node.set_multiselectable();
                        // Readers say "3 of 120" across the virtualized rows. AccessKit
                        // takes the set size from the container, so the Outline counts
                        // its visible rows of every level, as an outline view's rows
                        // are counted. Without a count, Narrator also counted the
                        // column headers and the disclosure button (#698).
                        node.set_size_of_set(row_count);
                    });
                    let viewport_width = ui.available_width();
                    let mut columns = table_columns(
                        ui,
                        &document,
                        &self.rows,
                        (self.column_order, self.column_mask),
                        self.auto_size_columns,
                        (self.generation, self.request, self.current.is_some()),
                        (display_mode == ViewMode::List).then_some(icon_size),
                    );
                    if !self.auto_size_columns {
                        for (column, width) in &mut columns {
                            let saved = self.column_widths[*column as usize];
                            if saved != 0 {
                                *width =
                                    f32::from(columns::manual_width(*column, f32::from(saved)));
                            }
                        }
                    }
                    let padding = archive_cell_padding(self.windows_workspace, self.column_mask);
                    let compact_date = self.windows_workspace
                        && columns.iter().any(|&(column, width)| {
                            column == Column::Modified
                                && width < full_timestamp_width(ui) + 2. * padding
                        });
                    let width = columns
                        .iter()
                        .map(|(_, width)| width)
                        .sum::<f32>()
                        .max(viewport_width);
                    ui.set_min_width(width);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (header, _) = ui.allocate_exact_size(
                        egui::vec2(
                            width,
                            if self.windows_workspace {
                                self.archive_line_height(ui).max(38.)
                            } else {
                                self.archive_line_height(ui)
                            },
                        ),
                        egui::Sense::hover(),
                    );
                    if self.windows_workspace {
                        ui.painter().rect_filled(header, 0, content_color(ui));
                        side_pane::paint_horizontal_hairline(
                            ui,
                            header.bottom()
                                - side_pane::hairline_width(ui.ctx().pixels_per_point()),
                            ui.clip_rect().x_range(),
                            true,
                        );
                    } else {
                        ui.painter().rect_filled(header, 0, chrome_color(ui));
                    }
                    if self.windows_workspace {
                        ui.add_space(3.);
                    }
                    let mut x = header.left();
                    const RESIZE_HANDLE: f32 = 4.0;
                    let context_menu_active = self.drawn_menu_open() || self.context_menu.is_some();
                    let mut headings = Vec::with_capacity(columns.len());
                    for (index, &(column, cell_width)) in columns.iter().enumerate() {
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(x, header.top()),
                            egui::vec2(cell_width, header.height()),
                        );
                        let sort = self
                            .applied_list_order
                            .sort
                            .filter(|sort| sort.column == column);
                        let mut sort_rect = rect;
                        sort_rect.min.x += if index == 0 { 0.0 } else { RESIZE_HANDLE };
                        sort_rect.max.x -= RESIZE_HANDLE;
                        let id = ui.scope_id().with(("archive-column", column as u8));
                        let drag = if index == 0 {
                            egui::Sense::empty()
                        } else {
                            egui::Sense::DRAG
                        };
                        let response = interact_focusable_on_request(ui, sort_rect, id, drag);
                        headings.push((column, rect));
                        if response.drag_started_by(egui::PointerButton::Primary)
                            && !context_menu_active
                            && let Some(press) = ui.input(|input| input.pointer.press_origin())
                        {
                            self.column_move = Some(ColumnMove {
                                column,
                                grip: press.x - rect.left(),
                            });
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::ColumnHeader,
                                true,
                                column.title(),
                            )
                        });
                        paint_header_cell(ui, rect.shrink2(egui::vec2(padding, 0.)), column, sort);
                        if response.has_focus() && response.interact_rect.is_positive() {
                            focused_column_header =
                                Some((response.id, column, response.interact_rect.left_bottom()));
                            if !context_menu_active {
                                ui.painter().rect_stroke(
                                    response.interact_rect,
                                    2.0,
                                    egui::Stroke::new(1.0, appearance::strong_color(ui)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                        if response.clicked()
                            && !context_menu_active
                            && !self.blocks_selection
                            && self.workspace_idle()
                        {
                            sort_click = Some(column);
                        }
                        if response.secondary_clicked() {
                            columns_menu = response
                                .interact_pointer_pos()
                                .map(|anchor| (column, anchor));
                        }
                        x += cell_width;
                        let divider = egui::Rect::from_x_y_ranges(
                            (x - RESIZE_HANDLE)..=(x + RESIZE_HANDLE),
                            header.y_range(),
                        );
                        let resize = pointer_only(
                            ui,
                            divider,
                            ui.scope_id().with(("archive-column-divider", column as u8)),
                        )
                        .on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
                        if resize.secondary_clicked() {
                            columns_menu =
                                resize.interact_pointer_pos().map(|anchor| (column, anchor));
                        }
                        self.resize_archive_column(column, cell_width, &columns, &resize);
                        if !self.windows_workspace || index + 1 < columns.len() {
                            let inset = if self.windows_workspace { 13. } else { 5. };
                            side_pane::paint_vertical_hairline(
                                ui,
                                x,
                                ((header.top() + inset)..=(header.bottom() - inset)).into(),
                                true,
                            );
                        }
                    }
                    self.drag_archive_column(ui, header, &headings);
                    if self.rows.is_empty() {
                        ui.add_space(12.0);
                        ui.weak(if document.totals.entries == 0 {
                            "Archive is empty"
                        } else {
                            "No matching entries"
                        });
                    }
                    ui.add_enabled_ui(!self.blocks_selection && self.workspace_idle(), |ui| {
                        let background = ui.painter().add(egui::Shape::Noop);
                        let mut content_origin_y = ui.cursor().top();
                        let marquee_id = ui.scope_id().with("archive_rows_marquee");
                        let mut scrolling = self.contents_scroll_area(
                            ui,
                            egui::ScrollArea::vertical(),
                            "contents_rows",
                        );
                        #[cfg(target_os = "macos")]
                        if let Some(offset) = self.table_offset(ui.available_height(), row_height) {
                            scrolling = scrolling.vertical_scroll_offset(offset);
                        }
                        let reveal = self.spatial_reveal_index();
                        if let Some(index) = reveal
                            && !self.visible_rows.contains(&index)
                        {
                            scrolling = scrolling.vertical_scroll_offset(
                                index.saturating_sub(3) as f32 * row_height,
                            );
                        }
                        let scrolling = scrolling.show_rows_contrasted(
                            ui,
                            row_height,
                            self.rows.len(),
                            |ui, range| {
                                self.visible_rows = range.clone();
                                content_origin_y =
                                    ui.max_rect().top() - range.start as f32 * row_height;
                                self.track_marquee_lane(
                                    ui,
                                    reveal,
                                    marquee::Lane::new(
                                        ui,
                                        marquee_id,
                                        range.start,
                                        0..self.rows.len(),
                                        egui::vec2(width, row_height),
                                        1,
                                    ),
                                );
                                // A drag held at the top or bottom edge scrolls the
                                // list while there is more of it that way.
                                if egui::DragAndDrop::has_payload_of_type::<moving::MovePayload>(
                                    ui.ctx(),
                                ) && let Some(pointer) = ui.ctx().pointer_latest_pos()
                                    && ui.clip_rect().x_range().contains(pointer.x)
                                {
                                    let clip = ui.clip_rect();
                                    let dt = ui.input(|input| input.stable_dt);
                                    let origin = ui
                                        .input(|input| input.pointer.press_origin())
                                        .map(|origin| origin.y);
                                    let delta = moving::edge_delta(
                                        pointer.y,
                                        origin,
                                        clip.top(),
                                        clip.bottom(),
                                        dt,
                                    );
                                    let offset = clip.top() - content_origin_y;
                                    let max_offset = (self.rows.len() as f32 * row_height
                                        - clip.height())
                                    .max(0.0);
                                    let room = if delta > 0.0 {
                                        offset > 0.5
                                    } else {
                                        offset < max_offset - 0.5
                                    };
                                    if delta != 0.0 && room {
                                        // No animation, so scrolling stops as soon as the
                                        // pointer leaves the edge.
                                        ui.scroll_with_delta_animation(
                                            egui::vec2(0.0, delta),
                                            egui::style::ScrollAnimation::none(),
                                        );
                                        ui.ctx().request_repaint();
                                    }
                                }
                                // Screen readers follow the keyboard-selected row
                                // through the focused node's active descendant (#681).
                                let active_row = self
                                    .archive_focus_holder(ui.ctx())
                                    .zip(self.keyboard_row_key());
                                for index in range {
                                    let row = self.rows[index];
                                    let key = row_key(&document, row);
                                    let selected = self.row_selected(&key);
                                    let name = row_display_name(&document, row, display_mode);
                                    #[cfg(target_os = "macos")]
                                    let hidden = self.applied_list_order.show_hidden
                                        && arcforge_core::archive::is_hidden_archive_path(
                                            columns::path(&document, row),
                                        );
                                    let mark = row_mark(
                                        &document,
                                        row,
                                        self.row_collapsed(&document, row),
                                    );
                                    let (rect, response) = {
                                        let (_, rect) =
                                            ui.allocate_space(egui::vec2(width, row_height));
                                        // The row keeps its ID while the document
                                        // generation changes under a pressed button.
                                        let id = row_scope.with(&key);
                                        (rect, ui.interact(rect, id, ARCHIVE_ITEM_SENSE))
                                    };
                                    response.widget_info(|| {
                                        let label = mark.as_ref().map_or_else(
                                            || name.clone(),
                                            |mark| format!("{name}, {}", mark.text),
                                        );
                                        #[cfg(target_os = "macos")]
                                        let label = {
                                            let mut description = label;
                                            if hidden {
                                                description.push_str(", Hidden");
                                            }
                                            if self.column_mask & Column::Index.bit() != 0
                                                && let Some(index) = row.entry
                                                && let Some(entry) =
                                                    document.snapshot.entries.get(index)
                                            {
                                                description
                                                    .push_str(&format!(", Index {}", entry.id));
                                            }
                                            description
                                        };
                                        egui::WidgetInfo::labeled(row_role, ui.is_enabled(), label)
                                    });
                                    ui.ctx().accesskit_node_builder(response.id, |node| {
                                        node.set_selected(selected);
                                        node.set_position_in_set(index);
                                        node.add_action(egui::accesskit::Action::Focus);
                                        if display_mode == ViewMode::Outline {
                                            node.set_level(row.depth);
                                        }
                                    });
                                    // The list takes the focus and the row becomes
                                    // the one it follows (#712).
                                    if ui.is_enabled()
                                        && focus_requested(ui, response.id)
                                        && !self.focus_selected_row(&key, ui.ctx())
                                    {
                                        clicked = Some((index, egui::Modifiers::NONE));
                                    }
                                    if let Some((holder, active)) = &active_row
                                        && *active == key
                                    {
                                        let row = response.id.accesskit_id();
                                        ui.ctx().accesskit_node_builder(*holder, |node| {
                                            node.set_active_descendant(row);
                                        });
                                    }
                                    let native_colors = self.native_workspace_colors.as_ref();
                                    let accent_row = self.windows_workspace
                                        && appearance::system_contrast(ui.ctx()).is_none();
                                    let fill = if selected && accent_row {
                                        if !ui.input(|i| i.focused) {
                                            sidebar_selection_color(ui)
                                        } else if ui.visuals().dark_mode {
                                            egui::Color32::from_rgb(28, 66, 92)
                                        } else {
                                            egui::Color32::from_rgb(229, 241, 251)
                                        }
                                    } else if selected {
                                        native_colors.map_or_else(
                                            || workspace_selection_color(ui),
                                            |colors| colors.selected_background,
                                        )
                                    } else if !self.windows_workspace && index % 2 == 1 {
                                        stripe_color(ui)
                                    } else {
                                        content_color(ui)
                                    };
                                    // A selected row can extend beyond the viewport in a
                                    // narrow Outline. Clip its fill geometry as well as
                                    // the painter's scissor to keep it visible on macOS.
                                    let fill_rect = if selected {
                                        rect.intersect(ui.clip_rect())
                                    } else {
                                        rect
                                    };
                                    if selected && accent_row {
                                        ui.painter().rect_filled(fill_rect, 4, fill);
                                        if active_row.as_ref().is_some_and(|(holder, active)| {
                                            *holder == pane_focus::Pane::Archive.id()
                                                && *active == key
                                        }) && ui.is_enabled()
                                            && ui.input(|input| input.focused)
                                        {
                                            ui.painter().rect_stroke(
                                                fill_rect.expand(0.5),
                                                5,
                                                egui::Stroke::new(
                                                    1.0,
                                                    appearance::strong_color(ui),
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        let bounds = egui::Rect::from_center_size(
                                            egui::pos2(fill_rect.left() + 2.0, rect.center().y),
                                            egui::vec2(1.3, (rect.height() - 14.0).max(4.0)),
                                        );
                                        ui.painter().rect_filled(
                                            bounds,
                                            2,
                                            windows_workspace::accent(ui),
                                        );
                                    } else {
                                        ui.painter().rect_filled(fill_rect, 0, fill);
                                    }
                                    // The row a macOS context menu acts on without
                                    // selecting it, ringed as NSTableView rings its
                                    // clicked row.
                                    if self.menu_target() == Some(&key) {
                                        ui.painter().rect_stroke(
                                            rect.shrink(1.0),
                                            4,
                                            egui::Stroke::new(2.0, workspace_selection_color(ui)),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let color = if selected && !accent_row {
                                        let foreground = appearance::system_contrast(ui.ctx())
                                            .map_or(egui::Color32::WHITE, |colors| {
                                                colors.selected_text
                                            });
                                        native_colors
                                            .map_or(foreground, |colors| colors.selected_text)
                                    } else {
                                        self.list_text_color(ui)
                                    };
                                    // M14. The lead of a range has the same fill as every
                                    // other selected row. Outline just the keyboard target
                                    // in the system foreground for that fill.
                                    #[cfg(target_os = "macos")]
                                    if self.increased_contrast
                                        && active_row
                                            .as_ref()
                                            .is_some_and(|(_, active)| *active == key)
                                        && ui.input(|input| input.focused)
                                        && fill_rect.height() > 4.0
                                        && fill_rect.width() > 4.0
                                    {
                                        // Leave a strip of fill around the stroke so a
                                        // white focus ring also reads on a white page.
                                        ui.painter().rect_stroke(
                                            fill_rect.shrink(1.0),
                                            3,
                                            egui::Stroke::new(1.0, color),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    #[cfg(target_os = "macos")]
                                    let color = if hidden
                                        && !selected
                                        && appearance::system_contrast(ui.ctx()).is_none()
                                    {
                                        quiet_color(ui)
                                    } else {
                                        color
                                    };
                                    let indent = outline_indent(
                                        row.depth,
                                        document.outline_depth,
                                        columns[0].1,
                                        icon_size,
                                    );
                                    let disclosure_rect = egui::Rect::from_center_size(
                                        egui::pos2(
                                            rect.left() + 4.0 + indent + DISCLOSURE_WIDTH / 2.0,
                                            rect.center().y,
                                        ),
                                        egui::vec2(DISCLOSURE_WIDTH, rect.height()),
                                    );
                                    let mut disclosure_clicked = false;
                                    if let Some(folder) = row.folder
                                        && self.view_mode == ViewMode::Outline
                                    {
                                        use egui::accesskit::Action;
                                        let path = &document.folders[folder];
                                        let always_open = self.outline_all_open();
                                        let expanded =
                                            always_open || self.expanded_folders.contains(path);
                                        let action = if expanded {
                                            Action::Collapse
                                        } else {
                                            Action::Expand
                                        };
                                        let can_disclose = ui.is_enabled() && !always_open;
                                        ui.ctx().accesskit_node_builder(response.id, |node| {
                                            // The pinned AT-SPI bridge does not export the expanded state.
                                            #[cfg(target_os = "linux")]
                                            node.set_description(if expanded {
                                                "Expanded"
                                            } else {
                                                "Collapsed"
                                            });
                                            // A search holds every folder open.
                                            node.set_expanded(expanded);
                                            // VoiceOver says how many items an open folder
                                            // has. Most of them can be outside the list's
                                            // viewport and have no element (#739).
                                            #[cfg(target_os = "macos")]
                                            if expanded {
                                                node.set_size_of_set(row.enclosed);
                                            }
                                            if can_disclose {
                                                node.add_action(action);
                                            }
                                        });
                                        let disclosure_color = if accent_row {
                                            quiet_color(ui)
                                        } else if selected {
                                            color
                                        } else {
                                            native_colors.map_or(color, |colors| colors.disclosure)
                                        };
                                        paint_disclosure(
                                            ui.painter(),
                                            disclosure_rect,
                                            expanded,
                                            disclosure_color,
                                            self.native_disclosure_icons.as_ref(),
                                        );
                                        if !always_open {
                                            // Right and Left disclose from the
                                            // keyboard, as in a native outline.
                                            let disclosure = ui.interact(
                                                disclosure_rect,
                                                response.id.with("disclosure"),
                                                egui::Sense::CLICK,
                                            );
                                            disclosure.widget_info(|| {
                                                let label = if expanded {
                                                    format!("Collapse {name}")
                                                } else {
                                                    format!("Expand {name}")
                                                };
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::Button,
                                                    can_disclose,
                                                    label,
                                                )
                                            });
                                            disclosure_clicked = can_disclose
                                                && (disclosure.clicked()
                                                    || ui.input(|input| {
                                                        input.has_accesskit_action_request(
                                                            response.id,
                                                            action,
                                                        )
                                                    }));
                                        }
                                    }
                                    let extra = if self.windows_workspace && columns[0].1 >= 156. {
                                        4.
                                    } else {
                                        0.
                                    };
                                    let icon_rect = egui::Rect::from_min_size(
                                        egui::pos2(
                                            disclosure_rect.right() + 2.0 + extra,
                                            rect.center().y - icon_size / 2.0,
                                        ),
                                        egui::vec2(icon_size, icon_size),
                                    );
                                    let entry = row.entry.map(|entry| document.row_entry(entry));
                                    let icon_name = entry
                                        .filter(|entry| row.folder.is_none() && !entry.is_directory)
                                        .map(|entry| entry.name.display.as_str());
                                    let has_subfolders = row.folder.is_some_and(|folder| {
                                        document.folder_has_subfolders(folder)
                                    });
                                    let _native_icon = paint_file_type_icon(
                                        &mut self.file_icons,
                                        ui,
                                        icon_rect,
                                        icon_name,
                                        None,
                                        has_subfolders,
                                        color,
                                    );
                                    #[cfg(target_os = "macos")]
                                    self.track_quick_look_anchor(
                                        entry.filter(|_| icon_name.is_some()),
                                        icon_rect,
                                        ui,
                                    );
                                    #[cfg(feature = "native-capture")]
                                    if ui.clip_rect().contains_rect(icon_rect)
                                        && self
                                            .file_icons
                                            .as_ref()
                                            .and_then(|icons| {
                                                icons.completed(
                                                    icon_rect.width(),
                                                    ui.ctx().pixels_per_point(),
                                                    icon_name,
                                                    has_subfolders,
                                                )
                                            })
                                            .is_some()
                                    {
                                        self.capture_icon_rows.push((
                                            row_full_path(&document, row),
                                            icon_rect,
                                            _native_icon,
                                        ));
                                    }
                                    if let Some(mark) = &mark {
                                        // On a selected row the list's own background rings the
                                        // marker, so it stands apart from the selection.
                                        let ring = if selected { content_color(ui) } else { fill };
                                        paint_mark(
                                            ui.painter(),
                                            icon_rect,
                                            ring,
                                            palette(ui),
                                            mark.kind,
                                        );
                                    }
                                    let name_rect = egui::Rect::from_min_max(
                                        egui::pos2(
                                            icon_rect.right() + LABEL_GAP + extra * 0.5 - 6.0,
                                            rect.top(),
                                        ),
                                        egui::pos2(rect.left() + columns[0].1, rect.bottom()),
                                    );
                                    let editing_name = self.rename_cell(ui, &key, name_rect);
                                    if !editing_name {
                                        let visible_name = if display_mode == ViewMode::List {
                                            fit_list_path(
                                                ui,
                                                name_rect.width() - 2.0 * CELL_HORIZONTAL_INSET,
                                                &name,
                                            )
                                        } else {
                                            Cow::Borrowed(name.as_str())
                                        };
                                        let _text =
                                            paint_name_cell(ui, name_rect, &visible_name, color);
                                        #[cfg(feature = "native-capture")]
                                        self.capture_names
                                            .push((row_full_path(&document, row), _text));
                                    }

                                    let metadata_color = if accent_row {
                                        quiet_color(ui)
                                    } else if cfg!(target_os = "macos") {
                                        if selected {
                                            color.gamma_multiply(0.78)
                                        } else {
                                            quiet_color(ui)
                                        }
                                    } else {
                                        color
                                    };
                                    let mut x = rect.left() + columns[0].1;
                                    for &(column, cell_width) in &columns[1..] {
                                        let mut value = columns::cell(&document, row, column);
                                        if compact_date && column == Column::Modified {
                                            value = windows_workspace::short_date(&value);
                                        }
                                        let cell = egui::Rect::from_min_size(
                                            egui::pos2(x, rect.top()),
                                            egui::vec2(cell_width, rect.height()),
                                        );
                                        let _text = paint_cell(
                                            ui,
                                            cell.shrink2(egui::vec2(padding, 0.)),
                                            &value,
                                            metadata_color,
                                            column.right_aligned(),
                                        );
                                        #[cfg(feature = "native-capture")]
                                        if column == Column::Modified
                                            && entry.is_some_and(|entry| {
                                                entry.name.display == "README.txt"
                                            })
                                        {
                                            let clip = cell
                                                .shrink2(egui::vec2(CELL_HORIZONTAL_INSET, 0.0))
                                                .intersect(ui.clip_rect());
                                            self.capture_readme_modified =
                                                Some((value.clone(), _text, clip));
                                        }
                                        x += cell_width;
                                    }
                                    // No row tooltip under an open context menu, as
                                    // AppKit and Win32 menus suppress them; egui still
                                    // sees the pointer resting on the row.
                                    let menu_open =
                                        self.context_menu.is_some() || self.drawn_menu.is_some();
                                    let response = if menu_open {
                                        response
                                    } else {
                                        response.on_hover_text(match &mark {
                                            Some(mark) => format!(
                                                "{}\n{}",
                                                row_full_path(&document, row),
                                                mark.text
                                            ),
                                            None => row_full_path(&document, row),
                                        })
                                    };
                                    // VoiceOver can read a row under the cursor
                                    // without announcing AXSelected. Keep its
                                    // name stable and include selection in AXHelp
                                    // alongside the existing path and edit detail.
                                    #[cfg(target_os = "macos")]
                                    if selected {
                                        ui.ctx().accesskit_node_builder(response.id, |node| {
                                            let detail = node.description().map_or_else(
                                                || row_full_path(&document, row),
                                                str::to_owned,
                                            );
                                            node.set_description(format!("Selected. {detail}"));
                                        });
                                    }
                                    #[cfg(feature = "native-capture")]
                                    self.capture_rows
                                        .push((row_full_path(&document, row), response.rect));
                                    row_paths.push((
                                        response.rect,
                                        row.folder.map_or_else(
                                            || {
                                                entry
                                                    .map(|entry| entry.name.display.clone())
                                                    .unwrap_or_default()
                                            },
                                            |folder| document.folders[folder].to_owned(),
                                        ),
                                    ));
                                    if editing_name {
                                        continue;
                                    }
                                    // Only the primary button drags rows; a secondary
                                    // press opens the context menu and may slide
                                    // onto one of its items.
                                    if response.drag_started_by(egui::PointerButton::Primary)
                                        && !self.start_marquee(
                                            &response,
                                            Some(marquee::file_grip(
                                                ui, icon_rect, name_rect, &name, false,
                                            )),
                                        )
                                        && let Some(payload) = self.drag_payload(&key, index)
                                    {
                                        response.dnd_set_drag_payload(payload);
                                    }
                                    #[cfg(all(target_os = "linux", feature = "native-capture"))]
                                    if matches!(
                                        name.as_str(),
                                        "Guide café.txt" | "Project café" | "Release notes.txt"
                                    ) && std::env::var_os("ARCFORGE_PROBE_WAYLAND_DRAG")
                                        .is_some()
                                    {
                                        let point = icon_rect.center();
                                        let scale = ui.ctx().pixels_per_point();
                                        eprintln!(
                                            "wayland archive drag: fixture row {name}\t{} {}",
                                            point.x * scale,
                                            point.y * scale
                                        );
                                    }
                                    // In the outline a file row hands a drop to its
                                    // folder; the flat list has no visible folders.
                                    let target = if self.view_mode == ViewMode::Outline {
                                        Some(moving::row_drop_folder(&document, row))
                                    } else {
                                        moving::row_folder(&document, row).map(str::to_owned)
                                    };
                                    if let Some(target) = target
                                        && self.drop_hovered(&response, &target)
                                    {
                                        if let Some(folder) = row.folder
                                            && self.view_mode == ViewMode::Outline
                                            && !self.outline_all_open()
                                            && !self
                                                .expanded_folders
                                                .contains(&document.folders[folder])
                                        {
                                            spring_hover =
                                                Some(document.folders[folder].to_owned());
                                        }
                                        if let Some(drop) = self.released_drop(&response, &target) {
                                            dropped = Some(drop);
                                        }
                                        hovered_row = Some(response.rect);
                                        drop_target = Some(target);
                                    }
                                    if self.entry_context_menu(&response, &document, &key, index) {
                                        continue;
                                    }
                                    if disclosure_clicked && let Some(folder) = row.folder {
                                        disclosed = Some(document.folders[folder].to_owned());
                                        continue;
                                    }
                                    // A staged copy has no file of its own to open
                                    // until it is saved; a double-click selects it.
                                    let staged = matches!(key, RowKey::Staged(_));
                                    if response.double_clicked() && !staged {
                                        if let Some(folder) = row.folder {
                                            entered = Some(document.folders[folder].to_owned());
                                        } else if let Some(entry) =
                                            entry.filter(|entry| !entry.is_directory)
                                        {
                                            opened = Some((index, entry.id));
                                        }
                                    } else if response.clicked() || response.double_clicked() {
                                        if clicked_by_reader(ui, response.id) {
                                            self.focus_pane_from_row(
                                                pane_focus::Pane::Archive,
                                                ui.ctx(),
                                            );
                                        }
                                        clicked = Some((index, click_modifiers(ui, &response)));
                                    }
                                }
                            },
                        );
                        ui.painter().set(
                            background,
                            if self.windows_workspace {
                                egui::Shape::Noop
                            } else {
                                table_stripes(
                                    ui,
                                    scrolling.inner_rect,
                                    content_origin_y,
                                    row_height,
                                )
                            },
                        );
                        #[cfg(target_os = "macos")]
                        {
                            self.positions.observe_table(
                                scrolling.inner_rect.height(),
                                scrolling.content_size.y,
                                scrolling.state.clamped_offset().y,
                            );
                        }
                        let list = scrolling.inner_rect;
                        self.set_marquee_lane_viewport(list.intersect(ui.clip_rect()));
                        // The empty space below the rows takes a drop into the
                        // open folder.
                        self.list_rect = Some(list);
                        #[cfg(all(feature = "native-capture", target_os = "macos"))]
                        {
                            self.capture_outline_viewport = Some(list.intersect(ui.clip_rect()));
                        }
                        let rows_bottom = row_paths
                            .last()
                            .map_or(list.top(), |(rect, _)| rect.bottom())
                            .max(list.top());
                        if rows_bottom < list.bottom() - 1.0 {
                            let empty = egui::Rect::from_min_max(
                                egui::pos2(list.left(), rows_bottom),
                                list.max,
                            );
                            let response =
                                pointer_only(ui, empty, ui.scope_id().with("contents_empty_drop"));
                            self.start_marquee(&response, None);
                            self.empty_area_context_menu(&response);
                            let control_click =
                                cfg!(target_os = "macos") && ui.input(|input| input.modifiers.ctrl);
                            clicked_empty =
                                !control_click && response.clicked_by(egui::PointerButton::Primary);
                            let open = self.folder.clone().unwrap_or_default();
                            if self.drop_hovered(&response, &open) {
                                if let Some(drop) = self.released_drop(&response, &open) {
                                    dropped = Some(drop);
                                }
                                hovered_row = None;
                                drop_target = Some(open);
                            }
                        }
                        // Outline the destination: the folder row with its visible
                        // rows, or the whole list for the open folder.
                        if let Some(target) = &drop_target {
                            let key = moving::folder_key(target);
                            let open =
                                moving::folder_key(self.folder.as_deref().unwrap_or_default());
                            let group =
                                if matches!(self.view_mode, ViewMode::List | ViewMode::FlatList) {
                                    hovered_row
                                } else if key.is_empty() || key == open {
                                    None
                                } else {
                                    row_paths
                                        .iter()
                                        .filter(|(_, path)| path.starts_with(&key))
                                        .map(|(rect, _)| *rect)
                                        .reduce(|a, b| a.union(b))
                                };
                            let outline = group.map_or(list, |rect| rect.intersect(list));
                            ui.painter().rect_stroke(
                                outline.shrink(1.0),
                                4,
                                egui::Stroke::new(2.0, workspace_selection_color(ui)),
                                egui::StrokeKind::Inside,
                            );
                            #[cfg(feature = "native-capture")]
                            {
                                self.capture_drop_group = row_paths
                                    .iter()
                                    .filter(|(rect, _)| outline.contains(rect.center()))
                                    .map(|(_, path)| path.clone())
                                    .collect();
                            }
                        }
                        let now = ui.input(|input| input.time);
                        let step =
                            moving::spring_step(self.spring.as_ref(), spring_hover.as_deref(), now);
                        self.spring = step.next;
                        if let Some(wait) = step.wait {
                            ui.ctx().request_repaint_after_secs(wait as f32);
                        }
                        spring_open = step.open;
                    });
                });
                self.finish_marquee_frame(ui, &document);
                if let Some((column, anchor)) = columns_menu {
                    self.open_context_menu(self.archive_column_menu(Some(column)), anchor);
                }
                if let Some(column) = sort_click {
                    self.sort_archive_rows(column, ui.ctx());
                }
                if let Some((payload, folder)) = dropped {
                    self.drop_payload(payload, folder, moving::copy_modifier(ui.ctx()), ui.ctx());
                } else if let Some(folder) = spring_open {
                    self.toggle_folder(folder, ui.ctx());
                } else if let Some(folder) = entered {
                    self.navigate(Some(folder), ui.ctx());
                } else if let Some(folder) = disclosed {
                    self.toggle_folder(folder, ui.ctx());
                } else if let Some((index, entry)) = opened {
                    if self.selected != Some(entry) || self.selection_count() != 1 {
                        self.select_row(index, egui::Modifiers::NONE);
                    }
                    self.open_file(entry, ui.ctx());
                } else if clicked_empty {
                    self.dispatch_command(WorkspaceCommand::ClearSelection, ui.ctx());
                } else if let Some((index, modifiers)) = clicked {
                    let key = self.rows.get(index).map(|row| row_key(&document, *row));
                    if self.end_inline_rename_elsewhere(ui.ctx()) {
                        self.select_after_rename = key.map(|key| (key, modifiers));
                    } else {
                        self.select_row_for_browsing(index, modifiers, ui.ctx());
                    }
                }
            });
        // The path bar is below the list, so Tab reaches it after the list.
        if let Some(bounds) = self.native_archive_path_bounds {
            self.native_stop(ui, NativeControl::ArchivePath, bounds);
        }
        self.keyboard_context_menu(ui.ctx(), focused_column_header);
    }

    // Keep the list available as the window shrinks. Only a deliberate
    // Inspector action takes over the document area at the narrowest widths.
    fn can_expand_inspector(&self, context: &egui::Context) -> bool {
        self.windows_workspace
            && context.content_rect().width() < 600.0
            && self.document.is_some()
            && !self.inline_extraction()
            && !self.inline_filename_review()
            && self.inline_rename.is_none()
    }

    fn open_inspector(&mut self, context: &egui::Context) {
        self.show_inspector = true;
        if self.inspector_return.is_none() && self.can_expand_inspector(context) {
            let from = context
                .memory(|memory| memory.focused())
                .unwrap_or_else(|| pane_focus::Pane::Archive.id());
            self.inspector_return = Some(from);
            self.pane_focus_requested = Some(pane_focus::Pane::Inspector);
            self.last_workspace_pane = Some(pane_focus::Pane::Inspector);
            context.request_repaint();
        }
    }

    fn back_from_inspector(&mut self, context: &egui::Context) {
        if let Some(from) = self.inspector_return.take() {
            self.pane_focus_requested = None;
            self.last_workspace_pane = Some(pane_focus::Pane::Archive);
            context.memory_mut(|memory| memory.request_focus(from));
            context.request_discard("return to the archive list");
        }
    }

    fn expanded_inspector(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        self.list_rect = None;
        self.native_favorites_width = 0.0;
        self.native_inspector_width = ui.available_width();
        #[cfg(feature = "native-capture")]
        {
            self.capture_pane_fractions = Some([0., 1.]);
            self.capture_pane_widths = [0., 0., self.native_inspector_width];
            self.capture_rows.clear();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(inspector_color(ui)))
            .show(ui, |ui| {
                self.register_workspace_pane(ui, pane_focus::Pane::Inspector);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.button("Back").clicked() {
                                self.back_from_inspector(ui.ctx());
                            }
                            if let Some(entry) = self.selected.and_then(|id| document.entry(id)) {
                                ui.add(
                                    egui::Label::new(appearance::strong(ui, &entry.name.display))
                                        .truncate(),
                                )
                                .on_hover_text(&entry.name.display);
                            }
                        });
                    });
                self.tabbed_inspector(ui, document);
            });
    }

    fn uses_inspector_tabs(&self) -> bool {
        cfg!(any(windows, target_os = "linux", target_os = "freebsd"))
            || self.uses_native_inspector_tabs()
    }

    fn uses_native_inspector_tabs(&self) -> bool {
        cfg!(target_os = "macos")
            && self.native_toolbar_attached
            && !self.native_inspector_in_titlebar
    }

    fn inspector(
        &mut self,
        ui: &mut egui::Ui,
        limits: side_pane::PaneLimits,
        fraction: f32,
    ) -> f32 {
        #[cfg(feature = "native-capture")]
        {
            self.capture_filename_control = None;
            self.capture_filename_disclosure = None;
            self.capture_file_tab = None;
            self.capture_apple_double = native_capture::MetadataLayout::default();
        }
        let document = self.document.clone();
        let (width, visibility) = side_pane::SidePane::Inspector.show(
            ui,
            limits,
            self.inspector_width,
            fraction,
            egui::Frame::NONE.fill(if self.windows_workspace { windows_workspace::surface(ui) } else { inspector_color(ui) }),
            |ui| {
                self.register_workspace_pane(ui, pane_focus::Pane::Inspector);
                if self.inline_extraction() {
                    self.show_extraction_pane(ui);
                    return;
                }
                if cfg!(target_os = "macos") {
                    let styles = &mut ui.style_mut().text_styles;
                    let body = typography::regular(typography::INSPECTOR_BODY);
                    styles.insert(egui::TextStyle::Body, body.clone());
                    styles.insert(egui::TextStyle::Button, body);
                    styles.insert(
                        egui::TextStyle::Heading,
                        typography::semibold(typography::INSPECTOR_HEADING),
                    );
                }
                let Some(document) = document else {
                    Self::empty_inspector(ui);
                    return;
                };
                if self.uses_inspector_tabs() {
                    self.tabbed_inspector(ui, &document);
                    return;
                }
                let height = ui.available_height();
                let compact = ui.available_width() < 150.0;
                let checksum_height = if ui.available_width() < 210.0 {
                    108.0_f32.min(height * 0.45)
                } else {
                    68.0
                };
                // In the narrow layout the checksum actions wrap. Leave
                // room for the preview controls too.
                let mut max_info_height = height * 0.67;
                if compact {
                    let preview_height = (height * 0.28).min(118.0);
                    max_info_height = max_info_height.min(height - checksum_height - preview_height);
                }
                // Fit the ordinary heading/properties and the closed metadata
                // disclosure initially. Longer names or expanded diagnostics
                // still scroll within the bounded, user-resizable Info pane.
                let row_height = ui.text_style_height(&egui::TextStyle::Body)
                    + ui.spacing().item_spacing.y;
                let property_rows_height = if cfg!(target_os = "macos") {
                    // The Preview-style property card uses fixed 36-point
                    // rows. Size the initial pane from that visible grammar,
                    // otherwise its last row and the metadata disclosure are
                    // clipped before the user has scrolled anything.
                    8.0 * 36.0
                } else {
                    8.0 * row_height
                };
                let ordinary_info_height = 32.0
                    + ui.text_style_height(&egui::TextStyle::Heading)
                    + ui.spacing().item_spacing.y
                    + 22.0
                    + property_rows_height
                    + 10.0
                    + ui.text_style_height(&egui::TextStyle::Button)
                    + 2.0 * ui.spacing().button_padding.y;
                egui::Panel::top(if compact { "compact_inspector_properties" } else { "inspector_properties" })
                    .default_size((height * 0.43).max(ordinary_info_height))
                    .size_range(180.0_f32.min(max_info_height)..=max_info_height)
                    .resizable(true)
                    .frame(egui::Frame::NONE.fill(inspector_color(ui)).inner_margin(egui::Margin::symmetric(18, 16)))
                    .show(ui, |ui| {
                        if !cfg!(target_os = "macos") {
                            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                                kinetic: ui.spacing().scroll.kinetic,
                                ..egui::style::ScrollStyle::solid()
                            };
                        }
                        let content_style = cfg!(target_os = "macos").then(|| {
                            side_pane::macos_pane_scroll_style(ui, self.native_pane_scrollbars_always_visible)
                        });
                        egui::ScrollArea::vertical().id_salt("information_scroll").auto_shrink([false, false]).show_contrasted(ui, |ui| {
                            if let Some(style) = content_style {
                                ui.set_style(style);
                            }
                            self.inspector_info(ui, &document);
                        });
                    });
                egui::Panel::top("inspector_checksum")
                    .exact_size(checksum_height)
                    .frame(egui::Frame::NONE.fill(inspector_color(ui)).inner_margin(egui::Margin::symmetric(10, 5)))
                    .show(ui, |ui| {
                        if ui.available_width() < 190.0 {
                            egui::ScrollArea::vertical().id_salt("checksum_controls").show_contrasted(ui, |ui| {
                                self.checksum_bar(ui, &document);
                            });
                        } else {
                            self.checksum_bar(ui, &document);
                        }
                    });
                egui::Frame::NONE.fill(inspector_color(ui)).inner_margin(egui::Margin::symmetric(10, 9)).show(ui, |ui| {
                    ui.set_min_height(ui.available_height());
                    let entry = self.selected.and_then(|id| document.entry(id));
                    if entry.is_some_and(|entry| entry.is_directory) || self.selected_folder.is_some() {
                        ui.weak("Folder preview");
                    } else if let Some(entry) = entry {
                        self.preview_window_button(ui);
                        if self.preview.as_ref().is_some_and(|preview| preview.preview.entry_id == entry.id) {
                            self.preview_view(ui, PreviewDisplay::Switchable);
                        } else if preview_exceeds_limit(&document.snapshot, entry) {
                            self.large_preview_controls(ui, entry, PreviewOrigin::Inspector);
                        } else if self.preview_is_loading(entry.id) {
                            self.show_preview_loading(ui);
                        } else {
                            ui.label(egui::RichText::new("Preview").font(typography::semibold(typography::INSPECTOR_SECTION)));
                            ui.add_space(8.0);
                            ui.weak("Select a small file to preview its text, image, or bytes.");
                            ui.small("Stored/Deflate, up to 25 MiB. The complete payload is checked against its CRC32.");
                            if ui.add_enabled(!self.blocks_selection && !self.source_changed && self.workspace_idle(), egui::Button::new("Load preview")).clicked() {
                                self.preview_requested(ui.ctx());
                            }
                        }
                    } else {
                        ui.weak("Select an item to preview it.");
                    }
                });
            });
        self.inspector_width = width;
        if let Some(visible) = visibility {
            self.show_inspector = visible;
        }
        if visibility == Some(true) {
            1.0
        } else {
            fraction
        }
    }

    fn empty_inspector(ui: &mut egui::Ui) {
        let compact = ui.available_width() < 136.0;
        let label = if compact {
            "No archive"
        } else {
            "Previews and file details appear here."
        };
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(if compact { 8 } else { 18 }, 16))
            .show(ui, |ui| {
                let color = quiet_color(ui);
                let icon_size = ui
                    .available_width()
                    .min(ui.available_height())
                    .clamp(0.0, 36.0);
                let width = ui.available_width();
                let font = egui::TextStyle::Body.resolve(ui.style());
                let words_fit = label.split_whitespace().all(|word| {
                    ui.painter()
                        .layout_no_wrap(word.into(), font.clone(), color)
                        .size()
                        .x
                        <= width
                });
                let message = words_fit.then(|| {
                    egui::WidgetText::from(egui::RichText::new(label).color(color)).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Wrap),
                        width,
                        egui::TextStyle::Body,
                    )
                });
                let message_height = message.as_ref().map_or(0.0, |galley| {
                    8.0 + ui.spacing().item_spacing.y + galley.size().y
                });
                ui.add_space(((ui.available_height() - icon_size - message_height) / 2.0).max(0.0));
                ui.vertical_centered(|ui| {
                    let (rect, icon) =
                        ui.allocate_exact_size(egui::Vec2::splat(icon_size), egui::Sense::hover());
                    paint_icon(ui.painter(), rect, LineIcon::File, color);
                    if let Some(message) = message {
                        ui.add_space(8.0);
                        ui.label(message);
                    } else {
                        icon.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Label, true, label)
                        });
                        icon.on_hover_text(label);
                    }
                });
            });
    }

    fn tabbed_inspector(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        if self.uses_native_inspector_tabs() {
            // AppKit places its control in this region above the inspector.
            let bounds = ui.allocate_space(egui::vec2(ui.available_width(), 48.0)).1;
            self.native_stop(ui, NativeControl::InspectorTabs, bounds);
        } else {
            let compact = ui.available_width() < 136.0;
            let windows_tabs = self.windows_workspace
                && appearance::system_contrast(ui.ctx()).is_none()
                && ui.available_width() >= 204.;
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(
                    if compact { 5 } else { 8 },
                    if windows_tabs { 0 } else { 6 },
                ))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if compact {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.spacing_mut().button_padding.x = 3.0;
                            ui.spacing_mut().interact_size.x = 0.0;
                        }
                        if windows_tabs {
                            let changed = windows_workspace::tabs(ui, &mut self.inspector_tab);
                            if changed && self.can_expand_inspector(ui.ctx()) {
                                self.open_inspector(ui.ctx());
                            }
                            if ui.available_width() >= 28. && self.inspector_return.is_none() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let side = ui.available_width().min(32.);
                                        let button = ui.add(
                                            egui::Button::new(
                                                egui::RichText::new("×")
                                                    .font(typography::regular(19.)),
                                            )
                                            .frame(false)
                                            .min_size(egui::vec2(side, 30.)),
                                        );
                                        button.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::Button,
                                                true,
                                                "Close Inspector",
                                            )
                                        });
                                        if button.on_hover_text("Close Inspector").clicked() {
                                            self.dispatch_command(
                                                WorkspaceCommand::ToggleInspector,
                                                ui.ctx(),
                                            );
                                        }
                                    },
                                );
                            }
                        } else if tab_strip::tab_strip(
                            ui,
                            "Inspector",
                            &mut self.inspector_tab,
                            &[
                                (
                                    0,
                                    if self.windows_workspace {
                                        "Preview"
                                    } else {
                                        "File"
                                    },
                                ),
                                (1, "Info"),
                                (2, "Hex"),
                            ],
                        ) && self.can_expand_inspector(ui.ctx())
                        {
                            self.open_inspector(ui.ctx());
                        }
                    });
                    if self.inspector_return.is_none()
                        && self.can_expand_inspector(ui.ctx())
                        && ui
                            .button("Expand")
                            .on_hover_text("Expand Inspector")
                            .clicked()
                    {
                        self.open_inspector(ui.ctx());
                    }
                });
            horizontal_hairline(ui);
        }
        if self.inspector_tab == 2 {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(12, 12))
                .show(ui, |ui| {
                    #[cfg(target_os = "macos")]
                    if self.uses_native_inspector_tabs() {
                        self.show_inspector_hex(ui, document);
                        return;
                    }
                    ui.label(
                        egui::RichText::new("Hex")
                            .font(typography::semibold(typography::INSPECTOR_SECTION)),
                    );
                    self.inspector_file_preview(ui, document, PreviewDisplay::Hex);
                });
            return;
        }

        let content_style = cfg!(target_os = "macos").then(|| {
            side_pane::macos_pane_scroll_style(ui, self.native_pane_scrollbars_always_visible)
        });
        egui::ScrollArea::vertical()
            .id_salt(("inspector_tab", self.inspector_tab))
            .auto_shrink([false, false])
            .show_contrasted(ui, |ui| {
                if let Some(style) = &content_style {
                    ui.set_style(style.clone());
                }
                let margin = (ui.available_width() * 0.08)
                    .clamp(0.0, if self.windows_workspace { 16.0 } else { 12.0 })
                    .round() as i8;
                egui::Frame::NONE
                    .inner_margin(if self.windows_workspace {
                        egui::Margin {left: margin, right:(margin-1).max(0), top:11, bottom:10}
                    } else { egui::Margin::symmetric(margin,16) })
                    .show(ui, |ui| match self.inspector_tab {
                        0 => self.inspector_overview(ui, document),
                        _ => {
                            if self.windows_workspace {
                                if self.selection_count() == 0 {
                                    self.windows_archive_overview(ui, document);
                                } else {
                                    self.windows_file_info(ui, document);
                                    self.windows_test_summary(ui, document);
                                }
                                ui.add_space(12.);
                            }
                            if self.windows_workspace {
                                horizontal_hairline(ui);
                                ui.add_space(10.);
                                ui.label(egui::RichText::new("Archive metadata").font(typography::semibold(16.)));
                                ui.add_space(6.);
                            } else {
                                                #[cfg(target_os = "macos")]
                            if self.selection_count() == 1
                                && let Some(entry) = self.selected_preview_entry(document)
                            {
                                self.checksum_record(ui, document, entry);
                            }
                                inspector_section_heading(ui, "Archive metadata");
                                ui.add_space(18.0);
                            }
                            let mut rows: Vec<(&str, String)> =
                                Vec::from([
                                    (
                                        "Provider",
                                        format!(
                                            "{} {}",
                                            document.properties.provider,
                                            document.properties.provider_version
                                        ),
                                    ),
                                    (
                                        "Volumes",
                                        document.properties.volume_count.map_or_else(
                                            || "Unknown".into(),
                                            |count| count.to_string(),
                                        ),
                                    ),
                                    (
                                        "Encrypted entries",
                                        document.properties.archive.encrypted_entries.to_string(),
                                    ),
                                    (
                                        "Header encryption",
                                        document
                                            .properties
                                            .header_encrypted
                                            .map_or("Unknown", |value| {
                                                if value { "Declared" } else { "No" }
                                            })
                                            .into(),
                                    ),
                                    (
                                        "Save copy",
                                        if document.properties.save_copy_supported {
                                            "Supported".into()
                                        } else {
                                            "Unavailable".into()
                                        },
                                    ),
                                ]);
                            rows.retain(|(label, _)| {
                                general_row_applies(&document.properties, label)
                            });
                            // Where the archive came from and how it was
                            // read, when not by the signature at the start
                            // of the selected file (#53).
                            rows.extend(location_rows(&document.snapshot, self.edition().level));
                            rows.extend(self.entry_ordinal_row());
                            // Facts only this format has, such as a gzip
                            // header's stored name or an XZ stream's check.
                            // A format's own line replaces the general one
                            // of the same name, and the password line says
                            // what the session knows now, after an unlock.
                            let details = &document.properties.format_details;
                            rows.retain(|(label, _)| {
                                details.iter().all(|detail| detail.label != *label)
                            });
                            let headers_encrypted =
                                document.properties.header_encrypted == Some(true);
                            rows.extend(details.iter().map(|detail| {
                                let value = match detail.label {
                                    "Password" => document
                                        .snapshot
                                        .password_status()
                                        .summary(headers_encrypted)
                                        .map_or_else(
                                            || bounded_display(&detail.value),
                                            str::to_owned,
                                        ),
                                    _ => info_card_value(detail),
                                };
                                (detail.label, value)
                            }));
                            let card = if self.windows_workspace {
                                windows_workspace::properties(ui,&rows)
                            } else {
                                macos_inspector_card(ui, &rows)
                            };
                            // Its context menu opens the file another way
                            // when Info lists "Can also open as" (#53).
                            self.info_card_context_menu(ui, card);
                            // Why the archive is read only is given once,
                            // with the other unavailable operations below.
                            ui.add_space(12.0);
                            #[cfg(not(target_os = "macos"))]
                            if self.selected_preview_entry(document).is_some() {
                                ui.add_space(12.0);
                                horizontal_hairline(ui);
                                ui.add_space(8.0);
                                self.checksum_bar(ui, document);
                            }
                            // Below the checksum, which a short inspector
                            // must still show without scrolling.
                            if let Some(row) = implementation_row(document) {
                                ui.add_space(8.0);
                                self.inspector_properties(ui, &[row], MACOS_PROPERTY_ROW_HEIGHT);
                            }
                            show_unavailable_reasons(ui, document);
                            ui.add_space(8.0);
                            if !self.windows_workspace || self.verified_test_summary(document).is_none() {
                                ui.small("Payload integrity has not been verified for the entire archive.");
                            }
                            self.archive_diagnostics(ui, document);
                        }
                    });
            });
        if let Some(style) = content_style {
            ui.set_style(style);
        }
    }

    fn selected_preview_entry<'a>(
        &self,
        document: &'a PreparedDocument,
    ) -> Option<&'a ArchiveEntry> {
        self.selected
            .and_then(|id| document.entry(id))
            .filter(|entry| !entry.is_directory && self.selected_folder.is_none())
    }

    fn inspector_file_preview(
        &mut self,
        ui: &mut egui::Ui,
        document: &PreparedDocument,
        display: PreviewDisplay,
    ) {
        #[cfg(target_os = "macos")]
        if self.source_changed {
            ui.weak("Reopen the archive to preview this file.");
            return;
        }
        let Some(entry) = self.selected_preview_entry(document) else {
            ui.weak("Select a file.");
            return;
        };
        if let Some(preview) = self
            .preview
            .as_ref()
            .filter(|preview| preview.preview.entry_id == entry.id)
        {
            if display == PreviewDisplay::ImageOrText
                && !preview.pdf
                && preview.image.is_none()
                && preview.text_rows.is_none()
            {
                let image_error = preview.image_error.as_deref();
                ui.vertical_centered(|ui| {
                    let actions_height = ui.text_style_height(&egui::TextStyle::Body)
                        + ui.text_style_height(&egui::TextStyle::Button)
                        + 3.0 * ui.spacing().item_spacing.y;
                    let size = ui
                        .available_width()
                        .min(256.0)
                        .min((ui.available_height() - actions_height).max(28.0));
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                    paint_file_type_icon(
                        &mut self.file_icons,
                        ui,
                        rect,
                        Some(&entry.name.display),
                        None,
                        false,
                        ui.visuals().text_color(),
                    );
                    let notice = if cfg!(target_os = "macos") && preview.preview.crc32_verified {
                        ui.weak("Data verified · No visual preview")
                    } else {
                        ui.weak("Preview unavailable for this file.")
                    };
                    if let Some(error) = image_error {
                        notice.on_hover_text(error);
                    }
                    if ui.link("View in Hex").clicked() {
                        self.inspector_tab = 2;
                    }
                });
            } else {
                self.preview_view(ui, display);
            }
        } else if let Err(error) = document
            .snapshot
            .check_entry(EntryAccess::Preview, entry.id)
        {
            self.preview_unavailable(ui, &error, entry.id);
        } else if preview_exceeds_limit(&document.snapshot, entry) {
            self.large_preview_controls(ui, entry, PreviewOrigin::Inspector);
        } else if self.preview_is_loading(entry.id) {
            self.show_preview_loading(ui);
        } else if ui
            .add_enabled(
                self.toolbar_state().can_preview,
                egui::Button::new("Load preview"),
            )
            .clicked()
        {
            self.preview_requested(ui.ctx());
        }
    }

    fn inspector_overview(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        if self.windows_workspace && self.selection_count() > 1 {
            inspector_section_heading(ui, &format!("{} items selected", self.selection_count()));
            ui.add_space(16.0);
            if let Some(totals) = document.selected_totals(
                &self.selected_entries,
                &self.selected_folders,
                &self.selected_staged,
            ) {
                let mut rows = vec![
                    ("Contents", counted(totals.entries, "file", "files")),
                    ("Size", total_size(totals.size, totals.size_unknown)),
                    ("Compressed", compressed_total(totals)),
                ];
                if let (Some(size), Some(packed)) = (totals.known_size(), totals.known_packed())
                    && size > 0
                {
                    rows.push(("Packed ratio", size_ratio(size, packed)));
                }
                self.inspector_properties(ui, &rows, MACOS_PROPERTY_ROW_HEIGHT);
                if !self.selected_folders.is_empty() {
                    ui.small("Files inside selected folders count once.");
                }
            } else {
                ui.label("Open the extraction preview to calculate output sizes.");
            }
            if !self.selected_staged.is_empty() || document.edits.is_dirty() {
                ui.small(
                    "These totals include staged changes. Save to include them in extracted files.",
                );
            }
        }
        #[cfg(target_os = "macos")]
        if self.selection_count() > 1 {
            self.selection_overview(ui, document);
            return;
        }
        // The richer filename and staged-entry controls remain available for
        // a selection. The archive overview uses Preview's quiet property-card
        // grammar instead of a centered form made of loose label/value pairs.
        if self.selected.is_some()
            || self.selected_folder.is_some()
            || self.selected_staged_item(document).is_some()
        {
            self.inspector_info(ui, document);
            return;
        }

        if self.windows_workspace {
            self.windows_archive_overview(ui, document);
            return;
        }
        inspector_section_heading(ui, "Archive info");
        ui.add_space(18.0);
        let rows = [
            ("Entries", archive_entries(document).to_string()),
            (
                "Size",
                total_size(document.totals.size, document.totals.size_unknown),
            ),
            ("Compressed", compressed_total(document.totals)),
        ];
        macos_inspector_card(ui, &rows);
        ui.add_space(18.0);
        #[cfg(target_os = "macos")]
        if document.snapshot.inside_encrypted_layer()
            && let Some(parent) = self.parent_archive_label()
        {
            ui.strong("Read-only archive");
            let capabilities = document.snapshot.capabilities();
            let message = if capabilities.supports(ArchiveCapability::Preview)
                && capabilities.supports(ArchiveCapability::Extract)
            {
                "This copy came from an encrypted entry. You can preview and extract its files."
            } else {
                "This copy came from an encrypted entry. You can’t save changes to it."
            };
            ui.label(message);
            ui.add_space(6.0);
            if ui
                .add_enabled_ui(self.workspace_idle(), |ui| {
                    ui.link(format!("Back to {parent}"))
                })
                .inner
                .clicked()
            {
                self.leave_levels(1, ui.ctx());
                return;
            }
        } else {
            ui.label("Select an item to see its properties and preview.");
        }
        #[cfg(not(target_os = "macos"))]
        ui.label("Select an item to see its properties and preview.");
        ui.add_space(18.0);
        self.archive_comment_editor(ui, document);
        ui.add_space(10.0);
        ui.collapsing("Archive metadata", |ui| {
            let rows = [
                (
                    "Provider",
                    format!(
                        "{} {}",
                        document.properties.provider, document.properties.provider_version
                    ),
                ),
                (
                    "Volumes",
                    document
                        .properties
                        .volume_count
                        .map_or_else(|| "Unknown".into(), |count| count.to_string()),
                ),
                (
                    "Encrypted entries",
                    document.properties.archive.encrypted_entries.to_string(),
                ),
            ];
            let mut rows = rows.to_vec();
            rows.retain(|(label, _)| general_row_applies(&document.properties, label));
            rows.extend(implementation_row(document));
            macos_inspector_card(ui, &rows);
            show_unavailable_reasons(ui, document);
            ui.add_space(8.0);
            ui.small("Payload integrity has not been verified.");
            self.archive_diagnostics(ui, document);
            show_hex(ui, "archive_comment", &document.snapshot.comment_hex);
        });
    }

    fn inspector_properties(&self, ui: &mut egui::Ui, rows: &[(&str, String)], row_height: f32) {
        if self.windows_workspace {
            horizontal_hairline(ui);
            ui.add_space(6.);
            for (name, value) in rows {
                windows_workspace::property(ui, name, value);
            }
        } else if cfg!(target_os = "macos") || self.uses_inspector_tabs() {
            macos_inspector_card_with_height(ui, rows, row_height);
        } else {
            for (name, value) in rows {
                inspector_property(ui, name, value);
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn inspector_record(ui: &mut egui::Ui, document: &PreparedDocument, entry: &ArchiveEntry) {
        if arcforge_core::archive::is_hidden_archive_path(&entry.name.display) {
            inspector_property(ui, "Visibility", "Hidden");
        }
        let count = document.path_count(&entry.name.display);
        if count > 1 {
            ui.label(format!(
                "Index {} · {count} entries have this path",
                entry.id
            ));
        }
    }

    fn inspector_info(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        if let Some(entry) = self.selected.and_then(|id| document.entry(id)) {
            let totals = self
                .selected_folder
                .as_ref()
                .and_then(|folder| document.folders.binary_search(folder).ok())
                .map(|folder| document.folder_totals[folder]);
            let has_preview = self.uses_inspector_tabs() && !entry.is_directory && totals.is_none();
            let windows_preview = if self.windows_workspace && has_preview {
                self.windows_preview_header(ui, document, entry)
            } else {
                None
            };
            if windows_preview.is_none() {
                self.inspector_file_heading(ui, entry, has_preview);
            }
            #[cfg(target_os = "macos")]
            if totals.is_some() {
                self.folder_pictures(ui, document);
            }
            #[cfg(target_os = "macos")]
            if totals.is_none() && !entry.is_directory {
                Self::inspector_record(ui, document, entry);
            }
            if let Some(input) = document.edits.files().replaced.get(&entry.id) {
                ui.small(format!(
                    "Staged replacement · {}",
                    detailed_size(input.size)
                ));
                ui.small(native_path::bounded(&input.source))
                    .on_hover_text(native_path::display(&input.source));
                ui.weak("Properties and preview below describe the saved file until you save.");
            }
            let path = entry
                .name
                .display
                .trim_end_matches('/')
                .rsplit_once('/')
                .map_or("Archive root", |(path, _)| path);
            let own = totals.unwrap_or_else(|| jobs::FolderTotals::of(entry));
            let (size, packed) = (own.known_size(), own.known_packed());
            let mut rows = vec![
                ("Path", bounded_display(path)),
                (
                    "Kind",
                    apple_double_view::kind(document, entry)
                        .map_or_else(|| entry_kind(entry), str::to_owned),
                ),
                ("Size", total_size(own.size, own.size_unknown)),
                ("Compressed", compressed_total(own)),
            ];
            rows.push(("Modified", columns::modified(entry)));
            rows.push(("Attributes", unix_permissions(entry)));
            if !own.pending_compression {
                rows.push(("Ratio", known_ratio(size, packed)));
            }
            if let Some(totals) = totals {
                rows.push(("Items", totals.entries.to_string()));
            }
            // Facts only this format records for the entry, such as a RAR
            // entry's dictionary or link target.
            let properties = arcforge_core::archive::entry_properties(&document.snapshot, entry);
            rows.extend(
                properties
                    .format_details
                    .iter()
                    .map(|detail| (detail.label, bounded_display(&detail.value))),
            );
            if totals.is_none()
                && let Some(verdict) = self.test_verdict(entry.id)
            {
                let result = testing::verdict_text(verdict);
                if cfg!(target_os = "macos") {
                    rows.insert(0, ("Test", bounded_display(&result)));
                } else {
                    rows.push(("Test", result));
                }
            }
            let tabbed_overview = self.uses_inspector_tabs();
            let card = tabbed_overview.then(|| {
                // The Windows pane already insets its flat list. Reserving
                // another pair of card margins can stack every property
                // for a single long label such as Extended attributes.
                if self.windows_workspace {
                    InspectorCardLayout::measure_with_inset(ui, &rows, 0.)
                } else {
                    InspectorCardLayout::measure(ui, &rows)
                }
            });
            let mut property_height = MACOS_PROPERTY_ROW_HEIGHT;
            // The space, preview height and floor of a prepared File tab
            // preview.
            #[cfg(feature = "native-capture")]
            let mut capture_file_tab = None;
            #[cfg(feature = "native-capture")]
            let mut windows_details = None;
            // The room the split kept for the metadata section, and the
            // tab's height it was a share of.
            let mut section_room: Option<(f32, f32)> = None;
            // The compact tab already separates the heading, preview and
            // property rows. Budget the actual gaps used below, leaving
            // room for the disclosure even with eleven RAR properties.
            let compact_tab = self.windows_workspace && windows_preview.is_none() && has_preview;
            let (before_preview, before_card, before_details) = if compact_tab {
                (2., 4., 2.)
            } else {
                (12., 22., 10.)
            };
            // The File tab of an AppleDouble file shows its metadata in
            // place of a preview; the Hex tab keeps its bytes (#554).
            if windows_preview.is_none()
                && let Some(card) = &card
                && self.selected_preview_entry(document).is_some()
                && !apple_double_view::replaces_preview(document, entry)
            {
                ui.add_space(before_preview);
                let prepared = self
                    .preview
                    .as_ref()
                    .is_some_and(|preview| preview.preview.entry_id == entry.id);
                let section_height = self.apple_double_section_height;
                let mut preview = |ui: &mut egui::Ui| {
                    self.inspector_file_preview(ui, document, PreviewDisplay::ImageOrText);
                };
                if prepared {
                    // Leave room for the card, its margins and the closed
                    // metadata header. Expanded details can extend the scroll area.
                    let reserve = before_card
                        + before_details
                        + 3.0 * ui.spacing().item_spacing.y
                        + ui.spacing().interact_size.y;
                    let floor = file_preview_floor(ui);
                    let available = ui.available_height();
                    // Room for the item's macOS metadata section, up to
                    // SECTION_SHARE of the tab, so its heading, source and
                    // summary show without scrolling (#554).
                    let section = section_height.min(available * SECTION_SHARE);
                    section_room = Some((section, available));
                    let reserve = reserve + section;
                    let split = card.split_preview(available, reserve, rows.len(), floor);
                    property_height = split.row;
                    let height = split.preview;
                    #[cfg(feature = "native-capture")]
                    {
                        capture_file_tab = Some((available, height, floor));
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_height(height);
                            preview(ui);
                        },
                    );
                } else {
                    preview(ui);
                }
            }
            if windows_preview.is_none() {
                ui.add_space(before_card);
            }
            if let Some(_preview) = windows_preview {
                let _details = self.windows_preview_properties(ui, document, entry, &rows);
                #[cfg(feature = "native-capture")]
                {
                    windows_details = Some((_preview, _details));
                }
            } else if let Some(card) = card {
                card.show(ui, &rows, property_height);
            } else {
                self.inspector_properties(ui, &rows, property_height);
            }
            let section_top = ui.cursor().top();
            self.apple_double_section(ui, document);
            let section_height = ui.cursor().top() - section_top;
            if section_height != self.apple_double_section_height {
                self.apple_double_section_height = section_height;
                // Lay the tab out again when the room the split keeps for
                // the section no longer matches it.
                if section_room.is_some_and(|(kept, available)| {
                    (section_height.min(available * SECTION_SHARE) - kept).abs() > 0.5
                }) {
                    ui.ctx()
                        .request_discard("the macOS metadata section changed height");
                }
            }
            ui.add_space(before_details);
            let issue = matches!(
                entry.name.state,
                NameState::Invalid | NameState::Conflict | NameState::Provisional
            );
            let _metadata = egui::CollapsingHeader::new("Filename and archive metadata").id_salt(("entry_filename_metadata", &document.snapshot.id, entry.id)).default_open(issue && !tabbed_overview).show(ui, |ui| {
                let policy = self.policy.clone();
                let mut overridden = policy.entries.contains_key(&entry.id);
                let mut choice = policy.entries.get(&entry.id).copied().unwrap_or(policy.archive);
                let mut changed = false;
                let mut selected_candidate = None;
                let mut encoding_button = None;
                ui.add_enabled_ui(self.can_edit_inspector_filename(), |ui| {
                    if !entry.name.candidates.is_empty() {
                        ui.label(appearance::strong(ui, "Names recorded in the archive"));
                        for candidate in &entry.name.candidates {
                            let label = format!("{}: {}", name_candidate_origin(candidate.id), bounded_display(&candidate.display));
                            let response = ui.radio(choice.representation == Some(candidate.id), appearance::window_text(ui, label));
                            #[cfg(feature = "native-capture")]
                            if candidate.id == NameCandidateId::LocalUnicode(0) {
                                self.capture_filename_control = Some((response.rect, ui.clip_rect()));
                            }
                            if response.clicked() {
                                selected_candidate = Some(candidate.id);
                            }
                        }
                        if entry.name.provenance == NameProvenance::StagedRename {
                            ui.small("The staged rename remains the current filename.");
                        }
                        ui.small("Choose a recorded name, or use a codec below to read the original bytes.");
                        ui.add_space(6.0);
                    }
                    changed |= ui.checkbox(&mut overridden, appearance::window_text(ui, "Override this entry's filename interpretation")).changed();
                    if overridden {
                        let button = row_menu::native_choice_button(
                            ui, "Filename encoding", filename_encoding_label(choice), ENCODING_BUTTON_WIDTH,
                        );
                        if button.clicked() {
                            encoding_button = Some(button);
                        }
                        let before = choice;
                        filename_recovery_checkbox(ui, &mut choice);
                        changed |= before != choice;
                    }
                });
                if let Some(candidate) = selected_candidate {
                    self.choose_name_candidate(entry.id, candidate, ui.ctx());
                } else if changed {
                    self.preview_filename_choice(filename_review::ReviewScope::Entry(entry.id),
                        if overridden { choice } else { FilenameChoice::default() }, ui.ctx());
                } else if let Some(button) = encoding_button {
                    self.open_inspector_filename_menu(entry.id, &button);
                }
                ui.small("Choices open a full-path review before Apply. Interpretation preserves original archive bytes.");
                ui.label(format!("Entry ID: {}", entry.id));
                ui.label(format!("Method: {}", method_label(entry)));
                ui.label(format!("Encrypted: {}", if entry.encrypted { "Yes" } else { "No" }));
                ui.label(format!("Payload reading: {}", if properties.payload_read_supported { "Supported, subject to validation and limits" } else { "Unavailable" }));
                if let Some(reason) = properties.payload_limitation { ui.weak(reason); }
                if let Some(comment) = properties.comment.text { ui.label(format!("Comment: {}", bounded_display(&comment))); }
                else if properties.comment.byte_length != 0 { ui.weak("Entry comment encoding is unknown or invalid."); }
                ui.label(format!("Name state: {:?}", entry.name.state));
                ui.label(format!("Evidence: {:?}", entry.name.provenance));
                ui.label(format!("Encoding: {}", entry.name.encoding.map(FilenameEncoding::label).unwrap_or("Unresolved")));
                show_diagnostics(ui, &entry.name.diagnostics);
                // Two copies of each header exist only in ZIP.
                if document.snapshot.capabilities().format.id.starts_with("zip") {
                    ui.collapsing("Central directory filename bytes (hex)", |ui| show_hex(ui, ("raw_name", entry.id), &entry.raw_name_hex));
                    ui.collapsing("Local header filename bytes (hex)", |ui| show_hex(ui, ("raw_local_name", entry.id), &entry.raw_local_name_hex));
                    ui.collapsing("Central directory extra fields (hex)", |ui| show_hex(ui, ("raw_extra", entry.id), &entry.raw_extra_hex));
                    ui.collapsing("Local header extra fields (hex)", |ui| show_hex(ui, ("raw_local_extra", entry.id), &entry.raw_local_extra_hex));
                    ui.small(format!("Header flags: central 0x{:04x}; local 0x{:04x}", entry.flags, entry.local_flags));
                    ui.collapsing("Original entry comment (hex)", |ui| show_hex(ui, ("raw_comment", entry.id), &entry.raw_comment_hex));
                } else {
                    ui.collapsing("Filename bytes (hex)", |ui| show_hex(ui, ("raw_name", entry.id), &entry.raw_name_hex));
                }
                show_diagnostics(ui, &entry.warnings);
            });
            #[cfg(feature = "native-capture")]
            if _metadata.body_response.is_none()
                && entry
                    .name
                    .candidates
                    .iter()
                    .any(|candidate| candidate.id == NameCandidateId::LocalUnicode(0))
            {
                self.capture_filename_disclosure =
                    Some((_metadata.header_response.rect, ui.clip_rect()));
            }
            #[cfg(feature = "native-capture")]
            if let Some((preview, details)) = windows_details {
                // In the reading layout one expandable row replaces the old
                // card. Measure the actual viewport and both disclosures.
                let visible = ui.clip_rect();
                let text = self.preview.as_ref().is_some_and(|p| p.image.is_none());
                self.capture_file_tab = Some(native_capture::InspectorLayout::new(
                    visible.bottom() - preview.top(),
                    preview.height(),
                    if text {
                        windows_workspace::TEXT_PREVIEW_FLOOR
                    } else {
                        64.
                    },
                    details.height(),
                    1,
                    details.union(_metadata.header_response.rect),
                    visible,
                ));
            }
            #[cfg(feature = "native-capture")]
            if let Some((available, preview, floor)) = capture_file_tab {
                self.capture_file_tab = Some(native_capture::InspectorLayout::new(
                    available,
                    preview,
                    floor,
                    property_height,
                    rows.len(),
                    _metadata.header_response.rect,
                    ui.clip_rect(),
                ));
            }
        } else if let Some((path, copy)) = self.selected_staged_item(document) {
            centered_heading(ui, &display_basename(copy));
            ui.add_space(22.0);
            let parent = path
                .rsplit_once('/')
                .map_or("Archive root", |(parent, _)| parent);
            let mut rows = vec![
                ("Path", bounded_display(parent)),
                ("Kind", entry_kind(copy)),
                ("Size", known_size(copy.recorded_size())),
            ];
            if !document.edits.files().added.contains_key(path) {
                rows.push(("Compressed", known_size(copy.recorded_packed_size())));
                rows.push(("Modified", columns::modified(copy)));
            }
            self.inspector_properties(ui, &rows, MACOS_PROPERTY_ROW_HEIGHT);
            ui.add_space(12.0);
            if let Some(input) = document.edits.files().added.get(path) {
                ui.small("Save verifies this file on disk before adding it.");
                ui.small(native_path::bounded(&input.source))
                    .on_hover_text(native_path::display(&input.source));
            } else {
                ui.small(format!(
                    "A copy of {}. Save writes the original's compressed data unchanged.",
                    copy_source(document, path)
                ));
            }
        } else if let Some(folder) = &self.selected_folder {
            centered_heading(
                ui,
                &bounded_display(
                    folder
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(folder),
                ),
            );
            ui.add_space(22.0);
            #[cfg(target_os = "macos")]
            let owned = folder.clone();
            #[cfg(target_os = "macos")]
            self.folder_pictures(ui, document);
            #[cfg(target_os = "macos")]
            let folder = &owned;
            let parent = folder
                .trim_end_matches('/')
                .rsplit_once('/')
                .map_or("Archive root", |(path, _)| path);
            let mut rows = vec![("Path", bounded_display(parent)), ("Kind", "Folder".into())];
            if let Ok(index) = document.folders.binary_search(folder) {
                let totals = document.folder_totals[index];
                rows.push(("Size", total_size(totals.size, totals.size_unknown)));
                rows.push(("Compressed", compressed_total(totals)));
                if !totals.pending_compression {
                    rows.push((
                        "Ratio",
                        known_ratio(totals.known_size(), totals.known_packed()),
                    ));
                }
                rows.push(("Items", totals.entries.to_string()));
            }
            self.inspector_properties(ui, &rows, MACOS_PROPERTY_ROW_HEIGHT);
            ui.add_space(12.0);
            if document.edits.files().added.contains_key(folder.as_str()) {
                ui.small("Save adds this folder from disk.");
            } else if document.edits.new_folders().contains(folder.as_str()) {
                ui.small(new_folder::NEW_FOLDER_NOTE);
            } else {
                ui.small(
                    "This folder is inferred from entry paths. Extraction includes its descendants.",
                );
            }
            self.apple_double_section(ui, document);
        } else {
            inspector_section_heading(ui, "Archive info");
            ui.add_space(22.0);
            inspector_property(ui, "Entries", &archive_entries(document).to_string());
            inspector_property(
                ui,
                "Size",
                &total_size(document.totals.size, document.totals.size_unknown),
            );
            inspector_property(ui, "Compressed", &compressed_total(document.totals));
            ui.add_space(16.0);
            ui.weak("Select an item to see its properties and preview.");
            self.archive_comment_editor(ui, document);
            ui.add_space(8.0);
            ui.collapsing("Archive metadata", |ui| {
                inspector_property(
                    ui,
                    "Provider",
                    &format!(
                        "{} {}",
                        document.properties.provider, document.properties.provider_version
                    ),
                );
                let applies = |label| general_row_applies(&document.properties, label);
                if applies("Volumes") {
                    inspector_property(
                        ui,
                        "Volumes",
                        &document
                            .properties
                            .volume_count
                            .map_or_else(|| "Unknown".into(), |count| count.to_string()),
                    );
                }
                if applies("Encrypted entries") {
                    inspector_property(
                        ui,
                        "Encrypted entries",
                        &document.properties.archive.encrypted_entries.to_string(),
                    );
                }
                if applies("Header encryption") {
                    inspector_property(
                        ui,
                        "Header encryption",
                        document
                            .properties
                            .header_encrypted
                            .map_or("Unknown", |value| if value { "Declared" } else { "No" }),
                    );
                }
                inspector_property(
                    ui,
                    "Save copy",
                    if document.properties.save_copy_supported {
                        "Supported"
                    } else {
                        "Unavailable"
                    },
                );
                inspector_property(
                    ui,
                    "Provider writing",
                    if document.properties.provider_write_supported {
                        "Supported"
                    } else {
                        "Unavailable"
                    },
                );
                if let Some((label, text)) = implementation_row(document) {
                    inspector_property(ui, label, &text);
                }
                show_unavailable_reasons(ui, document);
                ui.small("Payload integrity has not been verified.");
                self.archive_diagnostics(ui, document);
                show_hex(ui, "archive_comment", &document.snapshot.comment_hex);
            });
        }
    }

    /// Keep the recorded properties beside the checksum even after choosing
    /// SHA-256. A digest belongs to one saved member of this document.
    #[cfg(target_os = "macos")]
    fn checksum_record(
        &mut self,
        ui: &mut egui::Ui,
        document: &PreparedDocument,
        entry: &ArchiveEntry,
    ) {
        self.inspector_file_heading(ui, entry, true);
        Self::inspector_record(ui, document, entry);
        if self.source_changed {
            ui.weak("The archive changed on disk.");
            ui.add_space(12.0);
            return;
        }
        let parent = entry
            .name
            .display
            .rsplit_once('/')
            .map_or("Archive root", |(path, _)| path);
        let totals = jobs::FolderTotals::of(entry);
        let mut rows = vec![
            ("Path", bounded_display(parent)),
            (
                "Kind",
                apple_double_view::kind(document, entry)
                    .map_or_else(|| entry_kind(entry), str::to_owned),
            ),
            ("Size", total_size(totals.size, totals.size_unknown)),
            ("Compressed", compressed_total(totals)),
            (
                "Ratio",
                known_ratio(totals.known_size(), totals.known_packed()),
            ),
            ("Modified", columns::modified(entry)),
            ("Method", method_label(entry).into_owned()),
            (
                "Encryption",
                if entry.encrypted { "Encrypted" } else { "None" }.to_owned(),
            ),
            ("Attributes", unix_permissions(entry)),
            (
                "Recorded CRC32",
                entry
                    .recorded_crc32()
                    .map_or_else(|| "Not recorded".into(), |crc| format!("{crc:08x}")),
            ),
        ];
        if let Some(preview) = &self.preview
            && preview.preview.entry_id == entry.id
            && let Some([width, height]) = preview.image_dimensions
        {
            rows.insert(2, ("Dimensions", format!("{width} × {height}")));
        }
        ui.add_space(8.0);
        self.inspector_properties(ui, &rows, MACOS_COMPACT_PROPERTY_ROW_HEIGHT);
        ui.add_space(8.0);
        if document.edits.files().replaced.contains_key(&entry.id) {
            ui.weak("These properties describe the saved file. Save the replacement to compute its SHA-256.");
        }
        self.checksum_bar(ui, document);
        ui.add_space(12.0);
        horizontal_hairline(ui);
        ui.add_space(12.0);
        if self.uses_native_inspector_tabs() {
            self.show_name_evidence(ui, document, entry);
        }
    }

    fn checksum_bar(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        #[cfg(target_os = "macos")]
        if self.source_changed {
            ui.weak("The archive changed on disk.");
            return;
        }
        let compact = ui.available_width() < 190.0;
        let entry = self.selected_preview_entry(document);
        let hash_entry = self.hashable_selection();
        let algorithm = self.testing.checksum_algorithm;
        let exceeds_limit = self.uses_inspector_tabs()
            && entry.is_some_and(|entry| preview_exceeds_limit(&document.snapshot, entry));
        let menu_open = self.drawn_menu_open() || self.context_menu.is_some();
        let controls = |ui: &mut egui::Ui| {
            let button = row_menu::popup_button(
                ui,
                entry.is_some(),
                "Checksum algorithm",
                algorithm.label(),
                None,
            );
            remember_checksum_focus(&button);
            if button.clicked() && !menu_open {
                let entries = [ChecksumAlgorithm::Crc32, ChecksumAlgorithm::Sha256]
                    .into_iter()
                    .map(|choice| MenuEntry::Item {
                        title: choice.label().into(),
                        enabled: choice == ChecksumAlgorithm::Crc32 || hash_entry.is_some(),
                        checked: Some(choice == algorithm),
                        radio: true,
                        shortcut: None,
                        command: MenuCommand::ShowChecksum(choice),
                    })
                    .collect();
                self.open_choice_menu(entries, &button);
            }
            let ready = !menu_open
                && !self.blocks_selection
                && !self.source_changed
                && self.workspace_idle();
            match algorithm {
                ChecksumAlgorithm::Crc32 => {
                    let refresh = icon_button(
                        ui,
                        LineIcon::Refresh,
                        "Read the complete preview and verify its data",
                        ready && entry.is_some() && !exceeds_limit,
                        false,
                    );
                    remember_checksum_focus(&refresh);
                    if refresh.clicked() {
                        self.preview_requested(ui.ctx());
                    }
                }
                ChecksumAlgorithm::Sha256 => {
                    let compute =
                        ui.add_enabled(ready && hash_entry.is_some(), egui::Button::new("Compute"));
                    remember_checksum_focus(&compute);
                    if compute.clicked()
                        && let Some(entry) = hash_entry
                    {
                        self.start_entry_hash(entry, ui.ctx());
                    }
                }
            }
            let value = match algorithm {
                ChecksumAlgorithm::Crc32 => entry
                    .and_then(ArchiveEntry::recorded_crc32)
                    .map(|crc| format!("{crc:08x}")),
                ChecksumAlgorithm::Sha256 => hash_entry
                    .and_then(|entry| self.entry_hash(entry))
                    .and_then(|result| result.sha256.clone()),
            };
            let copy = |ui: &mut egui::Ui| {
                let tooltip = match algorithm {
                    ChecksumAlgorithm::Crc32 => "Copy CRC32",
                    ChecksumAlgorithm::Sha256 => "Copy SHA-256",
                };
                let copy = icon_button(ui, LineIcon::Copy, tooltip, value.is_some(), false);
                remember_checksum_focus(&copy);
                if copy.clicked()
                    && let Some(value) = value
                {
                    #[cfg(target_os = "macos")]
                    self.copy_with_notice(
                        ui.ctx(),
                        &value,
                        match algorithm {
                            ChecksumAlgorithm::Crc32 => ("CRC32 copied.", "CRC32 copied"),
                            ChecksumAlgorithm::Sha256 => ("SHA-256 copied.", "SHA-256 copied"),
                        },
                        (
                            "The clipboard did not accept the checksum. Try again.",
                            "Copy failed",
                        ),
                    );
                    #[cfg(not(target_os = "macos"))]
                    ui.ctx().copy_text(value);
                }
            };
            if compact {
                copy(ui);
            } else {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), copy);
            }
        };
        if compact {
            ui.horizontal_wrapped(controls);
        } else {
            ui.horizontal(controls);
        }
        if algorithm == ChecksumAlgorithm::Sha256 {
            self.sha256_result(ui, hash_entry);
        } else if let Some(entry) = entry {
            ui.horizontal_wrapped(|ui| {
                let Some(crc32) = entry.recorded_crc32() else {
                    ui.monospace("Not recorded");
                    return;
                };
                ui.monospace(format!("{crc32:08x}"));
                let verified = !self.source_changed
                    && self.preview.as_ref().is_some_and(|preview| {
                        preview.preview.entry_id == entry.id && preview.preview.crc32_verified
                    });
                ui.label(
                    egui::RichText::new(if verified {
                        "Verified"
                    } else {
                        "Archive value"
                    })
                    .small()
                    .color(quiet_color(ui)),
                );
            });
            if exceeds_limit
                && !self
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.preview.entry_id == entry.id)
            {
                self.large_preview_controls(ui, entry, PreviewOrigin::Inspector);
            }
        } else {
            ui.weak("Select a file to inspect its checksum.");
        }
    }

    fn sha256_result(&self, ui: &mut egui::Ui, entry: Option<EntryId>) {
        if let Some(result) = entry.and_then(|entry| self.entry_hash(entry)) {
            if let Some(digest) = &result.sha256 {
                ui.add(egui::Label::new(egui::RichText::new(digest).monospace()).wrap());
            } else if let Some(reason) = result.verdict.reason() {
                ui.weak(reason);
            }
        } else if self.testing.hash_entry.is_some() {
            ui.weak(&self.status);
        } else if entry.is_none() {
            ui.weak("Select one saved file to compute its SHA-256.");
        } else if cfg!(target_os = "macos") {
            ui.weak("Reads the complete saved file.");
        }
    }

    /// Choose File… for the file that has the data which the archive lacks.
    fn choose_missing_source_button(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let button = egui::Button::new(open_failure::FailureAction::ChooseFile.label());
        let enabled = self.can_choose_missing_source();
        if ui.add_enabled(enabled, button).clicked() {
            self.choose_missing_source();
        }
    }

    /// The warnings of the archive, and what can be done about missing data.
    fn archive_diagnostics(&mut self, ui: &mut egui::Ui, document: &PreparedDocument) {
        show_diagnostics(ui, &document.snapshot.warnings);
        if document.snapshot.missing_source().is_some() {
            self.choose_missing_source_button(ui);
        }
    }

    /// Why an entry has no preview. An encrypted entry offers Enter
    /// Password, which asks with the platform's prompt and then loads the
    /// preview with the password the session keeps.
    fn preview_unavailable(&mut self, ui: &mut egui::Ui, error: &ArchiveError, entry: EntryId) {
        if let Some((kind, name, _)) = open_failure::selectable_source(error) {
            if kind == SidecarKind::BASE_WIM {
                ui.label("The data of this file is in another WIM.");
                ui.weak("The archive was made against that WIM and does not name it.");
                self.choose_missing_source_button(ui);
                return;
            }
            ui.label(format!("This file needs “{name}”."));
            ui.weak("Choose Preview to locate it. The rest of the archive stays open.");
            return;
        }
        let (label, hint) = match error {
            ArchiveError::PasswordRequired { entry_id: Some(_) } => (
                "This file is encrypted.",
                "Enter the archive's password to preview, open, or extract it.",
            ),
            ArchiveError::DamagedOrEncrypted { .. } => (
                "This file is damaged or has a password.",
                "The archive does not say which. If the file has a password, enter it to preview, open, or extract the file.",
            ),
            _ => ("", ""),
        };
        // Without a native prompt there is nothing to offer here.
        if label.is_empty() || self.native_passwords.is_none() {
            ui.weak(native_path::archive_error(error));
            return;
        }
        ui.label(label);
        ui.weak(hint);
        let label = if cfg!(target_os = "windows") {
            "Enter password…"
        } else {
            "Enter Password…"
        };
        if ui
            .add_enabled(!self.password_pending(), egui::Button::new(label))
            .clicked()
            && let Some(document) = self.document.clone()
        {
            self.ask_password(
                password_prompt::Purpose::Unlock {
                    document,
                    entry: Some(entry),
                    resume: password_prompt::Resume::Preview(entry),
                },
                None,
            );
        }
    }

    fn large_preview_controls(
        &mut self,
        ui: &mut egui::Ui,
        entry: &ArchiveEntry,
        origin: PreviewOrigin,
    ) {
        if self.preview_is_loading(entry.id) {
            self.show_preview_loading(ui);
            return;
        }
        if let Some(error) = self.document.as_ref().and_then(|document| {
            document
                .snapshot
                .check_entry(EntryAccess::Preview, entry.id)
                .err()
        }) {
            self.preview_unavailable(ui, &error, entry.id);
            return;
        }
        let can_load = jobs::PreviewLoad::OnDemand.permits(entry);
        let paged = self
            .document
            .as_ref()
            .and_then(|document| paged_preview_for_large_file(&document.snapshot, entry));
        // A small file waits only because the archive is large.
        let large_archive = jobs::PreviewLoad::Automatic.permits(entry);
        ui.label(if large_archive {
            "Previewing this file reads more of the archive than an automatic preview."
        } else if can_load {
            "Load this large file on demand."
        } else {
            match paged {
                #[cfg(target_os = "macos")]
                Some(PagedPreview::Direct) => "4 KiB per page · Checksum unchecked",
                #[cfg(not(target_os = "macos"))]
                Some(PagedPreview::Direct) => "Jump to any part of this file.",
                Some(PagedPreview::Prepare) => "Preparing this preview uses temporary disk space.",
                None => "This file is too large to preview.",
            }
        });
        ui.small(format!("File size: {}", known_size(entry.recorded_size())));
        if can_load || paged.is_some() {
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let load = ui.add_enabled(
                self.toolbar_state().can_preview,
                egui::Button::new(if large_archive {
                    "Load Preview"
                } else {
                    match paged {
                        Some(PagedPreview::Direct) => "Open Paged Preview",
                        Some(PagedPreview::Prepare) if origin == PreviewOrigin::Window => {
                            "Prepare Paged Preview"
                        }
                        Some(PagedPreview::Prepare) => "Open Paged Preview",
                        None => "Load Full Preview",
                    }
                }),
            );
            if load.clicked() {
                if origin == PreviewOrigin::Inspector && load.has_focus() {
                    self.focus_pane_from_row(pane_focus::Pane::Inspector, ui.ctx());
                }
                match (paged, origin) {
                    (Some(_), PreviewOrigin::Inspector) => self.open_preview_window(ui.ctx()),
                    (Some(PagedPreview::Prepare), PreviewOrigin::Window) => {
                        if let Some(document) = self.document.clone() {
                            self.load_range_page(document, entry.id, None, 0, ui.ctx());
                        }
                    }
                    _ => self.load_preview(origin, ui.ctx()),
                }
            }
        } else {
            ui.small(format!(
                "Preview limit: {}",
                detailed_size(jobs::EXTENDED_PREVIEW_BYTES)
            ));
        }
    }

    fn preview_view(&mut self, ui: &mut egui::Ui, display: PreviewDisplay) {
        let Some(preview) = &self.preview else {
            return;
        };
        let window = display == PreviewDisplay::Window;
        let pane_scroller = (cfg!(target_os = "macos") && !window)
            .then_some(self.native_pane_scrollbars_always_visible);
        let switchable = matches!(display, PreviewDisplay::Switchable | PreviewDisplay::Window);
        let visual = if preview.pdf {
            Some("PDF")
        } else if preview.image.is_some() {
            Some("Image")
        } else if preview.formatted.is_some() {
            Some("Rendered")
        } else {
            None
        };
        // The inspector's File tab shows an image or text without a choice;
        // an HTML or Markdown document there can still switch between its
        // Rendered and Text views. Hex has its own tab.
        let formatted_choice =
            display == PreviewDisplay::ImageOrText && preview.formatted.is_some();
        #[cfg(target_os = "macos")]
        let visual = if window
            && preview.rich_text
            && self.embedded_quick_look.is_some()
            && !ui.ctx().embed_viewports()
            && !matches!(self.quick_look_phase, quick_look::Phase::ArcForge)
        {
            Some("Formatted")
        } else {
            visual
        };
        if window && ui.input(|input| input.pointer.any_pressed()) {
            self.preview_all_text_selected = false;
            self.preview_hex_copy = None;
        }
        if switchable || formatted_choice {
            ui.horizontal_wrapped(|ui| {
                if let Some(label) = visual
                    && ui
                        .selectable_label(self.preview_show_image, label)
                        .clicked()
                {
                    self.preview_show_image = true;
                }
                if preview.text_rows.is_some()
                    && ui
                        .selectable_label(
                            !(visual.is_some() && self.preview_show_image) && !self.preview_hex,
                            "Text (UTF-8)",
                        )
                        .clicked()
                {
                    self.preview_show_image = false;
                    self.preview_hex = false;
                }
                if switchable
                    && ui
                        .selectable_label(
                            !(visual.is_some() && self.preview_show_image) && self.preview_hex,
                            "Hex",
                        )
                        .clicked()
                {
                    self.preview_show_image = false;
                    self.preview_hex = true;
                }
                #[cfg(target_os = "macos")]
                if window
                    && self.preview_show_image
                    && preview.pdf
                    && self.embedded_quick_look.is_some()
                    && matches!(
                        self.quick_look_phase,
                        quick_look::Phase::Preparing(_) | quick_look::Phase::Ready { .. }
                    )
                    && ui.small_button("Use Built-In Viewer").clicked()
                {
                    self.preview_system_requested = false;
                    self.quick_look_phase = quick_look::Phase::ArcForge;
                }
            });
        }
        let show_image = match display {
            PreviewDisplay::Switchable | PreviewDisplay::Window => {
                visual.is_some() && self.preview_show_image
            }
            PreviewDisplay::ImageOrText => {
                preview.pdf
                    || preview.image.is_some()
                    || (formatted_choice && self.preview_show_image)
            }
            PreviewDisplay::Hex => false,
        };
        let show_hex = display == PreviewDisplay::Hex || (switchable && self.preview_hex);
        let rendered =
            show_image && !preview.pdf && preview.image.is_none() && preview.formatted.is_some();
        if window {
            let forwarded_copy = std::mem::take(&mut self.preview_copy_requested);
            if show_image && !rendered {
                self.preview_all_text_selected = false;
            } else {
                if ui
                    .input_mut(|input| keys::consume(input, egui::Modifiers::COMMAND, egui::Key::A))
                {
                    self.preview_all_text_selected = true;
                }
                let copy =
                    forwarded_copy || ui.input(|input| input.events.contains(&egui::Event::Copy));
                if copy {
                    self.preview_hex_copy = None;
                }
                if self.preview_all_text_selected && copy {
                    // The row labels can hold a partial selection of their
                    // own. Leave only this full-preview clipboard command.
                    ui.input_mut(|input| input.events.retain(|event| *event != egui::Event::Copy));
                    if show_hex {
                        let bytes = &preview.preview.bytes;
                        if bytes.len() > jobs::DESKTOP_PREVIEW_BYTES as usize {
                            self.preview_all_text_selected = false;
                            self.status =
                                "Select a smaller range to copy large Hex previews.".into();
                        } else if !cfg!(target_os = "macos") && bytes.len() <= 256 * 1024 {
                            if let Ok(text) =
                                jobs::format_preview_hex(bytes, &CancellationToken::new())
                            {
                                ui.ctx().copy_text(text);
                            }
                        } else {
                            #[cfg(target_os = "macos")]
                            {
                                self.inspector_hex.copy = None;
                            }
                            self.preview_hex_copy = PendingHexCopy::start(
                                Arc::clone(bytes),
                                ui.ctx(),
                                #[cfg(target_os = "macos")]
                                self.help.desktop.as_deref(),
                            );
                        }
                    } else if rendered && let Some(document) = &preview.formatted {
                        ui.ctx().copy_text(document.plain_text());
                    } else {
                        ui.ctx()
                            .copy_text(preview.preview.text().unwrap_or_default().to_owned());
                    }
                } else if forwarded_copy {
                    ui.input_mut(|input| input.events.push(egui::Event::Copy));
                }
            }
            if let Some(pending) = &self.preview_hex_copy {
                match pending.text.try_recv() {
                    Ok(text) => {
                        #[cfg(target_os = "macos")]
                        if let Some(desktop) = self.help.desktop.as_deref() {
                            if pending.publish(desktop, &text) == Some(false) {
                                self.status = "Could not copy Hex.".into();
                            }
                        } else {
                            ui.ctx().copy_text(text);
                        }
                        #[cfg(not(target_os = "macos"))]
                        ui.ctx().copy_text(text);
                        self.preview_hex_copy = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => self.preview_hex_copy = None,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        }
        #[cfg(target_os = "macos")]
        if window && let Some(host) = &mut self.embedded_quick_look {
            if show_image && !ui.ctx().embed_viewports() {
                match &self.quick_look_phase {
                    quick_look::Phase::Ready { file, .. } => {
                        if host.show(ui, file) {
                            return;
                        }
                        self.quick_look_phase = quick_look::Phase::ArcForge;
                        ui.ctx().request_repaint();
                    }
                    quick_look::Phase::Deciding | quick_look::Phase::Preparing(_) => {
                        (host.update)(EmbeddedQuickLookRequest::Release);
                        ui.weak("Preparing Quick Look…");
                        return;
                    }
                    quick_look::Phase::ArcForge => {}
                }
            } else if matches!(self.quick_look_phase, quick_look::Phase::Preparing(_)) {
                // Leaving the visual tab cancels an unfinished copy. When
                // returning to it, reuse the verified bytes already in memory.
                self.quick_look_phase = quick_look::Phase::Deciding;
            }
            (host.update)(
                if matches!(self.quick_look_phase, quick_look::Phase::Ready { .. }) {
                    EmbeddedQuickLookRequest::Hide
                } else {
                    EmbeddedQuickLookRequest::Release
                },
            );
        }
        if rendered && let Some(document) = &preview.formatted {
            ui.label(
                egui::RichText::new(preview_summary(&preview.preview))
                    .small()
                    .color(quiet_color(ui)),
            );
            let style = ui.style().clone();
            if let Some(always_visible) = pane_scroller {
                side_pane::macos_pane_scroll_style(ui, always_visible);
            }
            preview_formatted::show(
                ui,
                ("formatted-preview", preview.preview.entry_id, window),
                document,
                &mut self.preview_formatted_layouts[usize::from(window)],
                window && self.preview_all_text_selected,
            );
            ui.set_style(style);
            return;
        }
        if show_image && preview.pdf {
            if self.pdf_preview.is_none() {
                match preview_pdf::PdfPreview::start(Arc::clone(&preview.preview.bytes), ui.ctx()) {
                    Ok(Some(pdf)) => self.pdf_preview = Some(Ok(pdf)),
                    Ok(None) => ui
                        .ctx()
                        .request_repaint_after(std::time::Duration::from_millis(50)),
                    Err(error) => self.pdf_preview = Some(Err(error)),
                }
            }
            match &mut self.pdf_preview {
                Some(Ok(pdf)) => {
                    pdf.show(
                        ui,
                        ("pdf-preview", preview.preview.entry_id, window),
                        pane_scroller,
                        window,
                    );
                }
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().warn_fg_color, error.as_str());
                }
                None => preview_pdf::loading(ui),
            }
            #[cfg(target_os = "macos")]
            if display == PreviewDisplay::ImageOrText
                && self
                    .pdf_preview
                    .as_ref()
                    .is_some_and(|result| match result {
                        Ok(pdf) => pdf.failed_to_open(),
                        Err(_) => true,
                    })
                && ui.link("View in Hex").clicked()
            {
                self.inspector_tab = 2;
            }
            return;
        }
        if show_image
            && self.preview_texture.is_none()
            && let Some(image) = &preview.image
        {
            self.preview_texture = Some(ui.ctx().load_texture(
                format!(
                    "archive-image-{}-{}",
                    self.generation, preview.preview.entry_id
                ),
                image.clone(),
                egui::TextureOptions::LINEAR,
            ));
        }
        if display != PreviewDisplay::Hex
            && let Some(error) = &preview.image_error
        {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        if show_image && let Some(texture) = &self.preview_texture {
            if let Some(note) = &preview.image_note {
                ui.colored_label(ui.visuals().warn_fg_color, note);
            }
            if window {
                self.preview_image_view.show(ui, texture);
                return;
            }
            show_preview_texture(ui, texture, display == PreviewDisplay::ImageOrText);
            return;
        }
        ui.label(
            egui::RichText::new(preview_summary(&preview.preview))
                .small()
                .color(quiet_color(ui)),
        );
        let text_rows = preview.text_rows.as_ref().filter(|_| !show_hex);
        let row_count = text_rows.map_or_else(|| preview.hex_row_count(), jobs::PreviewText::len);
        let page = preview_row_page(
            ui,
            row_count,
            &mut self.preview_pages[usize::from(show_hex)],
        );
        if window && show_hex && preview.preview.bytes.len() > jobs::DESKTOP_PREVIEW_BYTES as usize
        {
            ui.small("Select a range to copy Hex from large files.");
        }
        let minimum_height = if display == PreviewDisplay::ImageOrText {
            ui.text_style_height(&egui::TextStyle::Monospace)
        } else {
            80.0
        };
        let height = ui.available_height().max(minimum_height);
        let style = ui.style().clone();
        if let Some(always_visible) = pane_scroller {
            side_pane::macos_pane_scroll_style(ui, always_visible);
        } else {
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                kinetic: style.spacing.scroll.kinetic,
                ..egui::style::ScrollStyle::solid()
            };
        }
        egui::ScrollArea::both()
            .id_salt(("preview", preview.preview.entry_id, show_hex, page.start))
            .auto_shrink([false, true])
            .max_height(height)
            .show_rows_contrasted(
                ui,
                ui.text_style_height(&egui::TextStyle::Monospace),
                page.len(),
                |ui, range| {
                    ui.set_style(style.clone());
                    let range = page.start + range.start..page.start + range.end;
                    let mut visible_text_rows =
                        text_rows.map(|rows| rows.range(&preview.preview.bytes, range.clone()));
                    for index in range {
                        let row = visible_text_rows.as_mut().map_or_else(
                            || Cow::Owned(preview.hex_row(index)),
                            |rows| Cow::Borrowed(rows.next().unwrap_or_default()),
                        );
                        let row = row.as_ref();
                        let spans = preview
                            .syntax_rows
                            .get(index)
                            .filter(|spans| !show_hex && !spans.is_empty());
                        let label = if window && self.preview_all_text_selected {
                            let mut job = preview_syntax::layout(ui, row, &[]);
                            for section in &mut job.sections {
                                section.format.background = ui.visuals().selection.bg_fill;
                                section.format.color = ui.visuals().selection.stroke.color;
                            }
                            egui::Label::new(job)
                        } else if let Some(spans) =
                            spans.filter(|_| appearance::system_contrast(ui.ctx()).is_none())
                        {
                            egui::Label::new(preview_syntax::layout(ui, row, spans))
                        } else {
                            egui::Label::new(egui::RichText::new(row).monospace())
                        };
                        ui.add(label.wrap_mode(egui::TextWrapMode::Extend));
                    }
                },
            );
        ui.set_style(style);
    }

    pub fn set_native_open_path_attached(&mut self, attached: bool) {
        self.native_open_path_attached = attached;
    }

    fn can_open_by_path(&self) -> bool {
        self.workspace_idle() && !self.password_pending()
    }

    /// The draft offered to the native dialog while input is pending.
    pub fn native_open_path_draft(&self) -> Option<&OsStr> {
        (self.show_open_path
            && (self.native_toolbar_attached
                || self.native_open_path_attached
                || self.open_path_dialog.uses_presenter()))
        .then_some(self.path_input.as_os_str())
    }

    pub fn answer_native_open_path(
        &mut self,
        draft: OsString,
        accepted: bool,
        context: &egui::Context,
    ) {
        if self.native_open_path_draft().is_none() {
            return;
        }
        self.show_open_path = false;
        let path = (accepted && !draft.is_empty()).then(|| PathBuf::from(&draft));
        self.path_input = draft;
        if let Some(path) = path
            && self.workspace_idle()
        {
            self.open(path, context);
        }
    }

    pub fn fail_native_open_path(&mut self, reason: &str) {
        if self.native_open_path_draft().is_some() {
            self.show_open_path = false;
            self.error = Some(escape_display(&format!(
                "Could not open the path dialog: {reason}"
            )));
        }
    }

    fn open_path_window(&mut self, context: &egui::Context) {
        if !self.show_open_path || self.native_open_path_draft().is_some() {
            return;
        }
        let mut visible = true;
        let mut open = false;
        egui::Window::new("Open by path")
            .open(&mut visible)
            .collapsible(false)
            .default_width(480.0)
            .auto_sized()
            .show(context, |ui| {
                ui.set_width(480.0);
                ui.label("Archive path:");
                let mut display_path = self.path_input.to_string_lossy().into_owned();
                let field = ui.add(
                    egui::TextEdit::singleline(&mut display_path)
                        .text_color_opt(appearance::editor_color(ui))
                        .desired_width(f32::INFINITY),
                );
                appearance::editor_outline(ui, &field);
                if field.changed() {
                    self.path_input = display_path.into();
                }
                open = ui
                    .add_enabled(!self.path_input.is_empty(), egui::Button::new("Open"))
                    .clicked()
                    || (field.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        && !self.path_input.is_empty());
            });
        self.show_open_path = visible && !open;
        if open {
            self.open(PathBuf::from(&self.path_input), context);
        }
    }

    fn extraction_window(&mut self, context: &egui::Context) {
        let id = egui::Id::unique("extraction_sheet");
        let return_focus = id.with("return_focus");
        if !self.extraction.open {
            let previous = context
                .data_mut(|data| data.remove_temp::<Option<egui::Id>>(return_focus))
                .flatten();
            if let Some(response) = previous.and_then(|id| context.read_response(id))
                && response.enabled()
            {
                response.request_focus();
            }
            return;
        }
        // Native confirmations own focus until the in-window form returns.
        if self.extraction.metadata_review.is_some()
            || self.extraction_native_report_pending()
            || self.memory_prompt_on_screen()
        {
            return;
        }
        if std::mem::take(&mut self.extraction.recheck) {
            self.run_extraction(true, context);
        }
        if self.inline_extraction() {
            return;
        }
        self.refresh_extraction_proposal();
        if (self.native_extraction_form_attached
            && matches!(self.extraction.state, ExtractionState::Editing))
            || (self.native_extraction_conflicts_attached
                && matches!(self.extraction.state, ExtractionState::Conflicts(_)))
            || (self.native_extraction_progress_attached && self.extraction_active())
        {
            return;
        }
        let layer = egui::LayerId::new(egui::Order::Foreground, id);
        let previous = context.memory_mut(|memory| {
            let entering = memory.top_modal_layer() != Some(layer);
            memory.set_modal_layer(layer);
            entering.then(|| {
                let previous = memory.focused();
                if let Some(id) = previous {
                    memory.surrender_focus(id);
                }
                previous
            })
        });
        if let Some(previous) = previous {
            // Keep the original workspace focus across native child dialogs.
            context.data_mut(|data| {
                data.get_temp_mut_or_insert_with(return_focus, || previous);
            });
        }
        let can_extract = self.can_run_extraction();
        let running = self.extraction_active();
        let mut visible = true;
        let mut cancel = false;
        let mut background = None;
        let mut edit = false;
        let mut dismiss = false;
        let mut choose_encoding = false;
        let mut conflict_step = extract_into::ConflictStep::Stay;
        let mut form_actions = extraction_form::FormActions::default();
        let mut window = egui::Window::new("Extract")
            .id(id)
            .order(layer.order)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 100.0])
            .auto_sized()
            .collapsible(false);
        if !running {
            window = window.open(&mut visible);
        }
        // Keep the native destination; report/preview strings are lossy JSON
        // labels and must not replace the path chosen in the system panel.
        let target = self.extraction.target();
        window.show(context, |ui| {
            // Fix the width for readable wrapping, while the height follows
            // the current form/progress/result rather than Window's 420px default.
            ui.set_width(500.0);
            if self.native_picker_pending() {
                ui.disable();
            }
            if let ExtractionState::Conflicts(conflicts) = &mut self.extraction.state {
                conflict_step = extract_into::conflicts_ui(ui, conflicts, &target, can_extract);
                return;
            }
            match &self.extraction.state {
                ExtractionState::Conflicts(_) => {}
                ExtractionState::Editing => {
                    form_actions = self.show_extraction_form(ui, can_extract);
                }
                ExtractionState::Running { .. } => {
                    let view = self.extraction_progress_view().expect("running extraction has progress");
                    ui.heading(view.heading);
                    ui.add_space(8.0);
                    ui.label(view.destination);
                    ui.label(view.phase);
                    if let Some(fraction) = view.fraction {
                        ui.add(egui::ProgressBar::new(f32::from(fraction) / 1000.0).show_percentage());
                    } else {
                        ui.spinner();
                    }
                    if let Some(counts) = view.counts {
                        ui.label(counts);
                    }
                    if let Some(item) = view.item {
                        ui.add(egui::Label::new(item).truncate());
                    }
                    ui.add_space(8.0);
                    ui.small(view.notice);
                    dialog_actions(ui, |ui| {
                        cancel = ui.add_enabled(view.can_cancel, egui::Button::new("Cancel extraction")).clicked();
                        if view.can_background {
                            let button = ui.button("Continue in background");
                            #[cfg(all(feature = "native-capture", not(any(windows, target_os = "macos"))))]
                            if self.capture_operations.is_some() {
                                ui.ctx().data_mut(|data| data.insert_temp(
                                    egui::Id::unique("capture-extraction-background"),
                                    (view.serial, button.rect.center()),
                                ));
                            }
                            if button.clicked() {
                                background = Some(view.serial);
                            }
                        }
                    });
                }
                ExtractionState::Finished(Ok(report)) => {
                    ui.heading(extraction_report::heading(report));
                    ui.add_space(8.0);
                    ui.label(native_path::display(&target));
                    for line in extraction_report::counts_lines(report) {
                        ui.label(line);
                    }
                    let notice = extraction_report::output_notice(report);
                    if report.status == ExtractionStatus::Completed {
                        ui.small(notice);
                    } else {
                        ui.colored_label(ui.visuals().warn_fg_color, notice);
                    }
                    for warning in &report.warnings {
                        ui.colored_label(ui.visuals().warn_fg_color, sentences(std::slice::from_ref(warning)));
                    }
                    if let Some(incomplete) = &report.incomplete {
                        ui.label(format!("Incomplete file: {}", escape_display(&incomplete.path)));
                        ui.label(format!("{} bytes written to this file", incomplete.bytes_written));
                    }
                    if let Some(error) = &report.error {
                        ui.colored_label(ui.visuals().error_fg_color, native_path::archive_error(error));
                    }
                    ui.add_space(10.0);
                    dialog_actions(ui, |ui| {
                        dismiss = ui.button("Done").clicked();
                        if ui.button("Copy destination").clicked() {
                            context.copy_text(extraction_report::destination_text(&target));
                        }
                        if !report.guessed_names.is_empty() {
                            choose_encoding = ui.button("Choose encoding…").clicked();
                        }
                    });
                }
                ExtractionState::Finished(Err(ArchiveError::Cancelled)) => {
                    ui.heading("Extraction canceled");
                    ui.label(native_path::bounded(&target));
                    let new_folder = self.extraction.placement == Placement::NewDirectory;
                    ui.label(extraction_report::before_writing_notice(new_folder));
                    dialog_actions(ui, |ui| {
                        dismiss = ui.button("Return to archive").clicked();
                    });
                }
                ExtractionState::Finished(Err(error)) => {
                    ui.heading("Could not extract");
                    ui.add_space(8.0);
                    ui.colored_label(ui.visuals().error_fg_color, native_path::archive_error(error));
                    let new_folder = self.extraction.placement == Placement::NewDirectory;
                    ui.label(extraction_report::before_writing_notice(new_folder));
                    ui.small(extraction_report::error_recovery(error));
                    ui.add_space(10.0);
                    dialog_actions(ui, |ui| {
                        dismiss = ui.button("Return to archive").clicked();
                        edit = ui.button("Edit destination").clicked();
                    });
                }
                ExtractionState::Interrupted(error) => {
                    ui.heading("Extraction worker stopped");
                    ui.colored_label(ui.visuals().error_fg_color, escape_display(error));
                    ui.label("The final output state is unknown. Inspect this directory for retained files:");
                    ui.label(native_path::bounded(&target));
                    dialog_actions(ui, |ui| {
                        dismiss = ui.button("Return to archive").clicked();
                    });
                }
            }
        });
        if !running && (!visible || dismiss || choose_encoding || form_actions.dismiss) {
            self.close_extraction_sheet();
            context.request_repaint();
        }
        if choose_encoding {
            self.begin_filename_review(
                filename_review::ReviewPurpose::Interpretation,
                filename_review::ReviewScope::Archive,
                context,
            );
        }
        if edit {
            self.extraction.state = ExtractionState::Editing;
        }
        if let Some((policy, button)) = form_actions.policy_menu {
            self.open_extraction_policy_menu(policy, &button);
        }
        self.apply_conflict_step(conflict_step, context);
        if form_actions.change_parent {
            self.request_extraction_parent(self.extraction.scope, ExtractionParent::Browse);
        }
        if form_actions.start {
            self.submit_extraction_form(context);
        }
        if cancel && !self.cancel_extraction_job() {
            self.cancel();
        }
        if let Some(serial) = background {
            self.background_extraction_progress(serial, context);
        }
    }

    fn can_change_settings_filename_fallback(&self) -> bool {
        self.toolbar_state().can_filename_encoding
    }
}

fn build_favorites_rows(
    browser: &FilesystemBrowser,
    expanded: &BTreeSet<PathBuf>,
    query: &str,
) -> Vec<FavoritesRow> {
    // The global row ceiling includes the progressively loaded folder pages.
    const MAX_ROWS: usize = 32 * (filesystem::MAX_VISIBLE_ENTRIES + 2) + 8;
    fn append_directory(
        rows: &mut Vec<FavoritesRow>,
        browser: &FilesystemBrowser,
        expanded: &BTreeSet<PathBuf>,
        path: &Path,
        label: &str,
        depth: usize,
        root_id: egui::Id,
    ) {
        if rows.len() >= MAX_ROWS || depth > 32 {
            return;
        }
        let listing = browser.listing(path);
        let is_expanded = expanded.contains(path);
        rows.push(FavoritesRow {
            root_id,
            path: path.to_path_buf(),
            label: label.to_owned(),
            depth,
            kind: FavoritesRowKind::Directory {
                expanded: is_expanded,
                count: listing.and_then(|listing| listing.supported_archive_count()),
            },
            status: None,
        });
        if !is_expanded {
            return;
        }
        let notice = |label: String| FavoritesRow {
            root_id,
            path: path.to_path_buf(),
            label,
            depth: depth + 1,
            kind: FavoritesRowKind::Notice,
            status: None,
        };
        if listing.is_none() && browser.pending(path) {
            rows.push(notice("Loading…".into()));
            return;
        }
        let Some(listing) = listing else {
            rows.push(notice("Refresh to load this folder".into()));
            return;
        };
        let mut visible = false;
        for entry in &listing.entries {
            if rows.len() >= MAX_ROWS {
                break;
            }
            if entry.is_directory {
                visible = true;
                append_directory(
                    rows,
                    browser,
                    expanded,
                    &entry.path,
                    &entry.label,
                    depth + 1,
                    root_id,
                );
            } else if entry.is_supported_archive {
                visible = true;
                rows.push(FavoritesRow {
                    root_id,
                    path: entry.path.clone(),
                    label: entry.label.clone(),
                    depth: depth + 1,
                    kind: FavoritesRowKind::Archive,
                    status: None,
                });
            }
        }
        if let Some(error) = &listing.error {
            rows.push(notice(error.clone()));
        } else if !visible {
            rows.push(notice(
                if listing.truncated {
                    "Could not finish scanning. Click to retry."
                } else {
                    "No archives"
                }
                .into(),
            ));
        }
        if browser.can_load_more(path) && rows.len() < MAX_ROWS {
            rows.push(FavoritesRow {
                kind: FavoritesRowKind::LoadMore,
                ..notice(String::new())
            });
        }
    }

    let mut rows = Vec::new();
    for place in browser.roots() {
        let start = rows.len();
        // System locations can name the same directory. The two trees keep
        // distinct widget identities even when their descendants share paths.
        let system_label = (!place.custom).then_some(&place.label);
        let root_id = egui::Id::unique(("Files root", &place.path, system_label));
        append_directory(
            &mut rows,
            browser,
            expanded,
            &place.path,
            &place.label,
            0,
            root_id,
        );
        if let Some(row) = rows.get_mut(start) {
            row.status = place.status.detail().map(str::to_owned);
        }
    }
    if !query.is_empty() {
        let query = query.to_lowercase();
        let mut matching_paths = BTreeSet::new();
        for row in &rows {
            if row.label.to_lowercase().contains(&query) {
                for path in row.path.ancestors().take(34) {
                    matching_paths.insert(path.to_path_buf());
                }
            }
        }
        rows.retain(|row| {
            row.depth == 0
                || matches!(
                    row.kind,
                    FavoritesRowKind::Notice | FavoritesRowKind::LoadMore
                )
                || matching_paths.contains(&row.path)
        });
    }
    rows
}

use typography::METRICS;

/// Duration used by pane and control transitions when the OS has not asked
/// for reduced motion. AppKit's standard contextual animation is 0.25 s;
/// egui's shorter default made a full-width pane read as an instant jump.
pub fn pane_animation_time() -> f32 {
    0.25
}

/// The drawn Open and New Archive buttons of the empty workspace, in the
/// platform's capitalization: sentence case on Windows, title case as in
/// GNOME and KDE buttons and on the AppKit buttons macOS shows in their
/// place.
pub(crate) const STARTUP_ACTIONS: [&str; 2] = if cfg!(windows) {
    ["Open archive…", "New archive…"]
} else {
    ["Open Archive…", "New Archive…"]
};

/// The disclosure triangle's column in outline and sidebar rows.
const DISCLOSURE_WIDTH: f32 = 16.0;
/// Space between a row's icon and its label, including the label's inset.
const LABEL_GAP: f32 = 6.0;
/// Between the name of a folder in Files and its status.
const STATUS_GAP: f32 = 11.0;

fn configure_style(context: &egui::Context) {
    typography::install(context);
    let retina = typography::uses_retina_text(context);
    // The theme follows `ArchiveWorkspace::appearance`. A system that
    // reports no appearance (X11 without the Settings portal) gets light,
    // as native applications there do.
    context.options_mut(|options| options.fallback_theme = egui::Theme::Light);
    context.all_styles_mut(|style| {
        if style.animation_time != 0.0 {
            style.animation_time = pane_animation_time();
        }
        // Platform text calibration below chooses fractional glyph origins on
        // macOS and whole-pixel origins where the native comparison requires
        // them on Windows and Linux.
        style.visuals.text_options.subpixel_binning = false;
        typography::apply_transfer(style, retina);
        style.spacing.item_spacing = egui::vec2(7.0, 5.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, typography::regular(METRICS.body));
        style
            .text_styles
            .insert(egui::TextStyle::Button, typography::regular(METRICS.body));
        style
            .text_styles
            .insert(egui::TextStyle::Small, typography::regular(METRICS.small));
        style.text_styles.insert(
            egui::TextStyle::Heading,
            typography::semibold(METRICS.heading),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::monospace(METRICS.mono),
        );
        style.visuals.selection.bg_fill = selection_color();
        style.visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(5);
        style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(5);
        style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(5);
        style.visuals.window_corner_radius = egui::CornerRadius::same(9);
        let palette = Palette::of(style.visuals.dark_mode);
        if cfg!(windows) && !style.visuals.dark_mode {
            style.visuals.widgets.noninteractive.bg_stroke.color =
                egui::Color32::from_rgb(224, 226, 231);
        }
        style.visuals.widgets.noninteractive.fg_stroke.color = palette.text;
        style.visuals.widgets.inactive.fg_stroke.color = palette.control_text;
        style.visuals.panel_fill = palette.panel;
        style.visuals.window_fill = palette.window;
        if !style.visuals.dark_mode {
            style.visuals.weak_text_alpha = 0.74;
            style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(241, 242, 244);
            style.visuals.widgets.inactive.bg_stroke =
                egui::Stroke::new(1.0, egui::Color32::from_rgb(210, 213, 217));
        }
        // The keyboard focus is a border in the accent color, as in editors.
        // egui's own colors are those of a pressed button.
        let widgets = &mut style.visuals.widgets;
        widgets.active.weak_bg_fill = widgets.inactive.weak_bg_fill;
        widgets.active.bg_stroke = egui::Stroke::new(2.0, selection_color());
    });
}

/// Each appearance's colors. Text meets WCAG AA (4.5:1) and row markers
/// 3:1 against what they sit on; `tests::palette` checks every pair.
#[derive(Clone, Copy, Debug)]
struct Palette {
    text: egui::Color32,
    control_text: egui::Color32,
    /// Secondary labels: headings in the sidebar, inspector property names.
    quiet: egui::Color32,
    chrome: egui::Color32,
    sidebar: egui::Color32,
    inactive_sidebar: egui::Color32,
    content: egui::Color32,
    stripe: egui::Color32,
    sidebar_selection: egui::Color32,
    panel: egui::Color32,
    window: egui::Color32,
    toolbar_group: egui::Color32,
    toolbar_group_stroke: egui::Color32,
    added: egui::Color32,
    moved: egui::Color32,
    contains: egui::Color32,
    /// The plus or arrow drawn on a marker.
    mark_glyph: egui::Color32,
}

impl Palette {
    const LIGHT: Self = Self {
        text: egui::Color32::from_rgb(31, 34, 38),
        control_text: egui::Color32::from_rgb(40, 43, 47),
        quiet: if cfg!(target_os = "macos") {
            egui::Color32::from_rgb(106, 107, 112)
        } else {
            egui::Color32::from_rgb(108, 109, 114)
        },
        chrome: egui::Color32::from_rgb(250, 250, 251),
        // A 360x650 empty-source-list sample from active Preview on macOS 27
        // measures 239.23/238.78/238.45. Keep the portable neutral on the
        // other platforms.
        sidebar: if cfg!(target_os = "macos") {
            egui::Color32::from_rgb(239, 239, 238)
        } else {
            egui::Color32::from_rgb(247, 247, 248)
        },
        inactive_sidebar: if cfg!(target_os = "macos") {
            egui::Color32::from_rgb(246, 246, 247)
        } else {
            egui::Color32::from_rgb(247, 247, 248)
        },
        content: egui::Color32::WHITE,
        stripe: egui::Color32::from_rgb(244, 244, 245),
        sidebar_selection: egui::Color32::from_rgb(222, 225, 230),
        panel: egui::Color32::from_rgb(249, 249, 250),
        window: egui::Color32::from_rgb(250, 250, 251),
        toolbar_group: egui::Color32::from_rgb(249, 249, 250),
        toolbar_group_stroke: egui::Color32::WHITE,
        added: egui::Color32::from_rgb(30, 140, 60),
        moved: egui::Color32::from_rgb(201, 100, 0),
        contains: egui::Color32::from_rgb(128, 128, 133),
        mark_glyph: egui::Color32::WHITE,
    };

    /// Neutral grays close to Finder's dark list and sidebar, with label
    /// text near the system's 85% white.
    const DARK: Self = Self {
        text: egui::Color32::from_rgb(223, 223, 225),
        control_text: egui::Color32::from_rgb(232, 232, 234),
        quiet: egui::Color32::from_rgb(160, 160, 165),
        chrome: egui::Color32::from_rgb(44, 44, 46),
        sidebar: egui::Color32::from_rgb(40, 40, 42),
        inactive_sidebar: egui::Color32::from_rgb(47, 47, 49),
        content: if cfg!(windows) {
            egui::Color32::from_rgb(26, 26, 26)
        } else {
            egui::Color32::from_rgb(30, 30, 30)
        },
        stripe: egui::Color32::from_rgb(38, 38, 39),
        sidebar_selection: egui::Color32::from_rgb(66, 66, 70),
        panel: egui::Color32::from_rgb(36, 36, 38),
        window: egui::Color32::from_rgb(44, 44, 46),
        toolbar_group: egui::Color32::from_rgb(52, 52, 55),
        toolbar_group_stroke: egui::Color32::from_gray(72),
        added: egui::Color32::from_rgb(48, 209, 88),
        moved: egui::Color32::from_rgb(255, 159, 10),
        contains: egui::Color32::from_rgb(152, 152, 157),
        mark_glyph: egui::Color32::from_gray(24),
    };

    fn of(dark: bool) -> &'static Self {
        if dark { &Self::DARK } else { &Self::LIGHT }
    }

    fn for_contrast(colors: SystemContrast) -> Self {
        Self {
            text: colors.window_text,
            control_text: colors.control_text,
            quiet: colors.window_text,
            chrome: colors.window,
            sidebar: colors.window,
            inactive_sidebar: colors.window,
            content: colors.window,
            stripe: colors.window,
            sidebar_selection: colors.selection,
            panel: colors.window,
            window: colors.window,
            toolbar_group: colors.control,
            toolbar_group_stroke: colors.control_text,
            added: colors.selection,
            moved: colors.selection,
            contains: colors.window_text,
            mark_glyph: colors.selected_text,
        }
    }
}

fn palette(ui: &egui::Ui) -> Palette {
    appearance::system_contrast(ui.ctx()).map_or_else(
        || {
            let mut colors = *Palette::of(ui.visuals().dark_mode);
            if cfg!(windows) {
                if ui.visuals().dark_mode {
                    colors.chrome = egui::Color32::from_rgb(35, 35, 37);
                    colors.sidebar = egui::Color32::from_rgb(32, 32, 34);
                } else {
                    colors.chrome = egui::Color32::from_rgb(245, 247, 249);
                    colors.sidebar = egui::Color32::from_rgb(243, 246, 250);
                    colors.sidebar_selection = egui::Color32::from_rgb(233, 236, 240);
                    colors.quiet = egui::Color32::from_rgb(88, 94, 103);
                }
            }
            colors
        },
        Palette::for_contrast,
    )
}

fn chrome_color(ui: &egui::Ui) -> egui::Color32 {
    palette(ui).chrome
}

/// Whether AppKit draws the source-list material behind the side panes,
/// which then stay clear. It does on macOS unless the shell failed to
/// attach (#664); the panes are then painted like on other systems.
fn native_pane_material(ui: &egui::Ui) -> bool {
    cfg!(target_os = "macos") && !shell_failure::shell_failed(ui.ctx())
}

fn sidebar_color(ui: &egui::Ui) -> egui::Color32 {
    if native_pane_material(ui) {
        return egui::Color32::TRANSPARENT;
    }
    let active = !cfg!(target_os = "macos") || ui.ctx().input(|input| input.focused);
    if active {
        palette(ui).sidebar
    } else {
        palette(ui).inactive_sidebar
    }
}

/// Archive rows and items take clicks and drags but are not Tab stops. The
/// archive list is one stop, its pane, and the arrow keys move within it,
/// as in a native list or outline view (#703).
const ARCHIVE_ITEM_SENSE: egui::Sense = egui::Sense::CLICK.union(egui::Sense::DRAG);

/// Whether an accessibility client asks to focus the element `id` now.
fn focus_requested(ui: &egui::Ui, id: egui::Id) -> bool {
    ui.input(|input| input.has_accesskit_action_request(id, egui::accesskit::Action::Focus))
}

/// Whether VoiceOver clicks the element `id` now. It selects a row this way
/// when its cursor goes there, while the keyboard can be in an AppKit field,
/// and the list then has to take the keyboard.
fn clicked_by_reader(ui: &egui::Ui, id: egui::Id) -> bool {
    cfg!(target_os = "macos")
        && ui.input(|input| input.has_accesskit_action_request(id, egui::accesskit::Action::Click))
}

fn primary_pointer_release(input: &egui::InputState) -> Option<(egui::Pos2, egui::Modifiers)> {
    let mut releases = input.events.iter().filter_map(|event| match event {
        egui::Event::PointerButton {
            button,
            pos,
            pressed: false,
            modifiers,
        } => Some((*button, *pos, *modifiers)),
        _ => None,
    });
    // Widget responses do not attribute an action to one of several releases.
    match (releases.next(), releases.next()) {
        (Some((egui::PointerButton::Primary, pos, modifiers)), None) => Some((pos, modifiers)),
        _ => None,
    }
}

/// An accessibility click ignores the reader's own keys, such as VoiceOver's
/// Control-Option (#774). A pointer click uses the modifiers at button release,
/// because the user can release a modifier before egui processes that frame.
fn click_modifiers(ui: &egui::Ui, response: &egui::Response) -> egui::Modifiers {
    let pointer_click = response.clicked_by(egui::PointerButton::Primary);
    ui.input(|input| {
        if input.has_accesskit_action_request(response.id, egui::accesskit::Action::Click) {
            return egui::Modifiers::NONE;
        }
        if pointer_click && let Some((_, modifiers)) = primary_pointer_release(input) {
            return modifiers;
        }
        input.modifiers
    })
}

/// Whether a control that Tab passes over has the focus, taking it if an
/// accessibility client asks. egui takes the focus away from a widget that
/// is not focusable, so this is asked before the widget is added.
fn focused_or_requested(ui: &egui::Ui, id: egui::Id) -> bool {
    let requested = focus_requested(ui, id);
    if requested {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    requested || ui.memory(|memory| memory.has_focus(id))
}

/// A control that assistive technology can focus but Tab passes over, as
/// a native column header: it is focusable only while it has focus or an
/// accessibility client asks to focus it (#703).
fn interact_focusable_on_request(
    ui: &egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    drag: egui::Sense,
) -> egui::Response {
    if focused_or_requested(ui, id) {
        return ui.interact(rect, id, egui::Sense::click() | drag);
    }
    let response = ui.interact(rect, id, egui::Sense::CLICK | drag);
    ui.ctx().accesskit_node_builder(id, |node| {
        node.add_action(egui::accesskit::Action::Focus);
    });
    response
}

/// A pointer target with no keyboard equivalent of its own, such as a column
/// divider or the space below the rows: kept out of the Tab order and out of
/// the accessibility tree, where it would be an unnamed stop (#676).
fn pointer_only(ui: &egui::Ui, rect: egui::Rect, id: egui::Id) -> egui::Response {
    let response = ui.interact(rect, id, egui::Sense::CLICK | egui::Sense::DRAG);
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_hidden());
    response
}

fn horizontal_hairline(ui: &mut egui::Ui) {
    let height = side_pane::hairline_width(ui.ctx().pixels_per_point());
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    side_pane::paint_horizontal_hairline(ui, rect.top(), rect.x_range(), false);
}

fn content_color(ui: &egui::Ui) -> egui::Color32 {
    palette(ui).content
}

fn inspector_color(ui: &egui::Ui) -> egui::Color32 {
    if native_pane_material(ui) {
        egui::Color32::TRANSPARENT
    } else {
        content_color(ui)
    }
}

fn stripe_color(ui: &egui::Ui) -> egui::Color32 {
    palette(ui).stripe
}

/// White row text on it meets WCAG AA in both appearances.
fn selection_color() -> egui::Color32 {
    egui::Color32::from_rgb(24, 112, 232)
}

fn workspace_selection_color(ui: &egui::Ui) -> egui::Color32 {
    appearance::system_contrast(ui.ctx()).map_or_else(selection_color, |colors| colors.selection)
}

fn quiet_color(ui: &egui::Ui) -> egui::Color32 {
    palette(ui).quiet
}

fn sidebar_selection_color(ui: &egui::Ui) -> egui::Color32 {
    palette(ui).sidebar_selection
}

#[derive(Clone, Copy)]
enum LineIcon {
    Sidebar,
    SidebarRight,
    Move,
    Save,
    Delete,
    Check,
    Extract,
    Preview,
    OpenPreview,
    Add,
    NewFolder,
    Collect,
    DirectMode,
    Share,
    More,
    Search,
    Copy,
    Refresh,
    Edit,
    Up,
    Down,
    Undo,
    Back,
    Forward,
    Folder,
    File,
    Grid,
}

fn toolbar_group(ui: &mut egui::Ui, framed: bool, contents: impl FnOnce(&mut egui::Ui)) {
    if !framed || !cfg!(target_os = "macos") {
        ui.horizontal(contents);
        return;
    }
    egui::Frame::NONE
        .fill(palette(ui).toolbar_group)
        .stroke(egui::Stroke::new(1.0, palette(ui).toolbar_group_stroke))
        .shadow(egui::epaint::Shadow {
            offset: [0, 3],
            blur: 12,
            spread: 0,
            color: egui::Color32::from_black_alpha(10),
        })
        .corner_radius(24)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.horizontal(contents);
        });
}

fn toolbar_icon(
    ui: &mut egui::Ui,
    icon: LineIcon,
    label: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(egui::vec2(35.0, 34.0))
            .frame(false),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, enabled && ui.is_enabled(), label)
    });
    let contrast = appearance::system_contrast(ui.ctx());
    if selected {
        ui.painter().rect_filled(
            response.rect.shrink(2.0),
            9,
            contrast.map_or_else(
                || selection_color().gamma_multiply(0.10),
                |colors| colors.selection,
            ),
        );
    }
    let color = if let Some(colors) = contrast {
        contrast_icon_foreground(colors, enabled && ui.is_enabled(), selected)
    } else if !enabled || !ui.is_enabled() {
        quiet_color(ui).gamma_multiply(0.5)
    } else if selected {
        selection_color()
    } else {
        appearance::strong_color(ui)
    };
    paint_icon(
        ui.painter(),
        egui::Rect::from_center_size(response.rect.center(), egui::vec2(23.0, 23.0)),
        icon,
        color,
    );
    response
}

fn toolbar_menu(
    ui: &mut egui::Ui,
    icon: LineIcon,
    label: &str,
    enabled: bool,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            let (response, _) = egui::containers::menu::MenuButton::from_button(
                egui::Button::new("")
                    .min_size(egui::vec2(45.0, 34.0))
                    .frame(false),
            )
            .ui(ui, contents);
            let color = if ui.is_enabled() {
                appearance::strong_color(ui)
            } else {
                quiet_color(ui).gamma_multiply(0.5)
            };
            paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(
                    response.rect.center() - egui::vec2(5.0, 0.0),
                    egui::vec2(23.0, 23.0),
                ),
                icon,
                color,
            );
            let center = response.rect.right_center() - egui::vec2(6.0, 0.0);
            ui.painter().add(egui::Shape::line(
                vec![
                    center + egui::vec2(-2.5, -1.0),
                    center + egui::vec2(0.0, 1.5),
                    center + egui::vec2(2.5, -1.0),
                ],
                egui::Stroke::new(1.4, color),
            ));
            response
        })
        .inner;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, enabled && ui.is_enabled(), label)
    });
    response.on_hover_text(label).on_disabled_hover_text(label);
}

fn remember_checksum_focus(response: &egui::Response) {
    if response.has_focus() {
        response.ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("focused_checksum_control"), response.id);
        });
    }
}

fn checksum_control_focused(context: &egui::Context) -> bool {
    let control = context
        .data(|data| data.get_temp::<egui::Id>(egui::Id::unique("focused_checksum_control")));
    control.is_some_and(|id| context.memory(|memory| memory.has_focus(id)))
}

fn icon_button(
    ui: &mut egui::Ui,
    icon: LineIcon,
    label: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    draw_icon_button(ui, icon, label, enabled, selected)
        .on_hover_text(label)
        .on_disabled_hover_text(label)
}

fn files_footer_button(
    ui: &mut egui::Ui,
    icon: LineIcon,
    label: &str,
    enabled: bool,
    // Why the button is off, for its tooltip and for screen readers.
    reason: Option<&str>,
    search: Option<egui::Rect>,
) -> egui::Response {
    let reason = reason.filter(|_| !enabled);
    let tip = match reason {
        Some(reason) => format!("{label}\n{reason}"),
        None => label.to_owned(),
    };
    let response = draw_icon_button(ui, icon, label, enabled, false);
    if let Some(reason) = reason {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_description(reason));
    }
    let Some(search) = search else {
        return response
            .on_hover_text(tip.as_str())
            .on_disabled_hover_text(tip);
    };
    if egui::Tooltip::should_show_tooltip(&response, false) {
        // AppKit search controls are above the egui renderer, including popups.
        let frame = egui::Frame::popup(ui.style());
        let margin = frame.total_margin();
        let bounds = ui.ctx().content_rect();
        let color = ui.visuals().text_color();
        let text =
            ui.painter()
                .layout_no_wrap(tip, egui::TextStyle::Body.resolve(ui.style()), color);
        let x =
            (response.rect.left() + margin.left).min(bounds.right() - text.size().x - margin.right);
        let y = search.top() - margin.bottom - text.size().y - 6.0;
        let rect = egui::Rect::from_min_size(egui::pos2(x, y), text.size());
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            response.id.with("files_tooltip"),
        ));
        let painter = painter.with_clip_rect(egui::Rect::from_min_max(
            bounds.min,
            egui::pos2(bounds.right(), search.top()),
        ));
        painter.add(frame.paint(rect));
        painter.galley(rect.min, text, color);
    }
    response
}

const ICON_BUTTON_WIDTH: f32 = 29.0;

fn draw_icon_button(
    ui: &mut egui::Ui,
    icon: LineIcon,
    label: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(egui::vec2(ICON_BUTTON_WIDTH, 27.0))
            .frame(false),
    );
    let contrast = appearance::system_contrast(ui.ctx());
    if selected {
        ui.painter().rect_filled(
            response.rect,
            5,
            contrast.map_or_else(
                || selection_color().gamma_multiply(0.12),
                |colors| colors.selection,
            ),
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, enabled && ui.is_enabled(), label)
    });
    let color = if let Some(colors) = contrast {
        contrast_icon_foreground(colors, enabled && ui.is_enabled(), selected)
    } else if !enabled || !ui.is_enabled() {
        ui.visuals().weak_text_color().gamma_multiply(0.45)
    } else if selected {
        selection_color()
    } else {
        ui.visuals().text_color()
    };
    paint_icon(
        ui.painter(),
        egui::Rect::from_center_size(response.rect.center(), egui::vec2(19.0, 19.0)),
        icon,
        color,
    );
    response
}

fn contrast_icon_foreground(
    colors: SystemContrast,
    enabled: bool,
    selected: bool,
) -> egui::Color32 {
    if selected {
        colors.selected_text
    } else if enabled {
        colors.window_text
    } else {
        colors.disabled_text
    }
}

// Original geometric line icons. No platform symbol artwork or reference assets.
fn paint_icon(painter: &egui::Painter, rect: egui::Rect, icon: LineIcon, color: egui::Color32) {
    let point =
        |x: f32, y: f32| rect.min + egui::vec2(rect.width() * x / 20.0, rect.height() * y / 20.0);
    // Thinner lines keep a 16-point icon from looking heavy.
    let stroke = egui::Stroke::new((1.35 * rect.width() / 20.0).clamp(1.0, 1.35), color);
    let line = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            points.iter().map(|(x, y)| point(*x, *y)).collect(),
            stroke,
        ));
    };
    match icon {
        LineIcon::Sidebar => {
            painter.rect_stroke(rect.shrink(1.5), 2, stroke, egui::StrokeKind::Inside);
            line(&[(7.0, 2.0), (7.0, 18.0)]);
            line(&[(3.5, 6.0), (5.0, 6.0)]);
            line(&[(3.5, 9.0), (5.0, 9.0)]);
        }
        LineIcon::SidebarRight => {
            painter.rect_stroke(rect.shrink(1.5), 2, stroke, egui::StrokeKind::Inside);
            line(&[(13.0, 2.0), (13.0, 18.0)]);
            line(&[(15.0, 6.0), (17.0, 6.0)]);
            line(&[(15.0, 9.0), (17.0, 9.0)]);
        }
        LineIcon::Grid => {
            for (x, y) in [(3.0, 3.0), (11.0, 3.0), (3.0, 11.0), (11.0, 11.0)] {
                line(&[
                    (x, y),
                    (x + 6.0, y),
                    (x + 6.0, y + 6.0),
                    (x, y + 6.0),
                    (x, y),
                ]);
            }
        }
        LineIcon::Move | LineIcon::Folder => {
            line(&[
                (2.0, 17.0),
                (2.0, 5.0),
                (8.0, 5.0),
                (10.0, 7.0),
                (18.0, 7.0),
                (18.0, 17.0),
                (2.0, 17.0),
            ]);
            line(&[(2.0, 9.0), (18.0, 9.0)]);
            if matches!(icon, LineIcon::Move) {
                line(&[(6.0, 13.0), (14.0, 13.0)]);
                line(&[(11.0, 10.0), (14.0, 13.0), (11.0, 16.0)]);
            }
        }
        LineIcon::Save => {
            line(&[
                (3.0, 2.0),
                (15.0, 2.0),
                (18.0, 5.0),
                (18.0, 18.0),
                (3.0, 18.0),
                (3.0, 2.0),
            ]);
            line(&[(10.0, 3.0), (10.0, 13.0)]);
            for y in [5.0, 8.0, 11.0] {
                line(&[(8.0, y), (12.0, y)]);
            }
            line(&[
                (8.0, 14.0),
                (12.0, 14.0),
                (12.0, 17.0),
                (8.0, 17.0),
                (8.0, 14.0),
            ]);
        }
        LineIcon::Delete => {
            line(&[(3.0, 5.0), (17.0, 5.0)]);
            line(&[(7.0, 5.0), (7.0, 2.0), (13.0, 2.0), (13.0, 5.0)]);
            line(&[(5.0, 5.0), (6.0, 18.0), (14.0, 18.0), (15.0, 5.0)]);
            line(&[(8.0, 8.0), (8.0, 15.0)]);
            line(&[(12.0, 8.0), (12.0, 15.0)]);
        }
        LineIcon::Check => {
            line(&[
                (16.0, 10.0),
                (16.0, 17.0),
                (3.0, 17.0),
                (3.0, 4.0),
                (11.0, 4.0),
            ]);
            line(&[(7.0, 9.0), (10.0, 12.0), (18.0, 2.0)]);
        }
        LineIcon::Extract | LineIcon::Add => {
            line(&[
                (2.0, 8.0),
                (18.0, 8.0),
                (18.0, 18.0),
                (2.0, 18.0),
                (2.0, 8.0),
            ]);
            line(&[(10.0, 1.0), (10.0, 10.0)]);
            if matches!(icon, LineIcon::Extract) {
                line(&[(6.0, 5.0), (10.0, 1.0), (14.0, 5.0)]);
            } else {
                line(&[(6.0, 6.0), (10.0, 10.0), (14.0, 6.0)]);
            }
        }
        LineIcon::Preview => {
            line(&[
                (13.0, 18.0),
                (3.0, 18.0),
                (3.0, 2.0),
                (12.0, 2.0),
                (16.0, 6.0),
            ]);
            painter.circle_stroke(point(11.0, 10.0), rect.width() * 0.22, stroke);
            line(&[(14.0, 13.0), (19.0, 18.0)]);
        }
        LineIcon::OpenPreview => {
            line(&[
                (8.0, 4.0),
                (4.0, 4.0),
                (4.0, 16.0),
                (16.0, 16.0),
                (16.0, 12.0),
            ]);
            line(&[(9.0, 11.0), (16.0, 4.0)]);
            line(&[(11.0, 4.0), (16.0, 4.0), (16.0, 9.0)]);
        }
        LineIcon::NewFolder => {
            line(&[
                (2.0, 17.0),
                (2.0, 5.0),
                (8.0, 5.0),
                (10.0, 7.0),
                (18.0, 7.0),
                (18.0, 17.0),
                (2.0, 17.0),
            ]);
            line(&[(7.0, 12.0), (13.0, 12.0)]);
            line(&[(10.0, 9.0), (10.0, 15.0)]);
        }
        LineIcon::Collect => {
            line(&[
                (3.0, 10.0),
                (1.0, 14.0),
                (1.0, 18.0),
                (19.0, 18.0),
                (19.0, 14.0),
                (17.0, 10.0),
            ]);
            line(&[
                (1.0, 14.0),
                (6.0, 14.0),
                (8.0, 16.0),
                (12.0, 16.0),
                (14.0, 14.0),
                (19.0, 14.0),
            ]);
            line(&[(10.0, 1.0), (10.0, 11.0)]);
            line(&[(6.0, 7.0), (10.0, 11.0), (14.0, 7.0)]);
        }
        LineIcon::DirectMode => {
            line(&[
                (5.0, 6.0),
                (15.0, 6.0),
                (15.0, 18.0),
                (5.0, 18.0),
                (5.0, 6.0),
            ]);
            line(&[(10.0, 7.0), (10.0, 15.0)]);
            line(&[(8.0, 9.0), (12.0, 9.0)]);
            line(&[(8.0, 12.0), (12.0, 12.0)]);
            line(&[(3.0, 1.0), (3.0, 5.0), (1.0, 3.0)]);
            line(&[(17.0, 5.0), (17.0, 1.0), (19.0, 3.0)]);
        }
        LineIcon::Share => {
            line(&[
                (6.0, 7.0),
                (3.0, 7.0),
                (3.0, 18.0),
                (17.0, 18.0),
                (17.0, 7.0),
                (14.0, 7.0),
            ]);
            line(&[(10.0, 12.0), (10.0, 1.0)]);
            line(&[(6.0, 5.0), (10.0, 1.0), (14.0, 5.0)]);
        }
        LineIcon::More => {
            for x in [4.0, 10.0, 16.0] {
                painter.circle_filled(point(x, 10.0), 1.5, color);
            }
        }
        LineIcon::Search => {
            painter.circle_stroke(point(8.5, 8.5), rect.width() * 0.32, stroke);
            line(&[(13.0, 13.0), (19.0, 19.0)]);
        }
        LineIcon::Copy => {
            painter.rect_stroke(
                egui::Rect::from_min_max(point(3.0, 6.0), point(14.0, 18.0)),
                1,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(&[
                (7.0, 6.0),
                (7.0, 2.0),
                (17.0, 2.0),
                (17.0, 14.0),
                (14.0, 14.0),
            ]);
        }
        LineIcon::Refresh => {
            line(&[
                (16.0, 6.0),
                (13.0, 3.0),
                (7.0, 3.0),
                (3.0, 7.0),
                (3.0, 13.0),
                (7.0, 17.0),
                (13.0, 17.0),
                (17.0, 13.0),
            ]);
            line(&[(16.0, 1.0), (16.0, 6.0), (11.0, 6.0)]);
        }
        LineIcon::Edit => {
            line(&[
                (4.0, 16.0),
                (5.0, 12.0),
                (14.0, 3.0),
                (17.0, 6.0),
                (8.0, 15.0),
                (4.0, 16.0),
            ]);
            line(&[(12.0, 5.0), (15.0, 8.0)]);
        }
        LineIcon::Up => {
            line(&[(5.0, 11.0), (10.0, 6.0), (15.0, 11.0)]);
            line(&[(10.0, 6.0), (10.0, 17.0)]);
        }
        LineIcon::Down => {
            line(&[(5.0, 9.0), (10.0, 14.0), (15.0, 9.0)]);
            line(&[(10.0, 3.0), (10.0, 14.0)]);
        }
        LineIcon::Undo => {
            line(&[(7.0, 3.0), (2.5, 7.5), (7.0, 12.0)]);
            line(&[
                (3.0, 7.5),
                (12.0, 7.5),
                (15.0, 8.5),
                (16.5, 11.0),
                (16.5, 13.0),
                (15.0, 15.5),
                (12.0, 16.5),
                (9.0, 16.5),
            ]);
        }
        LineIcon::Back => line(&[(12.0, 4.0), (6.0, 10.0), (12.0, 16.0)]),
        LineIcon::Forward => line(&[(8.0, 4.0), (14.0, 10.0), (8.0, 16.0)]),
        LineIcon::File => {
            line(&[
                (4.0, 2.0),
                (12.0, 2.0),
                (17.0, 7.0),
                (17.0, 18.0),
                (4.0, 18.0),
                (4.0, 2.0),
            ]);
            line(&[(12.0, 2.0), (12.0, 7.0), (17.0, 7.0)]);
            line(&[(7.0, 11.0), (14.0, 11.0)]);
            line(&[(7.0, 14.0), (13.0, 14.0)]);
        }
    }
}

/// Icon geometry is drawn on a 22-point grid and scaled to the icon's size.
fn icon_scale(rect: egui::Rect) -> f32 {
    rect.width() / 22.0
}

fn paint_file_type_icon(
    icons: &mut Option<file_icons::FileIcons>,
    ui: &egui::Ui,
    rect: egui::Rect,
    name: Option<&str>,
    path: Option<&Path>,
    has_subfolders: bool,
    foreground: egui::Color32,
) -> bool {
    if icons
        .as_mut()
        .is_some_and(|icons| icons.paint(ui, rect, name, path, has_subfolders, foreground))
    {
        return true;
    }
    if cfg!(target_os = "macos") {
        return false;
    }
    if let Some(name) = name {
        paint_archive_icon(ui.painter(), rect, is_image_name(name));
    } else {
        paint_folder_icon(ui.painter(), rect);
    }
    false
}

fn paint_folder_icon(painter: &egui::Painter, rect: egui::Rect) {
    let s = icon_scale(rect);
    let body = egui::Rect::from_min_max(
        rect.min + egui::vec2(s, 6.0 * s),
        rect.max - egui::vec2(s, 2.0 * s),
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            rect.min + egui::vec2(s, 3.0 * s),
            egui::vec2(rect.width() * 0.48, 7.0 * s),
        ),
        2.0 * s,
        egui::Color32::from_rgb(113, 201, 237),
    );
    painter.rect_filled(body, 2.0 * s, egui::Color32::from_rgb(79, 179, 223));
    painter.line_segment(
        [
            body.left_top() + egui::vec2(2.0 * s, 2.0 * s),
            body.right_top() + egui::vec2(-2.0 * s, 2.0 * s),
        ],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(157, 222, 245)),
    );
    paint_icon(
        painter,
        rect,
        LineIcon::Folder,
        egui::Color32::from_rgb(55, 145, 183),
    );
}

fn paint_archive_icon(painter: &egui::Painter, rect: egui::Rect, image_file: bool) {
    let s = icon_scale(rect);
    painter.rect_filled(
        rect.shrink2(egui::vec2(4.0 * s, 1.5 * s)),
        1,
        egui::Color32::WHITE,
    );
    paint_icon(
        painter,
        rect,
        LineIcon::File,
        egui::Color32::from_rgb(170, 176, 183),
    );
    let badge = egui::Rect::from_center_size(
        rect.center() + egui::vec2(0.0, 4.0 * s),
        egui::vec2(rect.width() * 0.58, 6.0 * s),
    );
    painter.rect_filled(
        badge,
        1,
        if image_file {
            egui::Color32::from_rgb(101, 175, 114)
        } else {
            egui::Color32::from_rgb(97, 151, 195)
        },
    );
}

fn paint_disclosure(
    painter: &egui::Painter,
    rect: egui::Rect,
    expanded: bool,
    color: egui::Color32,
    icons: Option<&[egui::TextureHandle; 2]>,
) {
    let center = rect.center();
    if let Some(icons) = icons {
        painter.image(
            icons[usize::from(expanded)].id(),
            egui::Rect::from_center_size(center, egui::vec2(8.0, 8.0)),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            color,
        );
        return;
    }
    if cfg!(windows) {
        let chevron = if expanded {
            [
                egui::vec2(-3.5, -1.75),
                egui::vec2(0., 1.75),
                egui::vec2(3.5, -1.75),
            ]
        } else {
            [
                egui::vec2(-1.75, -3.5),
                egui::vec2(1.75, 0.),
                egui::vec2(-1.75, 3.5),
            ]
        };
        painter.add(egui::Shape::line(
            chevron.map(|offset| center + offset).into(),
            egui::Stroke::new(1., color),
        ));
        return;
    }
    let points = if expanded {
        vec![
            center + egui::vec2(-3.5, -2.0),
            center + egui::vec2(3.5, -2.0),
            center + egui::vec2(0.0, 2.5),
        ]
    } else {
        vec![
            center + egui::vec2(-2.0, -3.5),
            center + egui::vec2(-2.0, 3.5),
            center + egui::vec2(2.5, 0.0),
        ]
    };
    painter.add(egui::Shape::convex_polygon(
        points,
        color,
        egui::Stroke::NONE,
    ));
}

const CELL_HORIZONTAL_INSET: f32 = 6.0;

/// The default Windows table has extra breathing room on either side.
/// Custom column sets keep the tighter inset used for measurements
/// and the drag handle next to the first metadata heading.
fn archive_cell_padding(windows_workspace: bool, mask: u16) -> f32 {
    if windows_workspace && mask == Column::WINDOWS_MASK {
        5.
    } else {
        0.
    }
}

fn full_timestamp_width(ui: &egui::Ui) -> f32 {
    ui.painter()
        .layout_no_wrap(
            "8888-88-88 88:88:88".into(),
            typography::regular(METRICS.body),
            egui::Color32::WHITE,
        )
        .size()
        .x
        .ceil()
        + 2. * CELL_HORIZONTAL_INSET
}

/// Keep measured widths stable while the viewport scrolls. A bounded
/// sample of filtered rows informs the automatic preset.
fn table_columns(
    ui: &egui::Ui,
    document: &PreparedDocument,
    rows: &[ViewRow],
    (order, mask): (columns::ColumnOrder, u16),
    auto_size: bool,
    view_revision: (u64, u64, bool),
    list_icon_size: Option<f32>,
) -> Vec<(Column, f32)> {
    #[derive(Clone, Copy)]
    struct MeasuredColumn {
        column: Column,
        preferred: f32,
        minimum: f32,
    }

    type LayoutKey = (
        columns::ColumnOrder,
        u16,
        bool,
        (u64, u64, bool),
        Option<f32>,
    );
    let key = ui.scope_id().with("archive-column-widths");
    let signature = (order, mask, auto_size, view_revision, list_icon_size);
    let auto_basename_table = auto_size && list_icon_size.is_none();
    let fit_metadata = auto_basename_table
        && (mask & !Column::DEFAULT_MASK == 0 || (cfg!(windows) && mask == Column::WINDOWS_MASK));
    let body_font = typography::regular(METRICS.body);
    let measure = |text: String, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text, font, egui::Color32::WHITE)
            .size()
            .x
            .ceil()
            + 2.0 * CELL_HORIZONTAL_INSET
    };
    let measured = ui
        .data_mut(|data| data.get_temp::<(LayoutKey, Vec<MeasuredColumn>)>(key))
        .and_then(|(previous, widths)| (previous == signature).then_some(widths))
        .unwrap_or_else(|| {
            let scale = METRICS.body / 13.0;
            // A timestamp outside the sample still needs a full column.
            let use_date_template = !fit_metadata || rows.len() > columns::AUTO_SIZE_SAMPLE_ROWS;
            let undated = !use_date_template
                && mask & Column::Modified.bit() != 0
                && !rows
                    .iter()
                    .any(|&row| columns::has_modified_time(document, row));
            let widths: Vec<_> = order
                .shown(mask)
                .map(|column| {
                    let mut content = if column == Column::Modified && use_date_template {
                        measure(
                            if cfg!(windows) {
                                "88 Sep 8888"
                            } else {
                                "8888-88-88 88:88:88"
                            }
                            .into(),
                            body_font.clone(),
                        )
                    } else {
                        0.0
                    };
                    if auto_size && column != Column::Name {
                        let heading = if fit_metadata {
                            typography::semibold(METRICS.header)
                        } else {
                            body_font.clone()
                        };
                        // Reserve enough room for the sort indicator in every
                        // heading so changing the sort keeps widths stable.
                        content = content.max(measure(column.title().into(), heading) + 15.0);
                        for &row in rows.iter().take(columns::AUTO_SIZE_SAMPLE_ROWS) {
                            content = content.max(
                                measure(
                                    {
                                        let cell = columns::cell(document, row, column);
                                        if cfg!(windows) && column == Column::Modified {
                                            windows_workspace::short_date(&cell)
                                        } else {
                                            cell
                                        }
                                    },
                                    body_font.clone(),
                                )
                                .min(320.0),
                            );
                        }
                    }
                    if auto_size
                        && column == Column::Name
                        && let Some(icon_size) = list_icon_size
                    {
                        let gutter = DISCLOSURE_WIDTH + icon_size + LABEL_GAP;
                        for &row in rows.iter().take(columns::AUTO_SIZE_SAMPLE_ROWS) {
                            let path = row_display_name(document, row, ViewMode::List);
                            content =
                                content.max((measure(path, body_font.clone()) + gutter).min(480.0));
                        }
                    }
                    let can_fit = fit_metadata && column != Column::Name;
                    if can_fit {
                        content = content
                            .max(f32::from(arcforge_core::settings::MIN_ARCHIVE_COLUMN_WIDTH));
                    }
                    // If none of the rows has a date, give Name all the
                    // room left after the measured headers and values.
                    if column != Column::Name && content > 0. {
                        content += 2. * archive_cell_padding(cfg!(windows), mask);
                    }
                    let preferred = if cfg!(windows) && can_fit && column == Column::Modified {
                        // Start with a compact date. A wide viewport can give
                        // Modified the exact local time after Name fits.
                        (102. * scale).round().max(content)
                    } else if cfg!(windows)
                        && can_fit
                        && matches!(column, Column::Size | Column::Packed)
                    {
                        (77. * scale).round().max(content)
                    } else if can_fit && undated {
                        content
                    } else {
                        (column.width() * scale).round().max(content)
                    };
                    let minimum = if !can_fit {
                        preferred
                    } else if rows.len() <= columns::AUTO_SIZE_SAMPLE_ROWS
                        || column == Column::Modified
                    {
                        content
                    } else if let Some(values) = document.metadata_samples.values(column) {
                        values.iter().fold(content, |width, text| {
                            width.max(measure(text.clone(), body_font.clone()).min(preferred))
                        })
                    } else {
                        preferred
                    };
                    MeasuredColumn {
                        column,
                        preferred,
                        minimum,
                    }
                })
                .collect();
            ui.data_mut(|data| data.insert_temp(key, (signature, widths.clone())));
            widths
        });
    let viewport_width = ui.available_width().min(ui.clip_rect().width());
    // Narrow the default metadata columns together, down to their measured
    // contents. Preserve the Name baseline and scroll if the text cannot fit.
    let mut shrink = 0.0;
    if fit_metadata {
        let preferred: f32 = measured.iter().map(|column| column.preferred).sum();
        let spare: f32 = measured
            .iter()
            .map(|column| column.preferred - column.minimum)
            .sum();
        if spare > 0.0 {
            shrink = ((preferred - viewport_width) / spare).clamp(0.0, 1.0);
        }
    }
    let mut columns: Vec<_> = measured
        .into_iter()
        .map(|column| {
            let width = column.preferred - (column.preferred - column.minimum) * shrink;
            (column.column, width)
        })
        .collect();
    if list_icon_size.is_some() {
        // Keep the entire name cell within the initial viewport, even if
        // the additional metadata columns need horizontal scrolling.
        columns[0].1 = columns[0]
            .1
            .min(ui.available_width().max(Column::Name.width()));
    }
    if cfg!(windows)
        && auto_basename_table
        && mask == Column::WINDOWS_MASK
        && order == columns::ColumnOrder::default()
    {
        // The size cache survives a resize. Decide how much of the timestamp
        // fits here, before assigning the remainder to Name.
        let others: f32 = columns
            .iter()
            .filter(|(col, _)| !matches!(col, Column::Name | Column::Modified))
            .map(|(_, w)| w)
            .sum();
        let exact = full_timestamp_width(ui) + 2. * archive_cell_padding(true, mask);
        let name = columns[0].1.max(280.);
        if viewport_width >= name + others + exact
            && let Some((_, width)) = columns.iter_mut().find(|(col, _)| *col == Column::Modified)
        {
            *width = (*width).max(exact);
        }
        while columns.len() > 2
            && columns.iter().map(|(_, width)| width).sum::<f32>() > viewport_width
        {
            columns.pop();
        }
    }
    let metadata_width: f32 = columns[1..].iter().map(|(_, width)| width).sum();
    if auto_basename_table {
        // Fill extra room with Name. Keep its normal width when metadata
        // needs horizontal scrolling so short filenames stay readable.
        columns[0].1 = (viewport_width - metadata_width).max(columns[0].1);
    } else {
        columns[0].1 = columns[0]
            .1
            .max(ui.available_width().max(600.0) - metadata_width);
    }
    columns
}

fn table_stripes(ui: &egui::Ui, viewport: egui::Rect, origin_y: f32, row: f32) -> egui::Shape {
    let viewport = viewport.intersect(ui.clip_rect());
    if !viewport.is_positive() {
        return egui::Shape::Noop;
    }
    let first = ((viewport.top() - origin_y) / row).floor().max(0.0) as usize;
    let count = (viewport.height() / row).ceil().max(0.0) as usize + 1;
    egui::Shape::Vec(
        (first..first + count)
            .map(|index| {
                let band = egui::Rect::from_min_size(
                    egui::pos2(viewport.left(), origin_y + index as f32 * row),
                    egui::vec2(viewport.width(), row),
                )
                .intersect(viewport);
                egui::Shape::rect_filled(
                    band,
                    0,
                    if index % 2 == 1 {
                        stripe_color(ui)
                    } else {
                        content_color(ui)
                    },
                )
            })
            .collect(),
    )
}

fn enclosing_archive_folder(folder: &str) -> Option<String> {
    folder
        .trim_end_matches('/')
        .rfind('/')
        .map(|end| folder[..=end].to_owned())
}

/// Win32 lays out the ListView with a whole-pixel em height. At 125%,
/// Windows Body is 17.5 physical pixels. Use the same rounded size to
/// measure a path, choose its ellipsis and draw it.
fn list_name_size(ui: &egui::Ui) -> f32 {
    if cfg!(windows) {
        let scale = ui.pixels_per_point();
        (METRICS.body * scale).round() / scale
    } else {
        METRICS.body
    }
}

/// Keep the filename and useful parent context when a path exceeds its cell.
fn fit_list_path<'a>(ui: &egui::Ui, width: f32, path: &'a str) -> Cow<'a, str> {
    let Some((parent, name)) = path.trim_end_matches('/').rsplit_once('/') else {
        return Cow::Borrowed(path);
    };
    let size = list_name_size(ui);
    let fits = |text: &str| {
        ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap(
                text.to_owned(),
                typography::regular(size),
                egui::Color32::WHITE,
            )
        })
        .size()
        .x <= width
    };
    if fits(path) {
        return Cow::Borrowed(path);
    }
    let slash = if path.ends_with('/') { "/" } else { "" };
    if let Some((first, rest)) = parent.split_once('/')
        && let Some((_, last)) = rest.rsplit_once('/')
    {
        let compact = format!("{first}/…/{last}/{name}{slash}");
        if fits(&compact) {
            return Cow::Owned(compact);
        }
    }
    let last = parent.rsplit('/').next().unwrap_or(parent);
    if last != parent {
        let compact = format!("…/{last}/{name}{slash}");
        if fits(&compact) {
            return Cow::Owned(compact);
        }
    }
    let compact = format!("…/{name}{slash}");
    if fits(&compact) {
        Cow::Owned(compact)
    } else {
        Cow::Borrowed(&path[parent.len() + 1..])
    }
}

/// Where a list cuts text that does not fit its cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Elision {
    Middle,
    End,
}

/// Finder cuts a long name in the middle, which keeps its extension; the
/// Explorer and GTK file lists cut it at the end.
const NAME_ELISION: Elision = if cfg!(target_os = "macos") {
    Elision::Middle
} else {
    Elision::End
};

/// `text` cut with an ellipsis so that it fits `width` points, or whole
/// when it fits. Cuts fall between characters.
fn elide<'a>(ui: &egui::Ui, text: &'a str, width: f32, elision: Elision) -> Cow<'a, str> {
    elide_at_size(ui, text, width, elision, METRICS.body)
}

fn elide_at_size<'a>(
    ui: &egui::Ui,
    text: &'a str,
    width: f32,
    elision: Elision,
    size: f32,
) -> Cow<'a, str> {
    let measure = |text: String| {
        ui.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text, typography::regular(size), egui::Color32::WHITE)
                .size()
                .x
        })
    };
    if measure(text.to_owned()) <= width {
        return Cow::Borrowed(text);
    }
    // Keep both sides of the Mac filename ellipsis on visible character boundaries.
    #[cfg(target_os = "macos")]
    let positions = {
        use unicode_segmentation::UnicodeSegmentation as _;
        text.grapheme_indices(true)
    };
    #[cfg(not(target_os = "macos"))]
    let positions = text.char_indices();
    let bounds: Vec<usize> = positions
        .map(|(index, _)| index)
        .chain([text.len()])
        .collect();
    let characters = bounds.len() - 1;
    let cut = |keep: usize| match elision {
        Elision::End => format!("{}…", &text[..bounds[keep]]),
        Elision::Middle => {
            let tail = keep / 2;
            format!(
                "{}…{}",
                &text[..bounds[keep - tail]],
                &text[bounds[characters - tail]..]
            )
        }
    };
    // The most characters that fit with the ellipsis.
    let (mut fits, mut over) = (0, characters);
    while over - fits > 1 {
        let keep = fits + (over - fits) / 2;
        if measure(cut(keep)) <= width {
            fits = keep;
        } else {
            over = keep;
        }
    }
    Cow::Owned(cut(fits))
}

/// Paint one cell's text and return where the text is drawn.
fn paint_cell(
    ui: &egui::Ui,
    rect: egui::Rect,
    text: &str,
    color: egui::Color32,
    right: bool,
) -> egui::Rect {
    paint_elided_cell(
        ui,
        rect,
        text,
        color,
        right,
        Elision::End,
        if cfg!(windows) {
            METRICS.small
        } else {
            METRICS.body
        },
    )
}

/// A file name in its cell, cut as the platform's file list cuts it.
fn paint_name_cell(
    ui: &egui::Ui,
    rect: egui::Rect,
    text: &str,
    color: egui::Color32,
) -> egui::Rect {
    paint_elided_cell(
        ui,
        rect,
        text,
        color,
        false,
        NAME_ELISION,
        list_name_size(ui),
    )
}

fn paint_elided_cell(
    ui: &egui::Ui,
    rect: egui::Rect,
    text: &str,
    color: egui::Color32,
    right: bool,
    elision: Elision,
    size: f32,
) -> egui::Rect {
    let rect = rect.shrink2(egui::vec2(CELL_HORIZONTAL_INSET, 0.0));
    let text = elide_at_size(ui, text, rect.width(), elision, size);
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .text(
            if right {
                rect.right_center()
            } else {
                rect.left_center()
            },
            if right {
                egui::Align2::RIGHT_CENTER
            } else {
                egui::Align2::LEFT_CENTER
            },
            text,
            typography::regular(size),
            color,
        )
}

fn favorites_display_label(row: &FavoritesRow) -> String {
    if matches!(row.kind, FavoritesRowKind::Notice) {
        bounded_display(&row.label)
    } else {
        native_path::bounded_label(&row.label)
    }
}

/// Keep a short basename beside the file icon, even deep in a narrow
/// outline. Use one step for the whole document so scrolling, expanding or
/// filtering cannot move a sibling's disclosure button.
fn outline_indent(depth: usize, deepest: usize, width: f32, icon: f32) -> f32 {
    const LEVELS: usize = 12;
    let gutter = 4.0 + DISCLOSURE_WIDTH + 2.0 + icon + LABEL_GAP + CELL_HORIZONTAL_INSET;
    let available = (width - gutter).max(0.0);
    // Keep at most two thirds for the name when the user narrows the column
    // by hand. At standard widths five and a half em fit names like Data.bin.
    let reserve = (5.5 * METRICS.body).min(available * 2.0 / 3.0);
    let step = ((available - reserve) / deepest.clamp(1, LEVELS) as f32).min(METRICS.indent);
    depth.min(LEVELS) as f32 * step
}

fn favorites_indent(depth: usize, compact: bool) -> f32 {
    let indent = depth as f32 * METRICS.indent;
    if compact { indent.min(4.0) } else { indent }
}

fn favorites_badge_size(ui: &egui::Ui, count: usize) -> egui::Vec2 {
    let minimum = egui::vec2(METRICS.small * 2.6, (METRICS.small + 5.0).round());
    let text = ui.painter().layout_no_wrap(
        count.to_string(),
        typography::semibold(METRICS.small),
        ui.visuals().text_color(),
    );
    minimum.max(text.size().ceil() + egui::vec2(8.0, 2.0))
}

fn favorites_row_width(ui: &egui::Ui, row: &FavoritesRow, compact: bool, open_here: bool) -> f32 {
    if matches!(row.kind, FavoritesRowKind::LoadMore) {
        return 0.0;
    }
    let text_color = ui.visuals().text_color();
    let measure =
        |text, font| ui.fonts_mut(|fonts| fonts.layout_no_wrap(text, font, text_color).size().x);
    let name_font = if open_here {
        typography::semibold(METRICS.body)
    } else {
        typography::regular(METRICS.body)
    };
    let label = measure(favorites_display_label(row), name_font);
    let decorations = if compact {
        DISCLOSURE_WIDTH + 4.0
    } else {
        let trailing = match (&row.status, &row.kind) {
            (Some(status), _) => {
                measure(bounded_display(status), typography::regular(METRICS.small)) + 5.0
            }
            (
                None,
                FavoritesRowKind::Directory {
                    count: Some(count), ..
                },
            ) => favorites_badge_size(ui, *count).x + 3.0,
            _ => 0.0,
        };
        DISCLOSURE_WIDTH + METRICS.sidebar_icon + CELL_HORIZONTAL_INSET * 2.0 + 6.0 + trailing
    };
    favorites_indent(row.depth, compact) + label + decorations
}

/// Fade the glyphs themselves so selection and the native material remain
/// visible through the trailing edge.
fn paint_sidebar_name(
    ui: &egui::Ui,
    rect: egui::Rect,
    name: &str,
    font: egui::FontId,
    color: egui::Color32,
) {
    let clip = rect.intersect(ui.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let mut galley = ui.painter().layout_no_wrap(name.to_owned(), font, color);
    let origin = rect.left_center() - egui::vec2(0.0, galley.size().y / 2.0);
    let cutoff = clip.right() - origin.x;
    if galley.mesh_bounds.right() > cutoff {
        let fade_width = 12.0_f32.min(clip.width());
        for row in &mut Arc::make_mut(&mut galley).rows {
            let right = cutoff - row.pos.x;
            let visuals = &mut Arc::make_mut(&mut row.row).visuals;
            for vertex in &mut visuals.mesh.vertices[visuals.glyph_vertex_range.clone()] {
                let opacity = ((right - vertex.pos.x) / fade_width).clamp(0.0, 1.0);
                vertex.color = vertex.color.gamma_multiply(opacity);
            }
        }
    }
    ui.painter()
        .with_clip_rect(clip)
        .galley(origin, galley, color);
}

fn property(ui: &mut egui::Ui, name: &str, value: &str) {
    ui.weak(name);
    ui.label(value);
    ui.end_row();
}

/// Mark the direction of the order at the end of a heading. Returns the
/// room that is left for its title.
fn paint_sort_mark(ui: &egui::Ui, mut rect: egui::Rect, descending: bool) -> egui::Rect {
    let center = rect.right_center() - egui::vec2(4.0, 0.0);
    let y = if descending { -2.0 } else { 2.0 };
    ui.painter().line(
        vec![
            center + egui::vec2(-3.0, y),
            center - egui::vec2(0.0, y),
            center + egui::vec2(3.0, y),
        ],
        egui::Stroke::new(
            1.0,
            if cfg!(windows) {
                quiet_color(ui)
            } else {
                appearance::strong_color(ui)
            },
        ),
    );
    rect.max.x -= 13.0;
    rect
}

fn paint_header_cell(ui: &egui::Ui, rect: egui::Rect, column: Column, sort: Option<columns::Sort>) {
    let mut rect = rect.shrink2(egui::vec2(CELL_HORIZONTAL_INSET, 0.0));
    let right = column.right_aligned();
    if let Some(sort) = sort {
        if cfg!(windows) && !right {
            let width = ui
                .painter()
                .layout_no_wrap(
                    column.title().into(),
                    typography::regular(METRICS.header),
                    quiet_color(ui),
                )
                .size()
                .x;
            rect.max.x = rect.max.x.min(rect.left() + width + 15.);
        }
        rect = paint_sort_mark(ui, rect, sort.descending);
    }
    let font = if !cfg!(windows) && (column == Column::Name || sort.is_some()) {
        typography::semibold(METRICS.header)
    } else {
        typography::regular(METRICS.header)
    };
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .text(
            if right {
                rect.right_center()
            } else {
                rect.left_center()
            },
            if right {
                egui::Align2::RIGHT_CENTER
            } else {
                egui::Align2::LEFT_CENTER
            },
            column.title(),
            font,
            if cfg!(windows) {
                quiet_color(ui)
            } else {
                appearance::strong_color(ui)
            },
        );
}

fn centered_heading(ui: &mut egui::Ui, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(text).font(typography::semibold(typography::INSPECTOR_HEADING)),
            )
            .wrap(),
        );
    });
}

fn inspector_section_heading(ui: &mut egui::Ui, text: &str) {
    let width = ui.available_width();
    let fits = |text: &str, font: &egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.into(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
            <= width
    };
    let heading = typography::semibold(typography::INSPECTOR_HEADING);
    let font = if fits(text, &heading) {
        heading
    } else {
        typography::semibold(typography::INSPECTOR_SECTION)
    };
    let words_fit = text.split_whitespace().all(|word| fits(word, &font));
    let label = egui::Label::new(egui::RichText::new(text).font(font));
    ui.vertical_centered(|ui| {
        ui.add(if words_fit {
            label.wrap()
        } else {
            label.truncate()
        });
    });
}

const MACOS_PROPERTY_ROW_HEIGHT: f32 = 36.0;
/// The most of the File tab's height kept for an item's macOS metadata
/// section; the rest of a long section scrolls.
const SECTION_SHARE: f32 = 0.3;
const MACOS_COMPACT_PROPERTY_ROW_HEIGHT: f32 = 28.0;
/// The shortest property row of the File tab, where the rows give up
/// height so the preview keeps some. Windows lists properties more densely
/// than macOS and GNOME: the Details tab of a file's Properties dialog is a
/// report-mode list view whose rows are one line of 9 pt Segoe UI with
/// little padding. 22 px keeps a 12 px label and value clear of the
/// dividers and leaves the 960 × 671 window room for a preview of several
/// lines.
const COMPACT_PROPERTY_ROW_HEIGHT: f32 = if cfg!(windows) {
    22.0
} else {
    MACOS_COMPACT_PROPERTY_ROW_HEIGHT
};
/// The text lines the File tab preview keeps before the metadata header
/// scrolls out of view instead.
const FILE_PREVIEW_FLOOR_LINES: f32 = 4.0;

/// How the File tab divides its height between the preview and the
/// property card.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FileTabSplit {
    preview: f32,
    row: f32,
}

/// Split `available` points between the preview and `rows` property rows,
/// keeping `reserve` for the gaps and the closed metadata header. The
/// preview takes up to half. The rows shrink from the regular height to
/// `compact` before the preview gets less than half, and the preview never
/// gets less than `floor`; below that the tab scrolls.
fn split_file_tab(
    available: f32,
    reserve: f32,
    rows: usize,
    compact: f32,
    floor: f32,
) -> FileTabSplit {
    let count = rows.max(1) as f32;
    let card_budget = (available - reserve).max(0.0);
    let half = available * 0.5;
    let row = ((card_budget - half) / count).clamp(compact, MACOS_PROPERTY_ROW_HEIGHT);
    let preview = half.min(card_budget - row * count).max(floor);
    FileTabSplit { preview, row }
}

/// The least height of the File tab preview: its summary line, four text
/// lines and a horizontal scroll bar.
fn file_preview_floor(ui: &egui::Ui) -> f32 {
    let spacing = ui.spacing().item_spacing.y;
    let summary = ui.text_style_height(&egui::TextStyle::Small) + spacing;
    let line = ui.text_style_height(&egui::TextStyle::Monospace) + spacing;
    let bar = egui::style::ScrollStyle::solid().allocated_width();
    (summary + FILE_PREVIEW_FLOOR_LINES * line + bar).max(88.0)
}

/// Paint `rows` as a grouped card and return where it is, or nothing for no
/// rows.
fn macos_inspector_card<S: AsRef<str>>(ui: &mut egui::Ui, rows: &[(S, String)]) -> egui::Rect {
    macos_inspector_card_with_height(ui, rows, MACOS_PROPERTY_ROW_HEIGHT)
}

fn macos_inspector_card_with_height<S: AsRef<str>>(
    ui: &mut egui::Ui,
    rows: &[(S, String)],
    row_height: f32,
) -> egui::Rect {
    InspectorCardLayout::measure(ui, rows).show(ui, rows, row_height)
}

const PROPERTY_CARD_INSET: f32 = 16.0;
const STACKED_PROPERTY_PADDING: f32 = 6.0;
const STACKED_PROPERTY_GAP: f32 = 2.0;

struct InspectorCardLayout {
    width: f32,
    inset: f32,
    stacked_rows: Option<Vec<f32>>,
    inline_rows: Vec<InspectorInlineRow>,
}

#[derive(Default)]
struct InspectorInlineRow {
    extra_height: f32,
    list_heights: Vec<f32>,
}

impl InspectorCardLayout {
    fn measure<S: AsRef<str>>(ui: &egui::Ui, rows: &[(S, String)]) -> Self {
        Self::measure_with_inset(ui, rows, PROPERTY_CARD_INSET)
    }

    fn measure_with_inset<S: AsRef<str>>(ui: &egui::Ui, rows: &[(S, String)], inset: f32) -> Self {
        let width = ui.available_width();
        let body = typography::regular(typography::INSPECTOR_BODY);
        let text_width = |text: &str, font: &egui::FontId| {
            ui.painter()
                .layout_no_wrap(text.into(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        };
        // Keep room for a typical size or file kind in the two-column card.
        // A very long path does not turn a wide card into a stacked one.
        let gap = ui.spacing().item_spacing.x;
        let value_budget = 7.0 * typography::INSPECTOR_BODY;
        let stacked = rows.iter().any(|(name, value)| {
            text_width(name.as_ref(), &body) + gap + text_width(value, &body).min(value_budget)
                > width - 2.0 * inset
        });
        if !stacked {
            let line_height = ui.fonts_mut(|fonts| fonts.row_height(&body));
            let content_width = width - 2.0 * inset;
            let wrap = |text: &str, width: f32| {
                ui.painter().layout(
                    text.into(),
                    body.clone(),
                    egui::Color32::WHITE,
                    width.max(1.0),
                )
            };
            let inline_rows = rows
                .iter()
                .map(|(name, value)| {
                    let value_width = content_width - text_width(name.as_ref(), &body) - gap;
                    if value.contains('\n') {
                        // Only the first item shares its band with the property name.
                        let list_heights: Vec<_> = value
                            .split('\n')
                            .enumerate()
                            .map(|(index, item)| {
                                let width = if index == 0 {
                                    value_width
                                } else {
                                    content_width
                                };
                                wrap(item, width).size().y
                            })
                            .collect();
                        return InspectorInlineRow {
                            extra_height: (list_heights.iter().sum::<f32>() - line_height).max(0.0),
                            list_heights,
                        };
                    }
                    // Wrap sizes, provider descriptions and Mac test results.
                    // Other metadata, such as a path, can elide on one line.
                    if matches!(
                        name.as_ref(),
                        "Size" | "Compressed" | "Size of all volumes" | "Implementation"
                    ) || (cfg!(target_os = "macos") && name.as_ref() == "Test")
                    {
                        let wrapped = wrap(value, value_width);
                        if wrapped.rows.len() > 1 {
                            return InspectorInlineRow {
                                extra_height: (wrapped.size().y - line_height).max(0.0),
                                ..Default::default()
                            };
                        }
                    }
                    InspectorInlineRow::default()
                })
                .collect();
            return Self {
                width,
                inset,
                stacked_rows: None,
                inline_rows,
            };
        }

        let caption = typography::regular(METRICS.small);
        let longest_caption_word = rows
            .iter()
            .flat_map(|(name, _)| name.as_ref().split_whitespace())
            .map(|word| text_width(word, &caption))
            .fold(0.0, f32::max);
        let preferred_inset = (width * 0.08).clamp(0.0, 8.0);
        let inset = preferred_inset.min((width - longest_caption_word).max(0.0) * 0.5);
        let content_width = (width - 2.0 * inset).max(1.0);
        let text_height = |text: &str, font: &egui::FontId| {
            ui.painter()
                .layout(
                    text.into(),
                    font.clone(),
                    egui::Color32::WHITE,
                    content_width,
                )
                .size()
                .y
        };
        let heights = rows
            .iter()
            .map(|(name, value)| {
                2.0 * STACKED_PROPERTY_PADDING
                    + text_height(name.as_ref(), &caption)
                    + STACKED_PROPERTY_GAP
                    + text_height(value, &body)
            })
            .collect();
        Self {
            width,
            inset,
            stacked_rows: Some(heights),
            inline_rows: Vec::new(),
        }
    }

    fn split_preview(&self, available: f32, reserve: f32, rows: usize, floor: f32) -> FileTabSplit {
        if let Some(heights) = &self.stacked_rows {
            let card_height: f32 = heights.iter().sum();
            FileTabSplit {
                preview: (available * 0.5)
                    .min(available - reserve - card_height)
                    .max(floor),
                row: card_height / rows.max(1) as f32,
            }
        } else {
            let extra_height = self
                .inline_rows
                .iter()
                .map(|row| row.extra_height)
                .sum::<f32>();
            split_file_tab(
                available,
                reserve + extra_height,
                rows,
                COMPACT_PROPERTY_ROW_HEIGHT,
                floor,
            )
        }
    }

    fn show<S: AsRef<str>>(
        &self,
        ui: &mut egui::Ui,
        rows: &[(S, String)],
        row_height: f32,
    ) -> egui::Rect {
        if rows.is_empty() {
            return egui::Rect::NOTHING;
        }
        let stacked = self.stacked_rows.is_some();
        let row_heights = self.stacked_rows.as_deref();
        let height_of = |index: usize| {
            row_heights.map_or_else(
                || row_height + self.inline_rows[index].extra_height,
                |heights| heights[index],
            )
        };
        let height = (0..rows.len()).map(height_of).sum();
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(self.width, height), egui::Sense::hover());
        let fill = if ui.visuals().dark_mode {
            egui::Color32::from_rgba_unmultiplied(92, 92, 96, 142)
        } else {
            egui::Color32::from_rgba_unmultiplied(218, 216, 214, 118)
        };
        // Preserve the measured compact row heights and the disclosure's
        // space in short windows. Windows uses a flat property list.
        if !cfg!(windows) {
            ui.painter().rect_filled(rect, 12.0, fill);
        }

        let divider = if ui.visuals().dark_mode {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        } else {
            egui::Color32::from_rgba_unmultiplied(60, 60, 67, 24)
        };
        let mut top = rect.top();
        let strong = appearance::strong_color(ui);
        let quiet = quiet_color(ui);
        let label = |text: &str, size, color| {
            egui::Label::new(
                egui::RichText::new(text)
                    .font(typography::regular(size))
                    .color(color),
            )
        };
        for (index, (name, value)) in rows.iter().enumerate() {
            let height = height_of(index);
            let row = egui::Rect::from_min_size(
                egui::pos2(rect.left(), top),
                egui::vec2(rect.width(), height),
            );
            // Use real labels instead of painter-only glyphs. Besides preserving
            // text selection and accessibility, this lets VoiceOver expose the
            // same name/value pairs that are visibly arranged as a Preview card.
            let padding = if stacked {
                STACKED_PROPERTY_PADDING
            } else {
                0.0
            };
            let content = row.shrink2(egui::vec2(self.inset, padding));
            let direction = if stacked {
                egui::Layout::top_down(egui::Align::Min)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let mut row_ui =
                ui.new_child(egui::UiBuilder::new().max_rect(content).layout(direction));
            row_ui.shrink_clip_rect(content);
            if stacked {
                row_ui.spacing_mut().item_spacing.y = STACKED_PROPERTY_GAP;
                row_ui.add(label(name.as_ref(), METRICS.small, strong).wrap());
                row_ui.add(label(value, typography::INSPECTOR_BODY, strong).wrap());
            } else if !self.inline_rows[index].list_heights.is_empty() {
                let heights = &self.inline_rows[index].list_heights;
                let mut top = content.center().y - heights.iter().sum::<f32>() / 2.0;
                for (line_index, (item, height)) in value.split('\n').zip(heights).enumerate() {
                    let band = egui::Rect::from_min_size(
                        egui::pos2(content.left(), top),
                        egui::vec2(content.width(), *height),
                    );
                    let mut line_ui = row_ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(band)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if line_index == 0 {
                        line_ui.add(
                            label(name.as_ref(), typography::INSPECTOR_BODY, strong).truncate(),
                        );
                    }
                    line_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(label(item, typography::INSPECTOR_BODY, quiet).wrap());
                    });
                    top += height;
                }
            } else {
                row_ui.add(label(name.as_ref(), typography::INSPECTOR_BODY, strong).truncate());
                row_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let value = label(value, typography::INSPECTOR_BODY, quiet);
                    if self.inline_rows[index].extra_height > 0.0 {
                        ui.add(value.wrap());
                    } else {
                        ui.add(value.truncate());
                    }
                });
            }
            if index + 1 != rows.len() {
                let y = row.bottom();
                ui.painter().line_segment(
                    [
                        egui::pos2(row.left() + self.inset, y),
                        egui::pos2(row.right() - self.inset, y),
                    ],
                    egui::Stroke::new(
                        side_pane::hairline_width(ui.ctx().pixels_per_point()),
                        divider,
                    ),
                );
            }
            top = row.bottom();
        }
        rect
    }
}

fn inspector_property(ui: &mut egui::Ui, name: &str, value: &str) {
    let width = ui.available_width();
    if width < 130.0 {
        ui.weak(name);
        if !value.is_empty() {
            ui.label(value);
        }
        return;
    }
    let label_width = (width * 0.28).clamp(65.0, 115.0);
    let height = ui.text_style_height(&egui::TextStyle::Body);
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let label =
                ui.allocate_exact_size(egui::vec2(label_width, height), egui::Sense::hover());
            #[cfg(target_os = "macos")]
            label.1.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), name)
            });
            ui.painter().text(
                label.0.right_top(),
                egui::Align2::RIGHT_TOP,
                name,
                typography::regular(METRICS.body),
                quiet_color(ui),
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(value).font(typography::regular(METRICS.body)),
                )
                .wrap(),
            );
        },
    );
}

fn display_basename(entry: &ArchiveEntry) -> String {
    let name = entry
        .name
        .display
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(&entry.name.display);
    if entry.name.provenance == NameProvenance::EscapedBytes {
        name.chars().take(1024).collect()
    } else {
        bounded_display(name)
    }
}

/// The entries Archive info counts: the archive's records, or with staged
/// edits the entries a save writes, which Size and the status line count.
fn archive_entries(document: &PreparedDocument) -> u64 {
    if document.edits.is_dirty() {
        document.totals.entries
    } else {
        document.properties.archive.records
    }
}

/// A recorded size, or "Unknown" when the format does not state it.
fn known_size(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "Unknown".into(), detailed_size)
}

/// A sum that may leave out items without a recorded size.
fn total_size(bytes: u64, incomplete: bool) -> String {
    match (incomplete, bytes) {
        (false, _) => detailed_size(bytes),
        (true, 0) => "Unknown".into(),
        (true, _) => format!("At least {}", detailed_size(bytes)),
    }
}

fn compressed_total(totals: jobs::FolderTotals) -> String {
    if totals.pending_compression {
        "After Save".into()
    } else {
        total_size(totals.compressed_size, totals.packed_unknown)
    }
}

fn known_ratio(size: Option<u64>, packed: Option<u64>) -> String {
    size.zip(packed)
        .map_or_else(|| "—".into(), |(size, packed)| size_ratio(size, packed))
}

fn detailed_size(bytes: u64) -> String {
    if bytes < 1024 {
        return counted(bytes, "byte", "bytes");
    }
    let digits = bytes.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{} ({grouped} bytes)", format_bytes(bytes))
}

fn unix_permissions(entry: &ArchiveEntry) -> String {
    let Some(mode) = entry.unix_mode else {
        return "Unknown".into();
    };
    let mut text = String::from(match entry.kind {
        EntryKind::Directory => "d",
        EntryKind::Symlink => "l",
        EntryKind::File => "-",
        EntryKind::Special => "?",
    });
    for (read, write, execute, special, lower, upper) in [
        (0o400, 0o200, 0o100, 0o4000, 's', 'S'),
        (0o040, 0o020, 0o010, 0o2000, 's', 'S'),
        (0o004, 0o002, 0o001, 0o1000, 't', 'T'),
    ] {
        text.push(if mode & read != 0 { 'r' } else { '-' });
        text.push(if mode & write != 0 { 'w' } else { '-' });
        text.push(if mode & special != 0 {
            if mode & execute != 0 { lower } else { upper }
        } else if mode & execute != 0 {
            'x'
        } else {
            '-'
        });
    }
    text
}

fn is_image_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg"
        )
    })
}

/// Core warnings are lowercase clauses; show them as sentences.
fn sentences(warnings: &[String]) -> String {
    warnings
        .iter()
        .map(|warning| {
            let mut chars = warning.chars();
            let first: String = chars
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .collect();
            let end = if warning.ends_with('.') { "" } else { "." };
            escape_display(&format!("{first}{}{end}", chars.as_str()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The status line while `preview` is shown.
fn show_preview_texture(ui: &mut egui::Ui, texture: &egui::TextureHandle, inline: bool) {
    let available = ui.available_size().max(egui::Vec2::splat(1.0));
    let dimensions = texture.resolution_vec2();
    let scale = (available.x / dimensions.x).min(available.y / dimensions.y);
    let size = dimensions * scale;
    ui.vertical_centered(|ui| {
        if !inline {
            ui.add_space(((available.y - size.y) * 0.5).max(0.0));
        }
        let image = egui::Image::new((texture.id(), size));
        #[cfg(windows)]
        let image = image.corner_radius(if inline { 4.0 } else { 0.0 });
        // VoiceOver says “image” for one without a name.
        #[cfg(target_os = "macos")]
        let image = image.alt_text("Preview");
        ui.add(image);
    });
}

fn preview_status(preview: &arcforge_core::archive::EntryPreviewPayload) -> String {
    format!("Previewed {}", preview_summary(preview))
}

fn counted(count: u64, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

fn view_status(rows: usize, entries: usize, searching: bool) -> String {
    format!(
        "{} · {}{}",
        counted(rows as u64, "visible row", "visible rows"),
        counted(entries as u64, "archive entry", "archive entries"),
        if searching { " · Search active" } else { "" }
    )
}

fn row_key(document: &PreparedDocument, row: ViewRow) -> RowKey {
    match row.folder {
        Some(folder) => RowKey::Folder(document.folders[folder].to_owned()),
        None => {
            let index = row.entry.expect("prepared entry row");
            match document.staged_path(index) {
                Some(path) => RowKey::Staged(path.to_owned()),
                None => RowKey::Entry(document.snapshot.entries[index].id),
            }
        }
    }
}

/// Whether `row` has `key`, without building the row's own key.
fn row_is(document: &PreparedDocument, row: ViewRow, key: &RowKey) -> bool {
    match (row.folder, key) {
        (Some(folder), RowKey::Folder(path)) => document.folders[folder] == *path,
        (None, RowKey::Entry(id)) => row
            .entry
            .and_then(|index| document.snapshot.entries.get(index))
            .is_some_and(|entry| entry.id == *id),
        (None, RowKey::Staged(path)) => row
            .entry
            .is_some_and(|index| document.staged_path(index) == Some(path.as_str())),
        _ => false,
    }
}

fn row_full_path(document: &PreparedDocument, row: ViewRow) -> String {
    match row.folder {
        Some(folder) => bounded_display(&document.folders[folder]),
        None => display_name(document.row_entry(row.entry.expect("prepared entry row"))),
    }
}

fn row_display_name(document: &PreparedDocument, row: ViewRow, mode: ViewMode) -> String {
    let path = match row.folder {
        Some(folder) => &document.folders[folder],
        None => document
            .row_entry(row.entry.expect("prepared entry row"))
            .name
            .display
            .as_str(),
    };
    let name = if mode != ViewMode::List {
        path.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
    } else {
        path
    };
    if row.entry.is_some_and(|index| {
        document.staged_path(index).is_none()
            && document.snapshot.entries[index].name.provenance == NameProvenance::EscapedBytes
    }) {
        name.chars().take(1024).collect()
    } else {
        bounded_display(name)
    }
}

/// Whether label text, such as a preview or an inspector value, is selected;
/// egui copies it on Copy.
fn label_text_selected(context: &egui::Context) -> bool {
    context
        .with_plugin::<egui::text_selection::LabelSelectionState, _>(|state| state.has_selection())
        .unwrap_or(false)
}

/// The kind of staged change a row's marker shows. Each has its own shape,
/// so the marker does not depend on color alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkKind {
    /// A copy or new folder the next save adds: a plus.
    Added,
    /// A renamed item: a short line, as a text cursor.
    Renamed,
    /// A moved item: an arrow.
    Moved,
    /// A collapsed folder with a change inside: a plain dot.
    Contains,
}

impl MarkKind {
    /// The kind's name in capture metadata.
    #[cfg_attr(not(feature = "native-capture"), allow(dead_code))]
    fn name(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Renamed => "renamed",
            Self::Moved => "moved",
            Self::Contains => "contains",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowMark {
    kind: MarkKind,
    /// The tooltip and accessibility text.
    text: String,
}

/// The roles of the archive list and its rows for assistive technology. The
/// rows report their selection on every platform, so each platform takes the
/// pair its AccessKit bridge exposes as selectable items (#688). UI Automation
/// gives a `Row` no selection item, and AppKit reports a list box option as
/// static text and selects only item roles. AT-SPI keeps the verified table.
fn archive_list_roles(outline: bool) -> (egui::Role, egui::Role) {
    use egui::Role;
    if cfg!(target_os = "linux") {
        if outline {
            (Role::TreeGrid, Role::Row)
        } else {
            (Role::Grid, Role::Row)
        }
    } else if cfg!(target_os = "windows") && !outline {
        (Role::ListBox, Role::ListBoxOption)
    } else {
        (Role::Tree, Role::TreeItem)
    }
}

/// What the next save changes at this row, for its marker, tooltip and
/// accessibility text. A collapsed folder with changes inside gets a lighter
/// marker, so a change in a closed folder is not hidden.
fn row_mark(document: &PreparedDocument, row: ViewRow, collapsed: bool) -> Option<RowMark> {
    let changed = |change: &changes::RowChange| RowMark {
        kind: match change {
            changes::RowChange::Renamed { .. } => MarkKind::Renamed,
            changes::RowChange::Moved { .. } => MarkKind::Moved,
        },
        text: change.describe(),
    };
    if let Some(index) = row.entry {
        if let Some(path) = document.staged_path(index) {
            if document.edits.files().added.contains_key(path) {
                return Some(RowMark {
                    kind: MarkKind::Added,
                    text: "Added from disk, written when you save".into(),
                });
            }
            let source = copy_source(document, path);
            return Some(RowMark {
                kind: MarkKind::Added,
                text: format!("Copy of {source}, written when you save"),
            });
        }
        let id = document.snapshot.entries[index].id;
        if document.edits.files().replaced.contains_key(&id) {
            return Some(RowMark {
                kind: MarkKind::Renamed,
                text: "Replacement from disk, written when you save".into(),
            });
        }
        if let Some(change) = document.changes.entries.get(&id) {
            return Some(changed(change));
        }
    }
    let folder = &document.folders[row.folder?];
    if document.edits.files().copied.contains_key(folder) {
        let source = copy_source(document, folder);
        return Some(RowMark {
            kind: MarkKind::Added,
            text: format!("Copy of {source}, written when you save"),
        });
    }
    if document.edits.files().added.contains_key(folder) {
        return Some(RowMark {
            kind: MarkKind::Added,
            text: "Added from disk, written when you save".into(),
        });
    }
    if document.edits.new_folders().contains(folder) {
        return Some(RowMark {
            kind: MarkKind::Added,
            text: "New folder, written when you save".into(),
        });
    }
    if let Some(change) = document.changes.folders.get(folder) {
        return Some(changed(change));
    }
    (collapsed && document.changes.containing.contains(folder)).then(|| RowMark {
        kind: MarkKind::Contains,
        text: "Contains staged changes".into(),
    })
}

/// The archive path of the entry a staged copy duplicates.
fn copy_source(document: &PreparedDocument, path: &str) -> String {
    document
        .edits
        .files()
        .copied
        .get(path)
        .and_then(|id| document.entry(*id))
        .map_or_else(|| "an archive item".into(), display_name)
}

/// The marker's radius at an icon size; legible at 16 points.
fn added_mark_radius(icon: egui::Rect) -> f32 {
    (4.5 * icon_scale(icon)).max(3.5)
}

/// A staged change's marker at the icon's lower right, ringed in the row's
/// fill so it stays distinct on a selected row. Added items are green and
/// renamed or moved ones orange, the system colors of each appearance; a
/// collapsed folder with changes inside gets a gray dot.
fn paint_mark(
    painter: &egui::Painter,
    icon: egui::Rect,
    ring: egui::Color32,
    palette: Palette,
    kind: MarkKind,
) {
    let s = icon_scale(icon);
    let radius = added_mark_radius(icon);
    let center = icon.right_bottom() - egui::vec2(3.0 * s, 3.5 * s);
    let color = match kind {
        MarkKind::Added => palette.added,
        MarkKind::Renamed | MarkKind::Moved => palette.moved,
        MarkKind::Contains => palette.contains,
    };
    if kind == MarkKind::Contains {
        let radius = radius * 0.7;
        painter.circle_filled(center, radius + 1.0, ring);
        painter.circle_filled(center, radius, color);
        return;
    }
    painter.circle_filled(center, radius + 1.0, ring);
    painter.circle_filled(center, radius, color);
    let stroke = egui::Stroke::new(1.25, palette.mark_glyph);
    let arm = radius * 0.56;
    match kind {
        MarkKind::Added => {
            painter.line_segment(
                [center - egui::vec2(arm, 0.0), center + egui::vec2(arm, 0.0)],
                stroke,
            );
            painter.line_segment(
                [center - egui::vec2(0.0, arm), center + egui::vec2(0.0, arm)],
                stroke,
            );
        }
        MarkKind::Renamed => {
            // A text cursor: a vertical bar with short serifs.
            painter.line_segment(
                [center - egui::vec2(0.0, arm), center + egui::vec2(0.0, arm)],
                stroke,
            );
            let serif = arm * 0.55;
            for y in [-arm, arm] {
                painter.line_segment(
                    [
                        center + egui::vec2(-serif, y),
                        center + egui::vec2(serif, y),
                    ],
                    stroke,
                );
            }
        }
        MarkKind::Moved => {
            // An arrow to the right.
            painter.line_segment(
                [center - egui::vec2(arm, 0.0), center + egui::vec2(arm, 0.0)],
                stroke,
            );
            let head = arm * 0.7;
            for y in [-head, head] {
                painter.line_segment(
                    [
                        center + egui::vec2(arm, 0.0),
                        center + egui::vec2(arm - head, y),
                    ],
                    stroke,
                );
            }
        }
        MarkKind::Contains => {}
    }
}

fn entry_kind(entry: &ArchiveEntry) -> String {
    match entry.kind {
        EntryKind::Directory => "Folder".into(),
        EntryKind::Symlink => "Symbolic link".into(),
        EntryKind::Special => "Special file".into(),
        EntryKind::File => {
            let name = entry
                .name
                .display
                .rsplit('/')
                .next()
                .unwrap_or(&entry.name.display);
            match name
                .rsplit_once('.')
                .map(|(_, extension)| extension.to_ascii_lowercase())
                .as_deref()
            {
                Some("png") => "PNG image".into(),
                Some("jpg" | "jpeg") => "JPEG image".into(),
                Some("txt") => "Plain text".into(),
                Some("md") => "Markdown".into(),
                Some("pdf") => "PDF document".into(),
                Some("json") => "JSON document".into(),
                Some("rs") => "Rust source".into(),
                Some(extension) if !extension.is_empty() && extension.len() <= 8 => {
                    format!("{} file", bounded_display(&extension.to_uppercase()))
                }
                _ => "File".into(),
            }
        }
    }
}

fn packed_percentage(size: u64, compressed_size: u64) -> Option<u128> {
    // The Ratio column is packed/original, truncated to an integer.
    (u128::from(compressed_size) * 100).checked_div(u128::from(size))
}

fn size_ratio(size: u64, compressed_size: u64) -> String {
    packed_percentage(size, compressed_size)
        .map_or_else(|| "—".into(), |percent| format!("{percent}%"))
}

/// The status of an open that waits because three canceled ones are still
/// ending, such as in a read on a share that stopped answering (#562).
const STOPPING_OPENS: &str = "Stopping the previous open…";

const READING_PREVIEW: &str = "Reading and checking preview…";

fn preview_progress_status(sample: &arcforge_core::archive::OpenProgress) -> String {
    let entry = bytes_progress(sample.bytes, sample.total_bytes.unwrap_or(0));
    if sample.decoded_bytes == 0 {
        return format!("Reading preview… {entry}");
    }
    let decoded = bytes_progress(
        sample.decoded_bytes,
        sample.total_decoded_bytes.unwrap_or(0),
    );
    if sample.bytes == 0 {
        format!("Reaching the file… {decoded} decoded")
    } else {
        format!("Reading preview… {entry} · {decoded} decoded to reach this file")
    }
}

/// The status line of an open: what it is doing, and how far it has come.
/// Bytes decoded, such as the TAR inside a `.tar.gz` or the files before an
/// entry in a solid archive, are shown apart from the file's bytes, with no
/// percentage: their total is rarely known before the end.
fn open_progress_status(sample: &arcforge_core::archive::OpenProgress) -> String {
    use arcforge_core::archive::OpenPhase;
    let line = open_phase_status(sample);
    if sample.decoded_bytes == 0 {
        return line;
    }
    let decoded = bytes_progress(
        sample.decoded_bytes,
        sample.total_decoded_bytes.unwrap_or(0),
    );
    match sample.phase {
        OpenPhase::Copying => format!("{line} · {decoded} decoded to reach it"),
        _ => format!("{line} · {decoded} decoded"),
    }
}

/// The phase and its counters, with the share of the phase that is done
/// where its total is known.
fn open_phase_status(sample: &arcforge_core::archive::OpenProgress) -> String {
    use arcforge_core::archive::OpenPhase;
    let percent = sample
        .percent()
        .map(|percent| format!(" ({percent}%)"))
        .unwrap_or_default();
    let entries = match sample.total_entries {
        Some(total) => format!("{} of {total} entries{percent}", sample.entries),
        None => format!("{} entries", sample.entries),
    };
    let bytes = || {
        let bytes = bytes_progress(sample.bytes, sample.total_bytes.unwrap_or(0));
        format!("{bytes}{percent}")
    };
    match sample.phase {
        OpenPhase::Detecting => format!("Looking for the archive… {}", bytes()),
        OpenPhase::Joining => format!("Joining the volumes… {}", bytes()),
        // A RAR volume set reads each volume's headers in turn.
        OpenPhase::Reading if sample.volume != 0 => match sample.total_volumes {
            Some(total) => format!(
                "Reading archive metadata… volume {} of {total} · {}",
                sample.volume,
                bytes()
            ),
            None => format!(
                "Reading archive metadata… volume {} · {}",
                sample.volume,
                bytes()
            ),
        },
        // A ZIP copies its directory and then reads the entries it counts;
        // RAR headers have no count until the end, only how far they are;
        // a scan finds entries as it goes.
        OpenPhase::Reading => match (sample.total_entries, sample.entries) {
            (Some(_), _) => format!("Reading entries… {entries}"),
            (None, 0) => format!("Reading archive metadata… {}", bytes()),
            (None, _) => format!("Reading archive metadata… {entries} · {}", bytes()),
        },
        OpenPhase::Checking => format!("Checking entry headers… {entries}"),
        // A ZIP hashes its directory again before it counts the entries.
        OpenPhase::Verifying if sample.total_entries.is_none() => {
            format!("Verifying archive metadata… {}", bytes())
        }
        OpenPhase::Verifying => format!("Verifying entry headers… {entries}"),
        OpenPhase::Listing => format!("Reading names… {entries}"),
        OpenPhase::Preparing if sample.total_entries == Some(sample.entries) => {
            match sample.total_steps.and(sample.percent()) {
                Some(percent) => format!("Finalizing the list… {percent}%"),
                None => "Finalizing the list…".into(),
            }
        }
        OpenPhase::Preparing => format!("Preparing the list… {entries}"),
        OpenPhase::Copying => format!("Copying the archive to a private file… {}", bytes()),
        OpenPhase::Password => match sample.percent() {
            Some(percent) => format!("Checking the password… {percent}%"),
            None => "Checking the password…".into(),
        },
    }
}

/// The status line of user-started work over the opened archive, such as
/// "Exporting the listing… 1200 of 100001 entries".
fn work_progress_status(action: &str, sample: &arcforge_core::archive::WorkProgress) -> String {
    use arcforge_core::archive::WorkPhase;
    let (done, total) = (sample.done, sample.total);
    match sample.phase {
        WorkPhase::Verifying => format!("{action}… verifying entry headers"),
        WorkPhase::Entries => format!("{action}… {done} of {total} entries"),
        WorkPhase::Checking => format!("{action}… checking {done} of {total} entries"),
        WorkPhase::Writing if sample.bytes == 0 => {
            format!("{action}… writing {done} of {total} entries")
        }
        WorkPhase::Writing => format!(
            "{action}… writing {done} of {total} entries, {}",
            format_bytes(sample.bytes)
        ),
        WorkPhase::CheckingWritten => {
            format!("{action}… verifying {done} of {total} written entries")
        }
    }
}

/// Bytes done against a total, or the bytes alone when the total is not
/// known, as for a gzip stream, whose size is not recorded.
fn bytes_progress(done: u64, total: u64) -> String {
    if total == 0 || done > total {
        format_bytes(done)
    } else {
        format!("{} of {}", format_bytes(done), format_bytes(total))
    }
}

fn dialog_actions(ui: &mut egui::Ui, actions: impl FnOnce(&mut egui::Ui)) {
    // A bare right-to-left scope inherits all remaining vertical space. A
    // horizontal row gives its centered buttons a finite interactive height.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
    });
}

fn valid_new_folder_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    !name.is_empty()
        && !name.contains(['/', '\\', '\0'])
        && matches!(
            (components.next(), components.next()),
            (Some(std::path::Component::Normal(_)), None)
        )
}

fn default_extraction_destination(source: &Path) -> PathBuf {
    let parent = source
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    parent.join(proposed_extraction_folder(source))
}

const AUTOMATIC_ENCODING: &str = "Automatic (use filename evidence)";
/// The Inspector's encoding button shows the longest label whole when the pane
/// has the room.
const ENCODING_BUTTON_WIDTH: f32 = 280.0;

fn filename_encoding_label(choice: FilenameChoice) -> &'static str {
    if choice.representation.is_some() {
        "Selected archive name"
    } else {
        choice
            .encoding
            .map(FilenameEncoding::label)
            .unwrap_or("Automatic")
    }
}

fn filename_encoding_choice(
    previous: FilenameChoice,
    encoding: Option<FilenameEncoding>,
) -> FilenameChoice {
    FilenameChoice {
        encoding,
        representation: None,
        recovery: encoding.is_some() && previous.recovery,
    }
}

fn filename_recovery_checkbox(ui: &mut egui::Ui, choice: &mut FilenameChoice) {
    if choice.encoding.is_none() {
        choice.recovery = false;
    }
    ui.add_enabled(choice.encoding.is_some(), egui::Checkbox::new(&mut choice.recovery, appearance::window_text(ui, "Recovery: ignore filename metadata")))
        .on_hover_text("Explicit recovery overrides conflicting or invalid filename metadata; original bytes are preserved.");
}

/// The encoding pop-up button and, below it, the recovery checkbox. The
/// button's menu lists Automatic and each encoding, with the current one
/// marked; the caller opens it with [`ArchiveWorkspace::open_encoding_menu`]
/// when the returned button was clicked. The returned flag says whether the
/// checkbox changed `choice`. `name` says what the encoding reads, for
/// screen readers.
fn encoding_picker(
    ui: &mut egui::Ui,
    name: &str,
    choice: &mut FilenameChoice,
) -> (egui::Response, bool) {
    let previous = *choice;
    let button = row_menu::popup_button(
        ui,
        ui.is_enabled(),
        name,
        filename_encoding_label(*choice),
        None,
    );
    filename_recovery_checkbox(ui, choice);
    (button, *choice != previous)
}

fn name_candidate_origin(candidate: NameCandidateId) -> String {
    match candidate {
        NameCandidateId::CentralEfs => "Central directory UTF-8".into(),
        NameCandidateId::LocalEfs => "Local header UTF-8".into(),
        NameCandidateId::CentralUnicode(_) => "Central directory Unicode name".into(),
        NameCandidateId::LocalUnicode(_) => "Local header Unicode name".into(),
        NameCandidateId::CentralRaw(encoding) => {
            format!("Central directory bytes ({})", encoding.label())
        }
        NameCandidateId::LocalRaw(encoding) => format!("Local header bytes ({})", encoding.label()),
    }
}

fn display_name(entry: &ArchiveEntry) -> String {
    let display: String = entry.name.display.chars().take(1024).collect();
    let mut display = if entry.name.provenance == NameProvenance::EscapedBytes {
        display
    } else {
        escape_display(&display)
    };
    if entry.name.display.chars().nth(1024).is_some() {
        display.push_str("… [see original bytes]");
    }
    display
}

/// Whether the general Info row `label` says anything about this archive.
/// Volumes and encryption are left out for a format that cannot have them,
/// such as a TAR, unless the archive has them all the same.
fn general_row_applies(
    properties: &arcforge_core::archive::ArchiveProperties,
    label: &str,
) -> bool {
    use arcforge_core::archive::support::{SupportFeature, format_record};
    let (feature, present) = match label {
        "Volumes" => (
            SupportFeature::Volumes,
            properties.volume_count.is_some_and(|count| count > 1),
        ),
        "Encrypted entries" => (
            SupportFeature::ContentEncryption,
            properties.archive.encrypted_entries > 0,
        ),
        "Header encryption" => (
            SupportFeature::HeaderEncryption,
            properties.header_encrypted == Some(true),
        ),
        _ => return true,
    };
    present
        || format_record(&properties.format).is_none_or(|record| {
            record
                .feature(feature)
                .is_some_and(|item| item.status.offered())
        })
}

/// The Info rows that say where an archive came from (#53): the archives
/// it is inside, how it was read when not by the signature at the start of
/// its file, and the other ways it could have been read.
fn location_rows(
    snapshot: &arcforge_core::archive::ArchiveSnapshot,
    level: arcforge_core::Level,
) -> Vec<(&'static str, String)> {
    use arcforge_core::archive::source::Confidence;
    let Some(location) = &snapshot.location else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if location.is_nested() {
        rows.push(("Inside", bounded_display(&location.nesting_path(" › "))));
    }
    if let Some(layer) = location.current() {
        if layer.interpretation.confidence != Confidence::Signature {
            // Detection names a TAR's variant from its first header; the
            // provider that read the whole archive knows which it is.
            let capabilities = snapshot.capabilities();
            let description = if layer.interpretation.provider == capabilities.provider {
                layer
                    .interpretation
                    .described_as(&capabilities.format.label)
            } else {
                layer.interpretation.description()
            };
            rows.push(("Opened as", description));
        }
        let others = location.alternatives(level);
        if !others.is_empty() {
            rows.push((
                "Can also open as",
                others
                    .iter()
                    .map(|item| item.description())
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
        }
        if let Some(count) = layer.neighbors {
            rows.push((
                "Similar names",
                format!(
                    "{count} files are named like the parts of one file, and this one is an archive by itself. Open As joins them."
                ),
            ));
        }
    }
    rows
}

/// Keep the exact size together when the Inspector wraps a volume row.
/// Only the final count in each escaped line is a size. An earlier count
/// can be part of a filename. Leave the provider and capture text alone.
fn info_card_value(detail: &arcforge_core::archive::FormatDetail) -> String {
    let value = detail_display(detail);
    if !matches!(detail.label, "Volume files" | "Size of all volumes") {
        return value;
    }
    value
        .split('\n')
        .map(|line| match line.strip_suffix(" bytes)") {
            Some(prefix) if prefix.contains('(') => format!("{prefix}\u{a0}bytes)"),
            _ => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A format detail as the Info card shows it: a list one item to a line,
/// each escaped, as any value is.
fn detail_display(detail: &arcforge_core::archive::FormatDetail) -> String {
    if detail.items.is_empty() {
        return bounded_display(&detail.value);
    }
    detail
        .items
        .iter()
        .map(|item| bounded_display(item))
        .collect::<Vec<_>>()
        .join("\n")
}

fn bounded_display(value: &str) -> String {
    let mut display = escape_display(&value.chars().take(1024).collect::<String>());
    if value.chars().nth(1024).is_some() {
        display.push('…');
    }
    display
}

struct PendingHexCopy {
    text: mpsc::Receiver<String>,
    cancel: CancellationToken,
    #[cfg(target_os = "macos")]
    revision: Option<isize>,
}

impl PendingHexCopy {
    #[cfg(target_os = "macos")]
    fn publish(&self, desktop: &dyn Desktop, text: &str) -> Option<bool> {
        desktop.copy_hex_if_current(text, self.revision?)
    }

    fn start(
        bytes: Arc<Vec<u8>>,
        context: &egui::Context,
        #[cfg(target_os = "macos")] desktop: Option<&dyn Desktop>,
    ) -> Option<Self> {
        #[cfg(target_os = "macos")]
        let revision = match desktop {
            Some(desktop) => Some(desktop.pasteboard_revision()?),
            None => None,
        };
        let (send, text) = mpsc::channel();
        let cancel = CancellationToken::new();
        let worker_cancel = cancel.clone();
        let owner = preview_owner(context);
        let context = context.clone();
        std::thread::Builder::new()
            .name("arcforge-preview-copy".into())
            .spawn(move || {
                if let Ok(formatted) = jobs::format_preview_hex(&bytes, &worker_cancel)
                    && send.send(formatted).is_ok()
                {
                    context.request_repaint_of(owner);
                    context.request_repaint_of(preview_window_id(owner));
                }
            })
            .ok()?;
        Some(Self {
            text,
            cancel,
            #[cfg(target_os = "macos")]
            revision,
        })
    }
}

impl Drop for PendingHexCopy {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn preview_window_id(owner: egui::ViewportId) -> egui::ViewportId {
    egui::ViewportId::from_hash_of((owner, "entry-preview"))
}

fn preview_owner(context: &egui::Context) -> egui::ViewportId {
    let viewport = context.viewport_id();
    let parent = context.parent_viewport_id();
    if viewport == preview_window_id(parent) {
        parent
    } else {
        viewport
    }
}

fn take_preview_space(ui: &egui::Ui) -> bool {
    ui.input_mut(|input| {
        let mut pressed = false;
        input.events.retain(|event| {
            if let egui::Event::Key {
                key: egui::Key::Space,
                modifiers,
                pressed: true,
                repeat,
                ..
            } = event
                && modifiers.is_none()
            {
                pressed |= !repeat;
                return false;
            }
            true
        });
        pressed
    })
}

/// Whether the entry's preview waits for the user to ask for it: the file is
/// too large to load automatically, or the rest of the archive the preview
/// reads, such as a large ZIP directory, is over the automatic budget.
fn preview_exceeds_limit(
    snapshot: &arcforge_core::archive::ArchiveSnapshot,
    entry: &ArchiveEntry,
) -> bool {
    !jobs::PreviewLoad::Automatic.permits(entry)
        || !jobs::PreviewLoad::Automatic.permits_archive(snapshot, entry.id)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PagedPreview {
    Direct,
    Prepare,
}

fn paged_preview_for_large_file(
    snapshot: &arcforge_core::archive::ArchiveSnapshot,
    entry: &ArchiveEntry,
) -> Option<PagedPreview> {
    if jobs::PreviewLoad::OnDemand.permits(entry) {
        None
    } else if snapshot.supports_preview_range(entry.id) {
        Some(PagedPreview::Direct)
    } else if snapshot.supports_spooled_preview(entry.id) {
        Some(PagedPreview::Prepare)
    } else {
        None
    }
}

fn preview_row_page(ui: &mut egui::Ui, rows: usize, page: &mut usize) -> std::ops::Range<usize> {
    // Limit each scroll surface to keep f32 scroll positions precise enough
    // for line-by-line movement even at the end of a large payload.
    const ROWS_PER_PAGE: usize = 262_144;
    if rows <= ROWS_PER_PAGE {
        return 0..rows;
    }
    let count = rows.div_ceil(ROWS_PER_PAGE);
    let mut number = (*page).saturating_add(1).min(count);
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(number > 1, egui::Button::new("Previous"))
            .clicked()
        {
            number -= 1;
        }
        ui.add(
            egui::DragValue::new(&mut number)
                .range(1..=count)
                .prefix("Page ")
                .suffix(format!(" of {count}")),
        );
        if ui
            .add_enabled(number < count, egui::Button::new("Next"))
            .clicked()
        {
            number += 1;
        }
    });
    *page = number - 1;
    let start = *page * ROWS_PER_PAGE;
    start..(start + ROWS_PER_PAGE).min(rows)
}

fn preview_summary(preview: &arcforge_core::archive::EntryPreviewPayload) -> String {
    let verification = if preview.crc32_verified {
        " · Data verified"
    } else {
        ""
    };
    format!("{} bytes{verification}", preview.bytes.len())
}

fn navigation_text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        )
        .size()
        .x
        .ceil()
}

fn archive_label(path: &Path) -> String {
    native_path::bounded(Path::new(path.file_name().unwrap_or(OsStr::new("Archive"))))
}

/// The codec an entry's data uses, from the provider-neutral facts when
/// the provider records one, so a stream never shows as ZIP Stored.
fn method_label(entry: &ArchiveEntry) -> Cow<'_, str> {
    match entry.container.codec.as_deref() {
        Some(codec) => arcforge_core::archive::codec_label(codec),
        None => Cow::Owned(match entry.compression_method {
            0 => "Stored".into(),
            8 => "Deflate".into(),
            value => format!("Method {value}"),
        }),
    }
}

fn show_diagnostics(ui: &mut egui::Ui, diagnostics: &[String]) {
    for diagnostic in diagnostics.iter().take(20) {
        ui.small(escape_display(diagnostic));
    }
    if diagnostics.len() > 20 {
        ui.small(format!(
            "{} more diagnostics; use CLI JSON for the full list.",
            diagnostics.len() - 20
        ));
    }
}

fn show_hex(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, text: &str) {
    let count = text.len().div_ceil(64);
    if count == 0 {
        ui.weak("Empty");
        return;
    }
    egui::ScrollArea::both()
        .id_salt(id)
        .max_height(110.0)
        .show_rows_contrasted(
            ui,
            ui.text_style_height(&egui::TextStyle::Monospace),
            count,
            |ui, range| {
                for index in range {
                    let start = index * 64;
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&text[start..(start + 64).min(text.len())])
                                .monospace(),
                        )
                        .wrap_mode(egui::TextWrapMode::Extend),
                    );
                }
            },
        );
}

/// How the provider runs, from the format support records.
/// The support record's route for the open archive's provider.
fn implementation_row(document: &PreparedDocument) -> Option<(&'static str, String)> {
    provider_implementation(&document.properties.provider).map(|text| ("Implementation", text))
}

/// Why commands are off for this archive, from the format support records.
fn show_unavailable_reasons(ui: &mut egui::Ui, document: &PreparedDocument) {
    let reasons = unavailable_reasons(document.snapshot.capabilities());
    if reasons.is_empty() {
        return;
    }
    ui.add_space(6.0);
    for reason in reasons {
        // A reason can name a file, such as the archive this one is in.
        ui.small(bounded_display(&reason));
    }
}

fn provider_implementation(provider: &str) -> Option<String> {
    let record = arcforge_core::archive::support::provider_record(provider)?;
    let mut text = format!("{}, bundled", record.route.label());
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    Some(text)
}

/// Why the commands this archive cannot offer are off, from the format
/// support records, and why the archive is read only, once per distinct
/// reason: the one place Info gives them.
fn unavailable_reasons(capabilities: &arcforge_core::archive::ArchiveCapabilities) -> Vec<String> {
    let mut reasons = Vec::new();
    for capability in [
        ArchiveCapability::Preview,
        ArchiveCapability::Extract,
        ArchiveCapability::Test,
        ArchiveCapability::SaveCopy,
    ] {
        if let Some(reason) = capabilities.unavailable_reason(capability)
            && !reasons.contains(&reason)
        {
            reasons.push(reason);
        }
    }
    // A format that cannot save gives its own reason for Save; the archive
    // is read only for another one too, such as being inside another file.
    if let Some(reason) = &capabilities.read_only
        && !reasons.contains(reason)
    {
        reasons.push(reason.clone());
    }
    reasons
}

/// An event that a window under a dialog must not get.
fn is_held(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::PointerButton { pressed: true, .. }
            | egui::Event::MouseWheel { .. }
            | egui::Event::Zoom(_)
            | egui::Event::Key { pressed: true, .. }
            | egui::Event::Text(_)
            | egui::Event::Cut
            | egui::Event::Copy
            | egui::Event::Paste(_)
    )
}

fn disabled_action(ui: &mut egui::Ui, label: &str) {
    ui.add_enabled(false, egui::Button::new(label))
        .on_disabled_hover_text("This operation is planned, not implemented.");
}
