//! Maintainer-only driving of real workspace commands for native CI captures.
//!
//! This module never inserts a document, preview, or completed operation. The
//! ordinary archive worker opens the fixture and produces every displayed byte.

use std::io::Read;
use std::path::Path;

mod alerts;
mod change_alert;
mod choices;
mod extraction_form;
mod extraction_names;
mod extraction_progress;
mod extraction_unread;
mod filename_workflow;
mod files_sidebar;
mod memory;
mod message_export;
mod nested;
mod new_archive;
mod operations;
mod passwords;
mod preparation;
mod previews;
mod rar;
mod rar_edit;
mod recovery;
mod storage;
mod temporary;
mod workflows;

pub use change_alert::ReadyChangeAlert;
pub(crate) use choices::SetAside;
pub use choices::{ReadyFormats, ReadyMetadataSetting, ReadyOpenChoice};
pub(super) use extraction_form::EarlierForms;
pub use extraction_names::ReadyNewNames;
pub(super) use extraction_progress::{DestinationCheck, ProgressCapture};
pub use extraction_unread::ReadyUnreadReport;
pub(crate) use memory::MemoryCapture;
pub use memory::{ReadyMemoryAlert, ReadyMemoryResult};
pub use message_export::ReadyMessageExport;
pub use nested::ReadyNested;
pub use new_archive::ReadyAssistant;
pub use operations::ReadyOperations;
pub(crate) use operations::{CaptureGate, OperationsCapture};
pub use passwords::ReadyPassword;
pub use preparation::ReadyPreparation;
pub use previews::ReadyDamagedPreview;
#[cfg(test)]
pub(crate) use rar::LONG_TAR_FIXTURE;
pub use rar::ReadyOpenStatus;
pub use recovery::ReadyRecovery;
pub use storage::{
    MetadataLayout, ReadyAppleDoubleReport, ReadyCompound, ReadyMetadataView, ReadySplitZip,
};
pub use temporary::{CopyEdit, EditorCaptureCopy, ReadyTemporaryAlert};
pub use workflows::{ReadyCollect, ReadyDirectMode};

use super::lifecycle::{Decision, Transition};
use super::{
    Appearance, ArchiveWorkspace, EntryId, FilenameEncoding, ListingFormat, ListingScope,
    NameCandidateId, NameProvenance, NameState, NativePickerPurpose, ViewMode, WorkspaceCommand,
};

const REMOVED_ENTRY: &str = "Photos/Color-study.png";
const ORIGINAL_ENTRY: &str = "Documents/Guide.txt";
const RENAMED_ENTRY: &str = "Documents/Handbook.txt";
/// Copy of the demo archive that the in-place scenes replace.
const IN_PLACE_FIXTURE: &str = "workspace-save.zip";
const DEMO_FIXTURE: &str = "workspace-demo.zip";
const CONVERSION_OUTPUT: &str = "Workspace converted.tar";
/// The demo archive cut off before its central directory, which the
/// harness writes for the open-failure alert.
const INCOMPLETE_FIXTURE: &str = "Download.zip";
/// A PNG signature and padding followed by the demo archive, which the
/// harness writes for the Open As alert (#53).
const OPEN_AS_FIXTURE: &str = "Cover.png";
/// A PDF with attachments and images, for the alert that offers to list
/// them (#1072).
const PDF_FIXTURE: &str = "Report.pdf";
/// The first volume of a two-of-three RAR volume set whose second volume
/// is missing, which the harness writes for the missing-volume alert (#84).
const MISSING_VOLUME_FIXTURE: &str = "Holiday.part1.rar";
/// The folder of the capture folder the harness writes the volume sets of
/// scenes 85 and 86 into, so that Files in scene 79 shows one row for them.
pub(super) const VOLUME_FOLDER: &str = "Volume sets";
/// The demo archive with one byte of Documents/Guide.txt changed, which the
/// harness writes for the test alert.
const DAMAGED_FIXTURE: &str = "Damaged.zip";
const COMMENT_DRAFT: &str = "Spring release\nBuilt from the workspace demo sources.";
/// The demo entry the move scenes drag, and the folder it is dropped on.
const MOVED_ENTRY: &str = "README.txt";
const MOVE_TARGET: &str = "Documents";
const ADD_INPUT: &str = "Agenda.txt";
const SAVE_REVIEW_TARGET: &str = "save-review-target.zip";
const SAVE_REVIEW_RENAMED_ENTRY: &str = "Revised.txt";
const SAVE_REVIEW_EXPIRED: &str = "The save review expired. Repeat the original save command.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scene {
    /// The window as a new process shows it, before any archive was
    /// opened: Files, the drop target with its two actions and the empty
    /// Inspector. Scene 01 then opens the demo archive from this window.
    FreshStart,
    Text,
    FilteredWorkspace,
    CompactToolbar,
    ZoomedWorkspace,
    RestoredWorkspace,
    EntryMenu,
    /// Scene 11's menu with its Open With submenu opened by the keyboard.
    /// Only Linux draws it; macOS and Windows show their own cascading menu.
    #[cfg(not(any(target_os = "macos", windows)))]
    OpenWithSubmenu,
    OpenFile,
    RenameEditor,
    StagedRename,
    Image,
    StagedDelete,
    /// The native document alert, observed and cancelled by the OS helper.
    DiscardPrompt,
    #[cfg(target_os = "macos")]
    SavePanel,
    SaveCollision,
    SavedCopy,
    ListingSavePanel,
    ListingExported,
    Cp850Fallback,
    FilenameConflict,
    FilenameSelected,
    FilenameGroupPreview,
    FilenameCancelled,
    FilenameRemembered,
    FilenameReset,
    FilenameRestored,
    FilenameConversionPreview,
    FilenameConversionStaged,
    FilenameConversionSavePanel,
    FilenameConversionSaved,
    FilenameCollision,
    SavedInPlace,
    SourceChanged,
    ArchiveComment,
    MoveDrag,
    MovedEntries,
    NewFolder,
    ExtractSimple,
    ExtractOptions,
    ExtractConflicts,
    ExtractProgress,
    ExtractProgressCanceled,
    ExtractWritingProgress,
    /// An extraction in the background and a test of the same archive,
    /// both running beside the window (#46).
    Operations,
    StagedCopies,
    StagedChanges,
    BackgroundMenu,
    UnselectedRowMenu,
    /// The staged changes again in the dark appearance, with the moved
    /// file selected and previewed.
    DarkStagedChanges,
    /// The native unsaved-changes alert in the dark appearance.
    DarkDiscardPrompt,
    /// The moved file's context menu in the dark appearance.
    DarkRowMenu,
    Empty,
    /// Opening an image with the demo archive appended asks the native
    /// alert that offers Open as ZIP, since the archive does not start the
    /// file (#53).
    OpenAsAlert,
    /// Opening a PDF asks the native alert that offers to look inside and
    /// the application for documents (#1072).
    PdfAlert,
    /// Opening the first volume of a RAR volume set whose second volume is
    /// not beside it asks the native alert that names the missing volume
    /// and offers Choose File… (#84).
    MissingVolumeAlert,
    /// The delta WIM is open, but two files need a separate base WIM.
    MissingBaseWim,
    SplitZipMissing,
    SplitZipDamaged,
    /// From the empty window, a Zstandard file whose decoder needs more
    /// memory than the capture says is available: the open-failure alert
    /// names the amount and offers Open Anyway.
    MemoryOpenAlert,
    MemoryOpened,
    /// Opening a cut-off copy of the demo archive asks the native alert
    /// that says it is incomplete and offers Scan for Entries.
    OpenFailure,
    /// The same cut-off file opened by Scan for Entries, with the
    /// inspector's Info tab: the support record's implementation and why
    /// saving is off.
    ScannedInfo,
    /// The same file opened with plenty of memory, then tested with less:
    /// the memory alert names the amount and asks to continue.
    MemoryAlert,
    MemoryTestCompleted,
    /// Reopen an independent copy. Cancel the first request and continue
    /// the second one through publication of the extracted file.
    MemoryExtractCancel,
    MemoryExtractAlert,
    MemoryExtracted,
    /// Testing a copy of the demo archive with a damaged entry reports it
    /// in a native alert with the error icon.
    TestFailure,
    BeforeAddReview,
    WriteLimits,
    AddReview,
    AddCancelled,
    SaveReview,
    SaveReviewExpired,
    AddPicker,
    AddPickedReview,
    AddStaged,
    /// The pages of New Archive in front of the demo archive with a staged
    /// edit (#1124): a file, a folder and a folder with links as a ZIP.
    NewArchiveSimple,
    NewArchiveFiles,
    NewArchivePurpose,
    NewArchiveCompression,
    /// A password is wanted and not typed yet.
    NewArchiveProtection,
    NewArchiveParts,
    NewArchiveSave,
    /// Create with the name of a file that is there: the native question
    /// offers a free name. The observer cancels it.
    NewArchiveNameTaken,
    /// The ZIP of the file alone, opened.
    NewArchiveCreated,
    /// The same file in XZ at the fastest level, opened, with its Info.
    NewStreamCreated,
    /// The page Save for a file and a folder, each as a gzip file: the
    /// folder is left out (#379). Nothing is written.
    NewArchiveEach,
    /// An archive the official RAR made, with one file selected and its
    /// RAR facts and CRC-checked preview in the inspector's File tab.
    RarEntry,
    /// The same archive's Info tab: its version, solid flag, recovery
    /// record and dictionary.
    RarInfo,
    /// The page Parts of a RAR with recovery data and spare parts (#83).
    NewArchiveRecovery,
    /// The page Compression with Advanced open, for a solid RAR 4 and the
    /// warning about it.
    NewArchiveAdvanced,
    /// Opening a RAR whose headers are encrypted asks for its password
    /// with the platform's prompt; the observer cancels it.
    EncryptedOpenPassword,
    /// The same RAR opened with a wrong password: the prompt asks again
    /// and says the password is not correct; the observer cancels it.
    WrongPasswordRetry,
    /// The RAR of scene 70 again, with one file deleted and another renamed
    /// but not saved.
    RarStagedEdit,
    /// Save As of those edits over an existing RAR asks the native review;
    /// the observer cancels it.
    RarSaveReview,
    /// The review is gone, the edits are still staged and nothing was
    /// written.
    RarSaveCanceled,
    /// Save As to a new name writes the edits, and the saved copy opens in
    /// their place.
    RarSavedCopy,
    /// The capture folder pinned in Files and expanded: its RAR archives
    /// and the XZ stream are listed with the ZIP archives, and plain files
    /// are not.
    FilesSidebarArchives,
    /// Opening a self-extracting RAR whose program is 3 MiB long: the
    /// status line says how much of the file the search for the archive
    /// has read, while it reads (#563). The capture holds the open after
    /// that report and lets it finish before scene 80.
    ArchiveSearchStatus,
    /// Opening a large `.tar.gz`: the status line shows the bytes decoded
    /// next to the share of the file that was read (#564). Held like scene
    /// 105, after a report with bytes decoded.
    DecodedOpenStatus,
    /// A large ZIP is being indexed and has published an intermediate count.
    ListPreparation,
    /// Hand a verified copy to the default editor before the driver writes it.
    EditorCreated,
    EditorHandoff,
    /// The ordinary native question prompted by the external edit.
    EditorUpdate,
    EditorAddReview,
    EditorEdits,
    EditorUndo,
    /// Save As persisted the approved version, which the inspector previews.
    EditorSavedCopy,
    EditorExtractReview,
    EditorExtractReport,
    /// An archive inside another, chosen with Go > Open in place of scene
    /// 111's copy, while its entry is copied: the parent stays on screen
    /// with the status line and Stop (#54). The capture holds the copy
    /// after a report with bytes copied.
    NestedOpenProgress,
    /// The copy goes on and the archive opens in the same window: the
    /// title and path name the chain, and Info says where it is.
    NestedArchive,
    /// Back at the child's root returns to the parent's folder with the
    /// entry selected, and Forward would open the child again.
    NestedReturn,
    /// The edited child was saved separately and staged in its parent.
    NestedStaged,
    /// Save As publishes the parent containing the edited child.
    NestedParentSaved,
    /// A self-extracting RAR, the Field Notes archive after a program, in
    /// the Info tab: it says the archive is self-extracting and where it
    /// starts.
    SfxArchiveInfo,
    /// Quitting with one of scene 10's copies changed in another app asks
    /// whether to keep it; the observer cancels, which cancels quitting.
    ChangedCopyQuestion,
    /// A session that ended without cleaning up left a changed copy, and
    /// the startup scan offers it; the observer cancels.
    RecoveryAlert,
    /// A six-volume solid RAR set opened from its last volume, in the Info
    /// tab: it lists the volumes, their sizes and the one that was opened
    /// (#84).
    VolumeSetInfo,
    /// A gzip-compressed TAR, opened in one step in place of scene 80's
    /// archive, with one file selected and its TAR facts in the File tab.
    TarEntry,
    /// The same TAR with nothing selected: its format and compression in
    /// the Info tab.
    TarInfo,
    /// Archive > macOS Metadata in Archives… in front of that TAR (#494): the
    /// system's default choice is active and the default button, with one
    /// button for each other choice the system offers. The observer
    /// cancels it, so the choice stays.
    MacMetadata,
    /// The pages of New Archive in the dark appearance, for a 7z whose
    /// names are hidden and that has several parts. Nothing is written.
    DarkNewArchiveFiles,
    DarkNewArchivePurpose,
    DarkNewArchiveCompression,
    DarkNewArchiveProtection,
    DarkNewArchiveParts,
    DarkNewArchiveSave,
    /// From the empty window, Rebuild Volumes… for a RAR 5 set whose
    /// second volume is missing and whose two recovery volumes are beside
    /// it: the check names the missing volume and offers Rebuild and
    /// Rebuild into Folder…. The observer cancels; nothing is written.
    RebuildVolumesCheck,
    /// A RAR 3 archive with damaged data and a recovery record, opened and
    /// repaired with Archive > Repair Archive… into a copy beside it: the
    /// result alert says what was repaired and offers Open Repaired
    /// Archive and the file manager's Show action. The observer chooses OK.
    RepairResult,
    CompoundStream,
    InstallerFile,
    InstallerMedia,
    ResourceBitmap,
    NsisFile,
    InnoFile,
    AppleArchiveFile,
    ApplePackageFile,
    UefiSection,
    HexAddressRange,
    GptPartition,
    QcowNested,
    DmgNested,
    ExfatFile,
    NtfsFile,
    ExtFile,
    SquashFile,
    CramFile,
    WimImage,
    ApfsSnapshots,
    /// The list of names that the destination cannot use.
    ExtractNewNames,
    MacBinHex,
    /// The report about files that could not be read.
    ExtractUnreadReport,
    /// The report about a damaged file in an archive that ends too early.
    ExtractDamagedReport,
    /// Two files written, one with an undeclared name encoding.
    ExtractGuessedName,
    /// The alert before a save over the archive of an app.
    AppArchiveChange,
    /// The report about messages that were exported from a damaged file.
    MessageExportReport,
    SplitZipInfo,
    AppleDoubleReview,
    AppleDoubleReport,
    /// `Notes/a.txt` of the ZIP Finder's Compress would write, with its
    /// macOS Metadata section under the property card of the File tab
    /// (#554).
    MetadataItem,
    /// `Notes/Sub/d.txt` and its tags and download source, with the
    /// inspector at its narrowest width in the dark appearance.
    MetadataNarrowDark,
    /// The AppleDouble file `__MACOSX/Notes/._a.txt`: its File tab shows
    /// the metadata in place of a preview.
    AppleDoubleFile,
    /// `__MACOSX/Notes/._lonely.txt`, which describes nothing in the
    /// archive.
    AppleDoubleOrphan,
    /// A native review of a ZIP with comments going to PAX TAR.
    ConversionReview,
    /// Settings with the list of formats searched and sorted (#1055).
    SortedFormats,
    /// How to open a file that is an archive of another app (#1057).
    OpenChoice,
    /// Settings with Ask chosen for the macOS metadata in archives (#1108).
    MacMetadataSetting,
    /// What an extraction then asks, once it found macOS metadata.
    MacMetadataQuestion,
    /// A picture of which a third is missing, in the Inspector (#1122).
    DamagedPicture,
    /// A PDF whose second page is broken, in the Inspector (#1129).
    DamagedPdf,
    /// `Documents/Release-notes.md` in its rendered view (#330).
    RenderedMarkdown,
    /// The alert before Direct Mode turns on for a copy of the demo
    /// archive; the observer chooses Turn On (#102).
    DirectModeAlert,
    /// A rename in Direct Mode, already saved over the copy.
    DirectModeRename,
    /// Collect Mode in a window without an archive, with two copied files
    /// (#103).
    CollectMode,
    /// The window that New Archive from Collection opens.
    ArchiveFromCollection,
    #[cfg(target_os = "macos")]
    OpenPanel,
}

impl Scene {
    pub const ALL: &'static [Self] = &[
        Self::FreshStart,
        Self::Text,
        Self::FilteredWorkspace,
        Self::CompactToolbar,
        Self::ZoomedWorkspace,
        Self::RestoredWorkspace,
        Self::EntryMenu,
        #[cfg(not(any(target_os = "macos", windows)))]
        Self::OpenWithSubmenu,
        Self::RenameEditor,
        Self::StagedRename,
        Self::OpenFile,
        Self::Image,
        Self::StagedDelete,
        Self::DiscardPrompt,
        #[cfg(target_os = "macos")]
        Self::SavePanel,
        Self::SaveCollision,
        Self::SavedCopy,
        Self::ListingSavePanel,
        Self::ListingExported,
        Self::Cp850Fallback,
        Self::FilenameConflict,
        Self::FilenameSelected,
        Self::FilenameGroupPreview,
        Self::FilenameCancelled,
        Self::FilenameRemembered,
        Self::FilenameReset,
        Self::FilenameRestored,
        Self::FilenameConversionPreview,
        Self::FilenameConversionStaged,
        Self::FilenameConversionSavePanel,
        Self::FilenameConversionSaved,
        Self::FilenameCollision,
        Self::SavedInPlace,
        Self::SourceChanged,
        Self::ArchiveComment,
        Self::MoveDrag,
        Self::MovedEntries,
        Self::NewFolder,
        #[cfg(not(windows))]
        Self::ExtractSimple,
        Self::ExtractOptions,
        Self::ExtractConflicts,
        Self::ExtractProgress,
        Self::ExtractProgressCanceled,
        Self::ExtractWritingProgress,
        Self::Operations,
        Self::StagedCopies,
        Self::StagedChanges,
        Self::BackgroundMenu,
        Self::UnselectedRowMenu,
        Self::DarkStagedChanges,
        Self::DarkDiscardPrompt,
        Self::DarkRowMenu,
        Self::Empty,
        Self::OpenAsAlert,
        Self::PdfAlert,
        Self::MissingVolumeAlert,
        Self::MissingBaseWim,
        Self::SplitZipMissing,
        Self::SplitZipDamaged,
        Self::MemoryOpenAlert,
        Self::MemoryOpened,
        Self::OpenFailure,
        Self::ScannedInfo,
        Self::MemoryAlert,
        Self::MemoryTestCompleted,
        Self::MemoryExtractCancel,
        Self::MemoryExtractAlert,
        Self::MemoryExtracted,
        Self::TestFailure,
        Self::BeforeAddReview,
        Self::WriteLimits,
        Self::AddReview,
        Self::AddCancelled,
        Self::SaveReview,
        Self::SaveReviewExpired,
        #[cfg(any(windows, target_os = "linux"))]
        Self::AddPicker,
        #[cfg(any(windows, target_os = "linux"))]
        Self::AddPickedReview,
        #[cfg(any(windows, target_os = "linux"))]
        Self::AddStaged,
        Self::NewArchiveSimple,
        Self::NewArchiveFiles,
        Self::NewArchivePurpose,
        Self::NewArchiveCompression,
        Self::NewArchiveProtection,
        Self::NewArchiveParts,
        Self::NewArchiveSave,
        Self::NewArchiveNameTaken,
        Self::NewArchiveCreated,
        Self::NewStreamCreated,
        Self::NewArchiveEach,
        Self::RarEntry,
        Self::RarInfo,
        Self::NewArchiveRecovery,
        Self::NewArchiveAdvanced,
        Self::EncryptedOpenPassword,
        // Scene 81 comes next so that scene 75 checks that its Cancel left
        // the file closed, as scene 81 does for scene 74.
        Self::WrongPasswordRetry,
        Self::RarStagedEdit,
        Self::RarSaveReview,
        Self::RarSaveCanceled,
        Self::RarSavedCopy,
        Self::FilesSidebarArchives,
        Self::ArchiveSearchStatus,
        Self::SfxArchiveInfo,
        Self::ChangedCopyQuestion,
        Self::RecoveryAlert,
        Self::VolumeSetInfo,
        Self::TarEntry,
        Self::TarInfo,
        Self::MacMetadata,
        Self::DarkNewArchiveFiles,
        Self::DarkNewArchivePurpose,
        Self::DarkNewArchiveCompression,
        Self::DarkNewArchiveProtection,
        Self::DarkNewArchiveParts,
        Self::DarkNewArchiveSave,
        Self::RebuildVolumesCheck,
        Self::RepairResult,
        Self::CompoundStream,
        Self::InstallerFile,
        Self::InstallerMedia,
        Self::ResourceBitmap,
        Self::NsisFile,
        Self::InnoFile,
        Self::AppleArchiveFile,
        Self::ApplePackageFile,
        Self::UefiSection,
        Self::HexAddressRange,
        Self::GptPartition,
        Self::QcowNested,
        Self::DmgNested,
        Self::ExfatFile,
        Self::NtfsFile,
        Self::ExtFile,
        Self::SquashFile,
        Self::CramFile,
        Self::WimImage,
        Self::ApfsSnapshots,
        Self::ExtractNewNames,
        Self::MacBinHex,
        Self::ExtractUnreadReport,
        Self::ExtractDamagedReport,
        Self::ExtractGuessedName,
        Self::AppArchiveChange,
        Self::MessageExportReport,
        Self::SplitZipInfo,
        Self::AppleDoubleReview,
        Self::AppleDoubleReport,
        Self::MetadataItem,
        Self::MetadataNarrowDark,
        Self::AppleDoubleFile,
        Self::AppleDoubleOrphan,
        Self::ListPreparation,
        Self::DecodedOpenStatus,
        Self::EditorCreated,
        Self::EditorHandoff,
        Self::EditorUpdate,
        Self::EditorAddReview,
        Self::EditorEdits,
        Self::EditorUndo,
        Self::EditorSavedCopy,
        Self::EditorExtractReview,
        Self::EditorExtractReport,
        Self::NestedOpenProgress,
        Self::NestedArchive,
        Self::NestedReturn,
        Self::NestedStaged,
        Self::NestedParentSaved,
        Self::SortedFormats,
        Self::OpenChoice,
        Self::MacMetadataSetting,
        Self::MacMetadataQuestion,
        Self::DamagedPicture,
        Self::DamagedPdf,
        Self::ConversionReview,
        // The macOS frames of these come from runs of the packaged app.
        #[cfg(not(target_os = "macos"))]
        Self::RenderedMarkdown,
        #[cfg(not(target_os = "macos"))]
        Self::DirectModeAlert,
        #[cfg(not(target_os = "macos"))]
        Self::DirectModeRename,
        #[cfg(not(target_os = "macos"))]
        Self::CollectMode,
        #[cfg(not(target_os = "macos"))]
        Self::ArchiveFromCollection,
        #[cfg(target_os = "macos")]
        Self::OpenPanel,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FreshStart => "00-fresh-start",
            Self::Text => "01-text-preview",
            Self::FilteredWorkspace => "159-filtered-workspace",
            Self::CompactToolbar => "61-compact-toolbar",
            Self::ZoomedWorkspace => "62-zoomed-workspace",
            Self::RestoredWorkspace if cfg!(target_os = "macos") => "63-pane-motion",
            Self::RestoredWorkspace => "63-restored-workspace",
            Self::EntryMenu => "11-entry-context-menu",
            #[cfg(not(any(target_os = "macos", windows)))]
            Self::OpenWithSubmenu => "44-open-with-submenu",
            Self::OpenFile => "10-open-in-default-app",
            Self::RenameEditor => "12-rename-editor",
            Self::StagedRename => "13-staged-rename",
            Self::Image => "02-image-preview",
            Self::StagedDelete => "05-staged-delete",
            Self::DiscardPrompt => "06-discard-prompt",
            #[cfg(target_os = "macos")]
            Self::SavePanel => "07-save-panel",
            Self::SaveCollision => "08-save-collision",
            Self::SavedCopy => "09-saved-copy",
            Self::ListingSavePanel => "14-listing-save-panel",
            Self::ListingExported => "15-listing-exported",
            Self::Cp850Fallback => "16-cp850-fallback",
            Self::FilenameConflict => "17-filename-conflict",
            Self::FilenameSelected => "18-filename-selected",
            Self::FilenameGroupPreview => "19-filename-group-preview",
            Self::FilenameCancelled => "20-filename-cancelled",
            Self::FilenameRemembered => "21-filename-remembered",
            Self::FilenameReset => "22-filename-reset",
            Self::FilenameRestored => "23-filename-restored",
            Self::FilenameConversionPreview => "24-filename-conversion-preview",
            Self::FilenameConversionStaged => "25-filename-conversion-staged",
            Self::FilenameConversionSavePanel => "26-filename-conversion-save-panel",
            Self::FilenameConversionSaved => "27-filename-conversion-saved",
            Self::FilenameCollision => "28-filename-collision",
            Self::SavedInPlace => "29-saved-in-place",
            Self::SourceChanged => "30-source-changed",
            Self::ArchiveComment => "31-archive-comment",
            Self::MoveDrag => "32-move-drag",
            Self::MovedEntries => "33-moved-entries",
            Self::NewFolder => "34-new-folder",
            Self::ExtractSimple => "193-extract-simple",
            Self::ExtractOptions => "35-extract-options",
            Self::ExtractConflicts => "36-extract-conflicts",
            Self::ExtractProgress => "112-extract-progress",
            Self::ExtractProgressCanceled => "113-extract-progress-canceled",
            Self::ExtractWritingProgress => "127-extract-writing-progress",
            Self::Operations => "120-two-operations",
            Self::StagedCopies => "37-staged-copies",
            Self::StagedChanges => "38-staged-changes",
            Self::BackgroundMenu => "39-background-context-menu",
            Self::UnselectedRowMenu => "40-unselected-row-menu",
            Self::DarkStagedChanges => "41-dark-staged-changes",
            Self::DarkDiscardPrompt => "42-dark-discard-prompt",
            Self::DarkRowMenu => "43-dark-row-menu",
            Self::Empty => "03-empty-window",
            Self::OpenAsAlert => "82-open-as-alert",
            Self::PdfAlert => "169-pdf-alert",
            Self::MissingVolumeAlert => "86-missing-volume-alert",
            Self::MissingBaseWim => "190-missing-base-wim",
            Self::CompoundStream => "132-compound-stream",
            Self::InstallerFile => "133-installer-file",
            Self::InstallerMedia => "134-installer-media",
            Self::ResourceBitmap => "135-resource-bitmap",
            Self::NsisFile => "136-nsis-file",
            Self::InnoFile => "137-inno-file",
            Self::AppleArchiveFile => "138-apple-archive-file",
            Self::ApplePackageFile => "139-apple-package-file",
            Self::UefiSection => "140-uefi-section",
            Self::HexAddressRange => "141-hex-address-range",
            Self::GptPartition => "142-gpt-partition",
            Self::QcowNested => "143-qcow-inside",
            Self::DmgNested => "144-dmg-inside",
            Self::ExfatFile => "145-exfat-file",
            Self::NtfsFile => "146-ntfs-file",
            Self::ExtFile => "147-ext4-file",
            Self::SquashFile => "148-squash-file",
            Self::CramFile => "149-cram-file",
            Self::WimImage => "150-wim-image",
            Self::ApfsSnapshots => "160-apfs-snapshots",
            Self::ExtractNewNames => "162-extract-new-names",
            Self::MacBinHex => "161-mac-binhex",
            Self::ExtractUnreadReport => "163-extract-unread-report",
            Self::ExtractDamagedReport => "168-extract-damaged-report",
            Self::ExtractGuessedName => "191-extract-guessed-name",
            Self::AppArchiveChange => "164-app-archive-change",
            Self::MessageExportReport => "165-message-export-report",
            Self::SplitZipInfo => "95-split-zip-info",
            Self::SplitZipMissing => "96-split-zip-missing",
            Self::MemoryOpenAlert => "107-memory-open-alert",
            Self::MemoryAlert => "108-memory-alert",
            Self::MemoryOpened => "128-memory-opened",
            Self::MemoryTestCompleted => "129-memory-test-completed",
            Self::MemoryExtractCancel => "156-memory-extract-cancel",
            Self::MemoryExtractAlert => "157-memory-extract-alert",
            Self::MemoryExtracted => "158-memory-extracted",
            Self::SplitZipDamaged => "97-split-zip-damaged",
            Self::AppleDoubleReview => "98-appledouble-review",
            Self::AppleDoubleReport => "99-appledouble-report",
            Self::MetadataItem => "101-macos-metadata-item",
            Self::MetadataNarrowDark => "102-macos-metadata-narrow-dark",
            Self::AppleDoubleFile => "103-appledouble-file",
            Self::AppleDoubleOrphan => "104-appledouble-orphan",
            Self::OpenFailure => "45-open-failure-alert",
            Self::ScannedInfo => "65-scanned-archive-info",
            Self::TestFailure => "46-test-damaged-alert",
            Self::BeforeAddReview => "47-before-add",
            Self::WriteLimits => "64-write-limits",
            Self::AddReview => "48-add-review",
            Self::AddCancelled => "49-add-cancelled",
            Self::SaveReview => "50-save-review",
            Self::SaveReviewExpired => "51-save-review-expired",
            Self::AddPicker => "52-add-picker",
            Self::AddPickedReview => "53-add-picked-review",
            Self::AddStaged => "54-add-staged",
            Self::NewArchiveSimple => "192-new-archive-simple",
            Self::NewArchiveFiles => "172-new-archive-files",
            Self::NewArchivePurpose => "173-new-archive-purpose",
            Self::NewArchiveCompression => "174-new-archive-compression",
            Self::NewArchiveProtection => "175-new-archive-protection",
            Self::NewArchiveParts => "176-new-archive-parts",
            Self::NewArchiveSave => "177-new-archive-save",
            Self::NewArchiveNameTaken => "178-new-archive-name-taken",
            Self::NewArchiveCreated => "60-new-archive-created",
            Self::NewStreamCreated => "69-new-stream-created",
            Self::NewArchiveEach => "179-new-archive-each",
            Self::RarEntry => "70-rar-entry-details",
            Self::RarInfo => "71-rar-archive-info",
            Self::NewArchiveRecovery => "180-new-archive-recovery",
            Self::NewArchiveAdvanced => "181-new-archive-advanced",
            Self::EncryptedOpenPassword => "74-encrypted-open-alert",
            Self::WrongPasswordRetry => "81-wrong-password-retry",
            Self::RarStagedEdit => "75-rar-staged-edit",
            Self::RarSaveReview => "76-rar-save-review",
            Self::RarSaveCanceled => "77-rar-save-canceled",
            Self::RarSavedCopy => "78-rar-saved-copy",
            Self::FilesSidebarArchives => "79-files-sidebar-archives",
            Self::ArchiveSearchStatus => "105-archive-search-status",
            Self::DecodedOpenStatus => "118-decoded-open-status",
            Self::ListPreparation => "106-list-preparation",
            Self::EditorCreated => "121-editor-created",
            Self::EditorHandoff => "109-editor-handoff",
            Self::EditorUpdate => "110-editor-update",
            Self::EditorAddReview => "122-editor-add-review",
            Self::EditorEdits => "123-editor-edits",
            Self::EditorUndo => "124-editor-undo",
            Self::EditorSavedCopy => "111-editor-saved-copy",
            Self::EditorExtractReview => "125-editor-extract-review",
            Self::EditorExtractReport => "126-editor-extract-report",
            Self::NestedOpenProgress => "115-nested-open-progress",
            Self::NestedArchive => "116-nested-archive",
            Self::NestedReturn => "117-nested-archive-return",
            Self::NestedStaged => "130-nested-child-staged",
            Self::NestedParentSaved => "131-nested-parent-saved",
            Self::ConversionReview => "119-archive-conversion-review",
            Self::SortedFormats => "166-sorted-formats",
            Self::OpenChoice => "167-open-choice",
            Self::MacMetadataSetting => "170-macos-metadata-setting",
            Self::MacMetadataQuestion => "171-macos-metadata-question",
            Self::DamagedPicture => "188-damaged-picture",
            Self::DamagedPdf => "189-damaged-pdf",
            Self::RenderedMarkdown => "150-rendered-markdown",
            Self::DirectModeAlert => "151-direct-mode-alert",
            Self::DirectModeRename => "152-direct-mode-rename",
            Self::CollectMode => "153-collect-mode",
            Self::ArchiveFromCollection => "154-archive-from-collection",
            Self::SfxArchiveInfo => "80-sfx-archive-info",
            Self::ChangedCopyQuestion => "83-changed-copy-question",
            Self::RecoveryAlert => "84-recovery-alert",
            Self::VolumeSetInfo => "85-volume-set-info",
            Self::TarEntry => "87-compressed-tar-entry",
            Self::TarInfo => "88-compressed-tar-info",
            Self::MacMetadata => "100-macos-metadata-choice",
            Self::DarkNewArchiveFiles => "182-dark-new-archive-files",
            Self::DarkNewArchivePurpose => "183-dark-new-archive-purpose",
            Self::DarkNewArchiveCompression => "184-dark-new-archive-compression",
            Self::DarkNewArchiveProtection => "185-dark-new-archive-protection",
            Self::DarkNewArchiveParts => "186-dark-new-archive-parts",
            Self::DarkNewArchiveSave => "187-dark-new-archive-save",
            Self::RebuildVolumesCheck => "91-rebuild-volumes-check",
            Self::RepairResult => "92-repair-result",
            #[cfg(target_os = "macos")]
            Self::OpenPanel => "04-open-panel",
        }
    }

    pub fn entry_name(self) -> &'static str {
        match self {
            Self::Text
            | Self::FilteredWorkspace
            | Self::CompactToolbar
            | Self::ZoomedWorkspace
            | Self::RestoredWorkspace
            | Self::EntryMenu
            | Self::RenameEditor
            | Self::EditorCreated
            | Self::EditorHandoff
            | Self::EditorSavedCopy => ORIGINAL_ENTRY,
            Self::StagedRename | Self::OpenFile => RENAMED_ENTRY,
            Self::Image => REMOVED_ENTRY,
            Self::RenderedMarkdown => workflows::DIRECT_RENAMED_FROM,
            _ => "",
        }
    }

    /// The scene continues from the previous scene's open menu, which
    /// therefore stays open.
    pub fn continues_menu(self) -> bool {
        #[cfg(not(any(target_os = "macos", windows)))]
        return self == Self::OpenWithSubmenu;
        #[cfg(any(target_os = "macos", windows))]
        return false;
    }

    /// A scene whose subject is the native document alert.
    pub fn is_alert(self) -> bool {
        matches!(
            self,
            Self::DiscardPrompt
                | Self::DarkDiscardPrompt
                | Self::OpenAsAlert
                | Self::PdfAlert
                | Self::MissingVolumeAlert
                | Self::MissingBaseWim
                | Self::SplitZipMissing
                | Self::SplitZipDamaged
                | Self::MemoryOpenAlert
                | Self::MemoryAlert
                | Self::MemoryExtractCancel
                | Self::MemoryExtractAlert
                | Self::MemoryExtracted
                | Self::ExtractUnreadReport
                | Self::ExtractDamagedReport
                | Self::ExtractGuessedName
                | Self::AppArchiveChange
                | Self::MessageExportReport
                | Self::AppleDoubleReview
                | Self::AppleDoubleReport
                | Self::EditorAddReview
                | Self::EditorExtractReview
                | Self::EditorExtractReport
                | Self::OpenFailure
                | Self::TestFailure
                | Self::WriteLimits
                | Self::MacMetadata
                | Self::ConversionReview
                | Self::OpenChoice
                | Self::MacMetadataQuestion
                | Self::DirectModeAlert
                | Self::AddReview
                | Self::AddPickedReview
                | Self::SaveReview
                | Self::NewArchiveNameTaken
                | Self::EncryptedOpenPassword
                | Self::WrongPasswordRetry
                | Self::RarSaveReview
                | Self::EditorUpdate
                | Self::ChangedCopyQuestion
                | Self::RecoveryAlert
                | Self::RebuildVolumesCheck
                | Self::RepairResult
        ) || (cfg!(target_os = "macos") && self == Self::MemoryTestCompleted)
    }

    /// A scene whose subject is the platform's password prompt, which
    /// the shell captions "ArcForge" on Windows and Linux.
    pub fn asks_password(self) -> bool {
        matches!(self, Self::EncryptedOpenPassword | Self::WrongPasswordRetry)
    }

    /// The scene shows the dark appearance; every other scene is light.
    pub fn is_dark(self) -> bool {
        matches!(
            self,
            Self::DarkStagedChanges
                | Self::DarkDiscardPrompt
                | Self::DarkRowMenu
                | Self::MetadataNarrowDark
                | Self::DarkNewArchiveFiles
                | Self::DarkNewArchivePurpose
                | Self::DarkNewArchiveCompression
                | Self::DarkNewArchiveProtection
                | Self::DarkNewArchiveParts
                | Self::DarkNewArchiveSave
        )
    }

    pub fn is_panel(self) -> bool {
        match self {
            Self::ListingSavePanel | Self::FilenameConversionSavePanel => true,
            Self::AddPicker => true,
            #[cfg(target_os = "macos")]
            Self::OpenPanel | Self::SavePanel => true,
            _ => false,
        }
    }
}

/// Observed state after the worker has returned a complete CRC-checked preview.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadyScene {
    Preview(ReadyPreview),
    Rename(ReadyRename),
    Encoding(ReadyEncoding),
    Editing(ReadyEdit),
    Filename(ReadyFilename),
    FilenameWorkflow(ReadyFilenameWorkflow),
    Comment(ReadyComment),
    Move(ReadyMove),
    NewFolder(ReadyNewFolder),
    Extraction(ReadyExtraction),
    ExtractionProgress(ReadyExtractionProgress),
    Operations(ReadyOperations),
    Copies(ReadyCopies),
    StagedChanges(ReadyStagedChanges),
    BackgroundMenu(ReadyContextMenu),
    UnselectedRowMenu(ReadyContextMenu),
    DarkRowMenu(ReadyContextMenu),
    OpenWith(ReadyOpenWith),
    Listing {
        snapshot_id: String,
        scope: ListingScope,
        format: ListingFormat,
        records: u64,
        exported_bytes: Option<u64>,
        picker_pending: bool,
        picker_title: String,
    },
    FreshStart(ReadyFreshStart),
    Empty,
    OpenFailure(ReadyOpenFailure),
    Compound(ReadyCompound),
    SplitZip(ReadySplitZip),
    AppleDoubleReview(ReadyInputAlert),
    AppleDoubleReport(ReadyAppleDoubleReport),
    /// Scenes 101 to 104.
    MetadataView(ReadyMetadataView),
    /// Scene 162: new names for an extraction.
    NewNames(ReadyNewNames),
    /// Scenes 163 and 168: an extraction without the files it could not read.
    UnreadReport(ReadyUnreadReport),
    /// Scene 164: a save over the archive of an app asks first.
    ChangeAlert(ReadyChangeAlert),
    /// Scene 165: messages without a part that could not be read.
    MessageExport(ReadyMessageExport),
    UnlockPrompt(ReadyPassword),
    TemporaryAlert(ReadyTemporaryAlert),
    EditorUpdate {
        snapshot_id: String,
        alert: ReadyInputAlert,
    },
    EditorExtraction {
        snapshot_id: String,
        alert: ReadyInputAlert,
        report: Option<temporary::ReadyEditorExtractionReport>,
    },
    ScannedInfo(ReadyScannedInfo),
    TestFailure(ReadyTestFailure),
    WriteLimits(ReadyInputAlert),
    /// Scene 100: the macOS Metadata in Archives alert.
    MacMetadata {
        snapshot_id: String,
        alert: ReadyInputAlert,
    },
    ConversionReview {
        snapshot_id: String,
        alert: ReadyInputAlert,
    },
    /// Scene 166: the list of formats in Settings.
    Formats(ReadyFormats),
    /// Scene 167: how to open an archive of another app.
    OpenChoice(ReadyOpenChoice),
    /// Scene 170: the macOS metadata in archives in Settings.
    MetadataSetting(ReadyMetadataSetting),
    /// Scene 171: what to do with the macOS metadata of the Finder ZIP.
    MetadataQuestion {
        snapshot_id: String,
        alert: ReadyInputAlert,
    },
    /// Scenes 188 and 189: a damaged picture and a PDF with a broken page.
    DamagedPreview(ReadyDamagedPreview),
    Add(ReadyAdd),
    AddPicker(ReadyAdd),
    SaveReview(ReadySaveReview),
    NewArchive(ReadyNewArchive),
    Rar(ReadyRar),
    /// Scenes 87 and 88, with the record of scenes 70 and 71.
    Tar(ReadyRar),
    /// Scenes 91 and 92: the check or the repair's alert.
    Recovery(ReadyRecovery),
    RarEdit(ReadyRarEdit),
    FilesSidebar(ReadyFilesSidebar),
    /// Scene 105: an open still running, with its status.
    OpenStatus(ReadyOpenStatus),
    /// Scene 108: the memory alert in front of the tested file.
    MemoryAlert(ReadyMemoryAlert),
    MemoryResult(ReadyMemoryResult),
    MemoryExtraction {
        snapshot_id: String,
        agreed_memory: u64,
        bytes_written: u64,
        alert: ReadyInputAlert,
    },
    ListPreparation(ReadyPreparation),
    /// Scenes 115 to 117: the levels of an archive inside another.
    Nested(ReadyNested),
    /// Scenes 151 and 152.
    DirectMode(ReadyDirectMode),
    /// Scenes 153 and 154.
    Collect(ReadyCollect),
    #[cfg(target_os = "macos")]
    OpenPanelRequested,
}

/// The drawn archive outline and the native disk-input review, when open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyAdd {
    pub archive_name: String,
    pub snapshot_id: String,
    pub source_metadata_revision: String,
    pub rows: Vec<String>,
    pub alert: Option<ReadyInputAlert>,
    pub status: String,
    pub staged: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadySaveReview {
    pub archive_name: String,
    pub snapshot_id: String,
    pub staged_path: &'static str,
    pub alert: Option<ReadyInputAlert>,
    pub error: Option<String>,
    pub status: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyNewArchive {
    pub archive_name: String,
    pub snapshot_id: String,
    pub document_dirty: bool,
    pub staged_path: Option<&'static str>,
    pub alert: Option<ReadyInputAlert>,
    pub error: Option<String>,
    pub status: String,
    /// The opened single-file stream and the Info tab that shows it.
    pub stream: Option<ReadyStream>,
    /// The page on screen.
    pub assistant: Option<ReadyAssistant>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyStream {
    pub provider: String,
    pub format: String,
    pub entries: Vec<String>,
    /// The entry's codec, as the Method column shows it.
    pub codec: Option<String>,
    /// Whether the entry's size is recorded; the list shows Unknown if not.
    pub size_recorded: bool,
    pub inspector_tab: u8,
    pub inspector_visible: bool,
    /// The format's own Info rows, as "Label: value".
    pub format_details: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyInputAlert {
    pub question: String,
    pub detail: String,
    pub details: Option<String>,
    pub actions: Vec<String>,
    /// "question", "warning" or "error": the icon the platform may show.
    pub kind: &'static str,
    /// The button Return chooses: Cancel when the choice loses data.
    pub default_button: String,
}

impl From<super::NativeAlert> for ReadyInputAlert {
    fn from(alert: super::NativeAlert) -> Self {
        Self {
            default_button: alert.default_label().into_owned(),
            question: alert.question,
            detail: alert.detail,
            details: alert.details,
            actions: alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect(),
            kind: alert_kind(alert.kind),
        }
    }
}

fn alert_kind(kind: super::AlertKind) -> &'static str {
    match kind {
        super::AlertKind::Question => "question",
        super::AlertKind::Information => "information",
        super::AlertKind::Warning => "warning",
        super::AlertKind::Error => "error",
    }
}

/// How the File tab laid out a file's preview, its property rows and the
/// closed Filename and archive metadata header, in points rounded to the
/// nearest whole point.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InspectorLayout {
    /// The height below the file's heading that the preview, the card and
    /// the closed header share.
    pub available_height: u32,
    pub preview_height: u32,
    /// The height the preview keeps before the tab scrolls instead.
    pub preview_floor: u32,
    pub property_row_height: u32,
    pub property_rows: usize,
    /// Whether the metadata header is entirely inside the tab's visible
    /// area.
    pub disclosure_in_view: bool,
}

impl InspectorLayout {
    pub(super) fn new(
        available: f32,
        preview: f32,
        floor: f32,
        row: f32,
        rows: usize,
        header: egui::Rect,
        visible: egui::Rect,
    ) -> Self {
        let points = |value: f32| value.round() as u32;
        Self {
            available_height: points(available),
            preview_height: points(preview),
            preview_floor: points(floor),
            property_row_height: points(row),
            property_rows: rows,
            disclosure_in_view: visible.contains_rect(header),
        }
    }
}

/// Scenes 70, 71 and 80: a RAR archive in the inspector's File or Info
/// tab; scenes 87 and 88: a compressed TAR there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyRar {
    pub archive_name: String,
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub provider: String,
    pub format: String,
    pub entries: usize,
    /// The selected file, with its codec, its recorded CRC32 and the size
    /// of its CRC-checked preview.
    pub selected_entry: Option<String>,
    pub entry_codec: Option<String>,
    pub entry_crc32: Option<String>,
    pub preview_bytes: Option<usize>,
    /// Whether the preview's bytes were checked against a checksum the
    /// archive records. A TAR records none.
    pub preview_crc32_verified: bool,
    /// The selected items: files, folders and staged copies.
    pub selection_count: usize,
    pub inspector_tab: u8,
    pub inspector_visible: bool,
    /// The File tab's layout, where the inspector has tabs.
    pub inspector_layout: Option<InspectorLayout>,
    /// The selected file's RAR rows in the File tab, as "Label: value".
    pub entry_details: Vec<String>,
    /// The archive's RAR rows in the Info tab, as "Label: value".
    pub format_details: Vec<String>,
    /// The Implementation row and the disabled-command reasons the Info tab
    /// draws.
    pub implementation: Option<String>,
    pub reasons: Vec<String>,
    pub dirty: bool,
    pub status: String,
    pub error: Option<String>,
}

/// Scenes 75 to 78: the RAR with a staged deletion and rename, the native
/// review of Save As over an existing file, the canceled review, and the
/// saved copy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyRarEdit {
    pub archive_name: String,
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub provider: String,
    pub format: String,
    pub entries: usize,
    /// The Outline's rows, by full path.
    pub rows: Vec<String>,
    /// The rows with a staged-change marker, as "path · kind".
    pub marked_rows: Vec<String>,
    pub pending_deletions: usize,
    pub pending_renames: usize,
    /// The selected file and the size of its CRC-checked text preview.
    pub selected_entry: Option<String>,
    pub preview_bytes: Option<usize>,
    pub inspector_tab: u8,
    pub inspector_visible: bool,
    /// The File tab's layout, where the inspector has tabs.
    pub inspector_layout: Option<InspectorLayout>,
    /// The archive comment as the document has it.
    pub comment: Option<String>,
    /// The status the save reported, before the capture expanded folders.
    pub saved_status: Option<String>,
    /// The native save review, while it is on screen.
    pub alert: Option<ReadyInputAlert>,
    pub dirty: bool,
    pub status: String,
    pub error: Option<String>,
}

/// Scene 79: the capture folder pinned in Files and expanded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyFilesSidebar {
    /// The pinned folder's row: its label, whether Files keeps it as a
    /// pinned place, is expanded and selected, its status note, and whether
    /// the row is fully in view.
    pub place_label: String,
    pub place_pinned: bool,
    pub place_expanded: bool,
    pub place_selected: bool,
    pub place_status: Option<String>,
    pub place_row_visible: bool,
    /// The labels of the rows under the pinned folder, in order, with a
    /// trailing slash on each folder.
    pub rows: Vec<String>,
    /// Those of the rows that are fully inside the visible list.
    pub visible_rows: Vec<String>,
    /// The folder's archive count, for a complete listing only.
    pub archive_count: Option<usize>,
    /// The listing is complete: not cut short, no error, nothing more to
    /// load.
    pub listing_complete: bool,
    /// The open document, if any.
    pub archive_name: Option<String>,
    pub snapshot_id: Option<String>,
    pub dirty: bool,
    pub files_error: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

/// Scene 46: the alert about damaged entries after Archive > Test Archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyTestFailure {
    pub file_name: String,
    pub question: String,
    pub detail: String,
    /// The buttons before OK, which the shell adds.
    pub actions: Vec<String>,
    /// The entries the details name, one per line.
    pub details: Option<String>,
    /// "question", "warning" or "error": the icon the platform may show.
    pub kind: &'static str,
    /// The label of the last button.
    pub dismiss: &'static str,
    pub status: String,
}

/// The alert about an archive that could not open or needs a companion file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyOpenFailure {
    /// An open archive can still ask for a file containing some of its data.
    pub missing_data: Option<u64>,
    pub file_name: String,
    pub question: String,
    pub detail: String,
    /// The buttons before Cancel, which the shell adds.
    pub actions: Vec<String>,
    /// Technical text is attached for the platform's disclosure.
    pub details: bool,
    pub status: String,
    pub error: Option<String>,
}

/// A row drag over a folder, or the staged result after the drop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyMove {
    pub snapshot_id: String,
    pub archive_name: String,
    /// The number of rows the drag carries; zero after the drop.
    pub dragged: usize,
    /// The folder showing drop feedback while dragging.
    pub drop_target: Option<String>,
    /// Whether that folder has opened under the held drag.
    pub drop_target_expanded: bool,
    /// The rows inside the destination outline.
    pub drop_group: Vec<String>,
    /// The moved entry's new path once the move is staged.
    pub moved_entry: Option<String>,
    pub pending_renames: usize,
    pub dirty: bool,
    pub status: String,
    pub error: Option<String>,
}

/// A staged new folder, selected, with its name editor focused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyNewFolder {
    pub snapshot_id: String,
    pub archive_name: String,
    /// The new folder's path, ending in a slash.
    pub folder: String,
    pub editor_text: String,
    pub new_folders: usize,
    pub pending_renames: usize,
    pub dirty: bool,
    pub status: String,
    pub error: Option<String>,
}

/// Scene 00: the window of a new process before any archive was opened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyFreshStart {
    /// Opening an archive adds it here and the list is kept only in
    /// memory, so an empty list means none was opened in this process.
    pub recent_archives: usize,
    /// Open archive… and New Archive… accept a click.
    pub startup_actions_enabled: bool,
    /// The AppKit buttons on macOS, ArcForge's buttons elsewhere.
    pub startup_actions: &'static str,
    /// On macOS, where each AppKit button was placed this frame; both are
    /// required to be in view.
    pub native_startup_actions_in_view: usize,
    /// The places Files lists, after its first scan settled.
    pub files_places: usize,
    pub inspector_visible: bool,
    pub status: String,
}

/// A recovered listing in the inspector's Info tab.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyScannedInfo {
    pub snapshot_id: String,
    pub archive_name: String,
    pub provider: String,
    pub format: String,
    pub entries: usize,
    pub inspector_tab: u8,
    pub inspector_visible: bool,
    /// The Implementation row the Info tab draws.
    pub implementation: Option<String>,
    /// The disabled-command reasons the Info tab draws.
    pub reasons: Vec<String>,
    pub dirty: bool,
    pub damage_warning: Option<&'static str>,
    pub status: String,
    pub error: Option<String>,
}

/// Copies staged by Copy and Paste, selected and marked in the list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyCopies {
    pub snapshot_id: String,
    pub archive_name: String,
    /// The staged copies' archive paths.
    pub copies: Vec<String>,
    /// The selected staged rows; Paste selects the copies.
    pub selected: Vec<String>,
    /// The copies drawn in the list, each with the added-item marker.
    pub marked_rows: Vec<String>,
    pub dirty: bool,
    pub status: String,
    pub error: Option<String>,
}

/// The list with View > Only Staged Changes on: each visible row with its
/// marker kind and text, or empty strings for a row without a marker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyStagedChanges {
    pub snapshot_id: String,
    pub archive_name: String,
    pub showing_changes: bool,
    pub rows: Vec<ReadyChangeRow>,
    pub dirty: bool,
    /// The selected row and whether its CRC-checked preview is shown.
    pub selected_path: Option<String>,
    pub previewed: bool,
    /// The unsaved-changes alert is pending.
    pub discard_prompt: bool,
    pub status: String,
    pub error: Option<String>,
}

/// An open context menu: handed to the platform or drawn, with its item
/// titles and "-" for each separator.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyContextMenu {
    pub snapshot_id: String,
    pub native: bool,
    pub items: Vec<String>,
    pub selection_count: usize,
    /// The selected rows' paths.
    pub selected_paths: Vec<String>,
    /// The row under the point the menu opened at.
    pub anchor_path: Option<String>,
    /// The row the menu acts on without having selected it (macOS).
    pub target_path: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

/// The drawn Open With submenu, as the platform's list filled it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyOpenWith {
    pub snapshot_id: String,
    /// The title on the row that goes back.
    pub title: String,
    /// The submenu's lines, "-" for each separator.
    pub items: Vec<String>,
    /// "found" or "unavailable".
    pub listing: &'static str,
    /// The applications the platform listed.
    pub applications: usize,
    /// The line the keyboard highlighted when the submenu slid in.
    pub focused: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyChangeRow {
    pub path: String,
    pub mark: &'static str,
    pub text: String,
}

/// The extraction sheet for an existing folder, with its options or with the
/// list of items that need a choice.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyExtraction {
    pub snapshot_id: String,
    pub archive_name: String,
    pub selected_folders: Vec<String>,
    /// `existing_directory` or `new_directory`.
    pub placement: &'static str,
    /// The last component of the chosen folder.
    pub destination: String,
    /// The name for a new folder, also while the form does not use it.
    pub folder_name: String,
    pub top_level: Option<String>,
    pub files: &'static str,
    pub folders: &'static str,
    /// `editing` for the options, `conflicts` for the list.
    pub state: &'static str,
    pub expanded: bool,
    /// The blocked output paths, sorted.
    pub conflicts: Vec<String>,
    /// `PATH=CHOICE` for each row with a choice, sorted.
    pub chosen: Vec<String>,
    /// The chosen folder still holds exactly what the capture put there.
    pub nothing_written: bool,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyExtractionProgress {
    pub snapshot_id: String,
    pub archive_name: String,
    pub serial: u64,
    pub canceled: bool,
    pub status: String,
    pub extraction_job: Option<u64>,
    pub bytes_written: u64,
}

/// The inspector's archive comment editor with an unsaved draft.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyComment {
    pub snapshot_id: String,
    pub archive_name: String,
    pub draft: String,
    pub editor_enabled: bool,
    pub selection_count: usize,
    pub dirty: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyEdit {
    pub snapshot_id: String,
    pub source_metadata_revision: String,
    pub archive_name: String,
    pub visible_entry_count: u64,
    pub pending_deletions: usize,
    pub pending_renames: usize,
    pub discard_prompt: bool,
    pub picker_pending: bool,
    pub error: Option<String>,
    pub status: String,
    pub source_changed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyRename {
    pub snapshot_id: String,
    pub entry_id: EntryId,
    pub entry_name: String,
    pub editor_text: Option<String>,
    pub pending_renames: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyEncoding {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub entry_id: EntryId,
    pub entry_name: String,
    pub raw_name_hex: String,
    pub encoding: &'static str,
    pub encoding_label: &'static str,
    pub preview_bytes: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyFilename {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub entry_id: EntryId,
    pub entry_name: String,
    pub name_state: NameState,
    pub candidate_count: usize,
    pub selected_candidate: Option<String>,
    pub control_visible: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyFilenameWorkflow {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub paths: Vec<(EntryId, String, NameState, String, u16)>,
    pub proposed_paths: Vec<(EntryId, String, String)>,
    pub selected_ids: Vec<EntryId>,
    pub selected_folders: Vec<String>,
    pub review_open: bool,
    pub can_apply: bool,
    pub can_place: bool,
    pub collisions: usize,
    pub remembered: bool,
    pub pending_conversions: usize,
    pub dirty: bool,
    pub undo_redo_verified: bool,
    pub picker_pending: bool,
    pub picker_title: String,
}

#[derive(Default)]
pub(super) struct WorkflowState {
    scene: Option<Scene>,
    step: u8,
}

pub enum FilenameInteraction {
    Click(egui::Pos2),
    Key(egui::Key, egui::Modifiers),
    #[cfg(target_os = "macos")]
    Native(crate::FilenameReviewAction),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyPreview {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub entry_id: EntryId,
    pub entry_name: String,
    pub preview_bytes: usize,
    pub image_size: Option<[usize; 2]>,
    pub opened_copy_bytes: Option<usize>,
    pub entry_menu_open: bool,
    /// The open row menu was handed to the platform instead of drawn.
    pub entry_menu_native: bool,
    /// The open row menu's item titles, with "-" for each separator.
    pub entry_menu_items: Vec<String>,
    /// The entry is shown in its rendered view (#330).
    pub rendered: bool,
}

impl ArchiveWorkspace {
    pub fn capture_pane_fractions(&self) -> Option<[f32; 2]> {
        self.capture_pane_fractions
    }

    /// Widths of the rendered Favorites, archive, and inspector in egui points.
    pub fn capture_pane_widths(&self) -> [f32; 3] {
        self.capture_pane_widths
    }

    /// Scene 159 records what the filter produced and what reached the screen.
    pub fn capture_archive_filter(&self) -> (&str, Vec<&str>) {
        let files = self
            .capture_rows
            .iter()
            .map(|(path, _)| path.as_str())
            .filter(|path| !path.ends_with('/'))
            .collect();
        (&self.applied_query, files)
    }

    /// Bounds of the visible outline through the demo text selection,
    /// after file type lookup has settled for the compared rows.
    pub fn capture_preview_rows(&self) -> Option<egui::Rect> {
        let (_, first) = self.capture_rows.first()?;
        let selected = self
            .capture_rows
            .iter()
            .position(|(path, _)| path == ORIGINAL_ENTRY)?;
        if self.file_icons.is_some()
            && self.capture_rows[..=selected]
                .iter()
                .any(|(path, _)| self.capture_file_type_icon(path).is_none())
        {
            return None;
        }
        let (_, last) = self.capture_rows[selected];
        Some(first.union(last).intersect(self.list_rect?))
    }

    /// AppKit points reserved for the native titlebar and toolbar in a
    /// full-size content view.
    pub fn capture_native_titlebar_inset(&self) -> f32 {
        self.native_titlebar_inset
    }

    /// Identify the current text selection without selecting or loading it.
    #[cfg(target_os = "macos")]
    pub fn capture_verified_text_selection(&self) -> Option<(&str, u64)> {
        let document = self.document.as_ref()?;
        let entry = self.selected?;
        let preview = self.preview.as_ref()?;
        (self.archive_selection_count() == 1
            && preview.preview.entry_id == entry
            && preview.preview.crc32_verified
            && preview.text_rows.is_some()
            && !self.preview_hex)
            .then_some((document.snapshot.id.as_str(), entry))
    }

    /// The rendered row origin relative to the visible outline and its limit.
    #[cfg(target_os = "macos")]
    pub fn capture_outline_scroll(&self) -> Option<(egui::Rect, [f32; 2])> {
        let list = self.list_rect?;
        let viewport = self.capture_outline_viewport?;
        let (_, first_visible) = self.capture_rows.first()?;
        let row_height = super::METRICS.list_row;
        let origin = first_visible.top() - self.visible_rows.start as f32 * row_height;
        let limit = self.rows.len() as f32 * row_height - list.height();
        (limit > row_height && viewport.width() > row_height)
            .then_some((viewport, [list.top() - origin, limit]))
    }

    /// The document alert that is being asked, for the external observer.
    pub fn capture_pending_alert(&self) -> Option<super::NativeAlert> {
        self.transition_alert()
            .or_else(|| self.open_failure_alert())
            .or_else(|| self.capture_extraction_metadata_alert())
            .or_else(|| self.capture_extraction_report_alert())
            .or_else(|| self.capture_message_export_alert())
            .or_else(|| self.test_alert())
            .or_else(|| self.capture_memory_alert())
            .or_else(|| self.capture_add_alert())
            .or_else(|| self.capture_change_alert())
            .or_else(|| self.capture_save_review_alert())
            .or_else(|| self.capture_creation_alert())
            .or_else(|| self.capture_write_limits_alert())
            .or_else(|| self.capture_mac_metadata_alert())
            .or_else(|| self.capture_conversion_alert())
            .or_else(|| self.capture_open_choice_alert())
            .or_else(|| self.temporary.shown_editor_alert(self.appearance))
            .or_else(|| self.capture_reset_settings_alert())
            .or_else(|| self.recovery_alert())
            .or_else(|| {
                self.temporary
                    .shown_alert(self.appearance)
                    .map(|shown| shown.alert)
            })
    }

    fn capture_add_alert(&self) -> Option<super::NativeAlert> {
        self.add_review
            .as_ref()
            .map(|review| review.native_alert(self.appearance, self.native_input_review.is_some()))
    }

    pub fn capture_filename_preferences(&mut self, path: std::path::PathBuf) {
        self.filename_preferences_path = Some(path);
    }
    /// The moved file's row for scene 43, once the dark appearance is
    /// drawn and scene 42's alert is gone.
    pub fn capture_dark_menu_position(&self, context: &egui::Context) -> Option<egui::Pos2> {
        if self.appearance != Appearance::Dark
            || !context.global_style().visuals.dark_mode
            || self.transition.is_some()
            || self.alert_on_screen()
            || !self.capture_idle()
        {
            return None;
        }
        self.capture_row_center(&format!("{MOVE_TARGET}/{MOVED_ENTRY}"))
    }

    pub fn capture_entry_menu_position(&self) -> Option<egui::Pos2> {
        self.capture_entry_menu.map(|(position, _)| position)
    }

    /// No job or edit is running, so input reaches the list.
    pub fn capture_idle(&self) -> bool {
        self.workspace_idle() && self.current.is_none()
    }

    /// Hit targets and screenshots must use a frame with the requested layout.
    pub fn capture_panes_settled(&self) -> bool {
        let visible = |open| if open { 1.0 } else { 0.0 };
        self.capture_pane_fractions
            == Some([
                visible(self.show_sidebar && !self.files_collapsed),
                visible(
                    self.inline_extraction()
                        || (self.show_inspector && !self.inline_filename_review()),
                ),
            ])
    }

    /// A point in the empty part of the list, two rows below the last row,
    /// so the menu opening there fits on the screen.
    pub fn capture_background_menu_position(&self) -> Option<egui::Pos2> {
        let list = self.list_rect?;
        let row = crate::typography::METRICS.list_row;
        let y = self
            .capture_rows
            .last()
            .map_or(list.top() + 2.0 * row, |(_, last)| {
                last.bottom() + 2.0 * row
            });
        let point = egui::pos2(list.left() + list.width() / 3.0, y);
        list.contains(point).then_some(point)
    }

    /// Two file rows on screen, by path, for scene 40: one to select and
    /// one to right-click. The clicked one is in the archive rather than a
    /// staged copy, so its menu has Open in Default App.
    pub fn capture_file_rows(&self) -> Option<(String, String)> {
        let document = self.document.as_ref()?;
        let on_screen = |path: &String| self.capture_rows.iter().any(|(row, _)| row == path);
        let files: Vec<(String, bool)> = self
            .rows
            .iter()
            .filter(|row| row.folder.is_none())
            .map(|row| {
                let staged = matches!(super::row_key(document, *row), super::RowKey::Staged(_));
                (super::row_full_path(document, *row), staged)
            })
            .filter(|(path, _)| on_screen(path))
            .collect();
        let clicked = files.iter().find(|(_, staged)| !staged)?.0.clone();
        let selected = files.iter().find(|(path, _)| *path != clicked)?.0.clone();
        Some((selected, clicked))
    }

    /// What the workspace was doing, for a scene that ran out of time.
    pub fn capture_wait_state(&self) -> String {
        format!(
            "job {:?}, transition pending {}, extraction sheet {}, staged edits {}, selection {}, clipboard items {}, status {:?}, error {:?}",
            self.current
                .map(|ticket| (ticket.generation, ticket.request)),
            self.transition.is_some(),
            self.extraction.open,
            self.has_staged_edits(),
            self.selection_count(),
            self.has_clipboard_items(),
            self.status,
            self.error
        )
    }

    /// The error the workspace shows, if any.
    pub fn capture_error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Where the name of the row with `path` is drawn, while it is on
    /// screen.
    pub fn capture_name_rect(&self, path: &str) -> Option<egui::Rect> {
        self.capture_names
            .iter()
            .find(|(row, _)| row == path)
            .map(|(_, rect)| *rect)
    }

    /// Bounds and source of a painted and fully visible icon after lookup.
    /// False means the row used its fallback artwork.
    pub fn capture_file_type_icon(&self, path: &str) -> Option<(egui::Rect, bool)> {
        self.capture_icon_rows
            .iter()
            .find(|(row, _, _)| row == path)
            .map(|(_, rect, native)| (*rect, *native))
    }

    /// The rendered date and its clip on the type specimen's README row.
    pub fn capture_readme_modified(&self) -> Option<(&str, egui::Rect, egui::Rect)> {
        self.capture_readme_modified
            .as_ref()
            .map(|(value, text, clip)| (value.as_str(), *text, *clip))
    }

    /// The row's actual input area, including its vertical padding.
    pub fn capture_row_rect(&self, path: &str) -> Option<egui::Rect> {
        self.capture_rows
            .iter()
            .find(|(row, _)| row == path)
            .map(|(_, rect)| *rect)
    }

    /// The centre of the row with `path`, while it is on screen.
    pub fn capture_row_center(&self, path: &str) -> Option<egui::Pos2> {
        self.capture_row_rect(path).map(|rect| rect.center())
    }

    /// Select only the row with `path`.
    pub fn capture_select_row_path(&mut self, path: &str) -> bool {
        let Some(document) = self.document.clone() else {
            return false;
        };
        let Some(index) = self
            .rows
            .iter()
            .position(|row| super::row_full_path(&document, *row) == path)
        else {
            return false;
        };
        self.select_row(index, egui::Modifiers::NONE);
        self.selection_count() == 1
    }

    /// The full paths of the selected rows, in list order.
    fn capture_selected_paths(&self) -> Vec<String> {
        let Some(document) = self.document.as_ref() else {
            return Vec::new();
        };
        self.rows
            .iter()
            .filter(|row| self.row_selected(&super::row_key(document, **row)))
            .map(|row| super::row_full_path(document, *row))
            .collect()
    }

    fn capture_row_path(&self, key: &super::RowKey) -> Option<String> {
        let document = self.document.as_ref()?;
        self.rows
            .iter()
            .find(|row| super::row_key(document, **row) == *key)
            .map(|row| super::row_full_path(document, *row))
    }

    /// A context menu is open or waiting for the shell's answer.
    pub fn capture_menu_pending(&self) -> bool {
        self.context_menu.is_some() || self.drawn_menu.is_some()
    }

    /// Close a drawn context menu after its scene; a native menu closes
    /// through the shell's dismiss check.
    pub fn capture_close_context_menu(&mut self) {
        self.drawn_menu = None;
    }

    /// The open context menu's item titles, "-" for each separator, and
    /// whether the platform shows it.
    fn capture_open_menu(&self) -> Option<(bool, Vec<String>)> {
        let (native, menu) = if self.native_context_menus {
            (true, self.context_menu.as_ref().filter(|menu| menu.shown)?)
        } else {
            (false, self.drawn_menu.as_ref()?)
        };
        let items =
            menu.menu
                .entries
                .iter()
                .map(|entry| match entry {
                    super::MenuEntry::Item { title, .. }
                    | super::MenuEntry::Submenu { title, .. } => title.clone(),
                    super::MenuEntry::Separator => "-".to_owned(),
                })
                .collect();
        Some((native, items))
    }

    /// Scene 39 right-clicks the empty part of the list, which clears the
    /// selection and opens the menu for the open folder. Scene 40 selects a
    /// file and right-clicks another one.
    fn prepare_context_menu_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let document = self
            .document
            .clone()
            .ok_or("context menu capture lost its archive")?;
        let Some((native, items)) = self.capture_open_menu() else {
            return Ok(None);
        };
        if !native {
            let visible_since = egui::AreaState::load(context, super::row_menu::drawn_menu_id())
                .and_then(|area| area.last_became_visible_at);
            let now = context.input(|input| input.time);
            if visible_since
                .is_none_or(|time| now - time < f64::from(context.global_style().animation_time))
            {
                return Ok(None);
            }
        }
        let anchor = self
            .context_menu
            .as_ref()
            .or(self.drawn_menu.as_ref())
            .map(|pending| pending.menu.anchor);
        let anchor_path = anchor.and_then(|anchor| {
            self.capture_rows
                .iter()
                .find(|(_, rect)| rect.contains(anchor))
                .map(|(path, _)| path.clone())
        });
        let selected_paths = self.capture_selected_paths();
        let menu = ReadyContextMenu {
            snapshot_id: document.snapshot.id.clone(),
            native,
            items,
            selection_count: self.selection_count(),
            selected_paths,
            anchor_path,
            target_path: self
                .menu_target()
                .cloned()
                .and_then(|key| self.capture_row_path(&key)),
            status: self.status.clone(),
            error: self.error.clone(),
        };
        Ok(Some(match scene {
            Scene::UnselectedRowMenu => ReadyScene::UnselectedRowMenu(menu),
            Scene::DarkRowMenu => ReadyScene::DarkRowMenu(menu),
            _ => ReadyScene::BackgroundMenu(menu),
        }))
    }

    /// The key scene 44 presses next in scene 11's drawn menu: Down until
    /// Open With is highlighted, then Right, which slides its list in.
    pub fn capture_menu_key(&self, scene: Scene) -> Option<egui::Key> {
        if !scene.continues_menu() {
            return None;
        }
        let pending = self.drawn_menu.as_ref()?;
        if pending.submenu.is_some() {
            return None;
        }
        let index = open_with_index(&pending.menu)?;
        Some(if pending.focus == Some(index) {
            egui::Key::ArrowRight
        } else {
            egui::Key::ArrowDown
        })
    }

    /// Scene 44: the submenu the keyboard opened, once the platform's list
    /// has arrived and the page has slid in.
    #[cfg(not(any(target_os = "macos", windows)))]
    fn prepare_open_with_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        use super::MenuEntry;
        if let Some(error) = &self.error {
            return Err(format!("44-open-with-submenu: {error}"));
        }
        let document = self
            .document
            .clone()
            .ok_or("the Open With capture lost its archive")?;
        let pending = self
            .drawn_menu
            .as_ref()
            .ok_or("the Open With capture lost scene 11's menu")?;
        let index = open_with_index(&pending.menu).ok_or("the row menu has no Open With")?;
        match pending.submenu {
            None => return Ok(None),
            Some(open) if open != index => {
                return Err("the keyboard opened another submenu".into());
            }
            Some(_) => {}
        }
        let Some(MenuEntry::Submenu { title, entries, .. }) = pending.menu.entries.get(index)
        else {
            return Err("the Open With row is not a submenu".into());
        };
        let entry = super::open_with::submenu_entry(entries)
            .ok_or("the Open With submenu names no file")?;
        let name = document
            .entry(entry)
            .ok_or("the Open With file left the archive")?
            .name
            .display
            .clone();
        let open_with = self
            .open_with
            .as_mut()
            .ok_or("the platform's applications are not installed")?;
        let (listing, applications) = match open_with.listing(&name, context) {
            super::open_with::Listing::Looking => return Ok(None),
            super::open_with::Listing::Found(applications) => ("found", applications.len()),
            super::open_with::Listing::Unavailable(_) => ("unavailable", 0),
        };
        let items = entries
            .iter()
            .map(|line| match line {
                MenuEntry::Item { title, .. } | MenuEntry::Submenu { title, .. } => title.clone(),
                MenuEntry::Separator => "-".to_owned(),
            })
            .collect::<Vec<_>>();
        if items.iter().any(|item| item.starts_with("Looking")) {
            // The menu takes the list on its next frame.
            return Ok(None);
        }
        // The page's rows are the back row, a separator, then the lines.
        let focused = pending
            .focus
            .and_then(|row| row.checked_sub(2))
            .and_then(|line| items.get(line).cloned());
        Ok(Some(ReadyScene::OpenWith(ReadyOpenWith {
            snapshot_id: document.snapshot.id.clone(),
            title: title.clone(),
            items,
            listing,
            applications,
            focused,
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    pub fn capture_rename_active(&self) -> bool {
        self.inline_rename.is_some()
    }

    /// Supply the deterministic export destination after normal preparation.
    /// This bypasses chooser interaction only for the completed-export scene;
    /// Every OS captures its actual Save dialog in the preceding scene.
    pub fn capture_listing_destination(
        &mut self,
        destination: &Path,
        context: &egui::Context,
    ) -> Result<(), String> {
        if self.native_picker_request != Some(NativePickerPurpose::ExportListing) {
            return Ok(());
        }
        if self.native_picker.is_some() || self.current.is_some() || self.listing.preparing {
            return Ok(());
        }
        if self.listing.prepared.is_none()
            || self.listing.scope != ListingScope::Archive
            || self.listing.format != ListingFormat::Csv
        {
            return Err("listing capture received an unexpected prepared export".into());
        }
        self.start_listing_export(destination.to_path_buf(), context);
        if self.current.is_none() {
            return Err(self
                .error
                .clone()
                .unwrap_or_else(|| "listing capture could not start its prepared export".into()));
        }
        Ok(())
    }

    /// Centers of the source name and destination row, when both are visible.
    pub fn capture_move_rows(&self) -> Option<(egui::Pos2, egui::Pos2)> {
        let source = self.capture_name_rect(MOVED_ENTRY)?;
        let (_, target) = self
            .capture_rows
            .iter()
            .find(|(row, rect)| row.trim_end_matches('/') == MOVE_TARGET && rect.is_positive())?;
        Some((source.center(), target.center()))
    }

    pub fn capture_filename_control(&self) -> Option<(egui::Rect, egui::Rect)> {
        (!self.filename_review.open)
            .then_some(self.capture_filename_control)
            .flatten()
    }

    pub fn capture_filename_disclosure(&self) -> Option<(egui::Rect, egui::Rect)> {
        (!self.filename_review.open)
            .then_some(self.capture_filename_disclosure)
            .flatten()
    }

    /// Finish the last scene, then wait for the ordinary window-close path.
    /// The capture can close its viewport once the workspace has released
    /// its temporary copies.
    pub fn finish_native_capture(&mut self, context: &egui::Context) -> Result<bool, String> {
        self.reset_capture_memory();
        self.release_status_hold(None);
        self.cancel_preparation_hold();
        self.release_nested_hold();
        if !self.capture_open_choice_closed(None)
            || !self.capture_assistant_closed(None, context)
            || !self.capture_temporary_closed(None)?
        {
            return Ok(false);
        }
        // A programmatic viewport close skips the workspace's close-request
        // event. Release the copies before closing, including restored files
        // whose change times need a content check.
        Ok(!self.hold_window_close())
    }

    /// Scene 00 needs the window as it starts: nothing opened, opening or
    /// selected, Files scanned, and both startup actions drawn and enabled.
    fn prepare_fresh_start_capture(&self) -> Result<Option<ReadyScene>, String> {
        if self.document.is_some()
            || self.initial_path.is_some()
            || !self.recent_archives.is_empty()
        {
            return Err("the fresh start scene began with an archive".into());
        }
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.current.is_some() || self.temporary.on_screen() {
            return Ok(None);
        }
        if self.selected.is_some() || self.preview.is_some() || self.native_picker_pending() {
            return Err("the fresh start retained a selection, preview, or active picker".into());
        }
        let native = cfg!(target_os = "macos") && self.native_toolbar_attached;
        let native_in_view = self
            .native_startup_controls
            .iter()
            .filter(|control| control.is_some())
            .count();
        if native && native_in_view != 2 {
            return Ok(None);
        }
        let files_places = self
            .filesystem
            .as_ref()
            .map_or(0, |browser| browser.roots().len());
        Ok(Some(ReadyScene::FreshStart(ReadyFreshStart {
            recent_archives: self.recent_archives.len(),
            startup_actions_enabled: self.workspace_idle(),
            startup_actions: if native { "appkit" } else { "drawn" },
            native_startup_actions_in_view: native_in_view,
            files_places,
            inspector_visible: self.show_inspector,
            status: self.status.clone(),
        })))
    }

    /// Drive selection through the same commands used by the visible workspace.
    /// Call after `show`; `Some` means the requested state was actually drawn in
    /// that UI pass. The native harness separately waits for renderer callbacks.
    pub fn prepare_native_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = self.filesystem_favorites_startup_error() {
            return Err(error.to_owned());
        }
        if !self.filesystem_favorites_ready() {
            return Ok(None);
        }
        if !self.capture_unlock_prompt_closed(scene)?
            || !self.capture_temporary_closed(Some(scene))?
            || !self.capture_memory_closed(scene, context)
            || !self.capture_operations_stopped(scene)
            || !self.capture_open_choice_closed(Some(scene))
            || !self.capture_assistant_closed(Some(scene), context)
            || !self.capture_metadata_question_closed(scene, context)
        {
            return Ok(None);
        }
        self.release_status_hold(Some(scene));
        if scene != Scene::ListPreparation {
            self.cancel_preparation_hold();
        }
        if scene != Scene::NestedOpenProgress {
            self.release_nested_hold();
        }
        match scene {
            Scene::FreshStart => return self.prepare_fresh_start_capture(),
            // Scene 01 opens the demo archive from scene 00's window, as a
            // dropped file or a path from the system does.
            Scene::Text
                if self.document.is_none()
                    && self.current.is_none()
                    && self.initial_path.is_none() =>
            {
                if let Some(error) = &self.error {
                    return Err(error.clone());
                }
                self.open(saved_copy.with_file_name(DEMO_FIXTURE), context);
                return Ok(None);
            }
            Scene::NestedOpenProgress
            | Scene::NestedArchive
            | Scene::NestedReturn
            | Scene::NestedStaged
            | Scene::NestedParentSaved => {
                return self.prepare_nested_capture(scene, context, saved_copy);
            }
            Scene::ListPreparation => return self.prepare_list_capture(context, saved_copy),
            Scene::ConversionReview => return self.prepare_conversion_capture(context, saved_copy),
            Scene::SortedFormats => return self.prepare_formats_capture(context),
            Scene::OpenChoice => return self.prepare_open_choice_capture(context, saved_copy),
            Scene::MacMetadataSetting => return self.prepare_metadata_setting_capture(context),
            Scene::MacMetadataQuestion => {
                return self.prepare_metadata_question_capture(context, saved_copy);
            }
            Scene::DamagedPicture | Scene::DamagedPdf => {
                return self.prepare_damaged_preview_capture(scene, context, saved_copy);
            }
            Scene::DirectModeAlert | Scene::DirectModeRename => {
                return self.prepare_direct_mode_capture(scene, context, saved_copy);
            }
            Scene::CollectMode | Scene::ArchiveFromCollection => {
                return self.prepare_collect_capture(scene, context, saved_copy);
            }
            Scene::EditorCreated if !self.prepare_editor_creation(context, saved_copy)? => {
                return Ok(None);
            }
            Scene::EditorHandoff
                if self.document.as_ref().is_none_or(|document| {
                    document.snapshot.path() != saved_copy.with_file_name(temporary::EDITOR_SOURCE)
                }) =>
            {
                return Err("editor handoff lost the archive created by New Archive".into());
            }
            Scene::EditorUpdate => return self.prepare_editor_update_capture(),
            Scene::EditorAddReview | Scene::EditorEdits | Scene::EditorUndo => {
                return self.prepare_editor_edits(scene, context, saved_copy);
            }
            Scene::EditorSavedCopy if !self.save_editor_capture(context, saved_copy)? => {
                return Ok(None);
            }
            Scene::EditorExtractReview | Scene::EditorExtractReport => {
                return self.prepare_editor_extraction(scene, context, saved_copy);
            }
            Scene::ArchiveSearchStatus | Scene::DecodedOpenStatus => {
                return self.prepare_open_status_capture(scene, context, saved_copy);
            }
            Scene::FilenameGroupPreview
            | Scene::FilenameCancelled
            | Scene::FilenameRemembered
            | Scene::FilenameReset
            | Scene::FilenameRestored
            | Scene::FilenameConversionPreview
            | Scene::FilenameConversionStaged
            | Scene::FilenameConversionSavePanel
            | Scene::FilenameConversionSaved
            | Scene::FilenameCollision => {
                return self.prepare_filename_workflow(scene, context, saved_copy);
            }
            Scene::FilenameConflict | Scene::FilenameSelected => {
                return self.prepare_filename_capture(scene, context, saved_copy);
            }
            Scene::ListingExported => {
                return self.prepare_listing_capture(scene, context, saved_copy);
            }
            Scene::ListingSavePanel => {
                return self.prepare_listing_capture(scene, context, saved_copy);
            }
            Scene::RenameEditor | Scene::StagedRename => {
                return self.prepare_rename_capture(scene, context);
            }
            Scene::SavedInPlace | Scene::SourceChanged => {
                return self.prepare_in_place_capture(scene, context, saved_copy);
            }
            Scene::ArchiveComment => {
                return self.prepare_comment_capture(context, saved_copy);
            }
            Scene::MoveDrag | Scene::MovedEntries => {
                return self.prepare_move_capture(scene, context);
            }
            Scene::NewFolder => return self.prepare_new_folder_capture(context),
            Scene::StagedCopies => return self.prepare_copies_capture(context),
            Scene::StagedChanges => return self.prepare_staged_changes_capture(context),
            Scene::DarkStagedChanges | Scene::DarkDiscardPrompt | Scene::DarkRowMenu => {
                return self.prepare_dark_capture(scene, context);
            }
            // The dark scenes come just before; the rest are light.
            Scene::Empty if self.appearance != Appearance::Light => {
                self.show_appearance(Appearance::Light, context);
                return Ok(None);
            }
            Scene::BackgroundMenu | Scene::UnselectedRowMenu => {
                return self.prepare_context_menu_capture(scene, context);
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            Scene::OpenWithSubmenu => return self.prepare_open_with_capture(context),
            Scene::ExtractProgress | Scene::ExtractProgressCanceled => {
                return self.prepare_progress_capture(scene, context);
            }
            Scene::ExtractWritingProgress | Scene::Operations => {
                return self.prepare_operations_capture(scene, context);
            }
            Scene::ExtractSimple | Scene::ExtractOptions | Scene::ExtractConflicts => {
                return self.prepare_extraction_capture(scene, context);
            }
            Scene::Cp850Fallback => {
                return self.prepare_cp850_capture(
                    context,
                    &saved_copy.with_file_name("workspace-cp850.zip"),
                );
            }
            Scene::StagedDelete
            | Scene::DiscardPrompt
            | Scene::SaveCollision
            | Scene::SavedCopy => {
                return self.prepare_edit_capture(scene, context, saved_copy);
            }
            #[cfg(target_os = "macos")]
            Scene::SavePanel => {
                return self.prepare_edit_capture(scene, context, saved_copy);
            }
            Scene::OpenFailure => {
                return self.prepare_open_failure_capture(
                    context,
                    &saved_copy.with_file_name(INCOMPLETE_FIXTURE),
                );
            }
            Scene::MemoryOpenAlert => {
                return self.prepare_memory_open_capture(context, saved_copy);
            }
            Scene::MemoryAlert | Scene::MemoryExtractCancel | Scene::MemoryExtractAlert => {
                return self.prepare_memory_alert_capture(scene, context, saved_copy);
            }
            Scene::MemoryExtracted => return self.prepare_memory_extracted_capture(saved_copy),
            Scene::MemoryOpened | Scene::MemoryTestCompleted => {
                return self.prepare_memory_result_capture(scene, saved_copy);
            }
            Scene::OpenAsAlert => {
                return self.prepare_open_failure_capture(
                    context,
                    &saved_copy.with_file_name(OPEN_AS_FIXTURE),
                );
            }
            Scene::PdfAlert => {
                return self.prepare_open_failure_capture(
                    context,
                    &saved_copy.with_file_name(PDF_FIXTURE),
                );
            }
            Scene::MissingVolumeAlert => {
                return self.prepare_open_failure_capture(
                    context,
                    &saved_copy
                        .with_file_name(VOLUME_FOLDER)
                        .join(MISSING_VOLUME_FIXTURE),
                );
            }
            Scene::MissingBaseWim => {
                return self.prepare_open_failure_capture(
                    context,
                    &saved_copy
                        .with_file_name(storage::STORAGE_FOLDER)
                        .join("Update.wim"),
                );
            }
            Scene::SplitZipMissing | Scene::SplitZipDamaged => {
                // Cancel on the base question leaves the WIM open. The next
                // missing-volume scene must start with an empty window.
                let delta = saved_copy
                    .with_file_name(storage::STORAGE_FOLDER)
                    .join("Update.wim");
                if self
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.snapshot.path() == delta)
                {
                    if self.open_failure.is_none() && self.current.is_none() {
                        self.dispatch_command(WorkspaceCommand::CloseArchive, context);
                    }
                    return Ok(None);
                }
                if let Some(width) = self.capture_wide_inspector.take() {
                    let width_id = crate::side_pane::capture_width_id();
                    context.data_mut(|data| data.insert_temp(width_id, width));
                    return Ok(None);
                }
                let folder = if scene == Scene::SplitZipMissing {
                    storage::SPLIT_MISSING
                } else {
                    storage::SPLIT_DAMAGED
                };
                return self.prepare_open_failure_capture(
                    context,
                    &saved_copy
                        .with_file_name(storage::STORAGE_FOLDER)
                        .join(folder)
                        .join(storage::SPLIT_FIRST),
                );
            }
            Scene::CompoundStream
            | Scene::InstallerFile
            | Scene::InstallerMedia
            | Scene::ResourceBitmap
            | Scene::NsisFile
            | Scene::InnoFile
            | Scene::AppleArchiveFile
            | Scene::ApplePackageFile
            | Scene::UefiSection
            | Scene::HexAddressRange
            | Scene::GptPartition
            | Scene::QcowNested
            | Scene::DmgNested
            | Scene::ExfatFile
            | Scene::NtfsFile
            | Scene::ExtFile
            | Scene::SquashFile
            | Scene::CramFile
            | Scene::WimImage
            | Scene::ApfsSnapshots
            | Scene::MacBinHex => {
                return self.prepare_compound_capture(scene, context, saved_copy);
            }
            Scene::ExtractNewNames => {
                return self.prepare_new_names_capture(context, saved_copy);
            }
            Scene::ExtractUnreadReport
            | Scene::ExtractDamagedReport
            | Scene::ExtractGuessedName => {
                return self.prepare_unread_report_capture(scene, context, saved_copy);
            }
            Scene::AppArchiveChange => {
                return self.prepare_change_alert_capture(context, saved_copy);
            }
            Scene::SplitZipInfo => {
                return self.prepare_split_zip_capture(context, saved_copy);
            }
            Scene::MessageExportReport => {
                if self.leave_change_alert_capture(context, saved_copy)? {
                    return Ok(None);
                }
                return self.prepare_message_export_capture(context, saved_copy);
            }
            Scene::AppleDoubleReview | Scene::AppleDoubleReport => {
                return self.prepare_apple_double_capture(scene, context, saved_copy);
            }
            Scene::MetadataItem
            | Scene::MetadataNarrowDark
            | Scene::AppleDoubleFile
            | Scene::AppleDoubleOrphan => {
                return self.prepare_metadata_capture(scene, context, saved_copy);
            }
            Scene::ScannedInfo => {
                return self.prepare_scanned_info_capture(
                    context,
                    &saved_copy.with_file_name(INCOMPLETE_FIXTURE),
                );
            }
            Scene::TestFailure => {
                return self
                    .prepare_test_capture(context, &saved_copy.with_file_name(DAMAGED_FIXTURE));
            }
            Scene::WriteLimits => {
                return self.prepare_write_limits_capture(context, saved_copy);
            }
            Scene::MacMetadata => {
                return self.prepare_mac_metadata_capture(context, saved_copy);
            }
            Scene::BeforeAddReview | Scene::AddReview | Scene::AddCancelled => {
                return self.prepare_add_capture(scene, context, saved_copy);
            }
            Scene::SaveReview | Scene::SaveReviewExpired => {
                return self.prepare_save_review_capture(scene, context, saved_copy);
            }
            Scene::AddPicker | Scene::AddPickedReview | Scene::AddStaged => {
                return self.prepare_add_picker_capture(scene, context, saved_copy);
            }
            Scene::NewArchiveCreated | Scene::NewStreamCreated => {
                return self.prepare_created_capture(scene, context, saved_copy);
            }
            _ if scene.shows_assistant() => {
                return self.prepare_assistant_capture(scene, context, saved_copy);
            }
            Scene::RarEntry
            | Scene::RarInfo
            | Scene::SfxArchiveInfo
            | Scene::VolumeSetInfo
            | Scene::TarEntry
            | Scene::TarInfo => {
                return self.prepare_rar_capture(scene, context, saved_copy);
            }
            Scene::EncryptedOpenPassword | Scene::WrongPasswordRetry => {
                return self.prepare_unlock_prompt_capture(
                    scene,
                    context,
                    &saved_copy.with_file_name(rar::LOCKED_FIXTURE),
                );
            }
            Scene::RarStagedEdit
            | Scene::RarSaveReview
            | Scene::RarSaveCanceled
            | Scene::RarSavedCopy => {
                return self.prepare_rar_edit_capture(scene, context, saved_copy);
            }
            Scene::FilesSidebarArchives => {
                return self.prepare_files_sidebar_capture(context, saved_copy);
            }
            Scene::ChangedCopyQuestion => return self.prepare_changed_copy_capture(),
            Scene::RecoveryAlert => return self.prepare_recovery_capture(context),
            Scene::RebuildVolumesCheck | Scene::RepairResult => {
                return self.prepare_rar_recovery_capture(scene, context, saved_copy);
            }
            _ => {}
        }
        // The open-failure alert, and scene 92's report, close before the
        // next scene starts.
        if self.open_failure.is_some() || self.recovery_alert().is_some() {
            return Ok(None);
        }
        if scene.entry_name().is_empty() {
            if self.close_every_form() {
                return Ok(None);
            }
            if self.document.is_some() || self.initial_path.is_some() {
                self.close(context);
                // The source-conflict scene leaves staged edits. Answer Don't
                // Save before the shell presents the alert.
                if self.transition.as_ref().is_some_and(|pending| {
                    pending.transition == Transition::CloseArchive && pending.prompt().is_some()
                }) {
                    self.answer_transition(Decision::Proceed, context);
                }
                return Ok(None);
            }
            if self.current.is_some() {
                return Ok(None);
            }
            #[cfg(target_os = "macos")]
            if scene == Scene::OpenPanel {
                if !self.native_picker_pending() {
                    self.request_open_archive();
                    return Ok(None);
                }
                return Ok(Some(ReadyScene::OpenPanelRequested));
            }
            if self.selected.is_some() || self.preview.is_some() || self.native_picker_pending() {
                return Err("empty capture retained a selection, preview, or active picker".into());
            }
            return Ok(Some(ReadyScene::Empty));
        }
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.source_changed {
            return Err("the fixture changed while preparing the capture".into());
        }
        if self.current.is_some() || self.initial_path.is_some() {
            return Ok(None);
        }
        let Some(document) = self.document.clone() else {
            return Ok(None);
        };
        let mut matches = document
            .snapshot
            .entries
            .iter()
            .filter(|entry| entry.name.display == scene.entry_name());
        let entry = matches
            .next()
            .ok_or_else(|| format!("capture fixture lacks {}", scene.entry_name()))?;
        if matches.next().is_some() {
            return Err(format!(
                "capture fixture has ambiguous {}",
                scene.entry_name()
            ));
        }
        if entry.is_directory {
            return Err("capture preview requires a file".into());
        }

        // Use the ordinary search command in the same window and document.
        // Clearing it for the compact view must bring back the other rows.
        let query = if scene == Scene::FilteredWorkspace {
            "guide"
        } else {
            ""
        };
        if self.view_mode != ViewMode::Outline || self.folder.is_some() {
            return Err("capture requires Outline at the archive root".into());
        }
        if self.query != query {
            if !matches!(scene, Scene::FilteredWorkspace | Scene::CompactToolbar)
                || !self.toolbar_state().can_search
            {
                return Err("capture cannot apply the expected archive search".into());
            }
            self.dispatch_command(WorkspaceCommand::SearchQuery(query.to_owned()), context);
            return Ok(None);
        }
        if self.applied_query != query {
            return Err("archive search did not finish with the requested query".into());
        }
        if scene == Scene::FilteredWorkspace
            && (self.capture_rows.len() != self.rows.len()
                || self
                    .capture_rows
                    .iter()
                    .zip(&self.rows)
                    .any(|((drawn, _), row)| *drawn != super::row_full_path(&document, *row)))
        {
            return Ok(None);
        }
        let mut changed = false;
        for (offset, character) in scene.entry_name().char_indices() {
            if character == '/' {
                changed |= self
                    .expanded_folders
                    .insert(scene.entry_name()[..=offset].to_owned());
            }
        }
        if changed {
            self.filter(context);
            return Ok(None);
        }

        if self.selected != Some(entry.id) {
            let row = self
                .rows
                .iter()
                .position(|row| {
                    row.entry
                        .is_some_and(|index| document.snapshot.entries[index].id == entry.id)
                })
                .ok_or("capture entry is not visible in the prepared Outline rows")?;
            self.select_row(row, egui::Modifiers::NONE);
            self.preview_selected(context);
            return Ok(None);
        }
        let Some(preview) = &self.preview else {
            self.preview_selected(context);
            return Ok(None);
        };
        if preview.preview.entry_id != entry.id || !preview.preview.crc32_verified {
            return Err("capture preview does not match the CRC-checked selection".into());
        }
        if matches!(
            scene,
            Scene::Text | Scene::FilteredWorkspace | Scene::RestoredWorkspace
        ) && self.capture_preview_rows().is_none()
        {
            return Ok(None);
        }
        let image_size = match scene {
            Scene::Text
            | Scene::FilteredWorkspace
            | Scene::CompactToolbar
            | Scene::ZoomedWorkspace
            | Scene::RestoredWorkspace
            | Scene::EntryMenu
            | Scene::OpenFile
            | Scene::EditorCreated
            | Scene::EditorHandoff
            | Scene::EditorSavedCopy
                if preview.text_rows.is_some() && !self.preview_hex =>
            {
                None
            }
            Scene::Text
            | Scene::FilteredWorkspace
            | Scene::CompactToolbar
            | Scene::ZoomedWorkspace
            | Scene::RestoredWorkspace
            | Scene::EntryMenu
            | Scene::OpenFile
            | Scene::EditorCreated
            | Scene::EditorHandoff
            | Scene::EditorSavedCopy => {
                return Err("text capture did not produce a text preview".into());
            }
            Scene::Image => {
                let image = preview.image.as_ref().ok_or_else(|| {
                    preview
                        .image_error
                        .clone()
                        .unwrap_or_else(|| "image capture did not decode an image".into())
                })?;
                if !self.preview_show_image || self.preview_texture.is_none() {
                    return Ok(None);
                }
                Some(image.resolution())
            }
            Scene::RenderedMarkdown if preview.formatted.is_none() => {
                return Err("the Markdown entry has no rendered view".into());
            }
            Scene::RenderedMarkdown if !self.preview_show_image || self.preview_hex => {
                return Err("the Markdown entry did not open in its rendered view".into());
            }
            Scene::RenderedMarkdown => None,
            _ => unreachable!("non-preview scenes return before archive inspection"),
        };
        let entry_menu_open = scene == Scene::EntryMenu;
        if entry_menu_open {
            let Some((_, id)) = self.capture_entry_menu else {
                return Ok(None);
            };
            let visible_since =
                egui::AreaState::load(context, id).and_then(|area| area.last_became_visible_at);
            let now = context.input(|input| input.time);
            if self.native_context_menus {
                // The shell opens the menu after this frame; the observer
                // waits for the platform's menu window itself.
                if !self.context_menu.as_ref().is_some_and(|menu| menu.shown) {
                    return Ok(None);
                }
            } else if !self.drawn_menu_open()
                || visible_since.is_none_or(|time| {
                    now - time < f64::from(context.global_style().animation_time)
                })
            {
                return Ok(None);
            }
        }
        let open_menu = if self.native_context_menus {
            self.context_menu.as_ref()
        } else {
            self.drawn_menu.as_ref()
        };
        let entry_menu_items = open_menu
            .filter(|_| entry_menu_open)
            .map(|menu| {
                menu.menu
                    .entries
                    .iter()
                    .map(|entry| match entry {
                        super::MenuEntry::Item { title, .. }
                        | super::MenuEntry::Submenu { title, .. } => title.clone(),
                        super::MenuEntry::Separator => "-".to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let editor_scene = matches!(scene, Scene::EditorHandoff | Scene::EditorSavedCopy);
        let textedit = editor_scene
            && cfg!(target_os = "macos")
            && std::env::var("ARCFORGE_CAPTURE_TEXTEDIT").as_deref() == Ok("1");
        let notepad = editor_scene
            && cfg!(windows)
            && std::env::var("ARCFORGE_CAPTURE_NOTEPAD").as_deref() == Ok("1");
        let mousepad = editor_scene
            && cfg!(target_os = "linux")
            && std::env::var("ARCFORGE_CAPTURE_MOUSEPAD").as_deref() == Ok("1");
        if scene == Scene::EditorSavedCopy {
            let editor = self
                .capture_editor_copy
                .as_mut()
                .ok_or("editor capture lost the handed-off copy")?;
            self.temporary.stop_capture_editor_watch(editor.path());
            editor.finish(&preview.preview.bytes, textedit || notepad || mousepad)?;
        }
        let opened_copy_bytes = if scene == Scene::EditorHandoff {
            let path = self.temporary.copies().iter().find(|copy| {
                copy.source() == document.snapshot.path() && copy.path().ends_with("Guide.txt")
            });
            let Some(copy) = path else {
                use super::open_file::OpenTarget;
                let target = if textedit {
                    OpenTarget::Application(super::open_with::Application {
                        id: "/System/Applications/TextEdit.app".into(),
                        name: "TextEdit".into(),
                        default: false,
                        #[cfg(windows)]
                        windows_icon: None,
                    })
                } else if mousepad {
                    use super::open_with::Listing;
                    let open_with = self
                        .open_with
                        .as_mut()
                        .ok_or("the platform's applications are not installed")?;
                    let applications = match open_with.listing("Guide.txt", context) {
                        Listing::Looking => return Ok(None),
                        Listing::Unavailable(reason) => return Err(reason),
                        Listing::Found(applications) => applications,
                    };
                    let application = applications
                        .into_iter()
                        .find(|app| app.name.eq_ignore_ascii_case("Mousepad"))
                        .ok_or("the desktop does not offer Mousepad for the editor fixture")?;
                    OpenTarget::Application(application)
                } else {
                    OpenTarget::DefaultApp
                };
                self.open_file_in(entry.id, target, context);
                return Ok(None);
            };
            if self.capture_editor_copy.is_none() {
                if !self.status.starts_with("Opened ") {
                    return Err("editor capture did not complete its system handoff".into());
                }
                self.capture_editor_copy = Some(EditorCaptureCopy::record(
                    copy.path(),
                    &preview.preview.bytes,
                )?);
            }
            Some(preview.preview.bytes.len())
        } else if scene == Scene::OpenFile {
            // Repeated opens must create independent copies that survive until
            // application exit. The capture parent observes both on disk.
            if self.temporary.copies().len() < 2 {
                self.open_file(entry.id, context);
                return Ok(None);
            }
            let copy = &self.temporary.copies()[1];
            if !copy.path().ends_with(scene.entry_name()) || !self.status.starts_with("Opened ") {
                return Err("file-open result does not match the selected fixture entry".into());
            }
            let expected = preview.preview.bytes.as_slice();
            let mut bytes = Vec::new();
            std::fs::File::open(copy.path())
                .and_then(|file| file.take(expected.len() as u64 + 1).read_to_end(&mut bytes))
                .map_err(|error| format!("could not check the opened copy: {error}"))?;
            if bytes != expected {
                return Err("opened copy differs from the CRC-verified preview".into());
            }
            Some(bytes.len())
        } else {
            None
        };
        Ok(Some(ReadyScene::Preview(ReadyPreview {
            snapshot_id: document.snapshot.id.clone(),
            metadata_revision: document.snapshot.metadata_revision.clone(),
            entry_id: entry.id,
            entry_name: entry.name.display.clone(),
            preview_bytes: preview.preview.bytes.len(),
            image_size,
            opened_copy_bytes,
            entry_menu_open,
            entry_menu_native: entry_menu_open && self.native_context_menus,
            entry_menu_items,
            rendered: self.preview_show_image
                && !preview.pdf
                && preview.image.is_none()
                && preview.formatted.is_some(),
        })))
    }

    /// Scenes 82, 86 and 45 start from the empty window and open the
    /// harness's image with the demo archive appended, the first volume of
    /// a set whose second volume is missing, or its cut-off copy of the
    /// demo archive. The scene is ready once the shell presents the alert;
    /// the controller observes it and answers Cancel.
    fn prepare_open_failure_capture(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if self.open_failure.is_none() {
            if self.document.is_some() {
                return Err("the open-failure scene must start from the empty window".into());
            }
            if self.capture_open_failure_requested {
                return Err(format!(
                    "opening {} asked no alert: {}",
                    super::archive_label(fixture),
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            self.capture_open_failure_requested = true;
            self.open(fixture.to_path_buf(), context);
            return Ok(None);
        }
        if !self.open_failure_on_screen() {
            return Ok(None);
        }
        let alert = self
            .open_failure_alert()
            .ok_or("the open-failure alert has no question")?;
        // The next open-failure scene opens its own file.
        self.capture_open_failure_requested = false;
        let missing_data = if let Some(document) = &self.document {
            if document.snapshot.path() != fixture {
                return Err("the alert belongs to a different archive".into());
            }
            Some(
                document
                    .snapshot
                    .missing_source()
                    .ok_or("no missing source")?
                    .files,
            )
        } else {
            None
        };
        Ok(Some(ReadyScene::OpenFailure(ReadyOpenFailure {
            missing_data,
            file_name: super::archive_label(fixture),
            question: alert.question,
            detail: alert.detail,
            actions: alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect(),
            details: alert.details.is_some(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scene 65 follows scene 45, whose alert the harness canceled. It runs
    /// the scan the alert's Scan for Entries runs on the same file, then
    /// shows the Info tab of the inspector.
    fn prepare_scanned_info_capture(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.open_failure.is_some() {
            return Ok(None);
        }
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            if self.capture_scan_requested {
                return Err(format!(
                    "scanning {INCOMPLETE_FIXTURE} opened nothing: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            if self.document.is_some() {
                return Err("the scan scene must start from the empty window".into());
            }
            self.capture_scan_requested = true;
            self.scan_for_entries(fixture.to_path_buf(), context);
            return Ok(None);
        };
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        if self.inspector_tab != 1 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), context);
            return Ok(None);
        }
        let capabilities = document.snapshot.capabilities();
        Ok(Some(ReadyScene::ScannedInfo(ReadyScannedInfo {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(fixture),
            provider: capabilities.provider.clone(),
            format: capabilities.format.id.clone(),
            entries: document.snapshot.entries.len(),
            inspector_tab: self.inspector_tab,
            inspector_visible: self.show_inspector,
            implementation: super::implementation_row(&document).map(|(_, text)| text),
            reasons: super::unavailable_reasons(capabilities),
            dirty: document.edits.is_dirty(),
            damage_warning: self.damage_warning(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    fn prepare_write_limits_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.test_alert_on_screen() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("ZIP Write Limits capture failed: {error}"));
        }
        let fixture = saved_copy.with_file_name(DEMO_FIXTURE);
        let Some(document) = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            self.open(fixture, context);
            return Ok(None);
        };
        if document.edits.is_dirty() || self.view_mode != ViewMode::Outline {
            return Err(
                "ZIP Write Limits must leave the original archive outline unchanged".into(),
            );
        }
        if context.global_style().visuals.dark_mode {
            return Ok(None);
        }
        if self.write_limits_dialog.is_none() {
            self.dispatch_command(WorkspaceCommand::ZipWriteLimits, context);
            return Ok(None);
        }
        let Some(alert) = self.capture_write_limits_alert() else {
            return Ok(None);
        };
        let labels: Vec<_> = alert
            .actions
            .iter()
            .map(|action| action.label.as_ref())
            .collect();
        let expected = [
            crate::new_archive::platform_case("Use Standard"),
            crate::new_archive::platform_case("Use Large Archives"),
        ];
        if alert.question != crate::new_archive::platform_case("ZIP Write Limits")
            || !alert.detail.contains("Active · No Limits")
            || labels != expected
        {
            return Err("ZIP Write Limits capture has the wrong active profile or action".into());
        }
        Ok(Some(ReadyScene::WriteLimits(alert.into())))
    }

    /// Scene 100: macOS Metadata in Archives… over scene 88's TAR, which stays
    /// open and unchanged behind the alert.
    fn prepare_mac_metadata_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        use crate::preferences::mac_metadata_policy_name;
        use arcforge_core::settings::AppleDoublePolicy;

        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!(
                "macOS Metadata in Archives capture failed: {error}"
            ));
        }
        let fixture = saved_copy.with_file_name(rar::TAR_FIXTURE);
        let Some(document) = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == fixture && !document.edits.is_dirty())
        else {
            return Err(
                "macOS Metadata in Archives must open over scene 88's unchanged TAR".into(),
            );
        };
        if context.global_style().visuals.dark_mode {
            return Ok(None);
        }
        if self.mac_metadata_dialog.is_none() {
            self.dispatch_command(WorkspaceCommand::MacMetadata, context);
            return Ok(None);
        }
        let Some(alert) = self.capture_mac_metadata_alert() else {
            return Ok(None);
        };
        let current = AppleDoublePolicy::default();
        let expected: Vec<String> = std::iter::once(current)
            .chain(
                AppleDoublePolicy::AVAILABLE
                    .iter()
                    .copied()
                    .filter(|choice| *choice != current),
            )
            .map(mac_metadata_policy_name)
            .collect();
        let labels: Vec<String> = alert
            .actions
            .iter()
            .map(|action| action.label.to_string())
            .collect();
        if self.apple_double_policy != current
            || alert.question != crate::new_archive::platform_case("macOS Metadata in Archives")
            || !alert.detail.contains(&format!(
                "Active · {} · ",
                mac_metadata_policy_name(current)
            ))
            || labels != expected
        {
            return Err(
                "macOS Metadata in Archives capture has the wrong active choice or actions".into(),
            );
        }
        Ok(Some(ReadyScene::MacMetadata {
            snapshot_id: document.snapshot.id.clone(),
            alert: alert.into(),
        }))
    }

    fn prepare_conversion_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("archive conversion capture failed: {error}"));
        }
        let fixture = saved_copy.with_file_name(DEMO_FIXTURE);
        let Some(document) = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            self.open(fixture, context);
            return Ok(None);
        };
        let destination = saved_copy.with_file_name(CONVERSION_OUTPUT);
        if destination.exists() {
            return Err("conversion capture wrote an archive before approval".into());
        }
        if let Some(alert) = self.capture_conversion_alert() {
            return Ok(Some(ReadyScene::ConversionReview {
                snapshot_id: document.snapshot.id.clone(),
                alert: alert.into(),
            }));
        }
        if !self.conversion.reviewing() && self.can_convert_archive() {
            self.dispatch_command(WorkspaceCommand::ConvertArchive, context);
            if self.native_picker_request.take() != Some(super::NativePickerPurpose::ConvertArchive)
            {
                return Err(
                    "Archive > Convert Archive did not request the destination panel".into(),
                );
            }
            // This scene observes the review. Supply a fixture destination
            // through the normal picker completion and leave the review
            // to the real platform dialog and its external observer.
            self.conversion_destination_picked(Some(destination), None, context);
        }
        Ok(None)
    }

    fn prepare_add_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.test_alert_on_screen() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("Add and Replace capture failed: {error}"));
        }
        let fixture = saved_copy.with_file_name(DEMO_FIXTURE);
        let Some(document) = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            self.open(fixture, context);
            return Ok(None);
        };
        if document.edits.is_dirty() || self.view_mode != ViewMode::Outline {
            return Err("Add and Replace capture must keep the original archive outline".into());
        }
        let rows: Vec<_> = self
            .capture_rows
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        if !rows.iter().any(|path| path == "README.txt") || context.global_style().visuals.dark_mode
        {
            return Ok(None);
        }
        if scene == Scene::AddReview && !self.capture_add_requested {
            if !self.can_add() {
                return Ok(None);
            }
            self.capture_add_requested = true;
            self.add_dropped_inputs(vec![saved_copy.with_file_name(ADD_INPUT)], context);
            return Ok(None);
        }
        let alert = if scene == Scene::AddReview {
            let alert = self
                .capture_add_alert()
                .ok_or("the disk scan did not ask for an Add review")?;
            if !self.add_confirmation_open() {
                return Ok(None);
            }
            Some(alert.into())
        } else {
            if self.add_review.is_some() {
                return Ok(None);
            }
            if scene == Scene::AddCancelled && self.status != self.unchanged_status() {
                return Err("native Cancel did not leave the archive edits unchanged".into());
            }
            None
        };
        Ok(Some(ReadyScene::Add(ReadyAdd {
            archive_name: super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            source_metadata_revision: document.source.metadata_revision.clone(),
            rows,
            alert,
            status: self.status.clone(),
            staged: false,
        })))
    }

    fn prepare_add_picker_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || (scene == Scene::AddStaged && self.add_review.is_some()) {
            return Ok(None);
        }
        let document = self
            .document
            .as_ref()
            .ok_or("Add picker lost the open ZIP")?;
        if document.snapshot.path() != saved_copy.with_file_name(DEMO_FIXTURE)
            || self.view_mode != ViewMode::Outline
            || self.folder.is_some()
        {
            return Err("Add picker did not retain the original ZIP root".into());
        }
        if scene == Scene::AddPicker && document.renamed_count == 1 && document.staged.is_empty() {
            // The preceding expiration scene proves the rename is still
            // staged. Restore the original outline for this separate flow.
            self.edit(super::edits::EditAction::Undo, context);
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("native Add picker or review failed: {error}"));
        }
        let staged = scene == Scene::AddStaged;
        if document.edits.is_dirty() != staged
            || (staged
                && (document.staged.len() != 1
                    || document.staged[0].name.display != ADD_INPUT
                    || !document
                        .edits
                        .files()
                        .added
                        .get(ADD_INPUT)
                        .is_some_and(|input| input.source == saved_copy.with_file_name(ADD_INPUT))))
        {
            return Err("native Add capture did not reach the expected staged state".into());
        }
        let rows: Vec<_> = self
            .capture_rows
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        if !rows.iter().any(|path| path == "README.txt")
            || rows.iter().any(|path| path == ADD_INPUT) != staged
        {
            return Ok(None);
        }
        let mut alert = None;
        match scene {
            Scene::AddPicker => {
                if !self.native_picker_pending() {
                    self.dispatch_command(
                        WorkspaceCommand::AddFiles(arcforge_core::archive::UpdateMode::AddReplace),
                        context,
                    );
                    return Ok(None);
                }
                if !self.native_picker.as_ref().is_some_and(|picker| {
                    matches!(&picker.purpose, NativePickerPurpose::Add(target)
                        if !target.folder_picker && target.destination.is_empty())
                }) {
                    return Ok(None);
                }
            }
            Scene::AddPickedReview => {
                if self.native_picker_pending() {
                    return Ok(None);
                }
                let review = self
                    .capture_add_alert()
                    .ok_or("the native Add picker returned no review")?;
                if !self.add_confirmation_open() {
                    return Ok(None);
                }
                alert = Some(review.into());
            }
            Scene::AddStaged => {
                if !self.toolbar_state().can_save {
                    return Err("native Stage Changes left Save unavailable".into());
                }
            }
            _ => unreachable!("only the Add picker scenes use this capture"),
        }
        let state = ReadyAdd {
            archive_name: super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            source_metadata_revision: document.source.metadata_revision.clone(),
            rows,
            alert,
            status: self.status.clone(),
            staged,
        };
        Ok(Some(if scene == Scene::AddPicker {
            ReadyScene::AddPicker(state)
        } else {
            ReadyScene::Add(state)
        }))
    }

    fn prepare_save_review_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        use super::{edits::EditAction, jobs::SaveDestination};

        let document = self
            .document
            .as_ref()
            .ok_or("Save review lost the open ZIP")?;
        if document.snapshot.path() != saved_copy.with_file_name(DEMO_FIXTURE) {
            return Err("Save review lost the source fixture".into());
        }
        let alert = if scene == Scene::SaveReview {
            if let Some(error) = &self.error {
                return Err(format!("could not show the ZIP Save review: {error}"));
            }
            if let Some(alert) = self.capture_save_review_alert() {
                Some(alert.into())
            } else {
                if self.current.is_some() {
                    return Ok(None);
                }
                if !document.edits.is_dirty() {
                    let entry = document
                        .snapshot
                        .entries
                        .iter()
                        .find(|entry| entry.name.display == "README.txt")
                        .ok_or("the ZIP fixture is missing README.txt")?;
                    let key = super::RowKey::Entry(entry.id);
                    self.edit(
                        EditAction::Rename {
                            key,
                            name: SAVE_REVIEW_RENAMED_ENTRY.into(),
                        },
                        context,
                    );
                } else {
                    if !self.toolbar_state().can_save_as {
                        return Err("Save As is unavailable for the staged rename".into());
                    }
                    self.start_save_with_review_timeout(
                        SaveDestination::Chosen(saved_copy.with_file_name(SAVE_REVIEW_TARGET)),
                        context,
                        Some(std::time::Duration::from_secs(18)),
                    );
                }
                return Ok(None);
            }
        } else {
            // Windows checks focus through the owned HWND after TaskDialog
            // exits. A hosted desktop can keep another application in front.
            if !self.capture_idle()
                || (!cfg!(windows) && context.input(|input| input.viewport().focused != Some(true)))
            {
                return Ok(None);
            }
            if self.error.as_deref() != Some(SAVE_REVIEW_EXPIRED)
                || !self.toolbar_state().can_save_as
            {
                return Err(format!(
                    "Save review did not expire with a retry available: {:?}",
                    self.error
                ));
            }
            None
        };
        if document.renamed_count != 1 || !document.edits.is_dirty() {
            return Err("Save review did not retain the staged rename".into());
        }
        if self.capture_row_center(SAVE_REVIEW_RENAMED_ENTRY).is_none() {
            return Ok(None);
        }
        Ok(Some(ReadyScene::SaveReview(ReadySaveReview {
            archive_name: super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            staged_path: SAVE_REVIEW_RENAMED_ENTRY,
            alert,
            error: self.error.clone(),
            status: self.status.clone(),
        })))
    }

    pub(super) fn prepare_test_capture(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        // The preceding native alert closes before the next test can start.
        if self.current.is_some()
            || self.open_failure.is_some()
            || (!self.capture_test_requested && self.test_alert().is_some())
        {
            return Ok(None);
        }
        let Some(document) = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            if self.capture_test_requested {
                return Err(format!(
                    "{DAMAGED_FIXTURE} did not stay open: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            if self.document.is_none() {
                self.open(fixture.to_path_buf(), context);
            } else {
                self.close(context);
            }
            return Ok(None);
        };
        if !self.capture_test_requested {
            if !self.toolbar_state().can_test {
                return Err(format!("{DAMAGED_FIXTURE} cannot be tested"));
            }
            self.capture_test_requested = true;
            self.dispatch_command(WorkspaceCommand::TestArchive, context);
            return Ok(None);
        }
        // Test Archive runs in the operation queue beside the workspace worker.
        if self.operations.test_of(document).is_some() {
            return Ok(None);
        }
        let Some(alert) = self.test_alert() else {
            // The test runs in the operation queue beside the window (#832),
            // not as the window's job: a slow runner is still testing.
            let testing = self.testing.running.is_some()
                || self
                    .document
                    .as_ref()
                    .is_some_and(|document| self.operations.test_of(document).is_some());
            if testing {
                return Ok(None);
            }
            return Err(format!(
                "testing {DAMAGED_FIXTURE} asked no alert: {}",
                self.error.as_deref().unwrap_or(&self.status)
            ));
        };
        if !self.test_alert_on_screen() {
            return Ok(None);
        }
        Ok(Some(ReadyScene::TestFailure(ReadyTestFailure {
            file_name: super::archive_label(fixture),
            question: alert.question,
            detail: alert.detail,
            actions: alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect(),
            details: alert.details,
            kind: alert_kind(alert.kind),
            dismiss: alert.dismiss.label(),
            status: self.status.clone(),
        })))
    }

    fn prepare_cp850_capture(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let Some(document) = self
            .document
            .clone()
            .filter(|doc| doc.snapshot.path() == fixture)
        else {
            self.open(fixture.to_path_buf(), context);
            return Ok(None);
        };
        let entry = document
            .entry(0)
            .ok_or("CP850 fixture has no legacy entry")?;
        if entry.raw_name_hex != "539b72656e2e747874" {
            return Err("CP850 fixture does not retain the expected original name bytes".into());
        }
        if document.snapshot.policy.archive.encoding != Some(FilenameEncoding::Cp850)
            && !self.filename_review.open
        {
            if entry.name.state != NameState::Provisional || entry.name.display != "S¢ren.txt" {
                return Err("CP850 fixture did not initially use provisional CP437".into());
            }
            self.dispatch_command(WorkspaceCommand::FilenameEncoding, context);
            return Ok(None);
        }
        if document.snapshot.policy.archive.encoding != Some(FilenameEncoding::Cp850) {
            return Ok(None);
        }
        if entry.name.state != NameState::Resolved
            || entry.name.provenance != NameProvenance::UserFallback
            || entry.name.display != "Søren.txt"
            || document.entry(1).is_none_or(|declared| {
                declared.name.provenance != NameProvenance::DeclaredUtf8
                    || declared.name.display != "café.txt"
            })
            || self.has_staged_edits()
        {
            return Err(
                "CP850 did not resolve the legacy name and preserve the declared name".into(),
            );
        }
        if self.selected != Some(entry.id) {
            let row = self
                .rows
                .iter()
                .position(|row| {
                    row.entry
                        .is_some_and(|index| document.snapshot.entries[index].id == entry.id)
                })
                .ok_or("the CP850 result is absent from the contents table")?;
            self.select_row(row, egui::Modifiers::NONE);
            self.preview_selected(context);
            return Ok(None);
        }
        let Some(preview) = &self.preview else {
            self.preview_selected(context);
            return Ok(None);
        };
        if preview.preview.entry_id != entry.id
            || !preview.preview.crc32_verified
            || preview.preview.bytes.as_slice() != b"Legacy filename fixture.\n"
        {
            return Err("the selected CP850 entry lost its verified payload".into());
        }
        Ok(Some(ReadyScene::Encoding(ReadyEncoding {
            snapshot_id: document.snapshot.id.clone(),
            metadata_revision: document.snapshot.metadata_revision.clone(),
            entry_id: entry.id,
            entry_name: entry.name.display.clone(),
            raw_name_hex: entry.raw_name_hex.clone(),
            encoding: FilenameEncoding::Cp850.as_str(),
            encoding_label: FilenameEncoding::Cp850.label(),
            preview_bytes: preview.preview.bytes.len(),
        })))
    }

    fn prepare_listing_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.source_changed {
            return Err("the archive changed during the listing capture".into());
        }
        if self.current.is_some() || self.listing.preparing {
            return Ok(None);
        }
        let document = self
            .document
            .as_ref()
            .ok_or("listing capture lost its document")?;
        if document.snapshot.path() != saved_copy || document.edits.is_dirty() {
            return Err("listing capture requires the completed saved copy".into());
        }
        if scene == Scene::ListingExported {
            if let Some(report) = &self.listing.report {
                let bytes = std::fs::read(saved_copy.with_extension("csv"))
                    .map_err(|error| error.to_string())?;
                if bytes.len() as u64 != report.bytes_written
                    || !bytes.starts_with(b"\"row_type\"")
                    || report.records != 13
                    || report.scope != ListingScope::Archive
                    || report.format != ListingFormat::Csv
                    || report.snapshot_id != document.snapshot.id
                    || self.native_picker_pending()
                {
                    return Err("exported listing does not match its completed report".into());
                }
                return Ok(Some(ReadyScene::Listing {
                    snapshot_id: report.snapshot_id.clone(),
                    scope: report.scope,
                    format: report.format,
                    records: report.records as u64,
                    exported_bytes: Some(report.bytes_written),
                    picker_pending: self.native_picker_pending(),
                    picker_title: self.listing_picker_title(),
                }));
            }
            // The preceding native dialog must finish cancellation before another
            // preparation can start. The pre-picker hook supplies the next path.
            if self.native_picker_pending() {
                return Ok(None);
            }
        }
        if let Some(prepared) = &self.listing.prepared {
            if self.listing.scope != ListingScope::Archive
                || self.listing.format != ListingFormat::Csv
                || prepared.properties.archive.records != 13
                || prepared.document.snapshot.id != document.snapshot.id
            {
                return Err("listing capture prepared an unexpected archive scope".into());
            }
            if scene == Scene::ListingExported {
                return Ok(None);
            }
            if self
                .native_picker
                .as_ref()
                .is_none_or(|picker| picker.purpose != NativePickerPurpose::ExportListing)
            {
                return Ok(None);
            }
            return Ok(Some(ReadyScene::Listing {
                snapshot_id: prepared.document.snapshot.id.clone(),
                scope: self.listing.scope,
                format: self.listing.format,
                records: prepared.properties.archive.records,
                exported_bytes: None,
                picker_pending: self.native_picker_pending(),
                picker_title: self.listing_picker_title(),
            }));
        }
        if !self.native_picker_pending() {
            self.dispatch_command(
                WorkspaceCommand::ExportListing {
                    scope: ListingScope::Archive,
                    format: ListingFormat::Csv,
                },
                context,
            );
        }
        Ok(None)
    }

    fn prepare_filename_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.close_every_form() {
            context.request_repaint();
            return Ok(None);
        }
        let fixture = saved_copy.with_file_name("filename-evidence.zip");
        if self.current.is_some() {
            return Ok(None);
        }
        if self.filename_review.open {
            return Ok(None);
        }
        if !self
            .document
            .as_ref()
            .is_some_and(|document| document.snapshot.path() == fixture)
        {
            self.open(fixture, context);
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("filename evidence scene failed: {error}"));
        }
        if !self.show_inspector || self.selected != Some(0) {
            self.show_inspector = true;
            self.select_row(0, egui::Modifiers::NONE);
            context.request_repaint();
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("filename fixture is not open")?;
        let entry = document
            .entry(0)
            .ok_or("filename fixture has no first entry")?;
        let Some((control, clip)) = self.capture_filename_control else {
            return Ok(None);
        };
        if !clip.contains_rect(control) {
            return Ok(None);
        }
        if scene == Scene::FilenameSelected
            && entry.name.selected_candidate != Some(NameCandidateId::LocalUnicode(0))
        {
            // The application driver supplies real pointer input to this radio.
            return Ok(None);
        }
        let expected = if scene == Scene::FilenameSelected {
            NameState::Resolved
        } else {
            NameState::Conflict
        };
        if entry.name.state != expected
            || entry.name.candidates.len() < 2
            || self.toolbar_state().dirty
        {
            return Err(
                "filename capture did not retain the expected evidence without an edit".into(),
            );
        }
        if scene == Scene::FilenameSelected && entry.name.display != "Local name.txt" {
            return Err("filename capture selected a different representation".into());
        }
        Ok(Some(ReadyScene::Filename(ReadyFilename {
            snapshot_id: document.snapshot.id.clone(),
            metadata_revision: document.snapshot.metadata_revision.clone(),
            entry_id: entry.id,
            entry_name: entry.name.display.clone(),
            name_state: entry.name.state,
            candidate_count: entry.name.candidates.len(),
            selected_candidate: entry
                .name
                .selected_candidate
                .map(|candidate| candidate.to_string()),
            control_visible: clip.contains_rect(control),
        })))
    }

    fn prepare_rename_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.current.is_some() {
            return Ok(None);
        }
        if scene == Scene::RenameEditor && !self.capture_rename_active() {
            if !self.toolbar_state().can_rename {
                return Err("the fixture selection cannot be renamed".into());
            }
            self.dispatch_command(WorkspaceCommand::RenameSelected, context);
            return Ok(None);
        }
        let editor_text = if let Some(editor) = &self.inline_rename {
            if scene == Scene::StagedRename
                || !context.memory(|memory| memory.has_focus(super::rename::editor_id()))
            {
                return Ok(None);
            }
            if editor.text != "Guide.txt" {
                return Err("inline editor does not show the original basename".into());
            }
            Some(editor.text.clone())
        } else {
            None
        };
        let document = self
            .document
            .as_ref()
            .ok_or("rename capture lost its archive")?;
        let entry = self
            .selected
            .and_then(|id| document.entry(id))
            .ok_or("rename capture lost its selection")?;
        let pending = usize::from(scene == Scene::StagedRename);
        if entry.name.display != scene.entry_name()
            || document.renamed_count != pending
            || (editor_text.is_none() && pending == 0)
        {
            return Err("rename capture did not reach the expected editor or staged state".into());
        }
        Ok(Some(ReadyScene::Rename(ReadyRename {
            snapshot_id: document.snapshot.id.clone(),
            entry_id: entry.id,
            entry_name: entry.name.display.clone(),
            editor_text,
            pending_renames: pending,
        })))
    }

    fn prepare_edit_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.source_changed {
            return Err("the archive changed during the edit capture".into());
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("edit capture lost its document")?;
        let copy_open = document.snapshot.path() == saved_copy;
        let dirty = document.edits.is_dirty();
        match scene {
            Scene::StagedDelete if document.edits.removed.is_empty() => {
                let selected = self.selected.and_then(|id| document.entry(id));
                if selected.is_none_or(|entry| entry.name.display != REMOVED_ENTRY)
                    || !self.toolbar_state().can_delete
                {
                    return Err("edit capture could not delete the selected fixture image".into());
                }
                self.dispatch_command(WorkspaceCommand::DeleteSelected, context);
                return Ok(None);
            }
            Scene::DiscardPrompt if self.transition.is_none() => {
                self.dispatch_command(WorkspaceCommand::CloseArchive, context);
                return Ok(None);
            }
            // The native alert is presented by the shell after this frame.
            // The capture controller observes and dismisses it with Cancel.
            Scene::DiscardPrompt if !self.alert_on_screen() => return Ok(None),
            Scene::DiscardPrompt => {}
            #[cfg(target_os = "macos")]
            Scene::SavePanel if self.transition.is_some() => return Ok(None),
            #[cfg(target_os = "macos")]
            Scene::SavePanel if !self.native_picker_pending() => {
                self.dispatch_command(WorkspaceCommand::SaveAs, context);
                return Ok(None);
            }
            Scene::SaveCollision if self.transition.is_some() || self.native_picker_pending() => {
                return Ok(None);
            }
            Scene::SaveCollision if self.error.is_none() => {
                // A new-file save refuses a name that exists when it starts; the
                // Save panel itself confirms names that already existed.
                self.start_save(
                    super::jobs::SaveDestination::NewFile(document.snapshot.path().to_path_buf()),
                    context,
                );
                return Ok(None);
            }
            Scene::SavedCopy if !copy_open => {
                if self
                    .error
                    .as_deref()
                    .is_none_or(|error| !error.contains("already exists"))
                {
                    return Err(
                        "native edit capture did not observe the expected destination conflict"
                            .into(),
                    );
                }
                self.start_save_as(saved_copy.to_owned(), context);
                return Ok(None);
            }
            _ => {}
        }
        let image_still_visible =
            document.snapshot.entries.iter().any(|entry| {
                entry.name.display == REMOVED_ENTRY && document.entry(entry.id).is_some()
            });
        if image_still_visible
            || (copy_open == dirty)
            || (!copy_open && document.edits.removed.len() != 1)
            || document.renamed_count != usize::from(!copy_open)
            || !document
                .snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display == RENAMED_ENTRY)
        {
            return Err("edit capture does not show the intended rename and deletion".into());
        }
        if (scene == Scene::SaveCollision)
            != self
                .error
                .as_deref()
                .is_some_and(|error| error.contains("already exists"))
        {
            return Err("edit capture did not reach the expected save outcome".into());
        }
        Ok(Some(ReadyScene::Editing(ReadyEdit {
            snapshot_id: document.snapshot.id.clone(),
            source_metadata_revision: document.source.metadata_revision.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            visible_entry_count: document.totals.entries,
            pending_deletions: document.edits.removed.len(),
            pending_renames: document.renamed_count,
            discard_prompt: self.alert_pending(),
            picker_pending: self.native_picker_pending(),
            error: self.error.clone(),
            status: self.status.clone(),
            source_changed: self.source_changed,
        })))
    }

    /// Open the original demo fixture and show a draft archive comment in
    /// the inspector, with nothing selected.
    fn prepare_comment_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        let target = saved_copy.with_file_name(DEMO_FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == target)
        else {
            // The previous scene ends in a source conflict, so only an error
            // from opening the fixture stops this one.
            if let Some(error) = &self.error {
                return Err(format!(
                    "{}: could not open the demo fixture: {error}",
                    Scene::ArchiveComment.name()
                ));
            }
            if self.transition.is_some() {
                return Err("comment capture found an unexpected prompt".into());
            }
            self.open(target.clone(), context);
            // The previous scene leaves a staged deletion: Don't Save,
            // before the shell presents the alert.
            if self.transition.as_ref().is_some_and(|pending| {
                pending.transition == Transition::Open(target) && pending.prompt().is_some()
            }) {
                self.answer_transition(Decision::Proceed, context);
            }
            return Ok(None);
        };
        let Some(draft) = &self.comment_draft else {
            self.comment_draft = Some(super::comment::CommentDraft::new(
                self.generation,
                COMMENT_DRAFT.into(),
            ));
            return Ok(None);
        };
        // Wait until the editor scrolled Cancel and Save into view and the
        // next pass applied the scroll.
        if draft
            .revealed_at()
            .is_none_or(|pass| context.cumulative_pass_nr() <= pass + 1)
        {
            context.request_repaint();
            return Ok(None);
        }
        Ok(Some(ReadyScene::Comment(ReadyComment {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            draft: self
                .comment_draft
                .as_ref()
                .map(|draft| draft.text().to_owned())
                .unwrap_or_default(),
            editor_enabled: self.toolbar_state().can_edit_comment,
            selection_count: self.selection_count(),
            dirty: document.edits.is_dirty(),
            error: self.error.clone(),
        })))
    }

    /// Save over a copy of the demo archive, then show the conflict when
    /// another application rewrites that file before the next Save.
    fn prepare_in_place_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        let target = saved_copy.with_file_name(IN_PLACE_FIXTURE);
        let document = match self.document.clone() {
            Some(document) if document.snapshot.path() == target => document,
            _ => {
                if self.error.is_some() || self.source_changed {
                    return Err(format!(
                        "{}: could not open the in-place fixture: {:?}",
                        scene.name(),
                        self.error
                    ));
                }
                if self.transition.is_some() {
                    return Err("in-place capture found an unexpected prompt".into());
                }
                self.open(target.clone(), context);
                // Leaving the previous scene's staged edits: Don't Save, before
                // the shell presents the alert.
                if self.transition.as_ref().is_some_and(|pending| {
                    pending.transition == Transition::Open(target) && pending.prompt().is_some()
                }) {
                    self.answer_transition(Decision::Proceed, context);
                }
                return Ok(None);
            }
        };
        let contains = |name: &str| {
            document
                .snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display == name && document.entry(entry.id).is_some())
        };
        let in_snapshot = |name: &str| {
            document
                .snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display == name)
        };
        let dirty = document.edits.is_dirty();
        match scene {
            Scene::SavedInPlace if in_snapshot(REMOVED_ENTRY) => {
                if self.error.is_some() || self.source_changed {
                    return Err(format!("in-place save failed: {:?}", self.error));
                }
                if !dirty {
                    if self.select_capture_entry(&document, REMOVED_ENTRY, context)? {
                        self.dispatch_command(WorkspaceCommand::DeleteSelected, context);
                    }
                } else if contains(REMOVED_ENTRY) || document.edits.removed.len() != 1 {
                    return Err("in-place capture staged an unexpected edit".into());
                } else if !self.toolbar_state().can_save {
                    return Err("Save is unavailable for the classic ZIP fixture".into());
                } else {
                    self.dispatch_command(WorkspaceCommand::Save, context);
                    if self.native_picker_request.is_some() {
                        return Err("Save asked for a destination instead of replacing".into());
                    }
                }
                return Ok(None);
            }
            Scene::SavedInPlace => {
                if dirty
                    || self.source_changed
                    || self.error.is_some()
                    || !self.status.starts_with("Saved ")
                {
                    return Err("in-place save did not finish with a clean document".into());
                }
            }
            Scene::SourceChanged if !self.source_changed => {
                if self.error.is_some() || in_snapshot(REMOVED_ENTRY) {
                    return Err("source conflict capture did not start from the saved file".into());
                }
                if !dirty {
                    if self.select_capture_entry(&document, ORIGINAL_ENTRY, context)? {
                        self.dispatch_command(WorkspaceCommand::DeleteSelected, context);
                    }
                    return Ok(None);
                }
                // Another application rewrites the file after ArcForge opened it.
                let original = saved_copy.with_file_name(DEMO_FIXTURE);
                std::fs::copy(&original, &target)
                    .map_err(|error| format!("could not simulate the external change: {error}"))?;
                self.dispatch_command(WorkspaceCommand::Save, context);
                return Ok(None);
            }
            Scene::SourceChanged => {
                if !dirty || document.edits.removed.len() != 1 || contains(ORIGINAL_ENTRY) {
                    return Err("the source conflict discarded the staged deletion".into());
                }
                if self.toolbar_state().can_save || !self.toolbar_state().can_reopen {
                    return Err(
                        "the source conflict left Save enabled or Reopen unavailable".into(),
                    );
                }
            }
            _ => return Err("unexpected in-place capture scene".into()),
        }
        Ok(Some(ReadyScene::Editing(ReadyEdit {
            snapshot_id: document.snapshot.id.clone(),
            source_metadata_revision: document.source.metadata_revision.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            visible_entry_count: document.totals.entries,
            pending_deletions: document.edits.removed.len(),
            pending_renames: document.renamed_count,
            discard_prompt: self.alert_pending(),
            picker_pending: self.native_picker_pending(),
            error: self.error.clone(),
            status: self.status.clone(),
            source_changed: self.source_changed,
        })))
    }

    /// Scene 32 waits for a real pointer drag of `MOVED_ENTRY` that rests on
    /// the collapsed `MOVE_TARGET` until it springs open, with the folder and
    /// its rows outlined; the harness sends the pointer events. Scene 33 waits for
    /// the staged move after the harness releases the button, then shows the
    /// moved entry selected inside its new folder.
    fn prepare_move_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("move capture lost its archive")?;
        if super::archive_label(document.snapshot.path()) != DEMO_FIXTURE {
            return Err("move capture expected the demo fixture".into());
        }
        let moved = format!("{MOVE_TARGET}/{MOVED_ENTRY}");
        let target_folder = format!("{MOVE_TARGET}/");
        let (dragged, drop_target, moved_entry) = if scene == Scene::MoveDrag {
            // The comment scene leaves a draft; start from the stored comment.
            if self.comment_draft.take().is_some() {
                context.request_repaint();
                return Ok(None);
            }
            if document.edits.is_dirty() {
                return Err("move capture expected no staged edits".into());
            }
            let Some(payload) = egui::DragAndDrop::payload::<super::moving::MovePayload>(context)
            else {
                return Ok(None);
            };
            if self.capture_drop_target.as_deref() != Some(MOVE_TARGET) {
                return Ok(None);
            }
            // The folder opens after the spring-loading delay; until then
            // only its row is outlined.
            if !self.expanded_folders.contains(&target_folder)
                || !self
                    .capture_drop_group
                    .iter()
                    .any(|row| row.starts_with(&target_folder) && *row != target_folder)
            {
                context.request_repaint();
                return Ok(None);
            }
            (payload.len(), self.capture_drop_target.clone(), None)
        } else {
            if egui::DragAndDrop::has_any_payload(context) {
                return Ok(None);
            }
            if !document
                .snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display == moved)
            {
                return Err(format!("{}: the drop did not stage {moved}", scene.name()));
            }
            // The dragged row keeps its selection and identity through the
            // move, so it may be selected but hidden in a collapsed folder.
            let selected = self
                .selected
                .and_then(|id| document.entry(id))
                .is_some_and(|entry| entry.name.display == moved);
            let listed = self.rows.iter().any(|row| {
                row.entry
                    .is_some_and(|index| document.snapshot.entries[index].name.display == moved)
            });
            if !selected || !listed {
                self.select_capture_entry(&document, &moved, context)?;
                return Ok(None);
            }
            if !self.capture_rows.iter().any(|(row, _)| *row == moved) {
                return Ok(None);
            }
            (0, None, Some(moved))
        };
        Ok(Some(ReadyScene::Move(ReadyMove {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            dragged,
            drop_target_expanded: drop_target.is_some()
                && self.expanded_folders.contains(&target_folder),
            drop_group: if drop_target.is_some() {
                self.capture_drop_group.clone()
            } else {
                Vec::new()
            },
            drop_target,
            moved_entry,
            pending_renames: document.renamed_count,
            dirty: document.edits.is_dirty(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scene 34 continues from the staged move: it selects the
    /// `MOVE_TARGET` folder row, runs New Folder and waits until the new row
    /// is drawn with its name editor focused.
    fn prepare_new_folder_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", Scene::NewFolder.name()));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("new folder capture lost its archive")?;
        let parent = format!("{MOVE_TARGET}/");
        let Some(folder) = document
            .edits
            .new_folders()
            .first()
            .map(|folder| folder.to_string())
        else {
            if self.created_folder.is_some() {
                return Ok(None);
            }
            let key = super::RowKey::Folder(parent.clone());
            if self.selected_folders.iter().ne([&parent]) {
                let index = self
                    .rows
                    .iter()
                    .position(|row| super::row_key(&document, *row) == key)
                    .ok_or("new folder capture cannot find the Documents row")?;
                self.select_row(index, egui::Modifiers::NONE);
                return Ok(None);
            }
            if !self.toolbar_state().can_new_folder {
                return Err("new folder capture: New Folder is unavailable".into());
            }
            self.dispatch_command(WorkspaceCommand::NewFolder, context);
            return Ok(None);
        };
        if !folder.starts_with(&parent) {
            return Err(format!(
                "new folder capture staged {folder} outside {parent}"
            ));
        }
        let Some(editor) = &self.inline_rename else {
            return Ok(None);
        };
        if editor.key != super::RowKey::Folder(folder.clone())
            || !context.memory(|memory| memory.has_focus(super::rename::editor_id()))
            || !self.capture_rows.iter().any(|(row, _)| *row == folder)
        {
            return Ok(None);
        }
        Ok(Some(ReadyScene::NewFolder(ReadyNewFolder {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            folder,
            editor_text: editor.text.clone(),
            new_folders: document.edits.new_folders().len(),
            pending_renames: document.renamed_count,
            dirty: document.edits.is_dirty(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scene 37 continues from 36: it cancels the conflict list, copies the
    /// moved README, selects `MOVE_TARGET` and pastes, which stages
    /// "README copy.txt" (or the platform's copy name) next to the original
    /// and selects it.
    pub(super) fn prepare_copies_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", Scene::StagedCopies.name()));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        if self.extraction.open {
            self.close_extraction_sheet();
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("copy capture lost its archive")?;
        let copies: Vec<String> = document
            .edits
            .files()
            .copied
            .keys()
            .map(|path| path.to_string())
            .collect();
        if copies.is_empty() {
            // The window integration returns clipboard content in a later frame.
            // A capture scene submits one Paste and waits for its result.
            if self.capture_copies_paste_requested {
                return Ok(None);
            }
            let (path, key) = if self.has_clipboard_items() {
                let folder = format!("{MOVE_TARGET}/");
                (folder.clone(), super::RowKey::Folder(folder))
            } else {
                let folder = format!("{MOVE_TARGET}/");
                if !self.expanded_folders.contains(&folder) {
                    self.toggle_folder(folder, context);
                    return Ok(None);
                }
                let moved = format!("{MOVE_TARGET}/{MOVED_ENTRY}");
                let row = self
                    .rows
                    .iter()
                    .find(|row| super::row_full_path(&document, **row) == moved)
                    .ok_or("copy capture cannot find the moved README row")?;
                (moved, super::row_key(&document, *row))
            };
            if !self.row_selected(&key) || self.selection_count() != 1 {
                let index = self
                    .rows
                    .iter()
                    .position(|row| super::row_key(&document, *row) == key)
                    .ok_or_else(|| format!("copy capture cannot find {path}"))?;
                self.select_row(index, egui::Modifiers::NONE);
                return Ok(None);
            }
            if self.has_clipboard_items() {
                self.capture_copies_paste_requested = true;
                self.dispatch_command(WorkspaceCommand::Paste, context);
            } else if self.toolbar_state().can_copy {
                self.dispatch_command(WorkspaceCommand::Copy, context);
            } else {
                return Err("copy capture: Copy is unavailable".into());
            }
            return Ok(None);
        }
        let marked_rows: Vec<String> = self
            .capture_rows
            .iter()
            .filter(|(path, _)| copies.contains(path))
            .map(|(path, _)| path.clone())
            .collect();
        if marked_rows.len() != copies.len() {
            return Ok(None);
        }
        Ok(Some(ReadyScene::Copies(ReadyCopies {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            copies,
            selected: self.selected_staged.iter().cloned().collect(),
            marked_rows,
            dirty: document.edits.is_dirty(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scene 38 continues from 37 and turns on View > Only Staged Changes:
    /// the list keeps the moved README, its copy, the new folder and the
    /// folder that holds them, each changed row with its marker.
    pub(super) fn prepare_staged_changes_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", Scene::StagedChanges.name()));
        }
        // Scene 42 is captured while the alert of a pending close is on
        // screen; any other pending transition is still settling.
        if self.current.is_some() || (self.transition.is_some() && !self.alert_on_screen()) {
            return Ok(None);
        }
        if !self.applied_show_changes {
            if !self.show_changes {
                if !self.toolbar_state().can_show_changes {
                    return Err("staged-changes capture: the filter is unavailable".into());
                }
                self.dispatch_command(WorkspaceCommand::ToggleStagedChanges, context);
            }
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("staged-changes capture lost its archive")?;
        let rows: Vec<ReadyChangeRow> = self
            .rows
            .iter()
            .map(|row| {
                let mark = super::row_mark(&document, *row, self.row_collapsed(&document, *row));
                ReadyChangeRow {
                    path: super::row_full_path(&document, *row),
                    mark: mark.as_ref().map_or("", |mark| mark.kind.name()),
                    text: mark.map(|mark| mark.text).unwrap_or_default(),
                }
            })
            .collect();
        // Wait until the filtered rows are drawn.
        if self.capture_rows.len() != rows.len()
            || self
                .capture_rows
                .iter()
                .zip(&rows)
                .any(|((drawn, _), row)| *drawn != row.path)
        {
            return Ok(None);
        }
        let selected_path = match self.capture_selected_paths().as_slice() {
            [path] => Some(path.clone()),
            _ => None,
        };
        let previewed = self.preview.as_ref().is_some_and(|preview| {
            Some(preview.preview.entry_id) == self.selected
                && preview.preview.crc32_verified
                && preview.text_rows.is_some()
        });
        Ok(Some(ReadyScene::StagedChanges(ReadyStagedChanges {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            showing_changes: self.toolbar_state().showing_changes,
            rows,
            dirty: document.edits.is_dirty(),
            selected_path,
            previewed,
            discard_prompt: self.alert_pending(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scenes 41 and 42 show the state of scene 38 in the dark appearance,
    /// chosen as from View > Appearance but not saved. Scene 41 selects the
    /// moved README and previews it; scene 42 closes the archive, so the
    /// shell asks about the staged changes and the observer cancels.
    fn prepare_dark_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.appearance != Appearance::Dark {
            self.show_appearance(Appearance::Dark, context);
            return Ok(None);
        }
        if !context.global_style().visuals.dark_mode || self.current.is_some() {
            return Ok(None);
        }
        match scene {
            Scene::DarkStagedChanges => {
                let moved = format!("{MOVE_TARGET}/{MOVED_ENTRY}");
                if self.capture_selected_paths() != [moved.clone()] {
                    if !self.capture_select_row_path(&moved) {
                        return Err(format!("{}: {moved} is not listed", scene.name()));
                    }
                    self.preview_selected(context);
                    return Ok(None);
                }
                if self.preview.is_none() {
                    self.preview_selected(context);
                    return Ok(None);
                }
                if !self.preview.as_ref().is_some_and(|preview| {
                    Some(preview.preview.entry_id) == self.selected && preview.text_rows.is_some()
                }) {
                    return Ok(None);
                }
            }
            Scene::DarkDiscardPrompt => {
                if self.transition.is_none() {
                    self.dispatch_command(WorkspaceCommand::CloseArchive, context);
                    return Ok(None);
                }
                // The shell presents the alert after this frame; the
                // capture controller observes it and cancels.
                if !self.alert_on_screen() {
                    return Ok(None);
                }
            }
            // The controller right-clicks the moved file once scene 42's
            // alert is cancelled; see capture_dark_menu_position.
            Scene::DarkRowMenu => return self.prepare_context_menu_capture(scene, context),
            _ => unreachable!("only the dark scenes come here"),
        }
        self.prepare_staged_changes_capture(context)
    }

    /// The AppKit observer chooses Keep Both through the native popup.
    #[cfg(target_os = "macos")]
    pub fn capture_extraction_conflict_row(&self) -> Option<usize> {
        let super::ExtractionState::Conflicts(conflicts) = &self.extraction.state else {
            return None;
        };
        if !self.native_extraction_conflicts_attached || conflicts.has_choices() {
            return None;
        }
        let moved = format!("{MOVE_TARGET}/{MOVED_ENTRY}");
        (0..conflicts.rows.len()).find(|&row| conflicts.item(row).path == moved)
    }

    /// Scenes 35 and 36 continue from New Folder. Scene 35 ends the name
    /// editor, selects `MOVE_TARGET` and opens the extraction sheet for a
    /// folder next to the fixture that already holds two of its files, so the
    /// sheet proposes extracting directly into it. Scene 36 starts the
    /// extraction, which stops at those files and lists them, and chooses
    /// Keep Both for one of them. Nothing is written in either scene.
    fn prepare_extraction_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        use super::{ExtractionScope, ExtractionState};
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("extraction capture lost its archive")?;
        let folder = extraction_capture_folder(document.source.path())?;
        if matches!(scene, Scene::ExtractSimple | Scene::ExtractOptions) {
            if !self.extraction.open && self.inline_rename.is_some() {
                self.finish_inline_rename(context, false);
                return Ok(None);
            }
            if !self.earlier_extraction_forms(&folder, context)? {
                return Ok(None);
            }
            if !self.extraction.open {
                let parent = format!("{MOVE_TARGET}/");
                if self.selected_folders.iter().ne([&parent]) || !self.selected_entries.is_empty() {
                    let key = super::RowKey::Folder(parent.clone());
                    let index = self
                        .rows
                        .iter()
                        .position(|row| super::row_key(&document, *row) == key)
                        .ok_or("extraction capture cannot find the Documents row")?;
                    self.select_row(index, egui::Modifiers::NONE);
                    return Ok(None);
                }
                self.review_extraction_parent(ExtractionScope::Selected, folder, false);
                return Ok(None);
            }
            if scene == Scene::ExtractOptions && !self.extraction.expanded {
                self.extraction.expanded = true;
                return Ok(None);
            }
            if !matches!(self.extraction.state, ExtractionState::Editing) {
                return Err("extraction capture: the sheet left its options".into());
            }
        } else {
            match &mut self.extraction.state {
                ExtractionState::Editing
                    if !self.native_extraction_form_attached && !self.extraction.recheck =>
                {
                    self.start_extraction(context);
                    self.answer_extraction_metadata(super::NativeAlertAnswer::Action(0), context);
                    return Ok(None);
                }
                ExtractionState::Editing | ExtractionState::Running { .. } => return Ok(None),
                ExtractionState::Conflicts(conflicts) if !conflicts.has_choices() => {
                    if self.native_extraction_conflicts_attached {
                        return Ok(None);
                    }
                    let moved = format!("{MOVE_TARGET}/{MOVED_ENTRY}");
                    let row = (0..conflicts.rows.len())
                        .find(|row| conflicts.item(*row).path == moved)
                        .ok_or("extraction capture: README.txt is not listed")?;
                    conflicts.set(row, arcforge_core::archive::ConflictChoice::KeepBoth);
                    return Ok(None);
                }
                ExtractionState::Conflicts(_) => {}
                ExtractionState::Finished(_) | ExtractionState::Interrupted(_) => {
                    return Err("extraction capture finished instead of listing conflicts".into());
                }
            }
        }
        let native_sheet = (matches!(scene, Scene::ExtractSimple | Scene::ExtractOptions)
            && self.native_extraction_form_attached)
            || (scene == Scene::ExtractConflicts && self.native_extraction_conflicts_attached);
        if !native_sheet && !self.extraction_sheet_settled(context) {
            return Ok(None);
        }
        let (state, conflicts, chosen) = match &self.extraction.state {
            ExtractionState::Conflicts(list) => {
                let mut conflicts: Vec<String> = (0..list.rows.len())
                    .map(|row| list.item(row).path.clone())
                    .collect();
                conflicts.sort();
                let chosen = list
                    .selected_choices()
                    .into_iter()
                    .map(|(path, choice)| format!("{path}={}", choice.name()))
                    .collect();
                ("conflicts", conflicts, chosen)
            }
            _ => ("editing", Vec::new(), Vec::new()),
        };
        let defaults = &self.extraction_defaults;
        Ok(Some(ReadyScene::Extraction(ReadyExtraction {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: super::archive_label(document.snapshot.path()),
            selected_folders: self.selected_folders.iter().cloned().collect(),
            placement: match self.extraction.placement {
                super::Placement::ExistingDirectory => "existing_directory",
                super::Placement::NewDirectory => "new_directory",
            },
            destination: super::extract_into::folder_name(&self.extraction.parent()),
            folder_name: self.extraction.name_input.clone(),
            top_level: match &self.extraction.top_level {
                super::extract_into::TopLevel::One { name, .. } => Some(name.clone()),
                _ => None,
            },
            files: defaults.files.name(),
            folders: defaults.folders.name(),
            state,
            conflicts,
            chosen,
            expanded: self.extraction.expanded,
            nothing_written: extraction_capture_untouched(&self.extraction.parent()),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    fn extraction_sheet_settled(&self, context: &egui::Context) -> bool {
        let sheet = egui::Id::unique("extraction_sheet");
        let visible_since =
            egui::AreaState::load(context, sheet).and_then(|area| area.last_became_visible_at);
        let now = context.input(|input| input.time);
        let settled = context.memory(|memory| memory.area_rect(sheet).is_some())
            && visible_since
                .is_some_and(|time| now - time >= f64::from(context.global_style().animation_time));
        if !settled {
            context.request_repaint();
        }
        settled
    }

    /// Select `name` in the Outline rows. `false` means its folders were
    /// expanded and the rows are being rebuilt; try again on a later frame.
    fn select_capture_entry(
        &mut self,
        document: &super::jobs::PreparedDocument,
        name: &str,
        context: &egui::Context,
    ) -> Result<bool, String> {
        let mut expanded = false;
        for (offset, character) in name.char_indices() {
            if character == '/' {
                expanded |= self.expanded_folders.insert(name[..=offset].to_owned());
            }
        }
        if expanded {
            self.filter(context);
            return Ok(false);
        }
        let row = self
            .rows
            .iter()
            .position(|row| {
                row.entry
                    .is_some_and(|index| document.snapshot.entries[index].name.display == name)
            })
            .ok_or_else(|| format!("{name} is not visible in the contents table"))?;
        self.select_row(row, egui::Modifiers::NONE);
        Ok(true)
    }
}

/// Files the extraction scenes put in the chosen folder before extracting
/// `MOVE_TARGET` into it, as older copies of two of its files.
const EXTRACTION_CAPTURE_FILES: [(&str, &[u8]); 2] = [
    ("Documents/README.txt", b"An older copy of the README\n"),
    (
        "Documents/Release-notes.md",
        b"# Release notes\n\nAn earlier draft.\n",
    ),
];

/// The folder next to the capture fixtures that the extraction scenes
/// extract into, created with `EXTRACTION_CAPTURE_FILES` on first use.
pub(crate) fn extraction_capture_folder(archive: &Path) -> Result<std::path::PathBuf, String> {
    let folder = extraction_capture_path(archive)?;
    if !folder.exists() {
        for (path, contents) in EXTRACTION_CAPTURE_FILES {
            let file = folder.join(path);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::write(&file, contents).map_err(|error| error.to_string())?;
        }
    }
    Ok(folder)
}

fn extraction_capture_path(archive: &Path) -> Result<std::path::PathBuf, String> {
    Ok(archive
        .parent()
        .ok_or("extraction capture: the fixture has no folder")?
        .join("extract-into")
        .join("Projects"))
}

/// Whether `folder` holds exactly `EXTRACTION_CAPTURE_FILES` and their
/// folder, unchanged.
fn extraction_capture_untouched(folder: &Path) -> bool {
    let listed = |path: &Path| -> Option<Vec<String>> {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .ok()?
            .map(|entry| {
                entry
                    .ok()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
            })
            .collect::<Option<_>>()?;
        names.sort();
        Some(names)
    };
    listed(folder).is_some_and(|names| names == ["Documents"])
        && listed(&folder.join("Documents"))
            .is_some_and(|names| names == ["README.txt", "Release-notes.md"])
        && EXTRACTION_CAPTURE_FILES.iter().all(|(path, contents)| {
            std::fs::read(folder.join(path)).is_ok_and(|read| read == *contents)
        })
}

/// The index of the Open With submenu in a row menu.
fn open_with_index(menu: &super::ContextMenu) -> Option<usize> {
    menu.entries
        .iter()
        .position(|entry| matches!(entry, super::MenuEntry::Submenu { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_row_capture_waits_for_icons_in_its_comparison_region() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_native_file_icon_resolver(&context, |_, _| None);
        let row = |top| egui::Rect::from_min_size(egui::pos2(0.0, top), egui::vec2(180.0, 20.0));
        let folder = row(0.0);
        let guide = row(20.0);
        let later = row(40.0);
        workspace.capture_rows = vec![
            ("Documents".into(), folder),
            (ORIGINAL_ENTRY.into(), guide),
            ("Photos".into(), later),
        ];
        workspace.list_rect = Some(folder.union(later));
        workspace
            .capture_icon_rows
            .push((ORIGINAL_ENTRY.into(), guide, true));
        assert!(workspace.capture_preview_rows().is_none());

        // A completed lookup with no native artwork uses a stable fallback.
        workspace
            .capture_icon_rows
            .push(("Documents".into(), folder, false));
        assert_eq!(workspace.capture_preview_rows(), Some(folder.union(guide)));
    }
}
