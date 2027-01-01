//! Audited AppKit ABI/target-action boundary. See ../README.md.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAboutPanelOptionCredits, NSAlertFirstButtonReturn, NSAppearanceCustomization, NSApplication,
    NSAutoresizingMaskOptions, NSBezelStyle, NSButton, NSCellImagePosition, NSColor, NSColorSpace,
    NSCompositingOperation, NSControl, NSControlSize, NSControlStateValueOn,
    NSControlTextEditingDelegate, NSEvent, NSEventMask, NSEventModifierFlags, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSImage, NSLayoutAttribute,
    NSLayoutConstraint, NSMenu, NSMenuDelegate, NSMenuItem, NSMenuItemValidation,
    NSMenuToolbarItem, NSModalResponseCancel, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSPopUpButton, NSRectFillUsingOperation, NSScrollView,
    NSSearchField, NSSearchFieldDelegate, NSSearchToolbarItem, NSSplitView, NSSplitViewController,
    NSTableColumn, NSTableView, NSTableViewDataSource, NSTableViewDelegate, NSTextAlignment,
    NSTextField, NSTextFieldDelegate, NSTextView, NSTitlebarAccessoryViewController,
    NSTitlebarSeparatorStyle, NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode,
    NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem, NSToolbarItemGroup,
    NSToolbarItemGroupControlRepresentation, NSToolbarItemGroupSelectionMode,
    NSToolbarItemIdentifier, NSToolbarItemVisibilityPriorityHigh,
    NSToolbarSidebarTrackingSeparatorItemIdentifier, NSToolbarSpaceItemIdentifier,
    NSToolbarToggleSidebarItemIdentifier, NSView, NSWindow, NSWindowDidBecomeKeyNotification,
    NSWindowOrderingMode, NSWindowStyleMask, NSWindowTitleVisibility, NSWindowToolbarStyle,
    NSWorkspace,
};
#[cfg(feature = "native-capture")]
use objc2_app_kit::{NSEventType, NSOpenPanel, NSSavePanel};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedString, NSDate, NSDictionary, NSError, NSNotification,
    NSNotificationCenter, NSOSStatusErrorDomain, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(feature = "native-capture")]
use crate::{AlertSheetInfo, FilePanelInfo};
use crate::{
    Appearance, AttachError, Command, Edition, ExtractionForm, FilenameReviewAction,
    FilenameReviewForm, HelpItem, InputReview, MenuItem, MoveItem, State, WorkspaceControl,
};

mod access_panel;
mod alert;
mod bookmark;
mod cli_tool;
mod extraction_conflicts;
mod extraction_form;
mod extraction_progress;
mod file_icons;
mod filename_review;
mod form;
mod image_io;
mod notification;
pub(crate) mod open_documents;
pub(crate) mod open_files;
mod open_path;
mod outbound_drag;
mod password;
mod report;
pub use report::{copy_hex_if_current, copy_support_report, pasteboard_revision};
mod spotlight;
pub use image_io::decode_preview_thumbnail;
mod quick_look;
pub use quick_look::{EmbeddedQuickLook, LoadStep, LoadWatch, permits_pdf_preview};
pub(crate) mod quit_event;
mod save_panel;
mod sidebar_surface;
pub use access_panel::ask_access;
pub use alert::show_alert;
pub use bookmark::{ScopedAccess, create_bookmark, start_bookmark};
pub use file_icons::{
    disclosure_icons, file_path_icon, file_type_icon, folder_with_subfolders_icon,
    generic_file_icon,
};
pub use form::FormWindow;
pub use notification::{notifications_unavailable, notify};
pub use outbound_drag::{ArchiveDrag, FilePromise, PromiseDelivery};
pub use password::ask_password;
pub use save_panel::{copy_panel, save_panel};

#[cfg(feature = "native-capture")]
#[derive(Clone, Copy, Debug)]
pub enum PaneCaptureInput {
    FavoritesMenu,
    FavoritesShortcut,
    FavoritesToolbar,
    InspectorToolbar,
}

/// Whether macOS requests stronger outlines and text in the current theme.
pub fn increase_contrast() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast()
}

/// Whether the macOS accessibility setting requests less on-screen motion.
pub fn reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Dismiss marked text in the content view that owned the ended editor.
pub fn discard_marked_text<W: HasWindowHandle + ?Sized>(window: &W) {
    let Some(_main_thread) = MainThreadMarker::new() else {
        return;
    };
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: An AppKit window handle borrows its NSView. The handle still
    // lives, and the input context is accessed only on the main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    if view.respondsToSelector(sel!(hasMarkedText)) && view.respondsToSelector(sel!(unmarkText)) {
        // SAFETY: The view advertises the NSTextInputClient selectors with
        // their AppKit signatures. Unmarking clears the client's own range.
        let marked: bool = unsafe { msg_send![view, hasMarkedText] };
        if marked {
            let _: () = unsafe { msg_send![view, unmarkText] };
            return;
        }
    }
    if let Some(context) = view.inputContext() {
        context.discardMarkedText();
    }
}

/// The height in points of a titled window's title bar on this release,
/// from AppKit's frame metrics. A full-size content view lies under it, so
/// a drawn menu bar starts below it (#664). It needs no window, which a
/// failed shell attach may not have found.
pub fn title_bar_height() -> Option<f64> {
    use objc2_app_kit::{NSWindow, NSWindowStyleMask};
    let mtm = MainThreadMarker::new()?;
    let content = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 300.0));
    let frame =
        NSWindow::frameRectForContentRect_styleMask(content, NSWindowStyleMask::Titled, mtm);
    Some(frame.size.height - content.size.height).filter(|height| *height > 0.0)
}

/// Whether this macOS release supports ArcForge's native AppKit workspace.
pub fn supports_native_shell() -> bool {
    objc2::available!(macos = 11.0)
}

/// Whether AppKit reserves space for persistent scrollbars in this session.
pub fn persistent_scrollbars() -> bool {
    use objc2_app_kit::{NSScroller, NSScrollerStyle};
    MainThreadMarker::new()
        .is_some_and(|mtm| NSScroller::preferredScrollerStyle(mtm) == NSScrollerStyle::Legacy)
}

fn view_tree_contains(view: &NSView, target: *const std::ffi::c_void) -> bool {
    if std::ptr::from_ref(view).cast::<std::ffi::c_void>() == target {
        return true;
    }
    view.subviews()
        .iter()
        .any(|child| view_tree_contains(&child, target))
}

fn window_owns_view(window: &NSWindow, target: *const std::ffi::c_void) -> bool {
    window
        .contentView()
        .is_some_and(|view| view_tree_contains(&view, target))
}

/// Present a native sheet with a read-only, scrollable list. Buttons are
/// installed in AppKit order and mapped back to the caller's action index.
pub fn review_inputs(
    parent: RawWindowHandle,
    review: InputReview<'_>,
    answer: impl FnOnce(Option<usize>) + 'static,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("input review requires the main thread")?;
    if review
        .close_requested
        .as_ref()
        .is_some_and(|closed| closed.load(Ordering::Acquire))
    {
        answer(None);
        return Ok(());
    }
    if !matches!(parent, RawWindowHandle::AppKit(_)) {
        return Err("input review requires an AppKit window".into());
    }
    let window = alert::owning_window(mtm, parent).ok_or("could not find the archive window")?;
    present_input_review(window, review, answer);
    Ok(())
}

/// Put a text view into its scroll view, as wide as the visible part. A scroll
/// bar that is always shown takes part of the width, and macOS 15 does not make
/// the text narrower for it (#769). The scroll bar can be there already, or
/// come later with the text or with a mouse.
fn show_scrolled_text(scroll: &NSScrollView, text: &NSTextView) {
    scroll.setDocumentView(Some(text));
    let height = text.frame().size.height;
    text.setFrameSize(NSSize::new(scroll.contentSize().width, height));
    text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
}

fn present_input_review(
    window: Retained<NSWindow>,
    review: InputReview<'_>,
    answer: impl FnOnce(Option<usize>) + 'static,
) {
    let mtm = window.mtm();
    let alert = alert::new_alert(mtm, review.heading, review.summary, review.warning);
    // SAFETY: The owning NSWindow implements NSAppearanceCustomization.
    unsafe { alert.window().setAppearanceSource(Some(&window)) };

    if !review.entries.is_empty() {
        let width = 460.0;
        // Start with room for each explicit line, even when TextKit
        // defers laying out the rest of a long list.
        let lines = review.entries.lines().take(12).count();
        // Keep the checkboxes visible on a compact display. Only the
        // read-only list scrolls, even with multiple kinds of loss.
        let maximum = (250.0 - review.approvals.len() as f64 * 24.0).max(64.0);
        let height = (lines as f64 * 21.0 + 14.0).clamp(64.0, maximum);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
        let (scroll, text) = alert::review_views(mtm, frame);
        extraction_form::accessibility_label(&text, "Details");
        text.setMaxSize(NSSize::new(width, 1_000_000.0));
        text.setTextContainerInset(NSSize::new(5.0, 5.0));
        text.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        text.setString(&NSString::from_str(review.entries));
        show_scrolled_text(&scroll, &text);
        // A single destination can occupy several lines. Measure it
        // at the actual width, including any space taken by a scroller.
        if height < maximum {
            text.layoutSubtreeIfNeeded();
            let needed = text.frame().size.height.ceil().clamp(height, maximum);
            scroll.setFrameSize(NSSize::new(width, needed));
        }
        alert.setAccessoryView(Some(&scroll));
    }

    let buttons = crate::alert_buttons(review.actions.len(), review.dismiss_is_default);
    alert::add_buttons(&alert, &buttons, review.actions, review.dismiss);
    let approvals = alert::ApprovalTarget::install(&alert, &buttons, review.approvals);
    alert::begin_sheet(
        window,
        alert,
        buttons,
        review.close_requested,
        None,
        move |index| {
            // A programmatic sheet completion can bypass the disabled button.
            answer(
                index.filter(|&action| {
                    action != 0 || approvals.as_ref().is_none_or(|a| a.approved())
                }),
            );
        },
    );
}

/// The key equivalent AppKit gives a button titled Cancel.
const ESCAPE: &str = "\u{1b}";

/// Whether a key press cancels a dialog on macOS: Escape, or Command-period,
/// the keys AppKit maps to a button whose key equivalent is Escape. Caps
/// Lock and the function and keypad flags do not matter.
pub(crate) fn cancels_dialog(characters: &str, modifiers: NSEventModifierFlags) -> bool {
    let held = modifiers
        & (NSEventModifierFlags::Shift
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Command);
    (characters == ESCAPE && held.is_empty())
        || (characters == "." && held == NSEventModifierFlags::Command)
}

/// Choose `cancel` when Escape or Command-period reaches `sheet`. The
/// caller removes the returned monitor when the sheet ends; until then it
/// sees only key presses that AppKit dispatches to this sheet.
fn monitor_cancel_keys(sheet: &NSWindow, cancel: &NSButton) -> Option<Retained<AnyObject>> {
    let mtm = sheet.mtm();
    let sheet = Weak::new(sheet);
    let cancel = Weak::new(cancel);
    let handler = RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| {
        // SAFETY: AppKit gives the monitor a live event for this callback.
        let key = unsafe { event.as_ref() };
        let target = sheet.load().zip(cancel.load()).filter(|(sheet, cancel)| {
            cancel.isEnabled()
                && key
                    .window(mtm)
                    .is_some_and(|owner| std::ptr::eq(&*owner, &**sheet))
                && key.charactersIgnoringModifiers().is_some_and(|characters| {
                    cancels_dialog(&characters.to_string(), key.modifierFlags())
                })
        });
        match target {
            Some((_, cancel)) => {
                // SAFETY: performClick: takes an optional sender, and nil is
                // the documented value when no control sends it. The button
                // belongs to the sheet the event was dispatched to, on the
                // main thread.
                unsafe { cancel.performClick(None) };
                std::ptr::null_mut()
            }
            None => event.as_ptr(),
        }
    });
    // SAFETY: AppKit invokes local monitors on the main thread. The handler
    // returns its live input event or null, and the sheet's completion
    // handler unregisters the token.
    unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler) }
}

struct SheetDismissal {
    parent: Retained<NSWindow>,
    sheet: Retained<NSWindow>,
    requested: Arc<AtomicBool>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. State stays on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = SheetDismissal]
    struct SheetDismissalTarget;

    impl SheetDismissalTarget {
        // SAFETY: NSTimer sends this selector with itself as the sole argument.
        #[unsafe(method(pollSheetDismissal:))]
        fn poll_sheet_dismissal(&self, timer: &NSTimer) {
            let state = self.ivars();
            if state.requested.load(Ordering::Acquire)
                && state.parent.sheets().into_iter().any(|sheet| std::ptr::eq(&*sheet, &*state.sheet))
            {
                let parent = state.parent.clone();
                let sheet = state.sheet.clone();
                timer.invalidate();
                parent.endSheet_returnCode(&sheet, NSModalResponseCancel);
            }
        }
    }
);

fn sheet_dismissal_timer(
    mtm: MainThreadMarker,
    parent: Retained<NSWindow>,
    sheet: Retained<NSWindow>,
    requested: Arc<AtomicBool>,
) -> Retained<NSTimer> {
    let allocated = SheetDismissalTarget::alloc(mtm).set_ivars(SheetDismissal {
        parent,
        sheet,
        requested,
    });
    // SAFETY: NSObject's initializer takes no arguments and preserves the subclass.
    let target: Retained<SheetDismissalTarget> = unsafe { msg_send![super(allocated), init] };
    // SAFETY: The timer retains the target and calls its one-argument NSTimer
    // selector above. This timer is scheduled on the main thread only.
    unsafe {
        NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
            0.05,
            &target,
            sel!(pollSheetDismissal:),
            None,
            true,
        )
    }
}

const ARCHIVE_GROUP: &str = "org.stokaro.arcforge.archive";
const EDIT_GROUP: &str = "org.stokaro.arcforge.edit";
const MODE_GROUP: &str = "org.stokaro.arcforge.mode";
const SHARE: &str = "org.stokaro.arcforge.share";
const SEARCH: &str = "org.stokaro.arcforge.search";
const INSPECTOR: &str = "org.stokaro.arcforge.inspector";
const INSPECTOR_GROUP: &str = "org.stokaro.arcforge.inspector-share";

struct ToolbarSegment {
    identifier: &'static str,
    title: &'static str,
    tooltip: &'static str,
    symbol: &'static str,
    action: Action,
}

#[derive(Clone, Copy)]
#[repr(isize)]
enum Action {
    Unavailable = 0,
    Open = 1,
    Close,
    ExtractAll,
    ExtractSelected,
    Test,
    Outline,
    Flat,
    Favorites,
    Inspector,
    Search,
    SelectAll,
    Cut,
    Copy,
    Paste,
    Cancel,
    IconsOnly,
    IconsAndLabels,
    Preview,
    OpenByPath,
    Back,
    Forward,
    Settings,
    Delete,
    Undo,
    Redo,
    SaveAs,
    Quit,
    Rename,
    ExportArchiveCsv,
    ExportViewCsv,
    ExportSelectionCsv,
    ExportArchiveText,
    ExportViewText,
    ExportSelectionText,
    FilenameEncoding,
    ConvertFilenamesToUtf8,
    Save,
    Reopen,
    NewFolder,
    StagedChanges,
    AppearanceSystem,
    AppearanceLight,
    AppearanceDark,
    HiddenFiles,
    HelpDocumentation,
    HelpReleaseNotes,
    HelpNotices,
    HelpReportIssue,
    HelpDiagnostics,
    HelpSettings,
    MoveTrash,
    MoveDocuments,
    MoveDesktop,
    MoveDownloads,
    MoveOther,
    RenameArchive,
    TextOnly,
    CustomizeToolbar,
    ToggleToolbar,
    AddFiles,
    AddFolder,
    UpdateFiles,
    UpdateFolder,
    FreshenFiles,
    FreshenFolder,
    SynchronizeFolder,
    NewArchive,
    PortableCleanup,
    ZipWriteLimits,
    LargeListIcons,
    Columns,
    EntryIcons,
    FlatList,
    FoldersFirst,
    OpenSelectedFolder,
    GoToEnclosingFolder,
    OpenAs,
    ForgetPassword,
    ForgetAllPasswords,
    RepairArchive,
    RebuildVolumes,
    FilesSearch,
    PreviousPane,
    NextPane,
    MacMetadata,
    SortArchiveOrder,
    /// A View > Sort By column; its item's tag is
    /// `SORT_COLUMN_TAG` plus the column's index in `ARCHIVE_COLUMNS`.
    SortColumn,
    SortAscending,
    SortDescending,
    /// A View > Columns column; its tag is `TOGGLE_COLUMN_TAG` plus the
    /// column's index.
    ToggleColumn,
    AutoSizeColumns,
    /// A View > Inspector page; its tag is `INSPECTOR_PAGE_TAG` plus the
    /// page's index in `INSPECTOR_PAGES`.
    InspectorPage,
    Activity,
    DeselectAll,
    RefreshFiles,
    QuickLook,
    EditPlaces,
    SelectByFilter,
    /// A folder the user added, in the Move menu; its tag is
    /// `MOVE_PLACE_TAG` plus the folder's index in `State::move_places`.
    MovePlace,
    /// A saved preset for a new archive, or none of them; its tag is
    /// `CREATE_PRESET_TAG` plus what [`preset`] reads.
    CreatePreset,
    /// The same for Extract with Preset, above `EXTRACT_PRESET_TAG`.
    ExtractPreset,
    EditPresets,
    ArchivePassword,
    ConvertArchive,
    HelpCreatingArchives,
    OpenRecentArchive,
    RemoveRecentArchive,
    ClearRecentArchives,
    NewWindow,
    BrowseImagesFullScreen,
    HelpDesktopSetup,
    InstallCli,
    RemoveCli,
    DirectMode,
    Collect,
    CollectionArchive,
    ClearCollection,
    InstallSpotlight,
    RemoveSpotlight,
    OpenAsFolder,
    ArchiveFolder,
    StopFolderRead,
    ExportMessages,
    ShowLevels,
    HelpPrivacyPolicy,
    ShareArchive,
}

/// The tags of the View > Sort By and View > Columns items for each
/// column, of the View > Inspector pages, and of the user's folders in the
/// Move menu, above every other action's tag.
const SORT_COLUMN_TAG: isize = 1000;
const TOGGLE_COLUMN_TAG: isize = 1100;
const INSPECTOR_PAGE_TAG: isize = 1200;
const MOVE_PLACE_TAG: isize = 1300;
/// The settings keep 32 folders at most.
const MOVE_PLACES: usize = 100;
const CREATE_PRESET_TAG: isize = 1400;
const EXTRACT_PRESET_TAG: isize = 1600;
const OPEN_RECENT_TAG: isize = 1800;
const REMOVE_RECENT_TAG: isize = 1900;
const RECENT_TAG_COUNT: usize = 100;
/// Three items for each folder. The helper keeps 32 folders at most.
const FOLDER_TAG: isize = 2000;
const FOLDER_ITEMS: [crate::FolderItem; 3] = [
    crate::FolderItem::Show,
    crate::FolderItem::Eject,
    crate::FolderItem::StopRead,
];

/// The position of a folder in the state's list, and what its item does.
fn folder_item(tag: isize) -> Option<(usize, crate::FolderItem)> {
    let index = usize::try_from(tag.checked_sub(FOLDER_TAG)?).ok()?;
    let item = FOLDER_ITEMS[index % FOLDER_ITEMS.len()];
    (index < 32 * FOLDER_ITEMS.len()).then_some((index / FOLDER_ITEMS.len(), item))
}

fn recent_index(tag: isize, base: isize) -> Option<usize> {
    let index = usize::try_from(tag.checked_sub(base)?).ok()?;
    (index < RECENT_TAG_COUNT).then_some(index)
}
/// The settings keep 100 presets at most.
const PRESETS: usize = 100;

/// The Inspector's pages: the segment's symbol and the page's name.
const INSPECTOR_PAGES: [(&str, &str); 3] = [
    ("doc", "Overview"),
    ("info", "Information"),
    ("number", "Hex"),
];

/// The Inspector page of a View > Inspector item with this tag.
fn move_place(tag: isize) -> Option<usize> {
    let index = usize::try_from(tag.checked_sub(MOVE_PLACE_TAG)?).ok()?;
    (index < MOVE_PLACES).then_some(index)
}

/// The preset of a menu item with this tag: its position in the list of
/// the state, or `None` for No Preset.
fn preset(tag: isize, base: isize) -> Option<Option<usize>> {
    let offset = usize::try_from(tag.checked_sub(base)?).ok()?;
    (offset <= PRESETS).then(|| offset.checked_sub(1))
}

fn inspector_page(tag: isize) -> Option<u8> {
    let page = u8::try_from(tag.checked_sub(INSPECTOR_PAGE_TAG)?).ok()?;
    (usize::from(page) < INSPECTOR_PAGES.len()).then_some(page)
}

/// The index into `ARCHIVE_COLUMNS` of a column item with this tag.
fn column_index(tag: isize, base: isize) -> Option<u8> {
    let index = u8::try_from(tag.checked_sub(base)?).ok()?;
    (usize::from(index) < crate::ARCHIVE_COLUMNS.len()).then_some(index)
}

/// The operation whose presets a menu lists.
#[derive(Clone, Copy)]
enum PresetList {
    Create,
    Extract,
}

impl PresetList {
    /// What its items do, and their first tag.
    fn action(self) -> (Action, isize) {
        match self {
            Self::Create => (Action::CreatePreset, CREATE_PRESET_TAG),
            Self::Extract => (Action::ExtractPreset, EXTRACT_PRESET_TAG),
        }
    }

    fn presets(self, state: &State) -> &crate::PresetTitles {
        match self {
            Self::Create => &state.create_presets,
            Self::Extract => &state.extract_presets,
        }
    }
}

impl Action {
    /// The command of a menu item with a tag for a particular choice.
    fn tagged_command(self, tag: isize, state: &State) -> Option<Command> {
        match self {
            Self::SortColumn => Some(Command::SortBy(Some(column_index(tag, SORT_COLUMN_TAG)?))),
            Self::ToggleColumn => {
                Some(Command::ToggleColumn(column_index(tag, TOGGLE_COLUMN_TAG)?))
            }
            Self::InspectorPage => Some(Command::SelectInspectorTab(inspector_page(tag)?)),
            Self::MovePlace => Some(Command::MoveArchive(MoveItem::Added(move_place(tag)?))),
            Self::CreatePreset => Some(Command::NewArchiveWith(preset(tag, CREATE_PRESET_TAG)?)),
            Self::ExtractPreset => Some(Command::ExtractWith(preset(tag, EXTRACT_PRESET_TAG)?)),
            Self::OpenRecentArchive => Some(Command::OpenRecentArchive(
                state
                    .recent_archives
                    .get(recent_index(tag, OPEN_RECENT_TAG)?)?
                    .0
                    .clone(),
            )),
            Self::ArchiveFolder | Self::StopFolderRead => {
                let (index, item) = folder_item(tag)?;
                let folder = state.archive_folders.get(index)?;
                Some(Command::ArchiveFolder(folder.id, item))
            }
            Self::RemoveRecentArchive => Some(Command::RemoveRecentArchive(
                state
                    .recent_archives
                    .get(recent_index(tag, REMOVE_RECENT_TAG)?)?
                    .0
                    .clone(),
            )),
            _ => None,
        }
    }

    fn from_tag(tag: isize) -> Option<Self> {
        Some(match tag {
            0 => Self::Unavailable,
            1 => Self::Open,
            2 => Self::Close,
            3 => Self::ExtractAll,
            4 => Self::ExtractSelected,
            5 => Self::Test,
            6 => Self::Outline,
            7 => Self::Flat,
            8 => Self::Favorites,
            9 => Self::Inspector,
            10 => Self::Search,
            11 => Self::SelectAll,
            12 => Self::Cut,
            13 => Self::Copy,
            14 => Self::Paste,
            15 => Self::Cancel,
            16 => Self::IconsOnly,
            17 => Self::IconsAndLabels,
            18 => Self::Preview,
            19 => Self::OpenByPath,
            20 => Self::Back,
            21 => Self::Forward,
            22 => Self::Settings,
            23 => Self::Delete,
            24 => Self::Undo,
            25 => Self::Redo,
            26 => Self::SaveAs,
            27 => Self::Quit,
            28 => Self::Rename,
            29 => Self::ExportArchiveCsv,
            30 => Self::ExportViewCsv,
            31 => Self::ExportSelectionCsv,
            32 => Self::ExportArchiveText,
            33 => Self::ExportViewText,
            34 => Self::ExportSelectionText,
            35 => Self::FilenameEncoding,
            36 => Self::ConvertFilenamesToUtf8,
            37 => Self::Save,
            38 => Self::Reopen,
            39 => Self::NewFolder,
            40 => Self::StagedChanges,
            41 => Self::AppearanceSystem,
            42 => Self::AppearanceLight,
            43 => Self::AppearanceDark,
            44 => Self::HiddenFiles,
            45 => Self::HelpDocumentation,
            46 => Self::HelpReleaseNotes,
            47 => Self::HelpNotices,
            48 => Self::HelpReportIssue,
            49 => Self::HelpDiagnostics,
            50 => Self::HelpSettings,
            51 => Self::MoveTrash,
            52 => Self::MoveDocuments,
            53 => Self::MoveDesktop,
            54 => Self::MoveDownloads,
            55 => Self::MoveOther,
            56 => Self::RenameArchive,
            57 => Self::TextOnly,
            58 => Self::CustomizeToolbar,
            59 => Self::ToggleToolbar,
            60 => Self::AddFiles,
            61 => Self::AddFolder,
            62 => Self::UpdateFiles,
            63 => Self::UpdateFolder,
            64 => Self::FreshenFiles,
            65 => Self::FreshenFolder,
            66 => Self::SynchronizeFolder,
            67 => Self::NewArchive,
            68 => Self::PortableCleanup,
            69 => Self::ZipWriteLimits,
            70 => Self::LargeListIcons,
            71 => Self::Columns,
            72 => Self::EntryIcons,
            73 => Self::FlatList,
            74 => Self::FoldersFirst,
            75 => Self::OpenSelectedFolder,
            76 => Self::GoToEnclosingFolder,
            77 => Self::OpenAs,
            78 => Self::ForgetPassword,
            79 => Self::ForgetAllPasswords,
            80 => Self::RepairArchive,
            81 => Self::RebuildVolumes,
            82 => Self::FilesSearch,
            83 => Self::PreviousPane,
            84 => Self::NextPane,
            85 => Self::MacMetadata,
            86 => Self::SortArchiveOrder,
            87 => Self::SortColumn,
            88 => Self::SortAscending,
            89 => Self::SortDescending,
            90 => Self::ToggleColumn,
            91 => Self::AutoSizeColumns,
            92 => Self::InspectorPage,
            93 => Self::Activity,
            94 => Self::DeselectAll,
            95 => Self::RefreshFiles,
            96 => Self::QuickLook,
            97 => Self::EditPlaces,
            98 => Self::SelectByFilter,
            102 => Self::EditPresets,
            103 => Self::ArchivePassword,
            104 => Self::ConvertArchive,
            105 => Self::HelpCreatingArchives,
            108 => Self::ClearRecentArchives,
            109 => Self::NewWindow,
            110 => Self::BrowseImagesFullScreen,
            111 => Self::HelpDesktopSetup,
            112 => Self::InstallCli,
            113 => Self::RemoveCli,
            114 => Self::DirectMode,
            115 => Self::Collect,
            116 => Self::CollectionArchive,
            117 => Self::ClearCollection,
            118 => Self::InstallSpotlight,
            119 => Self::RemoveSpotlight,
            120 => Self::OpenAsFolder,
            123 => Self::ExportMessages,
            124 => Self::ShowLevels,
            125 => Self::HelpPrivacyPolicy,
            126 => Self::ShareArchive,
            tag if let Some((_, item)) = folder_item(tag) => match item {
                crate::FolderItem::StopRead => Self::StopFolderRead,
                _ => Self::ArchiveFolder,
            },
            tag if recent_index(tag, OPEN_RECENT_TAG).is_some() => Self::OpenRecentArchive,
            tag if recent_index(tag, REMOVE_RECENT_TAG).is_some() => Self::RemoveRecentArchive,
            tag if preset(tag, CREATE_PRESET_TAG).is_some() => Self::CreatePreset,
            tag if preset(tag, EXTRACT_PRESET_TAG).is_some() => Self::ExtractPreset,
            tag if move_place(tag).is_some() => Self::MovePlace,
            tag if column_index(tag, SORT_COLUMN_TAG).is_some() => Self::SortColumn,
            tag if column_index(tag, TOGGLE_COLUMN_TAG).is_some() => Self::ToggleColumn,
            tag if inspector_page(tag).is_some() => Self::InspectorPage,
            _ => return None,
        })
    }

    fn enabled(self, state: &State) -> bool {
        match self {
            Self::Unavailable => false,
            Self::ShareArchive => state.can_share_archive && !state.dirty,
            Self::InstallCli | Self::RemoveCli => cli_tool::available(),
            Self::InstallSpotlight | Self::RemoveSpotlight => spotlight::available(),
            Self::NewArchive | Self::Open | Self::CreatePreset => state.can_open,
            // Windows of their own, which a running task does not block.
            Self::Settings
            | Self::Activity
            | Self::EditPlaces
            | Self::EditPresets
            | Self::ShowLevels => true,
            Self::OpenByPath => state.can_open_by_path,
            Self::OpenRecentArchive => state.can_open,
            Self::RemoveRecentArchive | Self::ClearRecentArchives => {
                !state.recent_archives.is_empty()
            }
            Self::ZipWriteLimits => state.can_choose_write_limits,
            Self::MacMetadata => state.can_choose_mac_metadata,
            Self::Close => state.can_close,
            Self::ExtractAll | Self::ExtractPreset => state.can_extract_all,
            Self::ExtractSelected => state.can_extract_selected,
            Self::Test => state.can_test,
            Self::RepairArchive => state.can_repair,
            Self::RebuildVolumes => state.can_rebuild_volumes,
            Self::Delete => state.can_delete,
            Self::Rename => state.can_rename,
            Self::NewFolder => state.can_new_folder,
            Self::AddFiles
            | Self::AddFolder
            | Self::UpdateFiles
            | Self::UpdateFolder
            | Self::FreshenFiles
            | Self::FreshenFolder
            | Self::SynchronizeFolder => state.can_add,
            Self::StagedChanges => state.can_show_changes,
            Self::DirectMode => state.can_toggle_direct_mode,
            Self::Collect => state.can_toggle_collect,
            Self::CollectionArchive => state.can_create_from_collection,
            Self::ClearCollection => state.can_clear_collection,
            Self::Undo => state.can_undo,
            Self::Redo => state.can_redo,
            // A copy-only provider answers Save with the Save panel.
            Self::Save => state.can_save || state.can_save_as,
            Self::SaveAs => state.can_save_as,
            Self::ConvertArchive => state.can_convert_archive,
            Self::Reopen => state.can_reopen,
            Self::OpenAs => state.can_open_as,
            Self::OpenAsFolder => state.can_open_as_folder,
            Self::ArchiveFolder => state.can_use_folders,
            // A running task does not block it.
            Self::StopFolderRead => true,
            Self::ArchivePassword => state.can_change_password,
            Self::ForgetPassword => state.can_forget_password,
            Self::ForgetAllPasswords => state.can_forget_all_passwords,
            Self::FilenameEncoding => state.can_filename_encoding,
            Self::PortableCleanup => state.can_cleanup,
            Self::ConvertFilenamesToUtf8 => state.can_convert_filenames,
            Self::ExportArchiveCsv
            | Self::ExportViewCsv
            | Self::ExportArchiveText
            | Self::ExportViewText => state.can_export_listing,
            Self::ExportSelectionCsv | Self::ExportSelectionText => {
                state.can_export_listing_selection
            }
            Self::ExportMessages => state.can_export_messages,
            Self::Preview => state.can_preview,
            Self::BrowseImagesFullScreen => state.can_browse_images,
            Self::QuickLook => state.can_quick_look,
            Self::Outline | Self::Flat | Self::Columns | Self::EntryIcons | Self::FlatList => {
                state.can_change_view
            }
            Self::LargeListIcons => true,
            Self::FoldersFirst | Self::SortArchiveOrder | Self::SortColumn => {
                state.can_change_folder_order
            }
            Self::SortAscending | Self::SortDescending => {
                state.can_change_folder_order && state.sort.is_some()
            }
            Self::ToggleColumn | Self::AutoSizeColumns => true,
            Self::InspectorPage => state.inspector_has_archive && !state.inspector_in_titlebar,
            Self::Search => state.can_search,
            Self::FilesSearch => state.can_search_files,
            Self::PreviousPane | Self::NextPane => state.can_cycle_panes,
            // The Rust dispatcher may have a text editor focused even when an
            // archive selection is unavailable; it owns that distinction.
            Self::SelectAll => true,
            Self::DeselectAll => state.can_clear_selection,
            Self::SelectByFilter => state.can_select_by_filter,
            Self::RefreshFiles => state.can_refresh_files,
            Self::Back => state.can_go_back,
            Self::Forward => state.can_go_forward,
            Self::OpenSelectedFolder => state.can_open_selected_folder,
            Self::GoToEnclosingFolder => state.can_go_to_enclosing_folder,
            Self::Cancel => state.can_cancel,
            Self::Favorites
            | Self::Inspector
            | Self::Cut
            | Self::Copy
            | Self::Paste
            | Self::Quit
            | Self::NewWindow
            | Self::IconsOnly
            | Self::IconsAndLabels
            | Self::TextOnly
            | Self::CustomizeToolbar
            | Self::ToggleToolbar
            | Self::AppearanceSystem
            | Self::AppearanceLight
            | Self::AppearanceDark
            | Self::HiddenFiles
            | Self::HelpDocumentation
            | Self::HelpReleaseNotes
            | Self::HelpNotices
            | Self::HelpReportIssue
            | Self::HelpDiagnostics
            | Self::HelpDesktopSetup
            | Self::HelpPrivacyPolicy
            | Self::HelpCreatingArchives => true,
            Self::HelpSettings => state.can_reveal_settings,
            Self::MoveTrash => state.can_trash_archive,
            Self::MoveDocuments
            | Self::MoveDesktop
            | Self::MoveDownloads
            | Self::MovePlace
            | Self::MoveOther
            | Self::RenameArchive => state.can_move_archive,
        }
    }

    fn command(self) -> Option<Command> {
        Some(match self {
            Self::NewArchive => Command::NewArchive,
            Self::PortableCleanup => Command::PortableCleanup,
            Self::Activity => Command::ShowActivity,
            Self::DeselectAll => Command::ClearSelection,
            Self::SelectByFilter => Command::SelectByFilter,
            Self::RefreshFiles => Command::RefreshSelectedPlace,
            Self::Open => Command::OpenArchive,
            Self::OpenByPath => Command::OpenByPath,
            Self::ClearRecentArchives => Command::ClearRecentArchives,
            Self::OpenRecentArchive
            | Self::RemoveRecentArchive
            | Self::ArchiveFolder
            | Self::StopFolderRead => return None,
            Self::Settings => Command::OpenSettings,
            Self::ZipWriteLimits => Command::ZipWriteLimits,
            Self::MacMetadata => Command::MacMetadata,
            Self::Close => Command::CloseArchive,
            Self::Delete => Command::DeleteSelected,
            Self::Rename => Command::RenameSelected,
            Self::NewFolder => Command::NewFolder,
            Self::AddFiles => Command::AddFiles,
            Self::AddFolder => Command::AddFolder,
            Self::UpdateFiles => Command::UpdateFiles,
            Self::UpdateFolder => Command::UpdateFolder,
            Self::FreshenFiles => Command::FreshenFiles,
            Self::FreshenFolder => Command::FreshenFolder,
            Self::SynchronizeFolder => Command::SynchronizeFolder,
            Self::StagedChanges => Command::ToggleStagedChanges,
            Self::DirectMode => Command::ToggleDirectMode,
            Self::Collect => Command::ToggleCollectMode,
            Self::CollectionArchive => Command::NewArchiveFromCollection,
            Self::ClearCollection => Command::ClearCollection,
            Self::Undo => Command::Undo,
            Self::Redo => Command::Redo,
            Self::Save => Command::Save,
            Self::SaveAs => Command::SaveAs,
            Self::ConvertArchive => Command::ConvertArchive,
            Self::Reopen => Command::ReopenArchive,
            Self::OpenAs => Command::OpenAs,
            Self::OpenAsFolder => Command::OpenAsFolder,
            Self::ArchivePassword => Command::ArchivePassword,
            Self::ForgetPassword => Command::ForgetRememberedPassword,
            Self::ForgetAllPasswords => Command::ForgetAllRememberedPasswords,
            Self::FilenameEncoding => Command::FilenameEncoding,
            Self::ConvertFilenamesToUtf8 => Command::ConvertFilenamesToUtf8,
            Self::ExportArchiveCsv => Command::ExportArchiveCsv,
            Self::ExportViewCsv => Command::ExportViewCsv,
            Self::ExportSelectionCsv => Command::ExportSelectionCsv,
            Self::ExportArchiveText => Command::ExportArchiveText,
            Self::ExportViewText => Command::ExportViewText,
            Self::ExportSelectionText => Command::ExportSelectionText,
            Self::ExportMessages => Command::ExportMessages,
            Self::ShowLevels => Command::ShowLevels,
            Self::Quit => Command::QuitApplication,
            Self::NewWindow => Command::NewWindow,
            Self::ExtractAll => Command::ExtractAll,
            Self::ExtractSelected => Command::ExtractSelected,
            Self::Test => Command::TestArchive,
            Self::RepairArchive => Command::RepairArchive,
            Self::RebuildVolumes => Command::RebuildVolumes,
            Self::Preview => Command::PreviewSelected,
            Self::BrowseImagesFullScreen => Command::BrowseImagesFullScreen,
            Self::QuickLook => Command::OpenPreviewWindow,
            Self::Outline => Command::ViewOutline,
            Self::Flat => Command::ViewFlat,
            Self::Columns => Command::ViewColumns,
            Self::EntryIcons => Command::ViewIcons,
            Self::FlatList => Command::ViewFlatList,
            Self::LargeListIcons => Command::ToggleLargeListIcons,
            Self::FoldersFirst => Command::ToggleFoldersFirst,
            Self::SortArchiveOrder => Command::SortBy(None),
            Self::SortAscending => Command::SortDescending(false),
            Self::SortDescending => Command::SortDescending(true),
            Self::AutoSizeColumns => Command::ToggleAutoSizeColumns,
            // The item's tag says which one; see `tagged_command`.
            Self::SortColumn
            | Self::ToggleColumn
            | Self::InspectorPage
            | Self::MovePlace
            | Self::CreatePreset
            | Self::ExtractPreset => return None,
            Self::EditPresets => Command::EditPresets,
            Self::Back => Command::GoBack,
            Self::Forward => Command::GoForward,
            Self::OpenSelectedFolder => Command::OpenSelectedFolder,
            Self::GoToEnclosingFolder => Command::GoToEnclosingFolder,
            Self::Favorites => Command::ToggleFavorites,
            Self::Inspector => Command::ToggleInspector,
            Self::ShareArchive => Command::ShareArchive,
            Self::Search => Command::FocusSearch,
            Self::FilesSearch => Command::FocusFilesSearch,
            Self::PreviousPane => Command::FocusPreviousPane,
            Self::NextPane => Command::FocusNextPane,
            Self::SelectAll => Command::SelectAll,
            Self::Cut => Command::Cut,
            Self::Copy => Command::Copy,
            Self::Paste => Command::Paste,
            Self::Cancel => Command::CancelOperation,
            Self::AppearanceSystem => Command::Appearance(Appearance::System),
            Self::AppearanceLight => Command::Appearance(Appearance::Light),
            Self::AppearanceDark => Command::Appearance(Appearance::Dark),
            Self::HiddenFiles => Command::ToggleHiddenFiles,
            Self::HelpDocumentation => Command::Help(HelpItem::Documentation),
            Self::HelpReleaseNotes => Command::Help(HelpItem::ReleaseNotes),
            Self::HelpNotices => Command::Help(HelpItem::Notices),
            Self::HelpReportIssue => Command::Help(HelpItem::ReportIssue),
            Self::HelpDiagnostics => Command::Help(HelpItem::CopyDiagnostics),
            Self::HelpDesktopSetup => Command::Help(HelpItem::DesktopSetup),
            Self::HelpSettings => Command::Help(HelpItem::RevealSettings),
            Self::HelpPrivacyPolicy => Command::Help(HelpItem::PrivacyPolicy),
            Self::HelpCreatingArchives => Command::Help(HelpItem::CreatingArchives),
            Self::MoveTrash => Command::MoveArchive(MoveItem::Trash),
            Self::MoveDocuments => Command::MoveArchive(MoveItem::Documents),
            Self::MoveDesktop => Command::MoveArchive(MoveItem::Desktop),
            Self::MoveDownloads => Command::MoveArchive(MoveItem::Downloads),
            Self::MoveOther => Command::MoveArchive(MoveItem::OtherFolder),
            Self::RenameArchive => Command::MoveArchive(MoveItem::Rename),
            Self::EditPlaces => Command::EditPlaces,
            Self::Unavailable
            | Self::InstallCli
            | Self::RemoveCli
            | Self::InstallSpotlight
            | Self::RemoveSpotlight
            | Self::IconsOnly
            | Self::IconsAndLabels
            | Self::TextOnly
            | Self::CustomizeToolbar
            | Self::ToggleToolbar => return None,
        })
    }

    // A window can accept undo: even with no editor or archive changes.
    // Only let the text responder override document history while editing.
    fn allows_native_edit(self, editing: bool) -> bool {
        self.edit_selector().is_some() && (editing || !matches!(self, Self::Undo | Self::Redo))
    }

    fn edit_selector(self) -> Option<Sel> {
        match self {
            Self::Cut => Some(sel!(cut:)),
            Self::Copy => Some(sel!(copy:)),
            Self::Paste => Some(sel!(paste:)),
            Self::SelectAll => Some(sel!(selectAll:)),
            Self::Undo => Some(sel!(undo:)),
            Self::Redo => Some(sel!(redo:)),
            _ => None,
        }
    }
}

struct TargetIvars {
    queue: RefCell<VecDeque<Command>>,
    state: RefCell<State>,
    preview_window: RefCell<Option<Weak<NSWindow>>>,
    wake: Box<dyn Fn()>,
    toolbar: OnceCell<Retained<NSToolbar>>,
    text_toolbar: Cell<Option<bool>>,
    /// The semantic split view tracked by AppKit's standard sidebar toolbar
    /// section. It is installed before the toolbar asks for default items.
    split_view: OnceCell<Retained<NSView>>,
    search_width: RefCell<Option<Retained<NSLayoutConstraint>>>,
    filename_review: OnceCell<filename_review::FilenameReviewSheet>,
    extraction_form: OnceCell<extraction_form::ExtractionSheet>,
    extraction_conflicts: OnceCell<extraction_conflicts::ConflictSheet>,
    extraction_progress: OnceCell<extraction_progress::ProgressSheet>,
    open_path: RefCell<Option<open_path::OpenPathPrompt>>,
    menu_items: RefCell<Vec<(Action, Retained<NSMenuItem>)>>,
    /// The submenus of File and Archive that list the saved presets.
    preset_menus: RefCell<Vec<(PresetList, Retained<NSMenu>)>>,
    recent_menu: OnceCell<Retained<NSMenu>>,
    folder_menu: OnceCell<Retained<NSMenu>>,
    open_as_folder: OnceCell<Retained<NSMenuItem>>,
    /// Whether new menu items are kept in `menu_items` for state updates.
    /// Items built for the customization sheet's palette are not: the sheet
    /// builds a fresh set each time it opens.
    register_items: Cell<bool>,
    /// Initial About label before the first document update.
    edition: Option<String>,
    /// The application's name in its menus, ArcForge or ArcForge Unpacker.
    application: String,
    command_line_tool: bool,
    /// Whether the edition carries the Spotlight importer the user can
    /// install (#104).
    spotlight_importer: bool,
    /// The tags of the actions that the edition does not have now.
    left_out: RefCell<Vec<isize>>,
    /// Positions of items removed by an edition change, never by customization.
    withheld_items: RefCell<Vec<(usize, Retained<NSString>)>>,
    /// A context menu waiting to open outside winit's event handler, with
    /// its location in the view.
    pending_menu: RefCell<Option<PendingMenu>>,
    /// The context menu is tracking; its chosen item's tag.
    menu_open: Cell<bool>,
    menu_choice: Cell<Option<isize>>,
    /// The tracking menu and its dismiss check, polled by a timer that runs
    /// in the tracking run loop mode too.
    tracking_menu: RefCell<Option<Retained<NSMenu>>>,
    menu_dismiss: RefCell<Option<Box<dyn Fn() -> bool>>>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no custom Drop.
    // MainThreadOnly prevents AppKit state and callbacks crossing thread bounds.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    struct ShellTarget;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for ShellTarget {}

    // SAFETY: These signatures exactly match pinned NSToolbarDelegate. Each
    // request constructs a fresh item; no AppKit lifecycle delegate is replaced.
    unsafe impl NSToolbarDelegate for ShellTarget {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn toolbar_item(
            &self,
            _toolbar: &NSToolbar,
            identifier: &NSToolbarItemIdentifier,
            inserted: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            self.ivars().register_items.set(inserted);
            let item = self.make_item(&identifier.to_string());
            self.ivars().register_items.set(true);
            item
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_identifiers(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.offered_identifiers(&default_identifiers())
        }

        // Also what a saved layout may name: AppKit drops the rest of it.
        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_identifiers(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.offered_identifiers(&allowed_identifiers())
        }
    }

    // SAFETY: The signature matches pinned NSMenuItemValidation. AppKit calls
    // it on the main thread for the items that have this target.
    unsafe impl NSMenuItemValidation for ShellTarget {
        /// ArcForge's own menus keep the state that `update` gives them. The
        /// toolbar's overflow menu is AppKit's: it enables every item that
        /// has a target, unless the target answers here.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            Action::from_tag(item.tag())
                .is_some_and(|action| self.action_enabled(action, &self.ivars().state.borrow()))
        }
    }

    // SAFETY: AppKit calls this on the main thread for the delegated text
    // control. The filename review table never enters text editing.
    unsafe impl NSControlTextEditingDelegate for ShellTarget {
        #[unsafe(method(controlTextDidChange:))]
        fn sheet_text_changed(&self, notification: &NSNotification) {
            if let Some(command) = self.ivars().extraction_form.get().and_then(|sheet| {
                sheet.changed_text(notification.object().as_deref())
            }) {
                self.enqueue(command);
            }
            if let Some(prompt) = self.ivars().open_path.borrow().as_ref() {
                prompt.update_open_button();
            }
        }

        // SAFETY: AppKit passes the edited control, its field editor and the
        // editing command. The search fields are told apart by the action
        // this shell gave them; every other control keeps AppKit's handling.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn search_field_command(
            &self,
            control: &NSControl,
            _editor: &NSTextView,
            command: Sel,
        ) -> bool {
            self.leave_search_field(control, command)
        }
    }

    // SAFETY: The text field delegate inherits the control callbacks above.
    unsafe impl NSTextFieldDelegate for ShellTarget {}

    // SAFETY: The search field delegate adds only optional callbacks.
    unsafe impl NSSearchFieldDelegate for ShellTarget {}

    // SAFETY: The signature matches pinned NSMenuDelegate. Only properties
    // of existing items change before AppKit displays the menu.
    unsafe impl NSMenuDelegate for ShellTarget {
        /// Both menus have automatic item validation turned off (#732).
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_opens(&self, menu: &NSMenu) {
            let full_screen = NSApplication::sharedApplication(self.mtm())
                .keyWindow()
                .is_some_and(|window| window.styleMask().contains(NSWindowStyleMask::FullScreen));
            let title = NSString::from_str(if full_screen {
                "Exit Full Screen"
            } else {
                "Enter Full Screen"
            });
            // Read each result once for the whole menu. A worker can
            // finish between the Install and Remove items.
            let cli = cli_tool::is_installed();
            let spotlight = spotlight::is_installed();
            for item in menu.itemArray() {
                if item.action() == Some(sel!(toggleFullScreen:)) {
                    item.setTitle(&title);
                } else if item.action() == Some(sel!(runMenuCommand:))
                    && let Some(action) = Action::from_tag(item.tag())
                    && let Some(hidden) = installer_hidden(action, cli, spotlight)
                {
                    item.setHidden(hidden || self.leaves_out(action));
                    if !hidden {
                        let available = self.ivars().open_path.borrow().is_none()
                            && !self.extraction_sheet_visible()
                            && action.enabled(&self.ivars().state.borrow());
                        item.setEnabled(available);
                    }
                }
            }
        }
    }

    unsafe impl NSTableViewDataSource for ShellTarget {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn review_row_count(&self, table: &NSTableView) -> isize {
            if let Some(sheet) = self.ivars().extraction_conflicts.get().filter(|sheet| sheet.owns_table(table)) {
                return sheet.row_count();
            }
            self.ivars().filename_review.get().map_or(0, filename_review::FilenameReviewSheet::row_count)
        }
    }

    unsafe impl NSTableViewDelegate for ShellTarget {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn review_path_cell(&self, table: &NSTableView, column: Option<&NSTableColumn>, row: isize) -> Option<Retained<NSView>> {
            if let Some(sheet) = self.ivars().extraction_conflicts.get().filter(|sheet| sheet.owns_table(table)) {
                column.and_then(|column| sheet.cell(column, row))
            } else {
                column.and_then(|column| {
                    let proposed = column.identifier().to_string() == "Proposed Path";
                    self.ivars().filename_review.get().and_then(|review| review.path_cell(row, proposed))
                })
            }
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn review_selection_changed(&self, notification: &NSNotification) {
            if let Some(table) = notification.object().as_deref().and_then(|object| object.downcast_ref::<NSTableView>())
                && let Some(sheet) = self.ivars().extraction_conflicts.get().filter(|sheet| sheet.owns_table(table))
            {
                sheet.update_action();
                return;
            }
            if let Some(review) = self.ivars().filename_review.get() {
                review.update_details();
            }
        }
    }

    impl ShellTarget {
        // SAFETY: A target-action receives one Objective-C object. A toolbar
        // overflow representation may send an NSMenuItem instead of the toolbar
        // item, so the object is checked before using either concrete API.
        #[unsafe(method(runToolbarCommand:))]
        fn toolbar_command(&self, sender: &AnyObject) {
            let tag = sender.downcast_ref::<NSToolbarItem>().map(|item| item.tag())
                .or_else(|| sender.downcast_ref::<NSMenuItem>().map(|item| item.tag()));
            if let Some(action) = tag.and_then(Action::from_tag) {
                self.perform(action);
            }
        }

        // SAFETY: Installed only on About ArcForge of an edition with a name.
        #[unsafe(method(showAboutPanel:))]
        fn show_about_panel(&self, _sender: Option<&AnyObject>) {
            let current = self.ivars().state.borrow().about_edition;
            let edition = current.or(self.ivars().edition.as_deref()).unwrap_or_default();
            show_about_panel(self.mtm(), edition);
            (self.ivars().wake)();
        }

        // SAFETY: Installed only on the Inspector and saved Inspector/Share groups.
        // Share is momentary. Never latch it or change the pane selection.
        #[unsafe(method(toggleGroupedInspector:))]
        fn toggle_grouped_inspector(&self, sender: &NSToolbarItemGroup) {
            if sender.subitems().count() == 2 && sender.isSelectedAtIndex(1) {
                sender.setSelected_atIndex(false, 1);
                self.perform(Action::ShareArchive);
            } else {
                self.perform(Action::Inspector);
            }
        }

        // SAFETY: Installed only on the Collect/Direct Mode group. The
        // clicked segment is the one whose selection no longer matches the
        // window's state.
        #[unsafe(method(toggleGroupedMode:))]
        fn toggle_grouped_mode(&self, sender: &NSToolbarItemGroup) {
            let state = self.ivars().state.borrow().clone();
            let actions = self.mode_actions();
            let clicked = actions.iter().enumerate().find(|(index, action)| {
                let on = match action {
                    Action::Collect => state.collecting,
                    _ => state.direct_mode,
                };
                sender.isSelectedAtIndex(*index as isize) != on
            });
            if let Some((_, action)) = clicked {
                self.perform(*action);
            }
        }

        // SAFETY: Installed only on NSMenuItem target-actions below.
        #[unsafe(method(runMenuCommand:))]
        fn menu_command(&self, sender: &NSMenuItem) {
            let Some(action) = Action::from_tag(sender.tag()) else {
                return;
            };
            if let Some(panel) = quick_look::key_panel() {
                if matches!(action, Action::Close) {
                    panel.orderOut(None);
                    (self.ivars().wake)();
                    return;
                }
                if let Some(selector) = action.edit_selector() {
                    let app = NSApplication::sharedApplication(self.mtm());
                    // SAFETY: These are the standard one-sender edit selectors.
                    // Quick Look must never dispatch them into the archive.
                    unsafe { app.sendAction_to_from(selector, None, Some(sender)) };
                    return;
                }
            }
            if let Some(window) = form::key_panel(self.mtm())
                && self.form_window_command(&window, action, sender)
            {
                return;
            }
            let conflict_sheet = self.ivars().extraction_conflicts.get().filter(|sheet| sheet.is_key());
            let options_sheet = self.ivars().extraction_form.get().filter(|sheet| sheet.is_key());
            let progress_sheet = self.ivars().extraction_progress.get().filter(|sheet| sheet.is_key());
            if conflict_sheet.is_some() || options_sheet.is_some() || progress_sheet.is_some() {
                if matches!(action, Action::Close) {
                    let cancel = conflict_sheet.and_then(extraction_conflicts::ConflictSheet::cancel_command)
                        .or_else(|| options_sheet.and_then(extraction_form::ExtractionSheet::cancel_command))
                        .or_else(|| progress_sheet.and_then(extraction_progress::ProgressSheet::cancel_command));
                    if let Some(command) = cancel {
                        self.enqueue(command);
                    }
                } else if let Some(selector) = action.edit_selector() {
                    let app = NSApplication::sharedApplication(self.mtm());
                    // SAFETY: These are AppKit's one-sender text-editing selectors.
                    // An unhandled selector in the sheet must not edit the archive.
                    unsafe { app.sendAction_to_from(selector, None, Some(sender)) };
                }
                return;
            }
            if matches!(action, Action::Close)
                && self.ivars().filename_review.get().is_some_and(filename_review::FilenameReviewSheet::close_if_key)
            {
                return;
            }
            if matches!(action, Action::Close | Action::SelectAll | Action::DeselectAll | Action::Copy | Action::Cut | Action::Paste)
                && let Some(window) = NSApplication::sharedApplication(self.mtm()).keyWindow()
                && self.owns_preview_window(&window)
            {
                if matches!(action, Action::SelectAll | Action::Copy)
                    && quick_look::embedded_preview_has_focus(&window)
                    && let Some(selector) = action.edit_selector()
                {
                    let app = NSApplication::sharedApplication(self.mtm());
                    // SAFETY: Only standard one-sender text-editing selectors.
                    unsafe { app.sendAction_to_from(selector, None, Some(sender)) };
                    return;
                }
                match action {
                    Action::Close => window.performClose(Some(sender)),
                    Action::SelectAll => self.enqueue(Command::SelectAllPreview),
                    Action::Copy => self.enqueue(Command::CopyPreview),
                    _ => {}
                }
                return;
            }
            if matches!(action, Action::Close) {
                // AppKit's About panel shares the document's menu. A close
                // there must never reach the archive behind the panel.
                let Some(key) = NSApplication::sharedApplication(self.mtm()).keyWindow() else {
                    return;
                };
                let document = self.ivars().split_view.get().and_then(|view| view.window());
                if !document.is_some_and(|window| std::ptr::eq(&*window, &*key)) {
                    key.performClose(Some(sender));
                    return;
                }
            }
            if let Some(selector) = action.edit_selector() {
                let app = NSApplication::sharedApplication(self.mtm());
                let history = matches!(action, Action::Undo | Action::Redo);
                if !history || app.keyWindow().is_some_and(|window| editing_text(&window)) {
                    // SAFETY: These are standard one-sender AppKit editing
                    // actions with the installed NSMenuItem as sender.
                    // A field with no undo stack must never undo a document edit.
                    if unsafe { app.sendAction_to_from(selector, None, Some(sender)) } || history {
                        return;
                    }
                }
                // NSWindow can claim Undo and Redo even when the list is
                // focused and its undo manager has no archive operations.
            }
            let tagged = action.tagged_command(sender.tag(), &self.ivars().state.borrow());
            if let Some(command) = tagged {
                if self.action_enabled(action, &self.ivars().state.borrow()) {
                    self.enqueue(command);
                }
                return;
            }
            self.perform(action);
        }

        // SAFETY: Installed only on the context menu items built in
        // `show_context_menu`, whose sender is an NSMenuItem.
        #[unsafe(method(runContextMenuItem:))]
        fn context_menu_item(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            if self.ivars().menu_open.get() {
                self.ivars().menu_choice.set(Some(tag));
            } else {
                self.enqueue(Command::ContextMenuChoice(usize::try_from(tag).ok()));
            }
        }

        // SAFETY: Sent by performSelector:withObject:afterDelay: below with a
        // nil object.
        #[unsafe(method(showPendingContextMenu:))]
        fn show_pending_context_menu(&self, _object: Option<&AnyObject>) {
            let Some((menu, point, view)) = self.ivars().pending_menu.borrow_mut().take() else {
                return;
            };
            self.ivars().menu_choice.set(None);
            self.ivars().menu_open.set(true);
            let poll = self.ivars().menu_dismiss.borrow().is_some().then(|| {
                *self.ivars().tracking_menu.borrow_mut() = Some(menu.clone());
                // SAFETY: pollContextMenuDismiss: is the one-object method
                // below; the timer retains this target until invalidated.
                let timer = unsafe {
                    NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                        0.05,
                        self,
                        sel!(pollContextMenuDismiss:),
                        None,
                        true,
                    )
                };
                // SAFETY: The common modes include the event tracking mode
                // the menu runs in; NSRunLoopCommonModes is a constant.
                unsafe {
                    NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes)
                };
                timer
            });
            // Tracking runs a nested run loop. It starts from the run loop,
            // not from inside winit's event handler, so the window keeps
            // drawing and winit's handler is never entered twice.
            let selected = menu.popUpMenuPositioningItem_atLocation_inView(None, point, Some(&view));
            if let Some(timer) = poll {
                timer.invalidate();
            }
            self.ivars().tracking_menu.borrow_mut().take();
            self.ivars().menu_dismiss.borrow_mut().take();
            self.ivars().menu_open.set(false);
            let choice = self.ivars().menu_choice.take();
            // A selection whose action has not arrived yet reports itself.
            if choice.is_some() || !selected {
                self.enqueue(Command::ContextMenuChoice(
                    choice.and_then(|tag| usize::try_from(tag).ok()),
                ));
            }
        }

        // SAFETY: Sent by the repeating NSTimer above with itself as the
        // object.
        #[unsafe(method(pollContextMenuDismiss:))]
        fn poll_context_menu_dismiss(&self, _timer: Option<&AnyObject>) {
            let close = self
                .ivars()
                .menu_dismiss
                .borrow()
                .as_ref()
                .is_some_and(|dismiss| dismiss());
            if close && let Some(menu) = self.ivars().tracking_menu.borrow().as_ref() {
                menu.cancelTracking();
            }
        }

        // SAFETY: Installed only on our NSSearchField target-action below.
        #[unsafe(method(searchChanged:))]
        fn search_changed(&self, sender: &NSSearchField) {
            if self.ivars().state.borrow().can_search {
                self.enqueue(Command::SearchQuery(sender.stringValue().to_string()));
            }
        }

        // SAFETY: Installed only on the Files NSSearchField.
        #[unsafe(method(filesSearchChanged:))]
        fn files_search_changed(&self, sender: &NSSearchField) {
            self.enqueue(Command::FilesSearchQuery(sender.stringValue().to_string()));
        }

        // SAFETY: Installed only on the Files refresh button.
        #[unsafe(method(refreshSelectedPlace:))]
        fn refresh_selected_place(&self, _sender: &NSButton) {
            self.enqueue(Command::RefreshSelectedPlace);
        }

        // SAFETY: Installed only on the two native startup buttons.
        #[unsafe(method(runStartupCommand:))]
        fn startup_command(&self, sender: &NSButton) {
            if let Some(action) = Action::from_tag(sender.tag()) {
                self.perform(action);
            }
        }

        #[unsafe(method(openInspectorPreview:))]
        fn open_inspector_preview(&self, _sender: &NSButton) {
            self.enqueue(Command::OpenPreviewWindow);
        }

        #[unsafe(method(copyInspectorHex:))]
        fn copy_inspector_hex(&self, _sender: &NSButton) {
            self.enqueue(Command::CopyInspectorHex);
        }

        #[unsafe(method(toggleInspectorMetadata:))]
        fn toggle_inspector_metadata(&self, _sender: &NSButton) {
            self.enqueue(Command::ToggleInspectorMetadata);
        }

        #[unsafe(method(reviewInspectorEncoding:))]
        fn review_inspector_encoding(&self, _sender: &NSButton) {
            self.enqueue(Command::FilenameEncoding);
        }

        // SAFETY: Installed only on the PDF preview window's button.
        #[unsafe(method(openPdfInQuickLook:))]
        fn open_pdf_in_quick_look(&self, sender: &NSButton) {
            if sender.window().is_some_and(|window| window.isKeyWindow() && self.owns_preview_window(&window)) {
                self.enqueue(Command::OpenPdfInQuickLook);
            }
        }

        // SAFETY: Installed only on the NSPathControl created in attach.
        #[unsafe(method(openArchivePath:))]
        fn open_archive_path(&self, sender: &NSControl) {
            // The clicked item is one of the items installed with setPathItems.
            // Its identity distinguishes repeated folder names.
            let level = unsafe {
                let clicked: Option<Retained<AnyObject>> = msg_send![sender, clickedPathItem];
                let items: Retained<NSArray<AnyObject>> = msg_send![sender, pathItems];
                clicked.and_then(|clicked| items.iter().position(|item| std::ptr::eq(&*item, &*clicked)))
            };
            if let Some(level) = level {
                self.enqueue(Command::OpenArchivePathLevel(level));
            }
        }

        #[unsafe(method(selectInspectorTab:))]
        fn select_inspector_tab(&self, sender: &NSControl) {
            // SAFETY: This selector is installed only on the native
            // NSSegmentedControl created in `attach`.
            let selected: isize = unsafe { msg_send![sender, selectedSegment] };
            if let Ok(tab) = u8::try_from(selected)
                && tab < 3
            {
                self.enqueue(Command::SelectInspectorTab(tab));
            }
        }

        // SAFETY: These selectors are installed only on the sheet controls
        // with the given one-object sender type.
        #[unsafe(method(filenameScopeChanged:))]
        fn filename_scope_changed(&self, sender: &NSPopUpButton) {
            if let Ok(index) = usize::try_from(sender.indexOfSelectedItem()) {
                self.enqueue(Command::FilenameReview(FilenameReviewAction::Scope(index)));
            }
        }

        #[unsafe(method(filenameEncodingChanged:))]
        fn filename_encoding_changed(&self, sender: &NSPopUpButton) {
            if let Ok(index) = usize::try_from(sender.indexOfSelectedItem()) {
                self.enqueue(Command::FilenameReview(FilenameReviewAction::Encoding(index)));
            }
        }

        #[unsafe(method(filenameRecoveryChanged:))]
        fn filename_recovery_changed(&self, sender: &NSButton) {
            self.enqueue(Command::FilenameReview(FilenameReviewAction::Recovery(sender.state() == NSControlStateValueOn)));
        }

        #[unsafe(method(filenameRememberChanged:))]
        fn filename_remember_changed(&self, sender: &NSButton) {
            self.enqueue(Command::FilenameReview(FilenameReviewAction::Remember(sender.state() == NSControlStateValueOn)));
        }

        #[unsafe(method(resetFilenameReview:))]
        fn reset_filename_review(&self, _sender: &NSButton) {
            self.enqueue(Command::FilenameReview(FilenameReviewAction::Reset));
        }

        #[unsafe(method(forgetFilenameReview:))]
        fn forget_filename_review(&self, _sender: &NSButton) {
            self.enqueue(Command::FilenameReview(FilenameReviewAction::Forget));
        }

        #[unsafe(method(applyFilenameReview:))]
        fn apply_filename_review(&self, _sender: &NSButton) {
            self.enqueue(Command::FilenameReview(FilenameReviewAction::Apply));
        }

        #[unsafe(method(cancelFilenameReview:))]
        fn cancel_filename_review(&self, _sender: &NSButton) {
            self.enqueue(Command::FilenameReview(FilenameReviewAction::Cancel));
        }

        // SAFETY: The extraction panel installs these selectors only on native controls of the matching type.
        #[unsafe(method(changeExtractionFormChoice:))]
        fn change_extraction_form_choice(&self, sender: &NSPopUpButton) {
            if let Some(command) = self.ivars().extraction_form.get().and_then(|sheet| sheet.changed_popup(sender)) {
                self.enqueue(command);
            }
        }

        #[unsafe(method(runExtractionFormButton:))]
        fn run_extraction_form_button(&self, sender: &NSButton) {
            if let Some(command) = self.ivars().extraction_form.get().and_then(|sheet| sheet.button_pressed(sender)) {
                self.enqueue(command);
            }
        }

        // SAFETY: Targets are the matching native button and popup controls in the conflict sheet.
        #[unsafe(method(extractConflictChoice:))]
        fn change_extraction_conflict_choice(&self, sender: &NSPopUpButton) {
            if let Some(command) = self.ivars().extraction_conflicts.get().and_then(|sheet| sheet.changed_choice(sender)) {
                self.enqueue(command);
            }
        }

        #[unsafe(method(extractConflictButton:))]
        fn run_extraction_conflict_button(&self, sender: &NSButton) {
            if let Some(command) = self.ivars().extraction_conflicts.get().and_then(|sheet| sheet.pressed(sender)) {
                self.enqueue(command);
            }
        }

        // SAFETY: Only the progress sheet's NSButtons send this selector.
        #[unsafe(method(extractionProgressButton:))]
        fn run_extraction_progress_button(&self, sender: &NSButton) {
            if let Some(command) = self.ivars().extraction_progress.get().and_then(|sheet| sheet.pressed(sender)) {
                self.enqueue(command);
            }
        }

    }
);

impl ShellTarget {
    /// The menu commands that belong to a form window while it has the
    /// keyboard. Its text and tables must never edit the archive. False
    /// leaves the command to the workspace.
    fn form_window_command(
        &self,
        window: &form::FormPanel,
        action: Action,
        sender: &NSMenuItem,
    ) -> bool {
        match action {
            Action::Close => window.close_from_menu(),
            Action::Search => {
                window.find();
            }
            Action::DeselectAll => {}
            _ => {
                let Some(selector) = action.edit_selector() else {
                    return false;
                };
                let app = NSApplication::sharedApplication(self.mtm());
                // SAFETY: These are AppKit's one-sender text-editing
                // selectors. Nothing happens when no view takes one.
                unsafe { app.sendAction_to_from(selector, None, Some(sender)) };
            }
        }
        true
    }

    /// Tab in the toolbar's search field goes to the overflow button, as in
    /// other toolbars, when the buttons are Tab stops (#781). AppKit has it
    /// after the field, and after it the first button of the toolbar again.
    fn focus_overflow_button(&self, search: &NSControl) -> bool {
        let (Some(toolbar), Some(window)) = (self.ivars().toolbar.get(), search.window()) else {
            return false;
        };
        NSApplication::sharedApplication(self.mtm()).isFullKeyboardAccessEnabled()
            && overflow_button(toolbar, search)
                .is_some_and(|button| window.makeFirstResponder(Some(&button)))
    }

    /// Tab on the toolbar's buttons, where AppKit has another next stop. The
    /// order is the buttons, the search field, the overflow button and the
    /// archive list. After the overflow button AppKit starts the toolbar again,
    /// and in full screen it has that button before the field (#781). False
    /// leaves the key to AppKit.
    fn tab_in_toolbar(&self, window: &NSWindow, focused: &NSView, forward: bool) -> bool {
        let Some(toolbar) = self.ivars().toolbar.get() else {
            return false;
        };
        let on_button = is_overflow_button(toolbar, focused);
        if on_button && forward {
            self.enqueue(Command::LeaveControl {
                control: WorkspaceControl::ToolbarOverflow,
                forward,
            });
            return true;
        }
        let Some(search) = search_field(toolbar) else {
            return false;
        };
        // SAFETY: AppKit returns a live view of the window, or none.
        let next = |view: &NSView| unsafe { view.nextValidKeyView() };
        // The button AppKit has before the field in full screen.
        let before_both = || {
            !focused.isDescendantOf(&search)
                && next(focused).is_some_and(|button| {
                    is_overflow_button(toolbar, &button)
                        && next(&button).is_some_and(|after| after.isDescendantOf(&search))
                })
        };
        (on_button || (forward && before_both())) && focus_search_field(window, &search)
    }

    /// Handles Escape and Tab in the two search fields. False leaves the
    /// command to AppKit.
    fn leave_search_field(&self, control: &NSControl, command: Sel) -> bool {
        let action = control.action();
        let files = action == Some(sel!(filesSearchChanged:));
        if !files && action != Some(sel!(searchChanged:)) {
            return false;
        }
        let forward = command == sel!(insertTab:);
        if forward && !files && self.focus_overflow_button(control) {
            return true;
        }
        if forward || command == sel!(insertBacktab:) {
            // The workspace is one view in the key view loop, which does
            // not lead from a search field back into it (#711).
            self.enqueue(if files {
                Command::LeaveControl {
                    control: WorkspaceControl::FilesSearch,
                    forward,
                }
            } else {
                Command::LeaveSearch
            });
            return true;
        }
        if files || command != sel!(cancelOperation:) {
            return false;
        }
        // Escape clears the search and returns the keyboard to the list.
        // macOS 15 does so for a toolbar search item; macOS 26 clears
        // the text and leaves the keyboard in the field.
        if let Some(toolbar) = control.window().and_then(|window| window.toolbar()) {
            for item in toolbar.items() {
                if let Ok(search) = item.downcast::<NSSearchToolbarItem>() {
                    search.endSearchInteraction();
                }
            }
        }
        control.setStringValue(&NSString::new());
        if self.ivars().state.borrow().can_search {
            self.enqueue(Command::SearchQuery(String::new()));
        }
        self.enqueue(Command::LeaveSearch);
        true
    }

    fn new(
        mtm: MainThreadMarker,
        edition: Edition<'_>,
        wake: impl Fn() + 'static,
    ) -> Retained<Self> {
        let left_out = RefCell::new(left_out_tags(edition.offers));
        let allocated = Self::alloc(mtm).set_ivars(TargetIvars {
            queue: RefCell::new(VecDeque::new()),
            state: RefCell::new(State::default()),
            preview_window: RefCell::new(None),
            wake: Box::new(wake),
            toolbar: OnceCell::new(),
            text_toolbar: Cell::new(Some(false)),
            split_view: OnceCell::new(),
            search_width: RefCell::new(None),
            filename_review: OnceCell::new(),
            extraction_form: OnceCell::new(),
            extraction_conflicts: OnceCell::new(),
            extraction_progress: OnceCell::new(),
            open_path: RefCell::new(None),
            menu_items: RefCell::new(Vec::new()),
            preset_menus: RefCell::new(Vec::new()),
            recent_menu: OnceCell::new(),
            folder_menu: OnceCell::new(),
            open_as_folder: OnceCell::new(),
            register_items: Cell::new(true),
            edition: edition.name.map(str::to_owned),
            application: edition.application.to_owned(),
            command_line_tool: edition.command_line_tool,
            spotlight_importer: edition.spotlight_importer,
            left_out,
            withheld_items: RefCell::new(Vec::new()),
            pending_menu: RefCell::new(None),
            menu_open: Cell::new(false),
            menu_choice: Cell::new(None),
            tracking_menu: RefCell::new(None),
            menu_dismiss: RefCell::new(None),
        });
        // SAFETY: NSObject.init has this exact signature; ivars are initialized
        // before the superclass initializer can expose the object to AppKit.
        unsafe { msg_send![super(allocated), init] }
    }

    fn enqueue(&self, command: Command) {
        {
            let mut queue = self.ivars().queue.borrow_mut();
            // Native typing may deliver several changes before a renderer frame.
            // Keep their final text without reordering unrelated user commands.
            if matches!(
                (&command, queue.back()),
                (Command::SearchQuery(_), Some(Command::SearchQuery(_)))
                    | (
                        Command::FilesSearchQuery(_),
                        Some(Command::FilesSearchQuery(_))
                    )
            ) {
                queue.pop_back();
            }
            queue.push_back(command);
        }
        (self.ivars().wake)();
    }

    fn extraction_sheet_visible(&self) -> bool {
        let fields = self.ivars();
        fields
            .extraction_form
            .get()
            .is_some_and(extraction_form::ExtractionSheet::is_visible)
            || fields
                .extraction_conflicts
                .get()
                .is_some_and(extraction_conflicts::ConflictSheet::is_visible)
            || fields
                .extraction_progress
                .get()
                .is_some_and(extraction_progress::ProgressSheet::is_visible)
    }

    fn action_enabled(&self, action: Action, state: &State) -> bool {
        action.enabled(state)
            && (!matches!(
                action,
                Action::FilesSearch
                    | Action::PreviousPane
                    | Action::NextPane
                    | Action::Undo
                    | Action::Redo
            ) || self
                .ivars()
                .split_view
                .get()
                .and_then(|view| view.window())
                .is_some_and(|window| window.isKeyWindow() && window.attachedSheet().is_none()))
    }

    fn leaves_out(&self, action: Action) -> bool {
        self.ivars().left_out.borrow().contains(&(action as isize))
    }

    /// Hide the items of left-out commands in `menu`, then the submenus that have
    /// nothing else and the separators that divide nothing anymore, and show the
    /// rest. The items stay in the menu, as the level can change while the app
    /// runs. AppKit does not run the shortcut of a hidden item. Returns whether
    /// anything is left.
    fn hide_left_out(&self, menu: &NSMenu) -> bool {
        // An item since the last separator, and that separator.
        let mut divided = false;
        let mut last: Option<Retained<NSMenuItem>> = None;
        for item in menu.itemArray() {
            if item.isSeparatorItem() {
                item.setHidden(!divided);
                if divided {
                    last = Some(item);
                }
                divided = false;
                continue;
            }
            if let Some(submenu) = item.submenu() {
                item.setHidden(!self.hide_left_out(&submenu));
            } else if (1..SORT_COLUMN_TAG).contains(&item.tag()) {
                // Column and preset items use their own tag ranges.
                item.setHidden(self.ivars().left_out.borrow().contains(&item.tag()));
            } else if [CREATE_PRESET_TAG, EXTRACT_PRESET_TAG]
                .iter()
                .any(|base| preset(item.tag(), *base).is_some())
            {
                item.setHidden(self.leaves_out(Action::EditPresets));
            }
            if !item.isHidden() {
                divided = true;
                last = None;
            }
        }
        if let Some(separator) = last {
            separator.setHidden(true);
        }
        divided || menu.itemArray().iter().any(|item| !item.isHidden())
    }

    /// Follow a change of what the edition has (#1161). Returns whether there was
    /// one.
    fn set_offers(&self, offers: &dyn Fn(&Command) -> bool) -> bool {
        let left_out = left_out_tags(offers);
        let before = self.ivars().left_out.replace(left_out);
        before != *self.ivars().left_out.borrow()
    }

    /// [`Self::set_offers`], and give the menu bar `main` and `toolbar` what is offered now.
    fn follow_offers(&self, offers: &dyn Fn(&Command) -> bool, main: &NSMenu, toolbar: &NSToolbar) {
        if !self.set_offers(offers) {
            return;
        }
        self.renew_toolbar(toolbar);
        let state = self.ivars().state.borrow().clone();
        self.update_preset_menus(toolbar, &state);
        self.hide_left_out(main);
    }

    /// Rebuild groups in place. If the edition removes the last button in
    /// a group, keep its position until an edition offers it again.
    fn renew_toolbar(&self, toolbar: &NSToolbar) {
        let offered = self.offered_identifiers(&allowed_identifiers()).to_vec();
        let mut withheld = self.ivars().withheld_items.take();
        let autosave = toolbar.autosavesConfiguration();
        toolbar.setAutosavesConfiguration(false);
        // From the end, as an item that goes moves the ones after it.
        for (index, item) in toolbar.items().to_vec().into_iter().enumerate().rev() {
            let identifier = item.itemIdentifier();
            let id = identifier.to_string();
            if !matches!(
                id.as_str(),
                ARCHIVE_GROUP | EDIT_GROUP | MODE_GROUP | INSPECTOR | INSPECTOR_GROUP | SHARE
            ) {
                continue;
            }
            if !offered.contains(&identifier) {
                toolbar.removeItemAtIndex(index as isize);
                withheld.push((index, identifier));
            } else if matches!(id.as_str(), ARCHIVE_GROUP | EDIT_GROUP | MODE_GROUP) {
                toolbar.removeItemAtIndex(index as isize);
                toolbar.insertItemWithItemIdentifier_atIndex(&identifier, index as isize);
            }
        }
        withheld.sort_by_key(|(index, _)| *index);
        withheld.retain(|(index, identifier)| {
            if !offered.contains(identifier) {
                return true;
            }
            let items = toolbar.items();
            if !items
                .iter()
                .any(|item| item.itemIdentifier() == *identifier)
            {
                let position = (*index).min(items.count());
                toolbar.insertItemWithItemIdentifier_atIndex(identifier, position as isize);
            }
            false
        });
        self.ivars().withheld_items.replace(withheld);
        toolbar.setAutosavesConfiguration(autosave);
    }

    // AppKit renders a segmented control as one inert group label in
    // Text Only. Replace just those groups with individually routed titles.
    // The toolbar context menu can also change the display mode.
    fn refresh_toggle_style(&self, toolbar: &NSToolbar) {
        let autosave = toolbar.autosavesConfiguration();
        toolbar.setAutosavesConfiguration(false);
        for (index, item) in toolbar.items().to_vec().into_iter().enumerate() {
            let id = item.itemIdentifier();
            if !matches!(
                id.to_string().as_str(),
                MODE_GROUP | INSPECTOR_GROUP | INSPECTOR
            ) {
                continue;
            }
            // Discard the old overflow validators as well as their buttons.
            let retired = if let Some(group) = item.downcast_ref::<NSToolbarItemGroup>() {
                group.subitems().to_vec()
            } else {
                vec![item]
            };
            let menus: Vec<_> = retired
                .iter()
                .filter_map(|button| button.menuFormRepresentation())
                .collect();
            self.ivars()
                .menu_items
                .borrow_mut()
                .retain(|(_, item)| !menus.contains(item));
            toolbar.removeItemAtIndex(index as isize);
            toolbar.insertItemWithItemIdentifier_atIndex(&id, index as isize);
        }
        toolbar.setAutosavesConfiguration(autosave);
    }

    /// The toolbar items of `identifiers` with at least one button that the
    /// edition has. `group` takes the single buttons out.
    fn offered_identifiers(&self, identifiers: &NSArray<NSString>) -> Retained<NSArray<NSString>> {
        let mut offered = identifiers.to_vec();
        offered.retain(|identifier| {
            let buttons: &[Action] = match &*identifier.to_string() {
                ARCHIVE_GROUP => &[
                    Action::ExtractAll,
                    Action::Save,
                    Action::Test,
                    Action::MoveOther,
                ],
                EDIT_GROUP => &[
                    Action::AddFiles,
                    Action::Preview,
                    Action::Delete,
                    Action::NewFolder,
                ],
                MODE_GROUP => &[Action::Collect, Action::DirectMode],
                SHARE => &[Action::ShareArchive],
                INSPECTOR => &[Action::Inspector],
                INSPECTOR_GROUP => {
                    return !self.leaves_out(Action::Inspector)
                        && !self.leaves_out(Action::ShareArchive);
                }
                _ => return true,
            };
            buttons.iter().any(|action| !self.leaves_out(*action))
        });
        NSArray::from_retained_slice(&offered)
    }

    fn perform(&self, action: Action) {
        if self.leaves_out(action) || !self.action_enabled(action, &self.ivars().state.borrow()) {
            return;
        }
        if let Some(toolbar) = self.ivars().toolbar.get() {
            let display = match action {
                Action::IconsOnly => Some(NSToolbarDisplayMode::IconOnly),
                Action::IconsAndLabels => Some(NSToolbarDisplayMode::IconAndLabel),
                Action::TextOnly => Some(NSToolbarDisplayMode::LabelOnly),
                _ => None,
            };
            if let Some(display) = display {
                toolbar.setDisplayMode(display);
                (self.ivars().wake)();
                return;
            }
            match action {
                Action::CustomizeToolbar => {
                    // SAFETY: The sender may be nil; AppKit opens its own
                    // customization sheet on the toolbar's window.
                    unsafe { toolbar.runCustomizationPalette(None) };
                    return;
                }
                Action::ToggleToolbar => {
                    toolbar.setVisible(!toolbar.isVisible());
                    (self.ivars().wake)();
                    return;
                }
                _ => {}
            }
        }
        if matches!(action, Action::InstallCli | Action::RemoveCli) {
            if crate::DIRECT_DOWNLOAD && self.ivars().command_line_tool {
                let task = if matches!(action, Action::InstallCli) {
                    cli_tool::Task::Install
                } else {
                    cli_tool::Task::Remove
                };
                let appearance = self.ivars().state.borrow().appearance;
                cli_tool::choose(task, appearance);
            }
            return;
        }
        if matches!(action, Action::InstallSpotlight | Action::RemoveSpotlight) {
            if crate::DIRECT_DOWNLOAD && self.ivars().spotlight_importer {
                let task = if matches!(action, Action::InstallSpotlight) {
                    spotlight::Task::Install
                } else {
                    spotlight::Task::Remove
                };
                let appearance = self.ivars().state.borrow().appearance;
                spotlight::choose(task, appearance);
            }
            return;
        }
        if matches!(action, Action::Favorites) {
            // ArcForge owns one pane transition; the semantic AppKit split
            // view follows its live divider in `update_side_panes`.
            self.enqueue(Command::ToggleFavorites);
            return;
        }
        if let Some(command) = action.command() {
            self.enqueue(command);
        }
    }

    fn make_item(&self, identifier: &str) -> Option<Retained<NSToolbarItem>> {
        // The tracking separator gives AppKit ownership of the titlebar
        // section. The sidebar toggle is a standard identifier, so AppKit
        // creates and positions it itself instead of asking this delegate for
        // an ArcForge-drawn approximation.
        let sidebar_separator = unsafe { NSToolbarSidebarTrackingSeparatorItemIdentifier };
        let item = match identifier {
            id if id == sidebar_separator.to_string() => {
                let split_view = self.ivars().split_view.get()?;
                let class = objc2::runtime::AnyClass::get(c"NSTrackingSeparatorToolbarItem")
                    .expect("NSTrackingSeparatorToolbarItem is available on macOS 11+");
                // SAFETY: split_view is retained in this target, belongs to
                // the same window, and divider zero is its sidebar boundary.
                unsafe {
                    msg_send![
                        class,
                        trackingSeparatorToolbarItemWithIdentifier: sidebar_separator,
                        splitView: &**split_view,
                        dividerIndex: 0isize
                    ]
                }
            }
            ARCHIVE_GROUP => self.group(
                ARCHIVE_GROUP,
                "Archive",
                &[
                    self.extract_item(),
                    self.button("save", "Save", "doc.zipper", Action::Save),
                    self.button("test", "Test", "checkmark.square", Action::Test),
                    self.move_item(),
                ],
            ),
            EDIT_GROUP => self.group(
                EDIT_GROUP,
                "Files",
                &[
                    self.button("add", "Add", "archivebox", Action::AddFiles),
                    self.button("view", "View", "doc.text.magnifyingglass", Action::Preview),
                    self.button("delete", "Delete", "trash", Action::Delete),
                    self.button(
                        "new-folder",
                        "New Folder",
                        "folder.badge.plus",
                        Action::NewFolder,
                    ),
                ],
            ),
            MODE_GROUP => self.modes_toolbar_group(),
            SHARE => {
                let item = self.button(SHARE, "Share", "square.and.arrow.up", Action::ShareArchive);
                item.setVisibilityPriority(NSToolbarItemVisibilityPriorityHigh);
                item
            }
            SEARCH => self.search_item(),
            INSPECTOR | INSPECTOR_GROUP => self.inspector_toolbar_group(identifier),
            _ => return None,
        };
        update_toolbar_item(&item, &self.ivars().state.borrow());
        Some(item)
    }

    fn button(
        &self,
        identifier: &str,
        title: &str,
        symbol: &str,
        action: Action,
    ) -> Retained<NSToolbarItem> {
        let item = NSToolbarItem::initWithItemIdentifier(
            NSToolbarItem::alloc(self.mtm()),
            &NSString::from_str(identifier),
        );
        configure_item(&item, title, symbol, action);
        // SAFETY: ShellTarget is retained by NativeShell until all installed
        // controls are detached. The selector accepts one checked ObjC sender.
        unsafe {
            item.setTarget(Some(self));
            item.setAction(Some(sel!(runToolbarCommand:)));
        }
        // Supply a separately typed menu action and explicit tag for AppKit's
        // narrow-window overflow instead of relying on its generated defaults.
        let overflow = self.make_menu_item(title, "", action);
        item.setMenuFormRepresentation(Some(&overflow));
        item
    }

    fn group(
        &self,
        identifier: &str,
        label: &str,
        items: &[Retained<NSToolbarItem>],
    ) -> Retained<NSToolbarItem> {
        let group = NSToolbarItemGroup::initWithItemIdentifier(
            NSToolbarItemGroup::alloc(self.mtm()),
            &NSString::from_str(identifier),
        );
        let offered: Vec<_> = items
            .iter()
            .filter(|item| !self.ivars().left_out.borrow().contains(&item.tag()))
            .cloned()
            .collect();
        // AppKit presents the group label as the name of a lone button.
        // Keep the customization identifier across edition changes, but
        // name the action that remains (View in the read-only edition).
        let label = match offered.as_slice() {
            [only] if identifier == EDIT_GROUP => only.label(),
            _ => NSString::from_str(label),
        };
        group.setLabel(&label);
        group.setPaletteLabel(&label);
        group.setSubitems(&NSArray::from_retained_slice(&offered));
        group.setControlRepresentation(NSToolbarItemGroupControlRepresentation::Expanded);
        group.setAutovalidates(false);
        group.into_super()
    }

    fn startup_button(&self, label: &str, identifier: &str, action: Action) -> Retained<NSButton> {
        let button = NSButton::new(self.mtm());
        let label = NSString::from_str(label);
        button.setTitle(&label);
        button.setTag(action as isize);
        button.setBezelStyle(NSBezelStyle::Push);
        button.setControlSize(NSControlSize::Large);
        button.setHidden(true);
        // SAFETY: NativeShell retains the target through button removal.
        unsafe {
            button.setTarget(Some(self));
            button.setAction(Some(sel!(runStartupCommand:)));
            let _: () = msg_send![&*button, setAccessibilityLabel: &*label];
            let identifier = NSString::from_str(identifier);
            let _: () = msg_send![&*button, setAccessibilityIdentifier: &*identifier];
        }
        button
    }

    /// The segments offered in this edition, in display order.
    fn mode_actions(&self) -> Vec<Action> {
        [Action::Collect, Action::DirectMode]
            .into_iter()
            .filter(|action| !self.leaves_out(*action))
            .collect()
    }

    fn modes_toolbar_group(&self) -> Retained<NSToolbarItem> {
        let segments: Vec<_> = self
            .mode_actions()
            .into_iter()
            .map(|action| match action {
                Action::Collect => ToolbarSegment {
                    identifier: "collect",
                    title: "Collect",
                    tooltip: "Collect copied files for a new archive",
                    symbol: "tray.and.arrow.down",
                    action,
                },
                _ => ToolbarSegment {
                    identifier: "direct",
                    title: "Direct Mode",
                    tooltip: "Direct Mode: save each change at once",
                    symbol: "archivebox",
                    action,
                },
            })
            .collect();
        self.selectable_group(MODE_GROUP, "Modes", &segments)
    }

    // Existing customized toolbars may still contain the two-segment group.
    fn inspector_toolbar_group(&self, identifier: &str) -> Retained<NSToolbarItem> {
        let combined = identifier == INSPECTOR_GROUP;
        let inspector = ToolbarSegment {
            identifier: INSPECTOR,
            title: "Inspector",
            tooltip: "Inspector",
            symbol: if combined { "info" } else { "sidebar.right" },
            action: Action::Inspector,
        };
        if !combined {
            return self.selectable_group(INSPECTOR, "Inspector", &[inspector]);
        }
        let share = ToolbarSegment {
            identifier: SHARE,
            title: "Share",
            tooltip: "Share",
            symbol: "square.and.arrow.up",
            action: Action::ShareArchive,
        };
        self.selectable_group(INSPECTOR_GROUP, "Inspector and Share", &[inspector, share])
    }

    // SelectAny lets AppKit distinguish a selected toggle from a disabled
    // action, including when Inspector is the only segment.
    fn selectable_group(
        &self,
        identifier: &str,
        title: &str,
        segments: &[ToolbarSegment],
    ) -> Retained<NSToolbarItem> {
        let labels: Vec<_> = segments
            .iter()
            .map(|s| NSString::from_str(s.title))
            .collect();
        let images: Option<Vec<_>> = segments
            .iter()
            .zip(&labels)
            .map(|(segment, label)| {
                NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(segment.symbol),
                    Some(label),
                )
            })
            .collect();
        let text_only = self
            .ivars()
            .toolbar
            .get()
            .is_some_and(|toolbar| toolbar.displayMode() == NSToolbarDisplayMode::LabelOnly);
        // The palette can reinstall the default set in another style
        // and switch back before the next document update.
        if self.ivars().register_items.get() && self.ivars().text_toolbar.get() != Some(text_only) {
            self.ivars().text_toolbar.set(None);
        }
        let Some(images) = images.filter(|images| !images.is_empty() && !text_only) else {
            let buttons: Vec<_> = segments
                .iter()
                .map(|s| {
                    let item = self.button(s.identifier, s.title, s.symbol, s.action);
                    item.setToolTip(Some(&NSString::from_str(s.tooltip)));
                    item
                })
                .collect();
            if identifier == INSPECTOR {
                let item = buttons
                    .into_iter()
                    .next()
                    .expect("Inspector has one action");
                item.setVisibilityPriority(NSToolbarItemVisibilityPriorityHigh);
                return item;
            }
            let group = self.group(identifier, title, &buttons);
            if identifier == INSPECTOR_GROUP {
                group.setVisibilityPriority(NSToolbarItemVisibilityPriorityHigh);
            }
            return group;
        };
        let selector = if identifier == MODE_GROUP {
            sel!(toggleGroupedMode:)
        } else {
            sel!(toggleGroupedInspector:)
        };
        // SAFETY: The shell retains this target. Each selector takes one
        // NSToolbarItemGroup sender. The images and labels align by index.
        let group = unsafe {
            NSToolbarItemGroup::groupWithItemIdentifier_images_selectionMode_labels_target_action(
                &NSString::from_str(identifier),
                &NSArray::from_retained_slice(&images),
                NSToolbarItemGroupSelectionMode::SelectAny,
                Some(&NSArray::from_retained_slice(&labels)),
                Some(self),
                Some(selector),
                self.mtm(),
            )
        };
        let label = NSString::from_str(title);
        group.setLabel(&label);
        group.setPaletteLabel(&label);
        group.setControlRepresentation(NSToolbarItemGroupControlRepresentation::Expanded);
        group.setAutovalidates(false);
        if identifier != MODE_GROUP {
            group.setVisibilityPriority(NSToolbarItemVisibilityPriorityHigh);
        }
        for (item, segment) in group.subitems().into_iter().zip(segments) {
            item.setTag(segment.action as isize);
            item.setAutovalidates(false);
            item.setToolTip(Some(&NSString::from_str(segment.tooltip)));
            let overflow = self.make_menu_item(segment.title, "", segment.action);
            item.setMenuFormRepresentation(Some(&overflow));
        }
        group.into_super()
    }

    fn extract_item(&self) -> Retained<NSToolbarItem> {
        let item = NSMenuToolbarItem::initWithItemIdentifier(
            NSMenuToolbarItem::alloc(self.mtm()),
            &NSString::from_str("extract"),
        );
        configure_item(&item, "Extract", "square.and.arrow.up", Action::ExtractAll);
        item.setShowsIndicator(true);
        let menu = new_menu(self.mtm(), "Extract");
        self.add_menu_item(&menu, "Extract All", "", Action::Unavailable);
        for destination in ["Downloads", "Documents", "Desktop"] {
            let destination = self.add_menu_item(&menu, destination, "", Action::Unavailable);
            destination.setToolTip(Some(&NSString::from_str("Quick destinations are planned")));
        }
        self.add_menu_item(&menu, "Other Folder…", "r", Action::ExtractAll);
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        self.add_menu_item(&menu, "Extract Selected…", "", Action::ExtractSelected);
        if !self.leaves_out(Action::EditPresets) {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            self.add_menu_item(&menu, "Extract with Preset", "", Action::Unavailable);
            self.add_menu_item(&menu, "Edit Presets…", "", Action::EditPresets);
            self.list_presets(&menu, PresetList::Extract, &self.ivars().state.borrow());
        }
        item.setMenu(&menu);
        item.into_super()
    }

    /// A submenu of File or Archive with the saved presets (#48).
    fn preset_menu(&self, title: &str, list: PresetList) -> Retained<NSMenu> {
        let menu = new_menu(self.mtm(), title);
        self.add_menu_item(&menu, "Edit Presets…", "", Action::EditPresets);
        self.list_presets(&menu, list, &self.ivars().state.borrow());
        self.ivars()
            .preset_menus
            .borrow_mut()
            .push((list, menu.clone()));
        menu
    }

    /// List the saved presets above Edit Presets…, with a separator after
    /// them. The item that leaves out a preset is there only while one of
    /// them is the default.
    fn list_presets(&self, menu: &NSMenu, list: PresetList, state: &State) {
        // The Extract menu of the toolbar has none in an edition without them.
        if menu.indexOfItemWithTag(Action::EditPresets as isize) < 0 {
            return;
        }
        let (action, base) = list.action();
        let presets = list.presets(state);
        let mut listed = false;
        for item in menu.itemArray() {
            if preset(item.tag(), base).is_some() {
                listed = true;
                menu.removeItem(&item);
            }
        }
        let edit = || menu.indexOfItemWithTag(Action::EditPresets as isize);
        if listed {
            // The separator after them.
            menu.removeItemAtIndex(edit() - 1);
        }
        let first = edit();
        // An edition without presets lists none of those that another one saved.
        let offered = !self.leaves_out(Action::EditPresets);
        let none = (offered && presets.has_default).then_some((0, "No Preset"));
        let count = if offered { PRESETS } else { 0 };
        let titles = presets.titles.iter().take(count).map(String::as_str);
        for ((offset, title), index) in (1..).zip(titles).chain(none).zip(first..) {
            let item = self.make_menu_item(title, "", action);
            item.setTag(base + offset);
            menu.insertItem_atIndex(&item, index);
        }
        if edit() > first {
            menu.insertItem_atIndex(&NSMenuItem::separatorItem(self.mtm()), edit());
        }
    }

    /// Give every menu with presets the ones of `state`.
    fn update_preset_menus(&self, toolbar: &NSToolbar, state: &State) {
        // The items of the former lists are gone with them.
        self.ivars()
            .menu_items
            .borrow_mut()
            .retain(|(action, _)| !matches!(action, Action::CreatePreset | Action::ExtractPreset));
        for menu in toolbar_menus(toolbar, Action::ExtractAll) {
            self.list_presets(&menu, PresetList::Extract, state);
        }
        for (list, menu) in self.ivars().preset_menus.borrow().iter() {
            self.list_presets(menu, *list, state);
        }
    }

    fn update_recent_menu(&self, menu: &NSMenu, state: &State) {
        self.ivars().menu_items.borrow_mut().retain(|(action, _)| {
            !matches!(
                action,
                Action::OpenRecentArchive
                    | Action::RemoveRecentArchive
                    | Action::ClearRecentArchives
            )
        });
        for item in menu.itemArray() {
            menu.removeItem(&item);
        }
        if !state.recent_archives.is_empty() {
            let remove = new_menu(self.mtm(), "Remove from Recents");
            let names = state.recent_archives.iter().take(RECENT_TAG_COUNT);
            for ((_, title), index) in names.zip(0..) {
                let item = self.add_menu_item(menu, title, "", Action::OpenRecentArchive);
                item.setTag(OPEN_RECENT_TAG + index);
                let item = self.add_menu_item(&remove, title, "", Action::RemoveRecentArchive);
                item.setTag(REMOVE_RECENT_TAG + index);
            }
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            add_submenu(menu, "Remove from Recents", &remove, self.mtm());
        }
        self.add_menu_item(
            menu,
            "Clear Recent Archives",
            "",
            Action::ClearRecentArchives,
        );
    }

    /// File > Archive Folders: each open folder with its own commands.
    fn update_folder_menu(&self, menu: &NSMenu, state: &State) {
        self.ivars().menu_items.borrow_mut().retain(|(action, _)| {
            !matches!(action, Action::ArchiveFolder | Action::StopFolderRead)
        });
        for item in menu.itemArray() {
            menu.removeItem(&item);
        }
        // A restricted build has no volumes to manage. Leave the submenu
        // empty so a later change of purchase level cannot bring it back.
        if state.no_folders.is_some() {
            return;
        }
        for (folder, index) in state.archive_folders.iter().zip(0..) {
            let commands = new_menu(self.mtm(), &folder.title);
            let waits = folder.waits_for.as_deref();
            for (title, action, offset) in [
                (Some("Show in Finder".to_owned()), Action::ArchiveFolder, 0),
                (Some("Eject".to_owned()), Action::ArchiveFolder, 1),
                (
                    waits.map(|name| format!("Stop Reading “{name}”")),
                    Action::StopFolderRead,
                    2,
                ),
            ] {
                if let Some(title) = title {
                    let item = self.add_menu_item(&commands, &title, "", action);
                    item.setTag(FOLDER_TAG + index * FOLDER_ITEMS.len() as isize + offset);
                }
            }
            add_submenu(menu, &folder.title, &commands, self.mtm());
        }
        if state.archive_folders.is_empty() {
            self.add_menu_item(menu, "No Open Folders", "", Action::Unavailable);
        }
    }

    /// Say why the command is not there for this edition or this Mac.
    fn explain_folders(&self, state: &State) {
        if let Some(item) = self.ivars().open_as_folder.get() {
            let reason = state.no_folders.map(NSString::from_str);
            item.setToolTip(reason.as_deref());
        }
    }

    /// List the folders the user added below Downloads (#67). The menu
    /// belongs to the toolbar item, so AppKit is not showing it while the
    /// workspace sends a new state.
    fn list_move_places(&self, menu: &NSMenu, state: &State) {
        for item in menu.itemArray() {
            if move_place(item.tag()).is_some() {
                menu.removeItem(&item);
            }
        }
        let first = menu.indexOfItemWithTag(Action::MoveDownloads as isize) + 1;
        for ((title, available), index) in state.move_places.iter().zip(0..) {
            // SAFETY: runMenuCommand: takes the NSMenuItem that sends it.
            let item = unsafe {
                menu.insertItemWithTitle_action_keyEquivalent_atIndex(
                    &NSString::from_str(title),
                    Some(sel!(runMenuCommand:)),
                    &NSString::new(),
                    first + index,
                )
            };
            item.setTag(MOVE_PLACE_TAG + index);
            item.setEnabled(*available && Action::MovePlace.enabled(state));
            // SAFETY: The retained ShellTarget implements this item's action.
            unsafe { item.setTarget(Some(self)) };
        }
    }

    fn update_move_menus(&self, toolbar: &NSToolbar, state: &State) {
        for menu in toolbar_menus(toolbar, Action::MoveOther) {
            self.list_move_places(&menu, state);
        }
    }

    /// Move the archive file, as BetterZip's Move menu does: the Trash,
    /// the usual folders, the folders the user added, or a folder from the
    /// Open panel. Clicking the button itself opens the panel.
    fn move_item(&self) -> Retained<NSToolbarItem> {
        let item = NSMenuToolbarItem::initWithItemIdentifier(
            NSMenuToolbarItem::alloc(self.mtm()),
            &NSString::from_str("move"),
        );
        configure_item(&item, "Move", "arrow.right.square", Action::MoveOther);
        item.setShowsIndicator(true);
        let menu = new_menu(self.mtm(), "Move");
        self.add_menu_item(&menu, "Move to Trash", "", Action::MoveTrash);
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        for (title, action) in [
            ("Documents", Action::MoveDocuments),
            ("Desktop", Action::MoveDesktop),
            ("Downloads", Action::MoveDownloads),
        ] {
            self.add_menu_item(&menu, title, "", action);
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        self.add_menu_item(&menu, "Other Folder…", "", Action::MoveOther);
        self.add_menu_item(&menu, "Edit Places…", "", Action::EditPlaces);
        self.list_move_places(&menu, &self.ivars().state.borrow());
        item.setMenu(&menu);
        item.into_super()
    }

    fn search_item(&self) -> Retained<NSToolbarItem> {
        let item = NSSearchToolbarItem::initWithItemIdentifier(
            NSSearchToolbarItem::alloc(self.mtm()),
            &NSString::from_str(SEARCH),
        );
        item.setLabel(&NSString::from_str("Search"));
        item.setTag(Action::Search as isize);
        item.setAutovalidates(false);
        let width = search_field_width(&self.ivars().state.borrow());
        item.setPreferredWidthForSearchField(width);
        let field = item.searchField();
        field.setTranslatesAutoresizingMaskIntoConstraints(false);
        let constraint = field.widthAnchor().constraintEqualToConstant(width);
        constraint.setActive(true);
        if self.ivars().register_items.get() {
            *self.ivars().search_width.borrow_mut() = Some(constraint);
        }
        field.setPlaceholderString(Some(&NSString::from_str("Search")));
        field.setSendsWholeSearchString(false);
        field.setSendsSearchStringImmediately(true);
        // SAFETY: This field is the only sender installed for searchChanged:;
        // the target is retained for at least as long as the toolbar. The
        // field keeps its delegate weakly.
        unsafe {
            field.setTarget(Some(self));
            field.setAction(Some(sel!(searchChanged:)));
            field.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        item.into_super()
    }

    fn add_menu_item(
        &self,
        menu: &NSMenu,
        title: &str,
        key: &str,
        action: Action,
    ) -> Retained<NSMenuItem> {
        let item = self.make_menu_item(title, key, action);
        menu.addItem(&item);
        item
    }

    fn make_menu_item(&self, title: &str, key: &str, action: Action) -> Retained<NSMenuItem> {
        // SAFETY: runMenuCommand: is the method above with an NSMenuItem sender.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm()),
                &NSString::from_str(title),
                Some(sel!(runMenuCommand:)),
                &NSString::from_str(key),
            )
        };
        item.setTag(action as isize);
        item.setEnabled(action.enabled(&self.ivars().state.borrow()));
        // SAFETY: The retained ShellTarget implements this item's exact action.
        unsafe { item.setTarget(Some(self)) };
        if self.ivars().register_items.get() {
            self.ivars()
                .menu_items
                .borrow_mut()
                .push((action, item.clone()));
        }
        item
    }
}

/// The standard About panel with the edition below the version. AppKit reads
/// the rest from the bundle.
fn show_about_panel(mtm: MainThreadMarker, edition: &str) {
    let text = NSString::from_str(edition);
    let style = NSMutableParagraphStyle::new();
    style.setAlignment(NSTextAlignment::Center);
    let font = NSFont::systemFontOfSize(NSFont::smallSystemFontSize());
    // SAFETY: AppKit exports these immutable keys on every supported macOS,
    // each value has the class that its key asks for, and the panel gives
    // credits without a color the one of the current appearance.
    unsafe {
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSFontAttributeName, NSParagraphStyleAttributeName],
            &[&*font as &AnyObject, &*style as &AnyObject],
        );
        let credits = NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &text,
            Some(&attributes),
        );
        let options = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSAboutPanelOptionCredits],
            &[&*credits as &AnyObject],
        );
        NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanelWithOptions(&options);
    }
}

/// One physical path-bar position and optional 32 × 32 premultiplied RGBA
/// from the file-type worker. No URL is synthesized from an archive name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchivePathItem {
    pub label: String,
    pub icon: PathIcon,
    pub rgba: Option<Arc<[u8]>>,
}

// Leave space for the path control's navigation and overflow affordances.
fn selection_width(available: f64, full: f64, short: f64) -> f64 {
    let remaining = available - 100.0 - 8.0;
    if full <= remaining {
        full
    } else if short <= remaining {
        short
    } else {
        0.0
    }
}

#[derive(PartialEq)]
enum PathSummary {
    Selection(usize, Option<String>),
    Notice(&'static str),
}

const FILES_SEARCH: &str = "Search Files";
const SHORT_SEARCH: &str = "Search";

// Measure before installing the delegate. Reserve the native clear button
// even while empty so editing and clearing never change the chosen hint.
fn files_search_widths(mtm: MainThreadMarker) -> [f64; 2] {
    let sample = NSSearchField::new(mtm);
    sample.setFrameSize(NSSize::new(220., 24.));
    sample.setStringValue(&NSString::from_str("x"));
    let insets = sample.bounds().size.width - sample.searchTextBounds().size.width;
    [FILES_SEARCH, SHORT_SEARCH].map(|text| {
        let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
        label.setFont(sample.font().as_deref());
        label.sizeToFit();
        (insets + label.frame().size.width).ceil()
    })
}

struct SelectionLabel {
    field: Retained<NSTextField>,
    previous: RefCell<Option<PathSummary>>,
    full_size: Cell<NSSize>,
    short_width: Cell<f64>,
    compact: Cell<bool>,
}

impl SelectionLabel {
    fn new(mtm: MainThreadMarker) -> Self {
        let field = NSTextField::labelWithString(&NSString::new(), mtm);
        field.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        field.setTextColor(Some(&NSColor::secondaryLabelColor()));
        field.setHidden(true);
        Self {
            field,
            previous: RefCell::default(),
            full_size: Cell::new(NSSize::new(0.0, 0.0)),
            short_width: Cell::new(0.0),
            compact: Cell::new(false),
        }
    }

    fn fit(&self, selection: Option<PathSummary>, available: f64) -> NSSize {
        let Some(summary) = selection.as_ref() else {
            self.field.setHidden(true);
            return NSSize::new(0.0, 0.0);
        };
        let short = || match summary {
            PathSummary::Notice(message) => NSString::from_str(message),
            PathSummary::Selection(count, _) => NSString::from_str(&format!("{count} selected")),
        };
        let full = || match summary {
            PathSummary::Selection(count, Some(size)) => {
                NSString::from_str(&format!("{count} selected · {size}"))
            }
            _ => short(),
        };
        // Measure with the control's system font only when the text changes.
        // Keep the label out of the key loop and avoid repeated AX changes.
        if *self.previous.borrow() != selection {
            self.field.setStringValue(&short());
            self.short_width
                .set(self.field.intrinsicContentSize().width.ceil());
            let title = full();
            self.field.setStringValue(&title);
            self.field.setToolTip(Some(&title));
            self.full_size.set(self.field.intrinsicContentSize());
            self.compact.set(false);
        }
        let full_size = self.full_size.get();
        let width = selection_width(available, full_size.width.ceil(), self.short_width.get());
        let compact = width < full_size.width;
        if width > 0.0 && self.compact.replace(compact) != compact {
            let text = if compact { short() } else { full() };
            self.field.setStringValue(&text);
        }
        self.previous.replace(selection);
        self.field.setHidden(width == 0.0);
        NSSize::new(width, full_size.height.ceil())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathIcon {
    Archive,
    Folder,
    File,
}

impl PathIcon {
    fn image(self) -> Option<Retained<NSImage>> {
        // The standard file images can block the main thread on the
        // same IconServices request as the file icon worker. These
        // components describe positions in an archive, not disk paths.
        let symbol = match self {
            Self::Archive => "doc.zipper",
            Self::Folder => "folder",
            Self::File => "doc",
        };
        let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            None,
        )?;
        file_icons::path_placeholder(&symbol)
    }
}

fn configure_item(item: &NSToolbarItem, title: &str, symbol: &str, action: Action) {
    let title = NSString::from_str(title);
    item.setLabel(&title);
    item.setPaletteLabel(&title);
    item.setToolTip(Some(&title));
    item.setTag(action as isize);
    item.setAutovalidates(false);
    item.setBordered(true);
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&title),
    );
    if let Some(image) = image {
        item.setImage(Some(&image));
    } else {
        // A symbol may be absent on an older installed macOS. Preserve a
        // usable native text item instead of an invisible or invented icon.
        #[cfg(any(debug_assertions, feature = "native-capture"))]
        eprintln!(
            "ArcForge native toolbar: system symbol {symbol:?} is unavailable; using its text label"
        );
        item.setTitle(&title);
    }
}

/// The tags of the commands that `offers` does not have.
fn left_out_tags(offers: &dyn Fn(&Command) -> bool) -> Vec<isize> {
    command_tags()
        .filter(|(_, command)| !offers(command))
        .map(|(tag, _)| tag)
        .collect()
}

/// The tags of the actions that send a command of their own. The items for
/// one preset, place, column or page have tags above these.
pub(crate) fn command_tags() -> impl Iterator<Item = (isize, Command)> {
    (1..SORT_COLUMN_TAG).filter_map(|tag| Some((tag, Action::from_tag(tag)?.command()?)))
}

fn default_identifiers() -> Retained<NSArray<NSString>> {
    // SAFETY: AppKit exports this immutable NSString constant for all supported
    // macOS versions. Reading it does not transfer or extend a raw lifetime.
    let flexible = unsafe { NSToolbarFlexibleSpaceItemIdentifier };
    // Keep the native Search field separate from the preceding Share button.
    let space = unsafe { NSToolbarSpaceItemIdentifier };
    let sidebar_separator = unsafe { NSToolbarSidebarTrackingSeparatorItemIdentifier };
    let sidebar = unsafe { NSToolbarToggleSidebarItemIdentifier };
    NSArray::from_retained_slice(&[
        // The leading flexible space belongs to the sidebar section. It
        // pushes Preview's toggle against the tracking separator while the
        // sidebar is open, then naturally collapses beside the traffic lights.
        NSString::from_str(&flexible.to_string()),
        NSString::from_str(&sidebar.to_string()),
        NSString::from_str(&sidebar_separator.to_string()),
        NSString::from_str(&flexible.to_string()),
        NSString::from_str(ARCHIVE_GROUP),
        NSString::from_str(EDIT_GROUP),
        NSString::from_str(MODE_GROUP),
        NSString::from_str(&flexible.to_string()),
        NSString::from_str(SHARE),
        NSString::from_str(&space.to_string()),
        NSString::from_str(SEARCH),
        NSString::from_str(INSPECTOR),
    ])
}

/// Preserve items from older customized layouts and offer both kinds of space.
fn allowed_identifiers() -> Retained<NSArray<NSString>> {
    // SAFETY: As above, immutable AppKit string constants.
    let (space, flexible) = unsafe {
        (
            NSToolbarSpaceItemIdentifier,
            NSToolbarFlexibleSpaceItemIdentifier,
        )
    };
    let mut identifiers = default_identifiers().to_vec();
    identifiers.retain(|identifier| **identifier != *flexible && **identifier != *space);
    // Preserve the combined item and the saved order under the same toolbar ID.
    identifiers.push(NSString::from_str(INSPECTOR_GROUP));
    identifiers.push(NSString::from_str(&space.to_string()));
    identifiers.push(NSString::from_str(&flexible.to_string()));
    NSArray::from_retained_slice(&identifiers)
}

fn new_menu(mtm: MainThreadMarker, title: &str) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    menu.setAutoenablesItems(false);
    menu
}

/// The items of the menu bar as [menu, title, shortcut], and how many
/// commands have no item. A test writes `docs/commands.md` from them. `then` is what
/// the edition has after a change.
pub(crate) fn menu_bar_items(
    edition: Edition<'_>,
    then: Option<&dyn Fn(&Command) -> bool>,
) -> Result<(Vec<[String; 3]>, Vec<isize>), String> {
    fn walk(menu: &NSMenu, path: &str, found: &mut Vec<[String; 3]>) {
        for item in menu.itemArray() {
            if item.isSeparatorItem() || item.isHidden() {
                continue;
            }
            let title = item.title().to_string();
            if let Some(submenu) = item.submenu() {
                let path = if path.is_empty() {
                    title
                } else {
                    format!("{path} › {title}")
                };
                walk(&submenu, &path, found);
            } else {
                found.push([path.to_owned(), title, shortcut_text(&item)]);
            }
        }
    }
    let mtm = MainThreadMarker::new().ok_or("menus are built on the main thread")?;
    let target = ShellTarget::new(mtm, edition, || {});
    let (main, _, _) = build_menus(&target);
    if let Some(then) = then {
        let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::new());
        target.follow_offers(then, &main, &toolbar);
    }
    let mut found = Vec::new();
    walk(&main, "", &mut found);
    let in_a_menu: Vec<isize> = target
        .ivars()
        .menu_items
        .borrow()
        .iter()
        .filter(|(_, item)| unsafe { item.menu() }.is_some() && !item.isHiddenOrHasHiddenAncestor())
        .map(|(action, _)| *action as isize)
        .collect();
    let without = (1..SORT_COLUMN_TAG)
        .filter(|tag| Action::from_tag(*tag).is_some() && !in_a_menu.contains(tag))
        .collect();
    Ok((found, without))
}

/// The title and height in points of each menu in the menu bar.
pub(crate) fn menu_heights() -> Result<Vec<(String, f64)>, String> {
    let mtm = MainThreadMarker::new().ok_or("menus are built on the main thread")?;
    let target = ShellTarget::new(mtm, Edition::default(), || {});
    let (main, _, _) = build_menus(&target);
    Ok(main
        .itemArray()
        .iter()
        .filter_map(|item| Some((item.title().to_string(), item.submenu()?.size().height)))
        .collect())
}

/// The items of a toolbar that have a menu. The default toolbar has them in a
/// group.
fn menu_items(toolbar: &NSToolbar) -> Vec<Retained<NSMenuToolbarItem>> {
    fn find(item: Retained<NSToolbarItem>, found: &mut Vec<Retained<NSMenuToolbarItem>>) {
        if let Some(group) = item.downcast_ref::<NSToolbarItemGroup>() {
            for item in group.subitems() {
                find(item, found);
            }
        } else if let Ok(item) = item.downcast::<NSMenuToolbarItem>() {
            found.push(item);
        }
    }
    let mut found = Vec::new();
    for item in toolbar.items() {
        find(item, &mut found);
    }
    found
}

/// The items that the customization sheet of `edition` offers, each with its
/// buttons and, after one with a menu, the items of that menu.
pub(crate) fn toolbar_items(edition: Edition<'_>) -> Result<Vec<(String, Vec<String>)>, String> {
    let mtm = MainThreadMarker::new().ok_or("toolbars are built on the main thread")?;
    let target = ShellTarget::new(mtm, edition, || {});
    let allowed = target.offered_identifiers(&allowed_identifiers());
    let mut found = Vec::new();
    for identifier in allowed {
        let identifier = identifier.to_string();
        let Some(item) = target.make_item(&identifier) else {
            continue;
        };
        let mut titles = Vec::new();
        if let Some(group) = item.downcast_ref::<NSToolbarItemGroup>() {
            for item in group.subitems() {
                titles.push(item.label().to_string());
                if let Some(item) = item.downcast_ref::<NSMenuToolbarItem>() {
                    titles.extend(
                        item.menu()
                            .itemArray()
                            .iter()
                            .filter(|item| !item.isSeparatorItem())
                            .map(|item| format!("› {}", item.title())),
                    );
                }
            }
        }
        found.push((item.label().to_string(), titles));
    }
    Ok(found)
}

/// The menus of the toolbar's buttons for `action`, such as Move.
fn toolbar_menus(toolbar: &NSToolbar, action: Action) -> Vec<Retained<NSMenu>> {
    menu_items(toolbar)
        .iter()
        .filter(|item| item.tag() == action as isize)
        .map(|item| item.menu())
        .collect()
}

/// The toolbar's search field, unless customization removed it.
fn search_field(toolbar: &NSToolbar) -> Option<Retained<NSSearchField>> {
    toolbar
        .items()
        .into_iter()
        .find(|item| item.tag() == Action::Search as isize)
        .and_then(|item| item.downcast::<NSSearchToolbarItem>().ok())
        .map(|item| item.searchField())
}

fn editing_text(window: &NSWindow) -> bool {
    window.firstResponder().is_some_and(|responder| {
        responder
            .downcast_ref::<NSTextView>()
            .is_some_and(NSTextView::isEditable)
    })
}

/// Begin typing in the toolbar's search field, with its text selected.
fn focus_search_field(window: &NSWindow, field: &NSSearchField) -> bool {
    let focused = window.makeFirstResponder(Some(field));
    // SAFETY: NSSearchField inherits NSTextField and accepts the documented
    // optional sender for selectText:.
    unsafe { field.selectText(None) };
    focused
}

/// Whether `view` is the button that AppKit adds to a toolbar with hidden
/// buttons. No method returns that button or names it. It is the one pop-up
/// button of the window whose menu belongs to no toolbar item.
fn is_overflow_button(toolbar: &NSToolbar, view: &NSView) -> bool {
    view.downcast_ref::<NSPopUpButton>().is_some_and(|button| {
        let menu = button.menu();
        !menu_items(toolbar)
            .iter()
            .any(|item| Some(item.menu()) == menu)
    })
}

fn accessibility_toolbar(window: &NSWindow) -> Option<Retained<NSView>> {
    use objc2_app_kit::NSAccessibility;

    window
        .accessibilityChildren()?
        .into_iter()
        .find_map(|child| {
            child.downcast::<NSView>().ok().filter(|view| {
                view.accessibilityRole()
                    .is_some_and(|role| role.to_string() == "AXToolbar")
            })
        })
}

/// In Text Only, AppKit can expose enabled cells for disabled group
/// members. These cells have no action tag and may display the overflow
/// title. Match only our grouped commands inside this window's toolbar.
fn sync_text_buttons(window: &NSWindow, toolbar: &NSToolbar) {
    use objc2_app_kit::{NSAccessibility, NSCell};

    let Some(views) = accessibility_toolbar(window).and_then(|view| view.accessibilityChildren())
    else {
        return;
    };
    let mut titles = Vec::new();
    for item in toolbar.items() {
        if let Some(group) = item.downcast_ref::<NSToolbarItemGroup>() {
            for button in group.subitems() {
                if Action::from_tag(button.tag()).is_some() {
                    let enabled = button.isEnabled();
                    titles.push((button.label(), enabled));
                    if let Some(menu) = button.menuFormRepresentation() {
                        titles.push((menu.title(), enabled));
                    }
                }
            }
        }
    }
    for cell in views
        .into_iter()
        .filter_map(|view| view.downcast::<NSView>().ok())
        .filter_map(|view| view.accessibilityChildren())
        .flatten()
        .filter_map(|child| child.downcast::<NSCell>().ok())
    {
        if let Some(label) = cell.accessibilityLabel()
            && let Some((_, enabled)) = titles
                .iter()
                .find(|(title, _)| title.isEqualToString(&label))
            && cell.isAccessibilityEnabled() != *enabled
        {
            cell.setAccessibilityEnabled(*enabled);
        }
    }
}

/// AppKit can draw a standard toolbar group without exposing an item view.
/// Limit the search to that window's toolbar, excluding document content
/// such as an archive member named Share.
fn share_segment(window: &NSWindow) -> Option<(Retained<NSView>, NSRect)> {
    fn find(node: &NSObject, depth: u8) -> Option<NSRect> {
        if node.respondsToSelector(sel!(accessibilityLabel))
            && node.respondsToSelector(sel!(accessibilityFrame))
        {
            // SAFETY: AppKit's accessibility children include non-view
            // segments. These public getters return NSString? and NSRect
            // respectively, on the owning window's main thread.
            let label: Option<Retained<NSString>> = unsafe { msg_send![node, accessibilityLabel] };
            if label.is_some_and(|label| {
                matches!(
                    label.to_string().as_str(),
                    "Share" | "Share the saved archive"
                )
            }) {
                let frame: NSRect = unsafe { msg_send![node, accessibilityFrame] };
                if frame.size.width > 0. && frame.size.height > 0. {
                    return Some(frame);
                }
            }
        }
        if depth == 0 || !node.respondsToSelector(sel!(accessibilityChildren)) {
            return None;
        }
        // SAFETY: This is the documented nullable array of child objects
        // on the same AppKit accessibility element.
        let children: Option<Retained<NSArray>> = unsafe { msg_send![node, accessibilityChildren] };
        children?
            .into_iter()
            .find_map(|child| find(child.downcast_ref::<NSObject>()?, depth - 1))
    }

    let toolbar = accessibility_toolbar(window)?;
    // A full-screen toolbar can belong to a separate window. A stale
    // segment during a layout change must use the document fallback.
    let frame = toolbar.window()?.convertRectFromScreen(find(&toolbar, 6)?);
    let local = toolbar.convertRect_fromView(frame, None);
    let bounds = toolbar.bounds();
    let center = local.mid();
    ((bounds.min().x..bounds.max().x).contains(&center.x)
        && (bounds.min().y..bounds.max().y).contains(&center.y))
    .then_some((toolbar, local))
}

/// The visible overflow button in the window of `near`, a view of the toolbar.
/// In full screen the toolbar is in a window of its own.
fn overflow_button(toolbar: &NSToolbar, near: &NSView) -> Option<Retained<NSView>> {
    let mut top = near.retain();
    // SAFETY: Every view here is in a window, whose views own each other, and
    // this reads them on the main thread.
    while let Some(view) = unsafe { top.superview() } {
        top = view;
    }
    let mut views = vec![top];
    while let Some(view) = views.pop() {
        if !view.isHidden() {
            if is_overflow_button(toolbar, &view) {
                return Some(view);
            }
            views.extend(view.subviews());
        }
    }
    None
}

/// The buttons of the default toolbar's groups, as (title, whether the button
/// is enabled, whether the overflow menu's item is). The menu here enables
/// its items itself, as AppKit's does. Extract and Move are not in the list:
/// a submenu can always be opened, and its items have their own state.
pub(crate) fn overflow_items(state: &State) -> Result<Vec<(String, bool, bool)>, String> {
    let mtm = MainThreadMarker::new().ok_or("menus are built on the main thread")?;
    let target = ShellTarget::new(mtm, Edition::default(), || {});
    target.ivars().state.replace(state.clone());
    let mut found = Vec::new();
    for identifier in [ARCHIVE_GROUP, EDIT_GROUP, MODE_GROUP, SHARE, INSPECTOR] {
        let parent = target.make_item(identifier).ok_or("missing toolbar item")?;
        let items = if let Some(group) = parent.downcast_ref::<NSToolbarItemGroup>() {
            group.subitems().to_vec()
        } else {
            vec![parent.clone()]
        };
        for item in items {
            let Some(form) = item.menuFormRepresentation() else {
                return Err(format!(
                    "{} has no item for the overflow menu",
                    item.label()
                ));
            };
            if form.hasSubmenu() {
                continue;
            }
            let menu = NSMenu::new(mtm);
            menu.addItem(&form);
            menu.update();
            found.push((form.title().to_string(), item.isEnabled(), form.isEnabled()));
            menu.removeItem(&form);
        }
    }
    Ok(found)
}

/// Whether the shell finds an overflow button in the default toolbar, for each
/// width of a window that is never shown. AppKit takes the button away in a
/// later turn of the run loop, so each width has some time to give the answer
/// that `expected` has for it.
pub(crate) fn overflow_button_found(expected: &[(f64, bool)]) -> Result<Vec<bool>, String> {
    let mtm = MainThreadMarker::new().ok_or("windows are built on the main thread")?;
    let target = ShellTarget::new(mtm, Edition::default(), || {});
    // SAFETY: The caller is on the main thread, and the window is not released
    // when it closes.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1600.0, 500.0)),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable,
            objc2_app_kit::NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    let toolbar =
        NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str("overflow"));
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    toolbar.setDisplayMode(NSToolbarDisplayMode::IconAndLabel);
    window.setToolbar(Some(&toolbar));
    let content = window.contentView().ok_or("the window has no content")?;
    Ok(expected
        .iter()
        .map(|(width, expected)| {
            window.setContentSize(NSSize::new(*width, 500.0));
            window.layoutIfNeeded();
            window.displayIfNeeded();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let found = overflow_button(&toolbar, &content).is_some();
                if found == *expected || Instant::now() >= deadline {
                    break found;
                }
                NSRunLoop::currentRunLoop()
                    .runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
            }
        })
        .collect())
}

/// The Move menu of a toolbar made with `first` and then given `then`.
pub(crate) fn move_menu_items(first: &State, then: &State) -> Result<Vec<(String, bool)>, String> {
    let mtm = MainThreadMarker::new().ok_or("menus are built on the main thread")?;
    let target = ShellTarget::new(mtm, Edition::default(), || {});
    target.ivars().state.replace(first.clone());
    // A toolbar of no window, with the items of the default one.
    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str("menu"));
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    toolbar.insertItemWithItemIdentifier_atIndex(&NSString::from_str(ARCHIVE_GROUP), 0);
    target.update_move_menus(&toolbar, then);
    let menus = toolbar_menus(&toolbar, Action::MoveOther);
    let [menu] = &menus[..] else {
        return Err(format!("the toolbar has {} Move menus", menus.len()));
    };
    Ok(menu
        .itemArray()
        .iter()
        .filter(|item| !item.isSeparatorItem())
        .map(|item| (item.title().to_string(), item.isEnabled()))
        .collect())
}

/// What the preset menus of File and Archive and the toolbar's Extract menu
/// have from the first preset on, after each of `states` in turn and, with `then`, a
/// change of what the edition has. A separator has no title and no command.
pub(crate) fn preset_menu_items(
    edition: Edition,
    states: &[State],
    then: Option<&dyn Fn(&Command) -> bool>,
) -> Result<Vec<crate::MenuCommands>, String> {
    let mtm = MainThreadMarker::new().ok_or("menus are built on the main thread")?;
    let target = ShellTarget::new(mtm, edition, || {});
    let (menu_bar, _, _) = build_menus(&target);
    // A toolbar of no window, with the items of the default one.
    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str("menu"));
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    toolbar.insertItemWithItemIdentifier_atIndex(&NSString::from_str(ARCHIVE_GROUP), 0);
    for state in states {
        target.ivars().state.replace(state.clone());
        target.update_preset_menus(&toolbar, state);
    }
    if let Some(then) = then {
        target.follow_offers(then, &menu_bar, &toolbar);
    }
    let in_file = target.ivars().preset_menus.borrow();
    let mut menus: Vec<_> = in_file.iter().map(|(_, menu)| menu.clone()).collect();
    menus.extend(toolbar_menus(&toolbar, Action::ExtractAll));
    let command = |tag| {
        let action = Action::from_tag(tag)?;
        action
            .tagged_command(tag, &target.ivars().state.borrow())
            .or_else(|| action.command())
    };
    Ok(menus
        .iter()
        .map(|menu| {
            let items = menu.itemArray();
            let heading = items
                .iter()
                .position(|item| item.title().to_string() == "Extract with Preset");
            items
                .iter()
                .skip(heading.map_or(0, |index| index + 1))
                .filter(|item| !item.isHidden())
                .map(|item| (item.title().to_string(), command(item.tag())))
                .collect()
        })
        .collect())
}

/// A menu item's key as Apple's guides write it, such as Shift-Command-N.
fn shortcut_text(item: &NSMenuItem) -> String {
    let key = item.keyEquivalent().to_string();
    if key.is_empty() {
        return String::new();
    }
    let mask = item.keyEquivalentModifierMask();
    let mut text = String::new();
    for (flag, name) in [
        (NSEventModifierFlags::Control, "Control-"),
        (NSEventModifierFlags::Option, "Option-"),
        (NSEventModifierFlags::Shift, "Shift-"),
        (NSEventModifierFlags::Command, "Command-"),
    ] {
        if mask.contains(flag) {
            text.push_str(name);
        }
    }
    text.push_str(match key.as_str() {
        "\u{f700}" => "Up Arrow",
        "\u{f701}" => "Down Arrow",
        "\u{f702}" => "Left Arrow",
        "\u{f703}" => "Right Arrow",
        "." => "Period",
        "," => "Comma",
        "?" => "Question Mark",
        _ => return text + &key.to_uppercase(),
    });
    text
}

fn add_submenu(parent: &NSMenu, title: &str, submenu: &NSMenu, mtm: MainThreadMarker) {
    // SAFETY: A submenu header has no action selector.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            None,
            &NSString::new(),
        )
    };
    item.setSubmenu(Some(submenu));
    parent.addItem(&item);
}

fn add_standard(
    menu: &NSMenu,
    title: &str,
    key: &str,
    selector: Sel,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    // SAFETY: Call sites supply only documented, one-sender AppKit action
    // selectors. A nil target uses the standard native responder chain.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(selector),
            &NSString::from_str(key),
        )
    };
    menu.addItem(&item);
    item
}

fn installer_hidden(action: Action, cli: bool, spotlight: bool) -> Option<bool> {
    match action {
        Action::InstallCli => Some(cli),
        Action::RemoveCli => Some(!cli),
        Action::InstallSpotlight => Some(spotlight),
        Action::RemoveSpotlight => Some(!spotlight),
        _ => None,
    }
}

fn build_menus(target: &ShellTarget) -> (Retained<NSMenu>, Retained<NSMenu>, Retained<NSMenu>) {
    let mtm = target.mtm();
    let name = target.ivars().application.as_str();
    let main = new_menu(mtm, name);
    let application = new_menu(mtm, name);
    if target.ivars().command_line_tool || target.ivars().spotlight_importer {
        application.setDelegate(Some(ProtocolObject::from_ref(target)));
    }
    let about = add_standard(
        &application,
        &format!("About {name}"),
        "",
        sel!(orderFrontStandardAboutPanel:),
        mtm,
    );
    if target.ivars().edition.is_some() {
        // SAFETY: The target is retained by NativeShell and implements this
        // action with one sender.
        unsafe {
            about.setTarget(Some(target));
            about.setAction(Some(sel!(showAboutPanel:)));
        }
    }
    application.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&application, "Settings…", ",", Action::Settings);
    target.add_menu_item(
        &application,
        "ArcForge Pro and Ultimate…",
        "",
        Action::ShowLevels,
    );
    if target.ivars().command_line_tool {
        application.addItem(&NSMenuItem::separatorItem(mtm));
        target.add_menu_item(
            &application,
            "Install Command-Line Tool…",
            "",
            Action::InstallCli,
        );
        target.add_menu_item(
            &application,
            "Remove Command-Line Tool…",
            "",
            Action::RemoveCli,
        );
    }
    if target.ivars().spotlight_importer {
        if !target.ivars().command_line_tool {
            application.addItem(&NSMenuItem::separatorItem(mtm));
        }
        target.add_menu_item(
            &application,
            "Install Spotlight Importer…",
            "",
            Action::InstallSpotlight,
        );
        target.add_menu_item(
            &application,
            "Remove Spotlight Importer…",
            "",
            Action::RemoveSpotlight,
        );
    }
    application.addItem(&NSMenuItem::separatorItem(mtm));
    add_standard(&application, &format!("Hide {name}"), "h", sel!(hide:), mtm);
    let hide_others = add_standard(
        &application,
        "Hide Others",
        "h",
        sel!(hideOtherApplications:),
        mtm,
    );
    hide_others
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    add_standard(
        &application,
        "Show All",
        "",
        sel!(unhideAllApplications:),
        mtm,
    );
    application.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&application, &format!("Quit {name}"), "q", Action::Quit);
    add_submenu(&main, name, &application, mtm);

    let file = new_menu(mtm, "File");
    target.add_menu_item(&file, "New Archive…", "n", Action::NewArchive);
    target
        .add_menu_item(&file, "New Window", "n", Action::NewWindow)
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    // Who looks for New Archive here, in an edition without it, finds the way.
    if target.leaves_out(Action::NewArchive) {
        target.add_menu_item(
            &file,
            "Create Archives with ArcForge",
            "",
            Action::HelpCreatingArchives,
        );
    }
    let title = "New Archive with Preset";
    add_submenu(
        &file,
        title,
        &target.preset_menu(title, PresetList::Create),
        mtm,
    );
    target.add_menu_item(&file, "Open…", "o", Action::Open);
    target.add_menu_item(&file, "Open by Path…", "", Action::OpenByPath);
    let recent = target
        .ivars()
        .recent_menu
        .get_or_init(|| new_menu(mtm, "Open Recent"));
    target.update_recent_menu(recent, &target.ivars().state.borrow());
    add_submenu(&file, "Open Recent", recent, mtm);
    // The other ways to read a file whose Info lists "Can also open as".
    target.add_menu_item(&file, "Open As…", "", Action::OpenAs);
    if !target.leaves_out(Action::OpenAsFolder) {
        let title = "Open as Folder in Finder";
        let item = target.add_menu_item(&file, title, "", Action::OpenAsFolder);
        target.ivars().open_as_folder.get_or_init(|| item);
        let folders = target
            .ivars()
            .folder_menu
            .get_or_init(|| new_menu(mtm, "Archive Folders"));
        target.update_folder_menu(folders, &target.ivars().state.borrow());
        add_submenu(&file, "Archive Folders", folders, mtm);
    }
    // Finder's File menu has it with the same key.
    target.add_menu_item(&file, "Quick Look", "y", Action::QuickLook);
    file.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&file, "Close Archive", "w", Action::Close);
    target.add_menu_item(&file, "Save", "s", Action::Save);
    let save_as = target.add_menu_item(&file, "Save As…", "s", Action::SaveAs);
    save_as
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    // The document Rename… and Move To… of the macOS File menu, for the
    // archive file; Edit > Rename… renames entries.
    target.add_menu_item(&file, "Rename…", "", Action::RenameArchive);
    target.add_menu_item(&file, "Move To…", "", Action::MoveOther);
    target.add_menu_item(&file, "Revert to Saved", "", Action::Reopen);
    // Save each edit at once (#102); checked while it is on.
    target.add_menu_item(&file, "Direct Mode", "", Action::DirectMode);
    file.addItem(&NSMenuItem::separatorItem(mtm));
    // Gather copied files for a new archive (#103); checked while it is on.
    target.add_menu_item(&file, "Collect Copied Files", "", Action::Collect);
    target.add_menu_item(
        &file,
        "New Archive from Collection…",
        "",
        Action::CollectionArchive,
    );
    target.add_menu_item(&file, "Clear Collection", "", Action::ClearCollection);
    file.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&file, "Cancel Operation", ".", Action::Cancel);
    add_submenu(&main, "File", &file, mtm);

    let edit = new_menu(mtm, "Edit");
    target.add_menu_item(&edit, "Undo", "z", Action::Undo);
    let redo = target.add_menu_item(&edit, "Redo", "z", Action::Redo);
    redo.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    edit.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&edit, "Cut", "x", Action::Cut);
    target.add_menu_item(&edit, "Copy", "c", Action::Copy);
    target.add_menu_item(&edit, "Paste", "v", Action::Paste);
    target.add_menu_item(&edit, "Rename…", "", Action::Rename);
    target.add_menu_item(&edit, "Delete Selected", "", Action::Delete);
    target.add_menu_item(&edit, "Select All", "a", Action::SelectAll);
    // As in Finder, it takes the place of Select All while Option is down.
    let deselect = target.add_menu_item(&edit, "Deselect All", "a", Action::DeselectAll);
    deselect
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    deselect.setAlternate(true);
    target.add_menu_item(&edit, "Select by Filter…", "", Action::SelectByFilter);
    edit.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&edit, "Find…", "f", Action::Search);
    let search_files = target.add_menu_item(&edit, "Search in Files", "f", Action::FilesSearch);
    search_files
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    add_submenu(&main, "Edit", &edit, mtm);

    let view = new_menu(mtm, "View");
    target.add_menu_item(&view, "as Outline", "2", Action::Outline);
    target.add_menu_item(&view, "as List", "1", Action::Flat);
    target.add_menu_item(&view, "as Columns", "3", Action::Columns);
    target.add_menu_item(&view, "as Icons", "4", Action::EntryIcons);
    target.add_menu_item(&view, "as Flat List", "5", Action::FlatList);
    target.add_menu_item(&view, "Preview Selected", "", Action::Preview);
    target.add_menu_item(
        &view,
        "Browse Images in Full Screen",
        "",
        Action::BrowseImagesFullScreen,
    );
    target.add_menu_item(&view, "Folders First", "", Action::FoldersFirst);
    // The column headers are not in the key view loop, as NSTableView's
    // are not, so the keyboard sorts and picks columns here (#703).
    let sort = new_menu(mtm, "Sort By");
    target.add_menu_item(&sort, "Archive Order", "", Action::SortArchiveOrder);
    sort.addItem(&NSMenuItem::separatorItem(mtm));
    for (index, title) in (0..).zip(crate::ARCHIVE_COLUMNS) {
        target
            .add_menu_item(&sort, title, "", Action::SortColumn)
            .setTag(SORT_COLUMN_TAG + index);
    }
    sort.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&sort, "Ascending", "", Action::SortAscending);
    target.add_menu_item(&sort, "Descending", "", Action::SortDescending);
    add_submenu(&view, "Sort By", &sort, mtm);
    let columns = new_menu(mtm, "Columns");
    target.add_menu_item(&columns, "Auto Size Columns", "", Action::AutoSizeColumns);
    columns.addItem(&NSMenuItem::separatorItem(mtm));
    for (index, title) in (0..).zip(crate::ARCHIVE_COLUMNS) {
        target
            .add_menu_item(&columns, title, "", Action::ToggleColumn)
            .setTag(TOGGLE_COLUMN_TAG + index);
    }
    add_submenu(&view, "Columns", &columns, mtm);
    target.add_menu_item(&view, "Large List Icons", "", Action::LargeListIcons);
    view.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&view, "Only Staged Changes", "", Action::StagedChanges);
    view.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&view, "Show Sidebar", "b", Action::Favorites);
    target.add_menu_item(&view, "Show Inspector", "i", Action::Inspector);
    // Keynote names its inspector panes in View > Inspector. The segmented
    // control is a Tab stop only with Keyboard navigation on, so these
    // items are the keyboard's way to each page (#705).
    let inspector = new_menu(mtm, "Inspector");
    for (page, (_, title)) in (0..).zip(INSPECTOR_PAGES) {
        target
            .add_menu_item(&inspector, title, "", Action::InspectorPage)
            .setTag(INSPECTOR_PAGE_TAG + page);
    }
    add_submenu(&view, "Inspector", &inspector, mtm);
    for (title, key, action) in [
        ("Focus Previous Pane", "\u{f702}", Action::PreviousPane),
        ("Focus Next Pane", "\u{f703}", Action::NextPane),
    ] {
        target
            .add_menu_item(&view, title, key, action)
            .setKeyEquivalentModifierMask(
                NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            );
    }
    // Finder and the Open panel toggle hidden files with Shift-Command-
    // Period; a menu item makes the shortcut discoverable.
    let hidden = target.add_menu_item(&view, "Show Hidden Files", ".", Action::HiddenFiles);
    hidden
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    target.add_menu_item(&view, "Refresh Sidebar", "", Action::RefreshFiles);
    view.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&view, "Toolbar Icons Only", "", Action::IconsOnly);
    target.add_menu_item(&view, "Toolbar Icons and Text", "", Action::IconsAndLabels);
    target.add_menu_item(&view, "Toolbar Text Only", "", Action::TextOnly);
    // Finder, Mail and Xcode place these two items here with these keys.
    let toolbar = target.add_menu_item(&view, "Hide Toolbar", "t", Action::ToggleToolbar);
    toolbar
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    target.add_menu_item(&view, "Customize Toolbar…", "", Action::CustomizeToolbar);
    view.addItem(&NSMenuItem::separatorItem(mtm));
    // Xcode words its appearance choice the same way. The menu bar itself
    // always follows the system.
    let appearance = new_menu(mtm, "Appearance");
    target.add_menu_item(&appearance, "System", "", Action::AppearanceSystem);
    target.add_menu_item(&appearance, "Light", "", Action::AppearanceLight);
    target.add_menu_item(&appearance, "Dark", "", Action::AppearanceDark);
    add_submenu(&view, "Appearance", &appearance, mtm);
    view.addItem(&NSMenuItem::separatorItem(mtm));
    // AppKit adds this item by itself when it is missing, but then only with
    // Globe-F. From an item with Control-Command-F it makes both keys work
    // (#732).
    add_standard(
        &view,
        "Enter Full Screen",
        "f",
        sel!(toggleFullScreen:),
        mtm,
    )
    .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
    view.setDelegate(Some(ProtocolObject::from_ref(target)));
    add_submenu(&main, "View", &view, mtm);

    let go = new_menu(mtm, "Go");
    target.add_menu_item(&go, "Back", "[", Action::Back);
    target.add_menu_item(&go, "Forward", "]", Action::Forward);
    // AppKit represents the Down and Up function keys by U+F701 and U+F700.
    // Open shows a folder, or opens an archive inside the archive (#54).
    target.add_menu_item(&go, "Open", "\u{f701}", Action::OpenSelectedFolder);
    target.add_menu_item(
        &go,
        "Enclosing Folder",
        "\u{f700}",
        Action::GoToEnclosingFolder,
    );
    add_submenu(&main, "Go", &go, mtm);

    // What works on the open archive. With these in File, that menu was
    // taller than a laptop's screen (#966).
    let archive = new_menu(mtm, "Archive");
    target.add_menu_item(&archive, "Extract All…", "r", Action::ExtractAll);
    let selected =
        target.add_menu_item(&archive, "Extract Selected…", "r", Action::ExtractSelected);
    selected
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    let title = "Extract with Preset";
    add_submenu(
        &archive,
        title,
        &target.preset_menu(title, PresetList::Extract),
        mtm,
    );
    archive.addItem(&NSMenuItem::separatorItem(mtm));
    let new_folder = target.add_menu_item(&archive, "New Folder", "n", Action::NewFolder);
    new_folder
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    target.add_menu_item(&archive, "Add Files…", "d", Action::AddFiles);
    target.add_menu_item(&archive, "Add Folder…", "", Action::AddFolder);
    let updating = new_menu(mtm, "Update from Disk");
    for (label, action) in [
        ("Update Files…", Action::UpdateFiles),
        ("Update Folder…", Action::UpdateFolder),
        ("Freshen Files…", Action::FreshenFiles),
        ("Freshen Folder…", Action::FreshenFolder),
    ] {
        target.add_menu_item(&updating, label, "", action);
    }
    updating.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(
        &updating,
        "Synchronize Folder…",
        "",
        Action::SynchronizeFolder,
    );
    add_submenu(&archive, "Update from Disk", &updating, mtm);
    archive.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&archive, "Test Archive", "t", Action::Test);
    target.add_menu_item(&archive, "Repair Archive…", "", Action::RepairArchive);
    target.add_menu_item(&archive, "Rebuild Volumes…", "", Action::RebuildVolumes);
    archive.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&archive, "Convert Archive…", "", Action::ConvertArchive);
    target.add_menu_item(&archive, "Portable Cleanup…", "", Action::PortableCleanup);
    let listing = new_menu(mtm, "Export Listing");
    for (title, csv, text) in [
        (
            "Full Archive",
            Action::ExportArchiveCsv,
            Action::ExportArchiveText,
        ),
        (
            "Current View",
            Action::ExportViewCsv,
            Action::ExportViewText,
        ),
        (
            "Selection",
            Action::ExportSelectionCsv,
            Action::ExportSelectionText,
        ),
    ] {
        let scope = new_menu(mtm, title);
        target.add_menu_item(&scope, "CSV…", "", csv);
        target.add_menu_item(&scope, "Text…", "", text);
        add_submenu(&listing, title, &scope, mtm);
    }
    add_submenu(&archive, "Export Listing", &listing, mtm);
    target.add_menu_item(&archive, "Export as EML…", "", Action::ExportMessages);
    archive.addItem(&NSMenuItem::separatorItem(mtm));
    // The password of the open archive's files (#77).
    target.add_menu_item(&archive, "Set Password…", "", Action::ArchivePassword);
    // Passwords remembered in the login keychain (#49). Disabled, as
    // capabilities are, when the shell installed no keychain store.
    target.add_menu_item(
        &archive,
        "Forget Remembered Password",
        "",
        Action::ForgetPassword,
    );
    target.add_menu_item(
        &archive,
        "Forget All Remembered Passwords…",
        "",
        Action::ForgetAllPasswords,
    );
    archive.addItem(&NSMenuItem::separatorItem(mtm));
    let encoding = target.add_menu_item(
        &archive,
        "Filename Encoding…",
        "e",
        Action::FilenameEncoding,
    );
    encoding
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    target.add_menu_item(
        &archive,
        "Convert Filenames to UTF-8…",
        "",
        Action::ConvertFilenamesToUtf8,
    );
    target.add_menu_item(&archive, "ZIP Write Limits…", "", Action::ZipWriteLimits);
    // What extracting a TAR from macOS tar does with its `._` members.
    target.add_menu_item(
        &archive,
        "macOS Metadata in Archives…",
        "",
        Action::MacMetadata,
    );
    add_submenu(&main, "Archive", &archive, mtm);

    let window = new_menu(mtm, "Window");
    add_standard(&window, "Minimize", "m", sel!(performMiniaturize:), mtm);
    add_standard(&window, "Zoom", "", sel!(performZoom:), mtm);
    window.addItem(&NSMenuItem::separatorItem(mtm));
    // Mail's Activity window has the same place and key.
    let activity = target.add_menu_item(&window, "Activity", "0", Action::Activity);
    activity
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    window.addItem(&NSMenuItem::separatorItem(mtm));
    add_standard(
        &window,
        "Bring All to Front",
        "",
        sel!(arrangeInFront:),
        mtm,
    );
    add_submenu(&main, "Window", &window, mtm);

    // AppKit puts its search field at the top of the menu it is given as
    // the Help menu.
    let help = new_menu(mtm, "Help");
    target.add_menu_item(
        &help,
        &format!("{name} Help"),
        "?",
        Action::HelpDocumentation,
    );
    help.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&help, "Release Notes", "", Action::HelpReleaseNotes);
    target.add_menu_item(&help, "License and Notices", "", Action::HelpNotices);
    target.add_menu_item(&help, "Privacy Policy", "", Action::HelpPrivacyPolicy);
    help.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(&help, "Report an Issue…", "", Action::HelpReportIssue);
    target.add_menu_item(&help, "Copy Diagnostics", "", Action::HelpDiagnostics);
    target.add_menu_item(&help, "Desktop Setup…", "", Action::HelpDesktopSetup);
    help.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(
        &help,
        "Show Settings File in Finder",
        "",
        Action::HelpSettings,
    );
    help.addItem(&NSMenuItem::separatorItem(mtm));
    target.add_menu_item(
        &help,
        "Create Archives with ArcForge",
        "",
        Action::HelpCreatingArchives,
    );
    add_submenu(&main, "Help", &help, mtm);
    target.hide_left_out(&main);
    (main, window, help)
}

define_class!(
    // SAFETY: Initialize NSSplitViewController with its standard init. The
    // weak target is used only on the controller's main thread.
    #[unsafe(super = NSSplitViewController)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<ShellTarget>]
    struct WorkspaceSplitController;

    impl WorkspaceSplitController {
        // SAFETY: This override matches AppKit's nullable-sender action.
        // Only the workspace may start a width transition in the renderer.
        #[unsafe(method(toggleSidebar:))]
        fn toggle_sidebar(&self, _sender: Option<&AnyObject>) {
            if let Some(target) = self.ivars().load() {
                target.perform(Action::Favorites);
            }
        }
    }
);

define_class!(
    // SAFETY: NSSplitView owns layout and dragging as usual. The background
    // split view contributes materials. The foreground owns the separators.
    #[unsafe(super = NSSplitView)]
    #[thread_kind = MainThreadOnly]
    struct WorkspaceMaterialSplitView;

    impl WorkspaceMaterialSplitView {
        #[unsafe(method(drawRect:))]
        fn draw_backing(&self, dirty: NSRect) {
            if objc2::available!(macos = 26.0) && !objc2::available!(macos = 27.0) {
                NSColor::windowBackgroundColor().setFill();
                NSRectFillUsingOperation(dirty, NSCompositingOperation::SourceOver);
            }
            // SAFETY: NSSplitView implements NSView's drawing callback.
            unsafe { msg_send![super(self), drawRect: dirty] }
        }

        #[unsafe(method(drawDividerInRect:))]
        fn draw_divider(&self, _rect: NSRect) {}

        // The renderer has the dividers that move the panes. VoiceOver would
        // stop at these too, and call them collapsed, because the panes of
        // this view are empty.
        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Option<Retained<NSArray>> {
            Some(NSArray::new())
        }
    }
);

fn update_toolbar_item(item: &NSToolbarItem, state: &State) {
    if is_sidebar_toggle(item) {
        // The traffic lights, padding, and toggle need this much titlebar
        // space in Unified style. Keep the item in the navigation group for
        // the narrow part of both transitions so it cannot enter overflow
        // before the tracked section is wide enough to show it.
        const MIN_TRACKED_SECTION_POINTS: u16 = 150;
        let navigational = state.favorites_width < MIN_TRACKED_SECTION_POINTS;
        if item.isNavigational() != navigational {
            item.setNavigational(navigational);
        }
        if item.visibilityPriority() != NSToolbarItemVisibilityPriorityHigh {
            item.setVisibilityPriority(NSToolbarItemVisibilityPriorityHigh);
        }
        return;
    }
    if let Some(group) = item.downcast_ref::<NSToolbarItemGroup>() {
        if matches!(
            group.itemIdentifier().to_string().as_str(),
            INSPECTOR | INSPECTOR_GROUP
        ) && group.selectionMode() == NSToolbarItemGroupSelectionMode::SelectAny
            && group.isSelectedAtIndex(0) != state.inspector_visible
        {
            group.setSelected_atIndex(state.inspector_visible, 0);
        }
        // A click selects the segment before the alert answers; the state
        // puts it back when the mode did not change.
        if group.itemIdentifier().to_string() == MODE_GROUP
            && group.selectionMode() == NSToolbarItemGroupSelectionMode::SelectAny
        {
            for (index, subitem) in group.subitems().into_iter().enumerate() {
                let on = match Action::from_tag(subitem.tag()) {
                    Some(Action::Collect) => state.collecting,
                    Some(Action::DirectMode) => state.direct_mode,
                    _ => continue,
                };
                if group.isSelectedAtIndex(index as isize) != on {
                    group.setSelected_atIndex(on, index as isize);
                }
            }
        }
        let buttons = group.subitems();
        for subitem in &buttons {
            update_toolbar_item(&subitem, state);
        }
        if group.itemIdentifier().to_string() == MODE_GROUP
            && group.selectionMode() != NSToolbarItemGroupSelectionMode::SelectAny
            && buttons.count() == 1
        {
            let label = buttons.objectAtIndex(0).label();
            if group.label() != label {
                group.setLabel(&label);
            }
        }
        return;
    }
    if let Some(action) = Action::from_tag(item.tag()) {
        // Standalone text buttons have no selection property. Mark the
        // active choice in its label, keeping the overflow title stable.
        if matches!(
            action,
            Action::Collect | Action::DirectMode | Action::Inspector
        ) && item.action() == Some(sel!(runToolbarCommand:))
        {
            let (title, checked) = match action {
                Action::Collect => ("Collect", state.collecting),
                Action::DirectMode => ("Direct Mode", state.direct_mode),
                _ => ("Inspector", state.inspector_visible),
            };
            let label = if checked {
                format!("✓ {title}")
            } else {
                title.to_owned()
            };
            if item.label().to_string() != label {
                item.setLabel(&NSString::from_str(&label));
            }
        }
        if matches!(action, Action::ShareArchive) {
            let hint = if state.dirty {
                "Save changes before sharing the archive."
            } else if state.can_share_archive {
                "Share the saved archive"
            } else {
                "Share requires one saved archive file."
            };
            item.setToolTip(Some(&NSString::from_str(hint)));
        }
        let enabled = if matches!(action, Action::ExtractAll)
            && item.downcast_ref::<NSMenuToolbarItem>().is_some()
        {
            state.can_extract_all || state.can_extract_selected
        } else {
            action.enabled(state)
        };
        item.setEnabled(enabled);
    }
    if let Some(search) = item.downcast_ref::<NSSearchToolbarItem>() {
        let width = search_field_width(state);
        search.setPreferredWidthForSearchField(width);
        let field = search.searchField();
        // A frame can run between a keystroke and searchChanged:, even
        // with immediate search enabled. Leave the field editor's newer
        // text and any uncommitted input alone until editing ends.
        if field.currentEditor().is_none() && field.stringValue().to_string() != state.search_query
        {
            field.setStringValue(&NSString::from_str(&state.search_query));
        }
    }
}

fn is_sidebar_toggle(item: &NSToolbarItem) -> bool {
    // The automatic group can supply Swift-backed identifier strings whose
    // isEqual: result encoding differs from NSObject's on Apple Silicon.
    // SAFETY: AppKit exports a process-lifetime identifier string.
    item.itemIdentifier().to_string() == unsafe { NSToolbarToggleSidebarItemIdentifier }.to_string()
}

pub(super) fn search_field_width(state: &State) -> f64 {
    let window = f64::from(state.window_width);
    // Preview's standalone field is about 230 points in a full-width document
    // window. Keep that compact search proportion while still leaving small
    // windows enough room for the archive controls.
    let standalone = (window * 0.18).clamp(180.0, 240.0);
    if !state.inspector_in_titlebar {
        return standalone;
    }
    let pane = (f64::from(state.inspector_width) - 72.0).clamp(140.0, 420.0);
    let fraction = f64::from(state.inspector_fraction_per_mille.min(1_000)) / 1_000.0;
    standalone + (pane - standalone) * fraction
}

/// Keep AppKit's semantic collapsed state in sync without starting a second
/// transition. ArcForge's rendered panes already provide the one animation
/// clock; AppKit needs only the endpoint state to lay out its standard sidebar
/// toolbar section exactly as Preview does.
unsafe fn set_collapsed_without_animation(item: &AnyObject, collapsed: bool) {
    // SAFETY: Callers pass an NSSplitViewItem created in `attach`.
    let current: bool = unsafe { msg_send![item, isCollapsed] };
    if current == collapsed {
        return;
    }
    let context_class = objc2::runtime::AnyClass::get(c"NSAnimationContext")
        .expect("NSAnimationContext is available on every supported macOS release");
    // SAFETY: The grouping API is balanced in this straight-line block. A
    // zero-duration context updates only AppKit's semantic endpoint and does
    // not compete with the frame-by-frame divider position below.
    unsafe {
        let _: () = msg_send![context_class, beginGrouping];
        let context: Retained<AnyObject> = msg_send![context_class, currentContext];
        let _: () = msg_send![&*context, setDuration: 0.0f64];
        let _: () = msg_send![item, setCollapsed: collapsed];
        let _: () = msg_send![context_class, endGrouping];
    }
}

/// A context menu, the point it opens at, and the view the point is in.
type PendingMenu = (Retained<NSMenu>, NSPoint, Retained<NSView>);

struct DocumentMenus {
    document: Weak<NSWindow>,
    launch_frame: NSRect,
    // The owner's frame and display during a full-screen preview.
    preview_return: Cell<Option<(NSRect, NSRect)>>,
    // The document itself can move to another Space independently of a viewer.
    document_return: Cell<Option<(NSRect, NSRect)>>,
    // A move or resize began at the intermediate Space transition frame.
    possible_launch_reset: Cell<bool>,
    late_return: Cell<Option<(NSRect, NSRect, std::time::Instant)>>,
    menu: Retained<NSMenu>,
    windows: Retained<NSMenu>,
    help: Retained<NSMenu>,
}

// A viewport can set its title before the Window menu exists. AppKit
// cannot rely on another setTitle: to add that document to the list.
fn register_document(app: &NSApplication, window: &NSWindow) {
    let title = window.title();
    if !window.isExcludedFromWindowsMenu() && !title.is_empty() {
        app.changeWindowsItem_title_filename(window, &title, false);
    }
}

impl DocumentMenus {
    fn geometry_will_change(&self, resizing: bool) {
        let phase = if resizing { "live resize" } else { "move" };
        // On a Space change AppKit can signal either a move or a live
        // resize with the inactive owner already at its launch origin
        // but still at its chosen size. Defer the decision until exit.
        if let Some((frame, display)) = self.preview_return.get()
            && let Some(window) = self.document.load()
            && !window.isKeyWindow()
            && window.frame().origin == self.launch_frame.origin
            && window.frame().size == frame.size
            && window
                .screen()
                .is_some_and(|screen| screen.frame() == display)
        {
            self.possible_launch_reset.set(true);
            self.trace_preview(phase);
            return;
        }
        // After Space closes the viewer, the owner can already be key
        // when AppKit repeats this sequence. The origin changes first,
        // without a move notification or a drag. Wait for the final
        // frame rather than treating this as a user resize.
        if resizing
            && let Some((frame, display, _)) = self.late_return.get()
            && frame.origin != self.launch_frame.origin
            && let Some(window) = self.document.load()
            && window.frame().origin == self.launch_frame.origin
            && window.frame().size == frame.size
            && window
                .screen()
                .is_some_and(|screen| screen.frame() == display)
            && NSEvent::pressedMouseButtons() == 0
        {
            self.trace_preview("return resize");
            return;
        }
        if self.preview_return.get().is_some() || self.late_return.get().is_some() {
            self.trace_preview(phase);
        }
        self.preview_return.set(None);
        self.late_return.set(None);
    }

    // The disposable keyboard run compares these AppKit measurements with
    // the external AX frames. The owner is absent from AX in another Space.
    fn trace_preview(&self, phase: &str) {
        if std::env::var_os("ARCFORGE_TRACE_PREVIEW_FRAMES").is_some()
            && let Some(window) = self.document.load()
        {
            eprintln!(
                "Preview frame {phase} owner {:?} key {} launch {:?} saved {:?} screen {:?}",
                window.frame(),
                window.isKeyWindow(),
                self.launch_frame,
                self.preview_return.get().map(|(frame, _)| frame),
                window.screen().map(|screen| screen.frame())
            );
        }
    }

    fn restore_document(&self) {
        self.trace_preview("return");
        let Some((frame, display)) = self.preview_return.take() else {
            return;
        };
        let Some(window) = self.document.load() else {
            return;
        };
        // A gesture at the same origin that ended at a different size
        // belongs to the user. Only reverse the exact automatic reset.
        if self.possible_launch_reset.replace(false)
            && (window.isKeyWindow() || window.frame() != self.launch_frame)
        {
            return;
        }
        if window.inLiveResize()
            || window.isMiniaturized()
            || window.styleMask().contains(NSWindowStyleMask::FullScreen)
        {
            return;
        }
        // The animation and the subsequent Space change can both resize
        // the owner. Watch for its launch frame even if we had to correct
        // it once already or AppKit has not yet returned it to a screen.
        if frame != self.launch_frame {
            self.late_return
                .set(Some((frame, display, std::time::Instant::now())));
        }
        if let Some(screen) = window.screen()
            && screen.frame() == display
            && window.frame() != frame
        {
            window.setFrame_display(fit_document_frame(frame, screen.visibleFrame()), true);
            self.trace_preview("restored");
        }
    }

    fn check_late_return(&self, document_exit: bool) {
        let Some((_, _, since)) = self.late_return.get() else {
            return;
        };
        let Some(window) = self.document.load() else {
            return;
        };
        // Closing the preview with Space can make the owner key before
        // AppKit applies the launch frame a second time. A real move or
        // live resize cancels the observation in geometry_will_change.
        if since.elapsed() >= std::time::Duration::from_secs(2) {
            self.trace_preview("return expired");
            self.late_return.set(None);
        } else if let Some(screen) = window.screen()
            && !window.isMiniaturized()
            && !window.styleMask().contains(NSWindowStyleMask::FullScreen)
            && let Some((frame, display)) = take_return_frame(
                &self.late_return,
                self.launch_frame,
                window.frame(),
                window.inLiveResize(),
                document_exit.then(|| screen.visibleFrame()),
            )
            && screen.frame() == display
        {
            window.setFrame_display(fit_document_frame(frame, screen.visibleFrame()), true);
            self.trace_preview("restored after Space change");
        }
    }

    fn activate(&self, mtm: MainThreadMarker) {
        let app = NSApplication::sharedApplication(mtm);
        if !app
            .mainMenu()
            .is_some_and(|item| std::ptr::eq(&*item, &*self.menu))
        {
            app.setMainMenu(Some(&self.menu));
            app.setWindowsMenu(Some(&self.windows));
            app.setHelpMenu(Some(&self.help));
            if let Some(window) = self.document.load() {
                register_document(app.as_ref(), &window);
            }
        }
    }
}

define_class!(
    // SAFETY: The object owns main-thread AppKit menus and NSObject has no ivar invariants.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = DocumentMenus]
    struct DocumentMenuObserver;

    impl DocumentMenuObserver {
        // SAFETY: Only the owner's main-thread full-screen notifications.
        #[unsafe(method(documentWillEnterFullScreen:))]
        fn entering_document_space(&self, _notification: &NSNotification) {
            let menus = self.ivars();
            menus.late_return.set(None);
            menus.document_return.set(menus.document.load().and_then(|window| {
                let name = window.frameAutosaveName();
                if !name.is_empty() {
                    window.saveFrameUsingName(&name);
                }
                Some((window.frame(), window.screen()?.frame()))
            }));
            menus.trace_preview("document entering");
        }

        // SAFETY: Only the owner's main-thread full-screen notifications.
        #[unsafe(method(documentDidExitFullScreen:))]
        fn leaving_document_space(&self, _notification: &NSNotification) {
            let menus = self.ivars();
            menus.trace_preview("document leaving");
            if let Some((frame, display)) = menus.document_return.take() {
                // A small screen can return the entire usable desktop at
                // didExit. Only a reset to the launch frame is valid later.
                menus.late_return.set(Some((frame, display, std::time::Instant::now())));
                menus.check_late_return(true);
                if frame == menus.launch_frame {
                    menus.late_return.set(None);
                }
            }
        }

        // SAFETY: Only NSWindowDidBecomeKeyNotification is installed for this selector.
        #[unsafe(method(documentWindowBecameKey:))]
        fn became_key(&self, _notification: &NSNotification) {
            self.ivars().activate(self.mtm());
        }

        // SAFETY: Only the registered preview's main-thread NSWindow notification.
        #[unsafe(method(previewWillEnterFullScreen:))]
        fn remember_document(&self, _notification: &NSNotification) {
            self.ivars().late_return.set(None);
            self.ivars().possible_launch_reset.set(false);
            let frame = self.ivars().document.load().and_then(|window| {
                if window.inLiveResize() || window.isMiniaturized()
                    || window.styleMask().contains(NSWindowStyleMask::FullScreen)
                {
                    return None;
                }
                let name = window.frameAutosaveName();
                if !name.is_empty() {
                    window.saveFrameUsingName(&name);
                }
                Some((window.frame(), window.screen()?.frame()))
            });
            self.ivars().preview_return.set(frame);
            self.ivars().trace_preview("enter");
        }

        // SAFETY: Only the registered preview's main-thread NSWindow notification.
        #[unsafe(method(previewDidExitFullScreen:))]
        fn restore_document(&self, _notification: &NSNotification) {
            self.ivars().restore_document();
        }

        // SAFETY: Only the owner's NSWindowWillMoveNotification.
        #[unsafe(method(documentWillMove:))]
        fn will_move(&self, _notification: &NSNotification) {
            self.ivars().geometry_will_change(false);
        }

        // SAFETY: Observes the document's live resize notification.
        #[unsafe(method(documentWillResize:))]
        fn will_resize(&self, _notification: &NSNotification) {
            self.ivars().geometry_will_change(true);
        }
    }
);

impl DocumentMenuObserver {
    fn for_window(
        window: &NSWindow,
        menus: DocumentMenus,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let observer = Self::alloc(mtm).set_ivars(menus);
        // SAFETY: NSObject's initializer preserves the allocated subclass.
        let observer: Retained<Self> = unsafe { msg_send![super(observer), init] };
        observer.observe_window(window);
        // SAFETY: These notifications have an NSNotification argument and
        // are delivered on the owning document's main thread.
        unsafe {
            for (name, action) in [
                (
                    objc2_app_kit::NSWindowWillEnterFullScreenNotification,
                    sel!(documentWillEnterFullScreen:),
                ),
                (
                    objc2_app_kit::NSWindowDidExitFullScreenNotification,
                    sel!(documentDidExitFullScreen:),
                ),
                (
                    objc2_app_kit::NSWindowWillStartLiveResizeNotification,
                    sel!(documentWillResize:),
                ),
                (
                    objc2_app_kit::NSWindowWillMoveNotification,
                    sel!(documentWillMove:),
                ),
            ] {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    &observer,
                    action,
                    Some(name),
                    Some(window),
                );
            }
        }
        observer
    }

    fn observe_window(&self, window: &NSWindow) {
        // SAFETY: NSWindow sends this notification on the main thread. The
        // observer has the notification selector above and is removed on drop.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                self,
                sel!(documentWindowBecameKey:),
                Some(NSWindowDidBecomeKeyNotification),
                Some(window),
            );
        }
    }

    fn observe_preview(&self, window: &NSWindow) {
        self.observe_window(window);
        // SAFETY: Only this preview sends the corresponding main-thread
        // notifications to the two NSNotification selectors above.
        unsafe {
            let center = NSNotificationCenter::defaultCenter();
            center.addObserver_selector_name_object(
                self,
                sel!(previewWillEnterFullScreen:),
                Some(objc2_app_kit::NSWindowWillEnterFullScreenNotification),
                Some(window),
            );
            center.addObserver_selector_name_object(
                self,
                sel!(previewDidExitFullScreen:),
                Some(objc2_app_kit::NSWindowDidExitFullScreenNotification),
                Some(window),
            );
        }
    }

    fn stop_observing_preview(&self, window: &NSWindow) {
        // SAFETY: Remove only this preview's registrations on the AppKit thread.
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver_name_object(
                self,
                None,
                Some(window),
            );
        }
    }
}

impl ShellTarget {
    fn owns_preview_window(&self, window: &NSWindow) -> bool {
        self.ivars()
            .preview_window
            .borrow()
            .as_ref()
            .and_then(Weak::load)
            .is_some_and(|registered| std::ptr::eq(&*registered, window))
    }

    fn bind_preview_window(&self, window: Option<&NSWindow>, menu: &DocumentMenuObserver) {
        menu.ivars().check_late_return(false);
        let old = self
            .ivars()
            .preview_window
            .borrow()
            .as_ref()
            .and_then(Weak::load);
        if match (&old, window) {
            (Some(old), Some(window)) => std::ptr::eq(&**old, window),
            (None, None) => self.ivars().preview_window.borrow().is_none(),
            _ => false,
        } {
            return;
        }
        // Closing with Space can release a full-screen window before
        // AppKit sends the exit notification. The first path consumes
        // the saved frame, so neither the second nor a later close can
        // undo a user resize.
        menu.ivars().restore_document();
        if let Some(old) = &old {
            menu.stop_observing_preview(old);
        }
        *self.ivars().preview_window.borrow_mut() = window.map(Weak::new);
        if let Some(window) = window {
            // A new viewer supersedes the last Space transition. When
            // closing, keep watching the owner without retaining its viewer.
            menu.ivars().late_return.set(None);
            menu.observe_preview(window);
            menu.ivars().trace_preview("bound");
            if window.isKeyWindow() {
                menu.ivars().activate(self.mtm());
            }
        }
    }
}

// A key window can already be at its launch frame while AppKit is
// still resizing it. Consume the correction only once it settles.
fn take_return_frame(
    pending: &Cell<Option<(NSRect, NSRect, std::time::Instant)>>,
    launch: NSRect,
    current: NSRect,
    resizing: bool,
    visible_at_document_exit: Option<NSRect>,
) -> Option<(NSRect, NSRect)> {
    if resizing || (current != launch && Some(current) != visible_at_document_exit) {
        return None;
    }
    pending.take().map(|(frame, display, _)| (frame, display))
}

/// AppKit uses bottom-left screen coordinates. A secondary display can
/// start below or to the left of the main one.
fn fit_document_frame(mut frame: NSRect, visible: NSRect) -> NSRect {
    frame.size.width = frame.size.width.min(visible.size.width);
    frame.size.height = frame.size.height.min(visible.size.height);
    frame.origin.x = frame.origin.x.clamp(
        visible.origin.x,
        visible.origin.x + (visible.size.width - frame.size.width),
    );
    frame.origin.y = frame.origin.y.clamp(
        visible.origin.y,
        visible.origin.y + (visible.size.height - frame.size.height),
    );
    frame
}

/// A file reference retained from the background check through the picker.
pub struct ShareFile(Retained<objc2_foundation::NSURL>);

impl ShareFile {
    /// Return the reference and the file it resolves to for verification
    /// against the open document, before dispatching to AppKit.
    pub fn bind(path: &std::path::Path) -> Option<(Self, std::path::PathBuf)> {
        let url = objc2_foundation::NSURL::from_file_path(path)?.fileReferenceURL()?;
        if !url.isFileReferenceURL() {
            return None;
        }
        let resolved = url.filePathURL()?.to_file_path()?;
        Some((Self(url), resolved))
    }
}

/// Owns the exact desktop window's native presentation. Main-thread-only by its
/// retained AppKit objects; construction never dereferences a raw handle.
pub struct NativeShell {
    quit_route: quit_event::Route,
    quick_look: RefCell<Option<quick_look::QuickLook>>,
    sharing: RefCell<Option<Retained<objc2_app_kit::NSSharingServicePicker>>>,
    swipe_monitor: Option<Retained<AnyObject>>,
    tab_monitor: Option<Retained<AnyObject>>,
    window: Retained<NSWindow>,
    toolbar: Retained<NSToolbar>,
    split_controller: Retained<WorkspaceSplitController>,
    favorites_split_item: Retained<AnyObject>,
    inspector_split_item: Retained<AnyObject>,
    split_view: Retained<NSView>,
    render_view: Retained<NSView>,
    inspector_tabs: Retained<NSControl>,
    inspector_preview: Retained<NSButton>,
    inspector_hex_copy: Retained<NSButton>,
    inspector_metadata: Retained<NSButton>,
    inspector_encoding: Retained<NSButton>,
    pdf_quick_look: Retained<NSButton>,
    pdf_quick_look_accessory: Retained<NSTitlebarAccessoryViewController>,
    pdf_quick_look_window: RefCell<Option<Weak<NSWindow>>>,
    startup_buttons: [Retained<NSButton>; 2],
    previous_inspector_tab: Cell<u8>,
    files_search: Retained<NSSearchField>,
    files_search_widths: [f64; 2],
    files_refresh: Retained<NSButton>,
    archive_path: Retained<NSControl>,
    path_selection: SelectionLabel,
    path_items: RefCell<Vec<ArchivePathItem>>,
    target: Retained<ShellTarget>,
    menu_observer: Retained<DocumentMenuObserver>,
    previous_menu: Option<Retained<NSMenu>>,
    previous_windows_menu: Option<Retained<NSMenu>>,
    previous_help_menu: Option<Retained<NSMenu>>,
    previous_toolbar: Option<Retained<NSToolbar>>,
    previous_toolbar_style: NSWindowToolbarStyle,
    previous_title_visibility: NSWindowTitleVisibility,
    previous_titlebar_transparent: bool,
    previous_titlebar_separator: NSTitlebarSeparatorStyle,
    previous_background: Option<Retained<NSColor>>,
}

impl NativeShell {
    pub fn attach<W: HasWindowHandle + ?Sized>(
        window: &W,
        edition: Edition<'_>,
        wake: impl Fn() + 'static,
    ) -> Result<Self, AttachError> {
        Self::attach_document(window, edition, true, wake)
    }

    pub fn attach_document<W: HasWindowHandle + ?Sized>(
        window: &W,
        edition: Edition<'_>,
        primary: bool,
        wake: impl Fn() + 'static,
    ) -> Result<Self, AttachError> {
        let mtm = MainThreadMarker::new().ok_or(AttachError::NotMainThread)?;
        if !supports_native_shell() {
            return Err(AttachError::UnsupportedSystem);
        }
        let borrowed = window
            .window_handle()
            .map_err(|_| AttachError::UnavailableWindowHandle)?;
        let RawWindowHandle::AppKit(handle) = borrowed.as_raw() else {
            return Err(AttachError::NotAppKitWindow);
        };
        let app = NSApplication::sharedApplication(mtm);
        let window = app
            .windows()
            .into_iter()
            .find(|window| window_owns_view(window, handle.ns_view.as_ptr().cast_const()))
            .ok_or(AttachError::WindowNotFound)?;
        let previous_menu = app.mainMenu();
        let previous_windows_menu = app.windowsMenu();
        let previous_help_menu = app.helpMenu();
        let previous_toolbar = window.toolbar();
        let previous_toolbar_style = window.toolbarStyle();
        let previous_title_visibility = window.titleVisibility();
        let previous_titlebar_transparent = window.titlebarAppearsTransparent();
        let previous_titlebar_separator = window.titlebarSeparatorStyle();

        if crate::DIRECT_DOWNLOAD && edition.command_line_tool {
            cli_tool::refresh();
        }
        if crate::DIRECT_DOWNLOAD && edition.spotlight_importer {
            // An installed importer follows the app's updates.
            spotlight::refresh();
        }
        let target = ShellTarget::new(mtm, edition, wake);
        let render_view = window.contentView().ok_or(AttachError::WindowNotFound)?;
        // SAFETY: AppKit retains the frame view for at least as long as its
        // content view remains installed in this retained window.
        let frame_view = unsafe { render_view.superview() }.ok_or(AttachError::WindowNotFound)?;
        // Glow supplies sRGB pixels. Let WindowServer convert them from
        // that space to the screen profile, just as it does for AppKit.
        window.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));

        // SAFETY: The classes and selectors in this block are public AppKit
        // API. NSSplitViewItem's semantic sidebar and inspector constructors
        // are the system path that supplies the current macOS material,
        // active-state behavior, and window-edge treatment.
        let (split_controller, favorites_split_item, inspector_split_item) = unsafe {
            let controller_class = objc2::runtime::AnyClass::get(c"NSViewController")
                .expect("NSViewController is available on macOS 11+");
            let item_class = objc2::runtime::AnyClass::get(c"NSSplitViewItem")
                .expect("NSSplitViewItem is available on macOS 11+");
            let pane_controller = |side_pane| {
                let controller: Retained<AnyObject> = msg_send![controller_class, new];
                // The semantic split item owns geometry. The AppKit sidebar
                // effect supplies the workspace's live background.
                let effect_class = objc2::runtime::AnyClass::get(c"NSVisualEffectView")
                    .expect("NSVisualEffectView is available on macOS 10.10+");
                let view: Retained<NSView> = msg_send![effect_class, new];
                view.setFrame(render_view.bounds());
                // NSVisualEffectMaterialSidebar (7), BehindWindow (0), and
                // FollowsWindowActiveState (0) are stable public AppKit enum
                // values on every supported ArcForge macOS release.
                let _: () = msg_send![&*view, setMaterial: 7isize];
                let _: () = msg_send![&*view, setBlendingMode: 0isize];
                let _: () = msg_send![&*view, setState: 0isize];
                if side_pane && objc2::available!(macos = 27.0) {
                    sidebar_surface::add_to(&view);
                }
                let _: () = msg_send![&*controller, setView: &*view];
                controller
            };
            let favorites_controller = pane_controller(true);
            let archive_controller = pane_controller(false);
            let inspector_controller = pane_controller(true);
            let favorites_split_item: Retained<AnyObject> =
                msg_send![item_class, sidebarWithViewController: &*favorites_controller];
            let archive_split_item: Retained<AnyObject> =
                msg_send![item_class, splitViewItemWithViewController: &*archive_controller];
            let inspector_split_item: Retained<AnyObject> =
                msg_send![item_class, inspectorWithViewController: &*inspector_controller];
            // ArcForge keeps its own archive-oriented width rules. The
            // semantic split item controls the material and behavior, not the
            // proportions.
            for item in [&favorites_split_item, &inspector_split_item] {
                let _: () = msg_send![&**item, setMinimumThickness: 0.0f64];
                let _: () = msg_send![&**item, setMaximumThickness: 10_000.0f64];
                let _: () = msg_send![&**item, setCanCollapse: true];
            }
            let _: () = msg_send![&*favorites_split_item, setPreferredThicknessFraction: 0.18f64];
            let _: () = msg_send![&*inspector_split_item, setPreferredThicknessFraction: 0.33f64];
            let _: () = msg_send![&*archive_split_item, setCanCollapse: false];

            let controller = WorkspaceSplitController::alloc(mtm).set_ivars(Weak::new(&target));
            let split_controller: Retained<WorkspaceSplitController> =
                msg_send![super(controller), init];
            // AppKit supports replacing its split view before loading the
            // controller's view. The foreground renderer will draw the one
            // matching hairline at each pane boundary.
            let background_split: Retained<WorkspaceMaterialSplitView> = msg_send![super(WorkspaceMaterialSplitView::alloc(mtm).set_ivars(())), initWithFrame: NSRect::ZERO];
            background_split.setVertical(true);
            background_split.setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
            split_controller.setSplitView(&background_split);
            let _: () = msg_send![&*split_controller, addSplitViewItem: &*favorites_split_item];
            let _: () = msg_send![&*split_controller, addSplitViewItem: &*archive_split_item];
            let _: () = msg_send![&*split_controller, addSplitViewItem: &*inspector_split_item];
            (split_controller, favorites_split_item, inspector_split_item)
        };
        // The controller owns its root and the NSSplitView inside it.
        let split_view = split_controller.view();
        let divider_view = Retained::into_super(split_controller.splitView());
        split_view.setFrame(render_view.frame());
        split_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        // Winit casts NSWindow.contentView back to its private WinitView for
        // cursor, IME and raw-window-handle operations, so it must remain the
        // root content view. The split view supplies material behind it.
        // AppKit does not document siblings in the window frame. See the
        // placement decision and native replay in docs/architecture.md (#714).
        frame_view.addSubview_positioned_relativeTo(
            &split_view,
            NSWindowOrderingMode::Below,
            Some(&render_view),
        );
        let _ = target.ivars().split_view.set(divider_view);

        // AppKit 26 insets the floating sidebar. Keep the WindowServer backing
        // clear for live material. The split view covers its own background so
        // the inset does not directly expose the desktop.
        let previous_background =
            if objc2::available!(macos = 26.0) && !objc2::available!(macos = 27.0) {
                let previous = window.backgroundColor();
                window.setBackgroundColor(Some(&NSColor::clearColor()));
                Some(previous)
            } else {
                None
            };

        // SAFETY: NSSegmentedControl is a public NSControl subclass on every
        // supported macOS version. The selectors and enum values below are
        // stable AppKit API: SelectOne (0), FillEqually (2).
        let inspector_tabs: Retained<NSControl> = unsafe {
            let class = objc2::runtime::AnyClass::get(c"NSSegmentedControl")
                .expect("NSSegmentedControl is available on macOS 11+");
            let control: Retained<NSControl> = msg_send![class, new];
            let _: () = msg_send![&*control, setSegmentCount: 3isize];
            let _: () = msg_send![&*control, setTrackingMode: 0usize];
            let _: () = msg_send![&*control, setSegmentDistribution: 2isize];
            let _: () = msg_send![&*control, setSelectedSegment: 0isize];
            control
        };
        // AppKit selects the shape from the control size. Large draws a 28-point
        // pill on modern macOS, while regular draws a 24-point rounded rectangle.
        inspector_tabs.setControlSize(NSControlSize::Large);
        for (segment, (symbol, description)) in INSPECTOR_PAGES.into_iter().enumerate() {
            let description = NSString::from_str(description);
            if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                Some(&description),
            ) {
                // SAFETY: image is retained for the duration of this AppKit
                // setter and the segment index is one of the four above.
                unsafe {
                    let _: () = msg_send![&*inspector_tabs, setImage: Some(&*image), forSegment: segment as isize];
                }
            }
            unsafe {
                let _: () = msg_send![&*inspector_tabs, setToolTip: Some(&*description), forSegment: segment as isize];
            }
        }
        // SAFETY: ShellTarget is retained by NativeShell for longer than this
        // subview, and selectInspectorTab: accepts this exact sender type.
        unsafe {
            inspector_tabs.setTarget(Some(&*target));
            inspector_tabs.setAction(Some(sel!(selectInspectorTab:)));
        }
        inspector_tabs.setHidden(true);
        let inspector_preview = NSButton::new(mtm);
        let preview_label = NSString::from_str("Open Preview Window");
        let preview_image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("arrow.up.right.square"),
            Some(&preview_label),
        );
        if let Some(image) = preview_image.as_deref() {
            inspector_preview.setImage(Some(image));
            inspector_preview.setImagePosition(NSCellImagePosition::ImageOnly);
        } else {
            inspector_preview.setTitle(&NSString::from_str("↗"));
        }
        inspector_preview.setBezelStyle(NSBezelStyle::AccessoryBarAction);
        inspector_preview.setToolTip(Some(&NSString::from_str("Open Preview Window (Space)")));
        inspector_preview.setHidden(true);
        // SAFETY: The shell retains the target and this is its NSButton action.
        unsafe {
            inspector_preview.setTarget(Some(&*target));
            inspector_preview.setAction(Some(sel!(openInspectorPreview:)));
            let _: () = msg_send![&*inspector_preview, setAccessibilityLabel: &*preview_label];
            let identifier = NSString::from_str("ArcForge.InspectorPreview");
            let _: () = msg_send![&*inspector_preview, setAccessibilityIdentifier: &*identifier];
        }
        let inspector_hex_copy = NSButton::new(mtm);
        inspector_hex_copy.setTitle(&NSString::from_str("Copy All Hex"));
        inspector_hex_copy.setBezelStyle(NSBezelStyle::Push);
        inspector_hex_copy.setHidden(true);
        // SAFETY: The shell retains the target and the selector accepts NSButton.
        unsafe {
            inspector_hex_copy.setTarget(Some(&*target));
            inspector_hex_copy.setAction(Some(sel!(copyInspectorHex:)));
            let identifier = NSString::from_str("ArcForge.InspectorHexCopy");
            let _: () = msg_send![&*inspector_hex_copy, setAccessibilityIdentifier: &*identifier];
        }
        let inspector_metadata = NSButton::new(mtm);
        inspector_metadata.setButtonType(objc2_app_kit::NSButtonType::PushOnPushOff);
        inspector_metadata.setBezelStyle(NSBezelStyle::Disclosure);
        inspector_metadata.setTitle(&NSString::from_str(""));
        inspector_metadata.setHidden(true);
        let inspector_encoding = NSButton::new(mtm);
        inspector_encoding.setTitle(&NSString::from_str("Filename Encoding…"));
        inspector_encoding.setBezelStyle(NSBezelStyle::Push);
        inspector_encoding.setHidden(true);
        // SAFETY: Each selector accepts the button and the shell owns its target.
        unsafe {
            inspector_metadata.setTarget(Some(&*target));
            inspector_metadata.setAction(Some(sel!(toggleInspectorMetadata:)));
            let label = NSString::from_str("Filename and Archive Metadata");
            let _: () = msg_send![&*inspector_metadata, setAccessibilityLabel: &*label];
            let identifier = NSString::from_str("ArcForge.InspectorMetadata");
            let _: () = msg_send![&*inspector_metadata, setAccessibilityIdentifier: &*identifier];
            inspector_encoding.setTarget(Some(&*target));
            inspector_encoding.setAction(Some(sel!(reviewInspectorEncoding:)));
            let identifier = NSString::from_str("ArcForge.InspectorEncoding");
            let _: () = msg_send![&*inspector_encoding, setAccessibilityIdentifier: &*identifier];
        }
        let pdf_quick_look = NSButton::new(mtm);
        pdf_quick_look.setTitle(&NSString::from_str("Open in Quick Look"));
        pdf_quick_look.setBezelStyle(NSBezelStyle::Push);
        // SAFETY: The shell retains the target and the selector accepts NSButton.
        unsafe {
            pdf_quick_look.setTarget(Some(&*target));
            pdf_quick_look.setAction(Some(sel!(openPdfInQuickLook:)));
        }
        pdf_quick_look.sizeToFit();
        let size = pdf_quick_look.frame().size;
        let accessory_view = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(size.width + 14.0, size.height),
            ),
        );
        pdf_quick_look.setFrameOrigin(NSPoint::new(3.0, 0.0));
        pdf_quick_look.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinYMargin | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        accessory_view.addSubview(&pdf_quick_look);
        let pdf_quick_look_accessory = NSTitlebarAccessoryViewController::new(mtm);
        pdf_quick_look_accessory.setLayoutAttribute(NSLayoutAttribute::Right);
        pdf_quick_look_accessory.setView(&accessory_view);
        let startup_buttons = [
            target.startup_button("Open Archive…", "ArcForge.StartupOpenArchive", Action::Open),
            target.startup_button(
                "New Archive…",
                "ArcForge.StartupNewArchive",
                Action::NewArchive,
            ),
        ];
        let files_search = NSSearchField::new(mtm);
        let search_label = NSString::from_str(FILES_SEARCH);
        files_search.setSendsWholeSearchString(false);
        files_search.setSendsSearchStringImmediately(true);
        files_search.setHidden(true);
        let files_refresh = NSButton::new(mtm);
        let refresh_label = NSString::from_str("Refresh Folder");
        let refresh_image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("arrow.clockwise"),
            Some(&refresh_label),
        );
        files_refresh.setImage(refresh_image.as_deref());
        if refresh_image.is_some() {
            files_refresh.setImagePosition(NSCellImagePosition::ImageOnly);
        } else {
            files_refresh.setTitle(&NSString::from_str("↻"));
        }
        files_refresh.setBezelStyle(NSBezelStyle::AccessoryBarAction);
        files_refresh.setToolTip(Some(&refresh_label));
        files_refresh.setHidden(true);
        // SAFETY: Both selectors have the matching sender type. The shell
        // retains the target through removal of both controls.
        unsafe {
            files_search.setTarget(Some(&*target));
            files_search.setAction(Some(sel!(filesSearchChanged:)));
            files_search.setDelegate(Some(ProtocolObject::from_ref(&*target)));
            files_refresh.setTarget(Some(&*target));
            files_refresh.setAction(Some(sel!(refreshSelectedPlace:)));
            let _: () = msg_send![&*files_search, setAccessibilityLabel: &*search_label];
            let _: () = msg_send![&*files_refresh, setAccessibilityLabel: &*refresh_label];
        }
        // NSPathControl's standard style includes container overflow handling.
        let archive_path: Retained<NSControl> = unsafe {
            let class = objc2::runtime::AnyClass::get(c"NSPathControl")
                .expect("NSPathControl is available on macOS 11+");
            let control: Retained<NSControl> = msg_send![class, new];
            let _: () = msg_send![&*control, setEditable: false];
            control.setControlSize(NSControlSize::Small);
            control.setAction(Some(sel!(openArchivePath:)));
            control.setTarget(Some(&*target));
            control
        };
        archive_path.setHidden(true);
        let path_selection = SelectionLabel::new(mtm);
        // AccessKit answers the WinitView's AXChildren and hit tests from its
        // own tree alone, so VoiceOver never reaches a subview of the content
        // view (#705). Each AppKit control is a sibling of the content view
        // in the window's frame view instead, just above it and in reading
        // order: Files, the archive path, then the Inspector. No class is
        // changed, so AccessKit's subclass and key-value observing of the
        // first responder are left as they are.
        let controls: [&NSView; 10] = [
            &files_search,
            &files_refresh,
            &archive_path,
            &inspector_tabs,
            &inspector_preview,
            &inspector_hex_copy,
            &inspector_metadata,
            &inspector_encoding,
            &startup_buttons[0],
            &startup_buttons[1],
        ];
        let mut below: &NSView = &render_view;
        for view in controls {
            frame_view.addSubview_positioned_relativeTo(
                view,
                NSWindowOrderingMode::Above,
                Some(below),
            );
            below = view;
        }
        frame_view.addSubview_positioned_relativeTo(
            &path_selection.field,
            NSWindowOrderingMode::Above,
            Some(&archive_path),
        );
        link_key_views(&window, &render_view, &controls);
        let toolbar = NSToolbar::initWithIdentifier(
            NSToolbar::alloc(mtm),
            // Reuse v7 so a custom layout retains its original groups.
            &NSString::from_str("org.stokaro.arcforge.main-toolbar-v7"),
        );
        let _ = target.ivars().toolbar.set(toolbar.clone());
        toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        // The standard customization sheet and toolbar context menu (label
        // modes, Customize Toolbar…). AppKit keeps the layout, label mode and
        // visibility in the user defaults. Captures always start from the
        // default set.
        toolbar.setAllowsUserCustomization(true);
        toolbar.setAutosavesConfiguration(cfg!(not(feature = "native-capture")));
        window.setTitleVisibility(NSWindowTitleVisibility::Visible);
        // The full-size content view carries the source-list material behind
        // the toolbar. AppKit still owns every titlebar control; only the
        // background is transparent, as in Preview and Finder sidebars.
        window.setTitlebarAppearsTransparent(true);
        // Automatic becomes a heavy shadow with a transparent full-size
        // titlebar on macOS 26/27. Preview uses the one-pixel line variant.
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::Line);
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        window.setToolbar(Some(&toolbar));
        // Autosave restores whether the toolbar is shown; captures always
        // show it.
        #[cfg(feature = "native-capture")]
        toolbar.setVisible(true);
        // AppKit keeps the window's size and place between launches and moves
        // a saved frame back onto an attached screen. The saved frame includes
        // the toolbar, so it is restored only once the toolbar is attached;
        // otherwise each launch would add the toolbar's height again.
        // Captures keep the size eframe gave the window.
        #[cfg(feature = "native-capture")]
        let _ = primary;
        #[cfg(not(feature = "native-capture"))]
        {
            let name = NSString::from_str("ArcForge Main Window");
            if primary {
                window.setFrameUsingName(&name);
            }
            if let Some(screen) = window.screen() {
                let visible = screen.visibleFrame();
                let frame = window.frame();
                // A new document can start at 1280 × 800 on a smaller Mac.
                // Leave deliberate placement alone if the window fits.
                if frame.size.width > visible.size.width || frame.size.height > visible.size.height
                {
                    window.setFrame_display(fit_document_frame(frame, visible), false);
                }
            }
            if primary {
                window.setFrameAutosaveName(&name);
            }
        }

        let (menu, windows, help) = build_menus(&target);
        let menus = DocumentMenus {
            document: Weak::new(&window),
            launch_frame: window.frame(),
            preview_return: Cell::new(None),
            document_return: Cell::new(None),
            possible_launch_reset: Cell::new(false),
            late_return: Cell::new(None),
            menu,
            windows,
            help,
        };
        if window.isKeyWindow() || previous_menu.is_none() {
            menus.activate(mtm);
        }
        let menu_observer = DocumentMenuObserver::for_window(&window, menus, mtm);
        // The Dock's Quit, logging out and other apps ask as Quit does.
        let quitting = objc2::rc::Weak::from_retained(&target);
        let quitting_window = objc2::rc::Weak::from_retained(&window);
        let quit_route = quit_event::route(mtm, move || {
            let Some(target) = quitting.load() else {
                return false;
            };
            // eframe draws, and so reads the queue, only while the window
            // can be seen; a minimized, hidden or covered window would never
            // ask. AppKit also brings a document forward to ask about it.
            if let Some(window) = quitting_window.load() {
                let app = NSApplication::sharedApplication(mtm);
                app.unhide(None);
                if window.isMiniaturized() {
                    window.deminiaturize(None);
                }
                window.makeKeyAndOrderFront(None);
                #[allow(deprecated, reason = "activate() needs macOS 14")]
                app.activateIgnoringOtherApps(true);
            }
            target.enqueue(Command::QuitApplication);
            true
        });
        let swipe_monitor = monitor_history_swipes(&window, &target);
        let tab_monitor = monitor_control_keys(
            &window,
            &target,
            [
                (
                    WorkspaceControl::FilesRefresh,
                    files_refresh.clone().into_super().into_super(),
                ),
                (
                    WorkspaceControl::ArchivePath,
                    archive_path.clone().into_super(),
                ),
                (
                    WorkspaceControl::InspectorTabs,
                    inspector_tabs.clone().into_super(),
                ),
                (
                    WorkspaceControl::InspectorPreview,
                    inspector_preview.clone().into_super().into_super(),
                ),
                (
                    WorkspaceControl::InspectorHexCopy,
                    inspector_hex_copy.clone().into_super().into_super(),
                ),
                (
                    WorkspaceControl::InspectorMetadata,
                    inspector_metadata.clone().into_super().into_super(),
                ),
                (
                    WorkspaceControl::InspectorEncoding,
                    inspector_encoding.clone().into_super().into_super(),
                ),
                (
                    WorkspaceControl::OpenArchive,
                    startup_buttons[0].clone().into_super().into_super(),
                ),
                (
                    WorkspaceControl::NewArchive,
                    startup_buttons[1].clone().into_super().into_super(),
                ),
            ],
        );
        let shell = Self {
            quit_route,
            quick_look: RefCell::new(None),
            sharing: RefCell::new(None),
            swipe_monitor,
            tab_monitor,
            window,
            toolbar,
            split_controller,
            favorites_split_item,
            inspector_split_item,
            split_view,
            render_view,
            inspector_tabs,
            inspector_preview,
            inspector_hex_copy,
            inspector_metadata,
            inspector_encoding,
            pdf_quick_look,
            pdf_quick_look_accessory,
            pdf_quick_look_window: RefCell::new(None),
            startup_buttons,
            previous_inspector_tab: Cell::new(0),
            files_search,
            files_search_widths: files_search_widths(mtm),
            files_refresh,
            archive_path,
            path_selection,
            path_items: RefCell::default(),
            target,
            menu_observer,
            previous_menu,
            previous_windows_menu,
            previous_help_menu,
            previous_toolbar,
            previous_toolbar_style,
            previous_title_visibility,
            previous_titlebar_transparent,
            previous_titlebar_separator,
            previous_background,
        };
        shell.update(&State::default(), [0.0; 2]);
        Ok(shell)
    }

    /// Open a context menu at `location`, in window content points from the
    /// top left. The menu opens once the current event has been handled;
    /// the choice arrives as `Command::ContextMenuChoice`. `dismiss` is
    /// polled about every 50 ms while the menu is open and closes it as
    /// dismissed once it returns true; the capture harness uses it.
    /// An NSMenu of `items`, each tagged with its position in the walk
    /// that `MenuItem` describes, counting on from `next`.
    fn context_menu(&self, items: &[MenuItem], next: &mut isize) -> Retained<NSMenu> {
        let mtm = self.target.mtm();
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
        // Items carry the workspace's state; AppKit must not re-validate
        // them through the responder chain.
        menu.setAutoenablesItems(false);
        for item in items {
            let tag = *next;
            *next = next.saturating_add(1);
            match item {
                MenuItem::Separator => menu.addItem(&NSMenuItem::separatorItem(mtm)),
                MenuItem::Item {
                    title,
                    enabled,
                    checked,
                    application_icon,
                } => {
                    // SAFETY: runContextMenuItem: is the ShellTarget method
                    // above, taking this NSMenuItem as its sender.
                    let native = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(title),
                            Some(sel!(runContextMenuItem:)),
                            &NSString::from_str(""),
                        )
                    };
                    native.setTag(tag);
                    native.setEnabled(*enabled);
                    if let Some(path) = application_icon
                        .as_deref()
                        .and_then(std::path::Path::to_str)
                    {
                        use objc2_foundation::NSCopying;
                        let image = NSWorkspace::sharedWorkspace()
                            .iconForFile(&NSString::from_str(path))
                            .copy();
                        image.setSize(NSSize::new(16.0, 16.0));
                        native.setImage(Some(&image));
                        if objc2::available!(macos = 27.0) {
                            // macOS 27 can hide menu images in Automatic mode.
                            // The installed SDK defines Visible as NSInteger 1.
                            const IMAGE_VISIBLE: isize = 1;
                            // SAFETY: NSMenuItem exposes this public setter on macOS 27+.
                            unsafe {
                                let _: () =
                                    msg_send![&*native, setPreferredImageVisibility: IMAGE_VISIBLE];
                            }
                        }
                    }
                    if *checked {
                        native.setState(NSControlStateValueOn);
                    }
                    // SAFETY: The retained ShellTarget implements the action.
                    unsafe { native.setTarget(Some(&*self.target)) };
                    menu.addItem(&native);
                }
                MenuItem::Submenu {
                    title,
                    enabled,
                    items,
                } => {
                    // SAFETY: A submenu's item has no action; AppKit opens
                    // the submenu instead.
                    let native = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(title),
                            None,
                            &NSString::from_str(""),
                        )
                    };
                    native.setTag(tag);
                    native.setEnabled(*enabled);
                    let submenu = self.context_menu(items, next);
                    submenu.setTitle(&NSString::from_str(title));
                    native.setSubmenu(Some(&submenu));
                    menu.addItem(&native);
                }
            }
        }
        menu
    }

    pub fn show_context_menu(
        &self,
        items: &[MenuItem],
        location: (f64, f64),
        dismiss: Option<Box<dyn Fn() -> bool>>,
    ) {
        let Some(view) = self.window.contentView() else {
            self.target.enqueue(Command::ContextMenuChoice(None));
            return;
        };
        let menu = self.context_menu(items, &mut 0);
        let bounds = view.bounds();
        let y = if view.isFlipped() {
            location.1
        } else {
            bounds.size.height - location.1
        };
        *self.target.ivars().pending_menu.borrow_mut() =
            Some((menu, NSPoint::new(location.0, y), view));
        *self.target.ivars().menu_dismiss.borrow_mut() = dismiss;
        // SAFETY: performSelector:withObject:afterDelay: takes a selector of
        // a one-object method, an optional object and a delay in seconds.
        // ShellTarget implements showPendingContextMenu: above.
        let _: () = unsafe {
            msg_send![
                &*self.target,
                performSelector: sel!(showPendingContextMenu:),
                withObject: std::ptr::null::<AnyObject>(),
                afterDelay: 0.0f64
            ]
        };
    }

    pub fn drain_commands(&self) -> Vec<Command> {
        self.target.ivars().queue.borrow_mut().drain(..).collect()
    }

    /// Drop the commands that wait: the archive window is closing.
    pub fn forget_commands(&self) {
        self.target.ivars().queue.borrow_mut().clear();
    }

    /// Whether the menu bar sends its commands to this shell.
    #[must_use]
    pub fn shows_menus(&self) -> bool {
        let app = NSApplication::sharedApplication(self.target.mtm());
        app.mainMenu()
            .is_some_and(|menu| std::ptr::eq(&*menu, &*self.menu_observer.ivars().menu))
    }

    /// Make the menu bar send its commands to this shell. It does so by
    /// itself when the archive window becomes the key window.
    pub fn show_menus(&self) {
        self.menu_observer.ivars().activate(self.target.mtm());
    }

    /// Whether commands wait for [`Self::drain_commands`], and whether one of
    /// them needs the window on the screen.
    #[must_use]
    pub fn waiting_commands(&self) -> Option<bool> {
        let queue = self.target.ivars().queue.borrow();
        (!queue.is_empty()).then(|| queue.iter().any(Command::needs_window))
    }

    /// Positions the Files controls in the reserved, top-origin content row.
    pub fn update_files_controls(&self, row: Option<([f64; 4], &str, bool)>) {
        const BUTTON_WIDTH: f64 = 28.0;
        const GAP: f64 = 7.0;
        const MIN_SEARCH_WIDTH: f64 = 54.0;
        let row = row.filter(|(bounds, _, _)| bounds[2] >= MIN_SEARCH_WIDTH);
        let Some(([x, y, width, height], query, refresh_enabled)) = row else {
            if self.files_search.currentEditor().is_some() {
                self.window.makeFirstResponder(Some(&self.render_view));
            }
            self.files_search.setHidden(true);
            self.files_refresh.setHidden(true);
            return;
        };
        let available = self.render_view.bounds();
        let bottom = if self.render_view.isFlipped() {
            y
        } else {
            available.size.height - y - height
        };
        let show_refresh = width >= MIN_SEARCH_WIDTH + GAP + BUTTON_WIDTH;
        let search_width = if show_refresh {
            width - GAP - BUTTON_WIDTH
        } else {
            width
        };
        if self.files_search.frame().size.width != search_width || self.files_search.isHidden() {
            let [full, short] = self.files_search_widths;
            let hint = if search_width >= full {
                Some(FILES_SEARCH)
            } else if search_width >= short {
                Some(SHORT_SEARCH)
            } else {
                None
            };
            self.files_search
                .setPlaceholderString(hint.map(NSString::from_str).as_deref());
            self.files_search.setToolTip(
                (search_width < full)
                    .then(|| NSString::from_str(FILES_SEARCH))
                    .as_deref(),
            );
        }
        self.place_over_workspace(
            &self.files_search,
            NSRect::new(NSPoint::new(x, bottom), NSSize::new(search_width, height)),
        );
        if self.files_search.isHidden() && self.files_search.stringValue().to_string() != query {
            self.files_search.setStringValue(&NSString::from_str(query));
        }
        self.files_search.setHidden(false);
        self.place_over_workspace(
            &self.files_refresh,
            NSRect::new(
                NSPoint::new(x + width - BUTTON_WIDTH, bottom),
                NSSize::new(BUTTON_WIDTH, height),
            ),
        );
        self.files_refresh.setEnabled(refresh_enabled);
        self.files_refresh.setHidden(!show_refresh);
    }

    /// AppKit supplies services eligible for this URL and handles dismissal.
    /// Never pick a service on behalf of the user.
    pub fn show_archive_sharing(&self, file: &ShareFile) -> bool {
        use objc2_app_kit::NSSharingServicePicker;
        use objc2_foundation::NSRectEdge;
        if !self.window.isKeyWindow() || self.window.attachedSheet().is_some() {
            return false;
        }
        let items = NSArray::<AnyObject>::from_slice(&[&*file.0]);
        // SAFETY: The array contains only a file NSURL, which conforms
        // to NSPasteboardWriting. AppKit retains the item for the picker.
        let picker = unsafe {
            NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items)
        };
        let anchor = self.toolbar.visibleItems().and_then(|items| {
            let item = items.into_iter().find(|item| {
                matches!(
                    item.itemIdentifier().to_string().as_str(),
                    SHARE | INSPECTOR_GROUP
                )
            })?;
            share_segment(&self.window).or_else(|| {
                let view = item.view()?;
                let bounds = view.bounds();
                Some((view, bounds))
            })
        });
        // An overflow menu has already closed by the time the check
        // returns. Anchor its picker to the top of the owning document.
        let (view, rect) = if let Some((view, rect)) = &anchor {
            (&**view, *rect)
        } else {
            let bounds = self.render_view.bounds();
            let top = if self.render_view.isFlipped() {
                0.
            } else {
                bounds.size.height
            };
            (
                &*self.render_view,
                NSRect::new(
                    NSPoint::new(bounds.size.width / 2., top),
                    NSSize::new(1., 1.),
                ),
            )
        };
        self.sharing.replace(Some(picker.clone()));
        picker.showRelativeToRect_ofView_preferredEdge(rect, view, NSRectEdge::MinY);
        true
    }

    /// Present the system preview and hold its private file for the item lifetime.
    pub fn show_quick_look(
        &self,
        path: &std::path::Path,
        title: &str,
        anchor: Option<[f64; 4]>,
        lease: Arc<dyn Send + Sync>,
        from_preview_window: bool,
    ) -> bool {
        self.close_quick_look();
        let (window, view) = if from_preview_window {
            // The PDF action belongs to the standalone preview window.
            // Quick Look looks for a controller on the active responder chain.
            let Some(window) = self.key_preview_window() else {
                return false;
            };
            let Some(view) = window.contentView() else {
                return false;
            };
            (window, view)
        } else {
            (self.window.clone(), self.render_view.clone())
        };
        let target = Weak::new(&*self.target);
        let preview = quick_look::QuickLook::open(
            &window,
            &view,
            quick_look::ItemFile { path, title, lease },
            anchor,
            move || {
                if let Some(target) = target.load() {
                    (target.ivars().wake)();
                }
            },
        );
        let visible = preview.is_some();
        *self.quick_look.borrow_mut() = preview;
        visible
    }

    /// Avoid stealing focus when the PDF worker finishes in the background.
    pub fn preview_window_is_key(&self) -> bool {
        self.key_preview_window().is_some()
    }

    fn key_preview_window(&self) -> Option<Retained<NSWindow>> {
        let app = NSApplication::sharedApplication(self.window.mtm());
        app.keyWindow()
            .filter(|window| app.isActive() && self.target.owns_preview_window(window))
    }

    /// Keep the transition aligned with the current row through scrolling.
    pub fn update_quick_look(&self, anchor: Option<[f64; 4]>, focus: bool) -> bool {
        self.quick_look.borrow().as_ref().is_some_and(|preview| {
            preview.set_anchor(anchor);
            if focus {
                preview.focus();
            }
            preview.visible()
        })
    }

    pub fn close_quick_look(&self) {
        let preview = self.quick_look.borrow_mut().take();
        drop(preview);
    }

    /// Bind the native preview window to this shell's menu and PDF action.
    pub fn preview_window_registration(
        &self,
    ) -> impl Fn(raw_window_handle::WindowHandle<'_>) + use<> {
        let target = Weak::new(&*self.target);
        let menu = Weak::new(&*self.menu_observer);
        move |handle| {
            if let Some(target) = target.load()
                && let Some(menu) = menu.load()
                && let Some(window) = quick_look::content_view(&handle).and_then(NSView::window)
            {
                target.bind_preview_window(Some(&window), &menu);
            }
        }
    }

    pub fn clear_preview_window(&self) {
        self.target.bind_preview_window(None, &self.menu_observer);
    }

    /// Keep the system viewer action in the separate preview's AppKit title bar.
    pub fn update_pdf_preview_control(&self, enabled: Option<bool>, reload: bool) {
        let window = self
            .target
            .ivars()
            .preview_window
            .borrow()
            .as_ref()
            .and_then(Weak::load);
        let preview = window.zip(enabled);
        let Some((window, enabled)) = preview else {
            self.remove_pdf_preview_control();
            return;
        };
        if self.pdf_preview_accessory_index(&window).is_none() {
            self.remove_pdf_preview_control();
            window.addTitlebarAccessoryViewController(&self.pdf_quick_look_accessory);
            *self.pdf_quick_look_window.borrow_mut() = Some(Weak::new(&*window));
        }
        let title = if reload {
            "Reload Quick Look"
        } else {
            "Open in Quick Look"
        };
        if self.pdf_quick_look.title().to_string() != title {
            self.pdf_quick_look.setTitle(&NSString::from_str(title));
        }
        self.pdf_quick_look.setEnabled(enabled);
    }

    fn pdf_preview_accessory_index(&self, window: &NSWindow) -> Option<isize> {
        window
            .titlebarAccessoryViewControllers()
            .iter()
            .position(|controller| std::ptr::eq(&*controller, &*self.pdf_quick_look_accessory))
            .and_then(|index| isize::try_from(index).ok())
    }

    fn remove_pdf_preview_control(&self) {
        let owner = self.pdf_quick_look_window.borrow_mut().take();
        if let Some(window) = owner.and_then(|owner| owner.load())
            && let Some(index) = self.pdf_preview_accessory_index(&window)
        {
            window.removeTitlebarAccessoryViewControllerAtIndex(index);
        }
    }

    /// Place the window's two buttons: Open Archive… and New Archive…, or
    /// while the window collects copied files (#103), Stop Collecting and
    /// Create Archive….
    pub fn update_startup_controls(
        &self,
        placements: [Option<[f64; 4]>; 2],
        enabled: [bool; 2],
        collecting: bool,
    ) {
        let roles = if collecting {
            [
                ("Stop Collecting", Action::Collect),
                ("Create Archive…", Action::CollectionArchive),
            ]
        } else {
            [
                ("Open Archive…", Action::Open),
                ("New Archive…", Action::NewArchive),
            ]
        };
        let first_responder = self.window.firstResponder();
        let mut restore_render_focus = false;
        for ((button, placement), ((title, action), enabled)) in self
            .startup_buttons
            .iter()
            .zip(placements)
            .zip(roles.into_iter().zip(enabled))
        {
            if button.tag() != action as isize {
                let title = NSString::from_str(title);
                button.setTitle(&title);
                button.setTag(action as isize);
                // SAFETY: An NSButton answers the NSAccessibility setter, and
                // the label is a live NSString.
                unsafe {
                    let _: () = msg_send![&**button, setAccessibilityLabel: &*title];
                }
            }
            button.setEnabled(enabled);
            self.position_workspace_button(button, placement);
            if (!enabled || placement.is_none())
                && first_responder
                    .as_ref()
                    .is_some_and(|responder| std::ptr::addr_eq(&**responder, &**button))
            {
                restore_render_focus = true;
            }
        }
        if restore_render_focus {
            self.window.makeFirstResponder(Some(&self.render_view));
        }
    }

    pub fn update_inspector_preview(&self, bounds: Option<[f64; 4]>) {
        self.position_workspace_button(&self.inspector_preview, bounds);
    }

    pub fn update_inspector_hex_copy(&self, bounds: Option<[f64; 4]>) {
        self.position_workspace_button(&self.inspector_hex_copy, bounds);
    }

    pub fn update_inspector_metadata(
        &self,
        toggle: Option<([f64; 4], bool)>,
        encoding: Option<[f64; 4]>,
    ) {
        self.position_workspace_button(&self.inspector_metadata, toggle.map(|(bounds, _)| bounds));
        if let Some((_, expanded)) = toggle {
            self.inspector_metadata
                .setState(if expanded { NSControlStateValueOn } else { 0 });
        }
        self.position_workspace_button(&self.inspector_encoding, encoding);
    }

    fn position_workspace_button(&self, button: &NSButton, bounds: Option<[f64; 4]>) {
        button.setHidden(bounds.is_none());
        if let Some([x, y, width, height]) = bounds {
            let origin = if self.render_view.isFlipped() {
                y
            } else {
                self.render_view.bounds().size.height - y - height
            };
            let rect = NSRect::new(NSPoint::new(x, origin), NSSize::new(width, height));
            self.place_over_workspace(button, rect);
        }
    }

    /// Places an AppKit control at a rectangle in the content view's
    /// coordinates. The controls are the content view's siblings (#705).
    fn place_over_workspace(&self, control: &NSView, rect: NSRect) {
        // SAFETY: The installed control and its parent share the retained window.
        let parent = unsafe { control.superview() };
        control.setFrame(self.render_view.convertRect_toView(rect, parent.as_deref()));
    }

    /// Whether `view` is the workspace or one of its AppKit controls, so
    /// that the selection keeps its emphasized color while one is focused.
    fn is_workspace_view(&self, view: &NSView) -> bool {
        let workspace: [&NSView; 11] = [
            &self.render_view,
            &self.files_search,
            &self.files_refresh,
            &self.archive_path,
            &self.inspector_tabs,
            &self.inspector_preview,
            &self.inspector_hex_copy,
            &self.inspector_metadata,
            &self.inspector_encoding,
            &self.startup_buttons[0],
            &self.startup_buttons[1],
        ];
        workspace
            .into_iter()
            .any(|parent| view.isDescendantOf(parent))
    }

    /// Shows a virtual path in the archive body's reserved AppKit rectangle.
    pub fn update_archive_path(
        &self,
        bounds: Option<[f64; 4]>,
        parts: Vec<ArchivePathItem>,
        selection: Option<(usize, Option<String>)>,
        notice: Option<&'static str>,
    ) {
        self.archive_path.setHidden(bounds.is_none());
        let Some([x, y, width, height]) = bounds else {
            self.path_selection.field.setHidden(true);
            return;
        };
        let rect = self.render_view.bounds();
        let bottom = if self.render_view.isFlipped() {
            y
        } else {
            rect.size.height - y - height
        };
        let available = (width - 12.0).max(0.0);
        let summary = notice
            .map(PathSummary::Notice)
            .or_else(|| selection.map(|(count, size)| PathSummary::Selection(count, size)));
        let size = self.path_selection.fit(summary, available);
        let mut path_width = available;
        if size.width > 0.0 {
            self.place_over_workspace(
                &self.path_selection.field,
                NSRect::new(
                    NSPoint::new(
                        x + width - 6.0 - size.width,
                        bottom + ((height - size.height) / 2.0).round(),
                    ),
                    size,
                ),
            );
            path_width -= size.width + 8.0;
        }
        self.place_over_workspace(
            &self.archive_path,
            NSRect::new(
                NSPoint::new(x + 6.0, bottom),
                NSSize::new(path_width, height),
            ),
        );
        let mut previous = self.path_items.borrow_mut();
        if *previous == parts {
            return;
        }
        let font = NSFont::systemFontOfSize(NSFont::smallSystemFontSize());
        let color = NSColor::secondaryLabelColor();
        // SAFETY: AppKit exports the font and color keys. NSPathControlItem
        // copies its attributed title and retains its image. The control
        // owns the resulting items and handles clipping and navigation.
        unsafe {
            let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[&*font as &AnyObject, &*color as &AnyObject],
            );
            let class = objc2::runtime::AnyClass::get(c"NSPathControlItem")
                .expect("NSPathControlItem is available on macOS 11+");
            // Setting the control's font alone leaves each item at 13 pt.
            let folder = OnceCell::new();
            let items: Vec<_> = parts
                .iter()
                .map(|part| {
                    let item: Retained<AnyObject> = msg_send![class, new];
                    let title = NSAttributedString::initWithString_attributes(
                        NSAttributedString::alloc(),
                        &NSString::from_str(&part.label),
                        Some(&attributes),
                    );
                    let _: () = msg_send![&*item, setAttributedTitle: &*title];
                    let render = || {
                        part.rgba
                            .as_deref()
                            .and_then(file_icons::path_image)
                            .or_else(|| part.icon.image())
                    };
                    let image = if part.icon == PathIcon::Folder {
                        folder.get_or_init(render).clone()
                    } else {
                        render()
                    };
                    let _: () = msg_send![&*item, setImage: image.as_deref()];
                    item
                })
                .collect();
            let items = NSArray::from_retained_slice(&items);
            let _: () = msg_send![&*self.archive_path, setPathItems: &*items];
        }
        *previous = parts;
    }

    pub fn is_editing_text(&self) -> bool {
        editing_text(&self.window)
    }

    pub fn workspace_colors(&self) -> Option<crate::WorkspaceColors> {
        fn srgb(color: &NSColor, space: &NSColorSpace) -> Option<[u8; 4]> {
            let color = color.colorUsingColorSpace(space)?;
            Some(
                [
                    color.redComponent(),
                    color.greenComponent(),
                    color.blueComponent(),
                    color.alphaComponent(),
                ]
                .map(|component| (component.clamp(0.0, 1.0) * 255.0).round() as u8),
            )
        }

        let key = self.window.isKeyWindow();
        let emphasized = key
            && self.window.firstResponder().is_some_and(|responder| {
                responder
                    .downcast_ref::<NSView>()
                    .is_some_and(|view| self.is_workspace_view(view))
            });
        let result = Cell::new(None);
        let draws = RcBlock::new(|| {
            let space = NSColorSpace::sRGBColorSpace();
            let (background, text) = if emphasized {
                (
                    NSColor::selectedContentBackgroundColor(),
                    NSColor::alternateSelectedControlTextColor(),
                )
            } else {
                (
                    NSColor::unemphasizedSelectedContentBackgroundColor(),
                    NSColor::unemphasizedSelectedTextColor(),
                )
            };
            let disclosure = if key {
                NSColor::secondaryLabelColor()
            } else {
                NSColor::tertiaryLabelColor()
            };
            if let (
                Some(list_text),
                Some(selected_background),
                Some(selected_text),
                Some(disclosure),
                Some(separator),
            ) = (
                srgb(&NSColor::textColor(), &space),
                srgb(&background, &space),
                srgb(&text, &space),
                srgb(&disclosure, &space),
                srgb(&NSColor::separatorColor(), &space),
            ) {
                result.set(Some(crate::WorkspaceColors {
                    list_text,
                    selected_background,
                    selected_text,
                    disclosure,
                    separator,
                }));
            }
        });
        self.window
            .effectiveAppearance()
            .performAsCurrentDrawingAppearance(&draws);
        result.take()
    }

    pub fn update_extraction_form(&self, form: Option<ExtractionForm<'_>>) {
        let sheet = &self.target.ivars().extraction_form;
        if let Some(form) = form {
            sheet
                .get_or_init(|| extraction_form::ExtractionSheet::new(&self.target))
                .update(&self.window, form);
        } else if let Some(sheet) = sheet.get() {
            sheet.dismiss();
        }
    }

    #[cfg(feature = "native-capture")]
    pub fn extraction_form_window_numbers(&self) -> Option<(isize, isize)> {
        self.target.ivars().extraction_form.get()?.window_numbers()
    }

    /// The folder name the Extract sheet shows.
    #[cfg(feature = "native-capture")]
    pub fn capture_extraction_folder_name(&self) -> Option<String> {
        let sheet = self.target.ivars().extraction_form.get()?;
        Some(sheet.shown_folder_name())
    }

    #[cfg(feature = "native-capture")]
    pub fn capture_continue_extraction_form(&self, window_number: isize) -> bool {
        self.target
            .ivars()
            .extraction_form
            .get()
            .is_some_and(|sheet| sheet.capture_continue(window_number))
    }

    pub fn update_extraction_conflicts(&self, form: Option<crate::ExtractionConflictForm<'_>>) {
        let sheet = &self.target.ivars().extraction_conflicts;
        if let Some(form) = form {
            sheet
                .get_or_init(|| extraction_conflicts::ConflictSheet::new(&self.target))
                .update(&self.window, form);
        } else if let Some(sheet) = sheet.get() {
            sheet.dismiss();
        }
    }

    #[cfg(feature = "native-capture")]
    pub fn extraction_conflict_window_numbers(&self) -> Option<(isize, isize)> {
        self.target
            .ivars()
            .extraction_conflicts
            .get()?
            .window_numbers()
    }

    #[cfg(feature = "native-capture")]
    pub fn capture_choose_extraction_conflict(
        &self,
        row: usize,
        choice: crate::ExtractionConflictChoice,
    ) -> bool {
        self.target
            .ivars()
            .extraction_conflicts
            .get()
            .is_some_and(|sheet| sheet.capture_choice(row, choice))
    }

    pub fn update_extraction_progress(&self, form: Option<crate::ExtractionProgressForm<'_>>) {
        let sheet = &self.target.ivars().extraction_progress;
        if let Some(form) = form {
            sheet
                .get_or_init(|| extraction_progress::ProgressSheet::new(&self.target))
                .update(&self.window, form);
        } else if let Some(sheet) = sheet.get() {
            sheet.dismiss();
        }
    }

    #[cfg(feature = "native-capture")]
    pub fn extraction_progress_window_numbers(&self) -> Option<(isize, isize)> {
        self.target
            .ivars()
            .extraction_progress
            .get()?
            .window_numbers()
    }

    #[cfg(feature = "native-capture")]
    pub fn capture_cancel_extraction_progress(&self, window_number: isize) -> bool {
        self.target
            .ivars()
            .extraction_progress
            .get()
            .is_some_and(|sheet| sheet.capture_cancel(window_number))
    }

    #[cfg(feature = "native-capture")]
    pub fn capture_background_extraction_progress(&self, window_number: isize) -> bool {
        self.target
            .ivars()
            .extraction_progress
            .get()
            .is_some_and(|sheet| sheet.capture_background(window_number))
    }

    pub fn update_filename_review(&self, form: Option<FilenameReviewForm<'_>>) {
        let sheet = &self.target.ivars().filename_review;
        if let Some(form) = form {
            sheet
                .get_or_init(|| filename_review::FilenameReviewSheet::new(&self.target))
                .update(&self.window, form);
        } else if let Some(sheet) = sheet.get() {
            sheet.dismiss();
        }
    }

    #[cfg(feature = "native-capture")]
    pub fn capture_filename_review(&self, action: FilenameReviewAction) -> bool {
        self.target
            .ivars()
            .filename_review
            .get()
            .is_some_and(|sheet| sheet.capture(action))
    }

    #[cfg(feature = "native-capture")]
    pub fn filename_review_window_number(&self) -> Option<isize> {
        self.target.ivars().filename_review.get()?.window_number()
    }

    pub fn show_open_path(&self, draft: &str) {
        if self.target.ivars().open_path.borrow().is_some() || self.window.attachedSheet().is_some()
        {
            return;
        }
        let prompt = open_path::OpenPathPrompt::new(&self.target, draft);
        let alert = prompt.alert.clone();
        self.target.ivars().open_path.replace(Some(prompt));
        let target = Weak::new(&*self.target);
        let answer = RcBlock::new(move |response: isize| {
            if let Some(target) = target.load()
                && let Some(prompt) = target.ivars().open_path.take()
            {
                target.enqueue(Command::OpenPathAnswered {
                    draft: prompt.draft(),
                    accepted: response == NSAlertFirstButtonReturn,
                });
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&self.window, Some(&answer));
    }

    /// Give the menus and the toolbar what the edition has now, when the level of the
    /// user is another one. [`Self::update`] follows with the state of the items.
    pub fn update_offers(&self, offers: &dyn Fn(&Command) -> bool) {
        let menu = &self.menu_observer.ivars().menu;
        self.target.follow_offers(offers, menu, &self.toolbar);
    }

    pub fn update(&self, state: &State, pane_widths: [f64; 2]) {
        let before = self.target.ivars().state.replace(state.clone());
        if before.recent_archives != state.recent_archives
            && let Some(menu) = self.target.ivars().recent_menu.get()
        {
            self.target.update_recent_menu(menu, state);
        }
        let restriction_changed = before.no_folders != state.no_folders;
        if (restriction_changed || before.archive_folders != state.archive_folders)
            && let Some(menu) = self.target.ivars().folder_menu.get()
        {
            self.target.update_folder_menu(menu, state);
        }
        if restriction_changed {
            self.target.explain_folders(state);
            self.target.hide_left_out(&self.menu_observer.ivars().menu);
        }
        if before.move_places != state.move_places
            || before.can_move_archive != state.can_move_archive
        {
            self.target.update_move_menus(&self.toolbar, state);
        }
        if before.create_presets != state.create_presets
            || before.extract_presets != state.extract_presets
        {
            self.target.update_preset_menus(&self.toolbar, state);
        }
        if self.window.title().to_string() != state.title {
            self.window.setTitle(&NSString::from_str(&state.title));
        }
        if before.title != state.title
            && (self.shows_menus() || self.window.isVisible() || self.window.isMiniaturized())
        {
            let app = NSApplication::sharedApplication(self.target.mtm());
            register_document(&app, &self.window);
        }
        self.window.setDocumentEdited(state.dirty);
        let subtitle = crate::window_subtitle(state);
        if self.window.subtitle().to_string() != subtitle {
            self.window.setSubtitle(&NSString::from_str(subtitle));
        }
        let text_only = self.toolbar.displayMode() == NSToolbarDisplayMode::LabelOnly;
        if !self.toolbar.customizationPaletteIsRunning()
            && self.target.ivars().text_toolbar.replace(Some(text_only)) != Some(text_only)
        {
            self.target.refresh_toggle_style(&self.toolbar);
        }
        for item in self.toolbar.items() {
            update_toolbar_item(&item, state);
        }
        if let Some(constraint) = self.target.ivars().search_width.borrow().as_ref() {
            let width = search_field_width(state);
            if (constraint.constant() - width).abs() > 0.25 {
                constraint.setConstant(width);
            }
        }
        self.update_side_panes(state, pane_widths);
        // Clone retained handles before native calls so an AppKit callback can
        // enqueue commands without a reentrant borrow of the menu collection.
        let items = self.target.ivars().menu_items.borrow().clone();
        let open_path_active = self.target.ivars().open_path.borrow().is_some();
        let extraction_form_active = self.target.extraction_sheet_visible();
        // About can be opened even from Untitled or during background work.
        // This only enables the shortcut. The handler checks the key window
        // again and still requires can_close for a document.
        let panel_is_key = !self.window.isKeyWindow()
            && NSApplication::sharedApplication(self.target.mtm())
                .keyWindow()
                .is_some_and(|key| key.sheetParent().is_none());
        let native_editing = NSApplication::sharedApplication(self.target.mtm())
            .keyWindow()
            .is_some_and(|key| editing_text(&key));
        for (action, item) in items {
            // Keep native text editing available in an Open sheet even while
            // the archive workspace itself cannot change its selection.
            let customizing = matches!(action, Action::CustomizeToolbar | Action::ToggleToolbar)
                && self.toolbar.customizationPaletteIsRunning();
            let closes_form =
                matches!(action, Action::Close) && form::any_visible(self.target.mtm());
            let closes_filename_review = matches!(action, Action::Close)
                && self
                    .target
                    .ivars()
                    .filename_review
                    .get()
                    .is_some_and(filename_review::FilenameReviewSheet::is_visible);
            let closes_extraction_form = extraction_form_active && matches!(action, Action::Close);
            let closes_panel = panel_is_key && matches!(action, Action::Close);
            let edits_text = action.allows_native_edit(native_editing);
            item.setEnabled(
                !customizing
                    && (!open_path_active || edits_text)
                    && (!extraction_form_active || edits_text || closes_extraction_form)
                    && (closes_extraction_form
                        || closes_panel
                        || closes_form
                        || closes_filename_review
                        || edits_text
                        || self.target.action_enabled(action, state)),
            );
            let checked = match action {
                Action::Outline => state.archive_view == crate::ArchiveView::Outline,
                Action::Flat => state.archive_view == crate::ArchiveView::List,
                Action::Columns => state.archive_view == crate::ArchiveView::Columns,
                Action::EntryIcons => state.archive_view == crate::ArchiveView::Icons,
                Action::FlatList => state.archive_view == crate::ArchiveView::FlatList,
                Action::LargeListIcons => state.large_list_icons,
                Action::FoldersFirst => state.folders_first,
                Action::SortArchiveOrder => state.sort.is_none(),
                Action::SortColumn => state.sort.is_some_and(|(column, _)| {
                    column_index(item.tag(), SORT_COLUMN_TAG) == Some(column)
                }),
                Action::SortAscending => state.sort.is_some_and(|(_, descending)| !descending),
                Action::SortDescending => state.sort.is_some_and(|(_, descending)| descending),
                Action::ToggleColumn => column_index(item.tag(), TOGGLE_COLUMN_TAG)
                    .is_some_and(|column| state.column_mask & (1 << column) != 0),
                Action::AutoSizeColumns => state.auto_size_columns,
                Action::InspectorPage => inspector_page(item.tag()) == Some(state.inspector_tab),
                Action::StagedChanges => state.showing_changes,
                Action::DirectMode => state.direct_mode,
                Action::Collect => state.collecting,
                Action::IconsOnly => self.toolbar.displayMode() == NSToolbarDisplayMode::IconOnly,
                Action::IconsAndLabels => {
                    self.toolbar.displayMode() == NSToolbarDisplayMode::IconAndLabel
                }
                Action::TextOnly => self.toolbar.displayMode() == NSToolbarDisplayMode::LabelOnly,
                Action::AppearanceSystem => state.appearance == Appearance::System,
                Action::AppearanceLight => state.appearance == Appearance::Light,
                Action::AppearanceDark => state.appearance == Appearance::Dark,
                Action::HiddenFiles => state.hidden_files_visible,
                _ => false,
            };
            item.setState(if checked { 1 } else { 0 });
            // Column visibility never limits the available sort keys.
            // The Name column itself must always be visible.
            if matches!(action, Action::ToggleColumn)
                && column_index(item.tag(), TOGGLE_COLUMN_TAG) == Some(0)
            {
                item.setEnabled(false);
            }
            match action {
                Action::Favorites => {
                    item.setTitle(&NSString::from_str(if state.favorites_visible {
                        "Hide Sidebar"
                    } else {
                        "Show Sidebar"
                    }))
                }
                Action::Inspector => {
                    item.setTitle(&NSString::from_str(if state.inspector_visible {
                        "Hide Inspector"
                    } else {
                        "Show Inspector"
                    }))
                }
                Action::QuickLook
                    if before.use_system_viewer_for_previews
                        != state.use_system_viewer_for_previews =>
                {
                    item.setTitle(&NSString::from_str(
                        if state.use_system_viewer_for_previews {
                            "Quick Look"
                        } else {
                            "Open Preview Window"
                        },
                    ))
                }
                Action::ToggleToolbar => {
                    item.setTitle(&NSString::from_str(if self.toolbar.isVisible() {
                        "Hide Toolbar"
                    } else {
                        "Show Toolbar"
                    }))
                }
                _ => {}
            }
        }
        if text_only && !self.toolbar.customizationPaletteIsRunning() {
            sync_text_buttons(&self.window, &self.toolbar);
        }
    }

    fn update_side_panes(&self, state: &State, pane_widths: [f64; 2]) {
        let bounds = self.render_view.bounds();
        let height = bounds.size.height.max(0.0);
        let [requested_favorites_width, inspector_width] = pane_widths;
        let favorites_width = if state.favorites_visible && state.window_width == 0 {
            // Attachment precedes egui's first measured panel. Start with the
            // source-list share instead of collapsing the semantic sidebar.
            bounds.size.width * 0.18
        } else {
            requested_favorites_width
        }
        .min(bounds.size.width.max(0.0));
        let inspector_width =
            inspector_width.clamp(0.0, (bounds.size.width - favorites_width).max(0.0));

        let favorites_present = favorites_width > 0.25;
        let inspector_visible = inspector_width > 0.25 && state.inspector_fraction_per_mille > 0;
        // SAFETY: These objects were created from the matching public AppKit
        // classes in `attach`. AppKit lays out the native toolbar against
        // the split items. The workspace drives their visibility and widths.
        let split_view = unsafe {
            let allows_full_height: bool =
                msg_send![&*self.inspector_split_item, allowsFullHeightLayout];
            if allows_full_height != state.inspector_in_titlebar {
                let _: () = msg_send![
                    &*self.inspector_split_item,
                    setAllowsFullHeightLayout: state.inspector_in_titlebar
                ];
            }
            set_collapsed_without_animation(&self.favorites_split_item, !favorites_present);
            set_collapsed_without_animation(&self.inspector_split_item, !inspector_visible);
            let split_view = self.split_controller.splitView();
            // Resolve any resize or collapse layout before applying the
            // renderer's divider positions for this frame.
            split_view.layoutSubtreeIfNeeded();
            let scale = self.window.backingScaleFactor().max(1.0);
            let views = split_view.arrangedSubviews();
            let origin = split_view.bounds().origin.x;
            // Consult the arranged views after AppKit has resolved layout. A
            // settled edge needs no new position write when the other pane
            // is dragged. A window resize can move either edge between frames.
            let needs_position = |current: Option<f64>, expected: f64| {
                current.is_none_or(|current| ((current - origin) - expected).abs() >= 0.25 / scale)
            };
            if favorites_present {
                let edge = (favorites_width * scale).round() / scale;
                let current = views.firstObject().map(|view| {
                    let frame = view.frame();
                    frame.origin.x + frame.size.width
                });
                if needs_position(current, edge) {
                    split_view.setPosition_ofDividerAtIndex(edge, 0);
                }
            }
            if inspector_visible {
                // AppKit places the right pane after the divider rectangle.
                // Keep that gap underneath the opaque archive, so it cannot
                // expose the desktop beyond the renderer's one-pixel rule.
                let edge = ((bounds.size.width - inspector_width) * scale).floor() / scale;
                let current = views.lastObject().map(|view| view.frame().origin.x);
                if needs_position(current, edge) {
                    let position = (edge - split_view.dividerThickness()).max(0.0);
                    split_view.setPosition_ofDividerAtIndex(position, 1);
                }
            }
            split_view
        };
        split_view.layoutSubtreeIfNeeded();

        let layout = self.window.contentLayoutRect();
        let inspector_height = if state.inspector_in_titlebar {
            height
        } else {
            (layout.origin.y + layout.size.height).clamp(0.0, height)
        };

        let tabs_visible = inspector_visible
            && !state.inspector_in_titlebar
            && state.inspector_has_archive
            && inspector_width >= 80.0
            && inspector_height >= 48.0;
        self.inspector_tabs.setHidden(!tabs_visible);
        if tabs_visible {
            let inspector_view: Retained<NSView> = unsafe {
                let controller: Retained<AnyObject> =
                    msg_send![&*self.inspector_split_item, viewController];
                msg_send![&*controller, view]
            };
            let inspector_bounds = inspector_view.bounds();
            let tabs_rect = NSRect::new(
                NSPoint::new(
                    10.0,
                    (inspector_height.min(inspector_bounds.size.height) - 38.0).max(0.0),
                ),
                NSSize::new((inspector_bounds.size.width - 20.0).max(60.0), 28.0),
            );
            self.place_over_workspace(
                &self.inspector_tabs,
                self.render_view
                    .convertRect_fromView(tabs_rect, Some(&inspector_view)),
            );
            self.size_inspector_segments(
                (tabs_rect.size.width / INSPECTOR_PAGES.len() as f64).floor(),
            );
            let tab = state.inspector_tab.min(2);
            // AppKit sets the segment while tracking the press and sends the
            // action on release. Ordinary workspace repaints must leave that
            // in-progress selection alone until the action reaches Rust.
            if self.previous_inspector_tab.replace(tab) != tab {
                // SAFETY: This is the three-segment NSSegmentedControl created in attach.
                unsafe {
                    let _: () =
                        msg_send![&*self.inspector_tabs, setSelectedSegment: isize::from(tab)];
                }
            }
        }
    }

    /// On macOS 26 a segmented control that grows keeps the segment widths of
    /// its earlier, narrower frame, so equal segments leave part of it empty
    /// (#737). A width set on each segment follows the frame.
    fn size_inspector_segments(&self, width: f64) {
        // SAFETY: This is the three-segment NSSegmentedControl created in
        // attach, and both selectors take and return a CGFloat width.
        unsafe {
            let current: f64 = msg_send![&*self.inspector_tabs, widthForSegment: 0isize];
            if (current - width).abs() < 0.01 {
                return;
            }
            for segment in 0..INSPECTOR_PAGES.len() as isize {
                let _: () = msg_send![&*self.inspector_tabs, setWidth: width, forSegment: segment];
            }
        }
    }

    /// Height in native AppKit points covered by the titlebar and toolbar in
    /// this full-size content view. Workspace rows stay below this inset.
    pub fn content_top_inset(&self) -> f32 {
        let Some(content) = self.window.contentView() else {
            return 0.0;
        };
        let bounds = content.bounds();
        let layout = self.window.contentLayoutRect();
        (bounds.size.height - (layout.origin.y + layout.size.height)).max(0.0) as f32
    }

    /// Focus the visible Files search field in the active archive window.
    pub fn focus_files_search(&self) -> bool {
        self.window.isKeyWindow()
            && !self.files_search.isHidden()
            && self.window.makeFirstResponder(Some(&self.files_search))
            && self.files_search.currentEditor().is_some()
    }

    /// Give the keyboard to a control that Tab reached in the workspace. False
    /// when the control cannot take it now.
    pub fn focus_control(&self, control: WorkspaceControl) -> bool {
        let view: &NSControl = match control {
            WorkspaceControl::FilesSearch => return self.focus_files_search(),
            WorkspaceControl::FilesRefresh => &self.files_refresh,
            WorkspaceControl::ArchivePath => &self.archive_path,
            WorkspaceControl::InspectorTabs => &self.inspector_tabs,
            WorkspaceControl::InspectorPreview => &self.inspector_preview,
            WorkspaceControl::InspectorHexCopy => &self.inspector_hex_copy,
            WorkspaceControl::InspectorMetadata => &self.inspector_metadata,
            WorkspaceControl::InspectorEncoding => &self.inspector_encoding,
            WorkspaceControl::OpenArchive => &self.startup_buttons[0],
            WorkspaceControl::NewArchive => &self.startup_buttons[1],
            WorkspaceControl::ToolbarOverflow => {
                let search = search_field(&self.toolbar);
                let near: &NSView = search.as_deref().map_or(&self.render_view, |view| view);
                return self.window.isKeyWindow()
                    && overflow_button(&self.toolbar, near)
                        .is_some_and(|button| self.window.makeFirstResponder(Some(&button)));
            }
        };
        self.window.isKeyWindow()
            && !view.isHidden()
            && view.isEnabled()
            && self.window.makeFirstResponder(Some(view))
    }

    /// Whether "Keyboard navigation" is on in System Settings, so that Tab
    /// also stops at buttons.
    pub fn keyboard_navigation(&self) -> bool {
        NSApplication::sharedApplication(self.target.mtm()).isFullKeyboardAccessEnabled()
    }

    pub fn files_search_focused(&self) -> bool {
        self.files_search.currentEditor().is_some()
    }

    /// An applied filter supersedes the active edit. Clear the editor
    /// before returning focus so end editing cannot send the old query.
    pub fn clear_archive_search(&self) {
        // The last edit may already be queued for the next frame.
        // Keep Files searches and all other commands in their order.
        self.target
            .ivars()
            .queue
            .borrow_mut()
            .retain(|command| !matches!(command, Command::SearchQuery(_)));
        if let Some(field) = search_field(&self.toolbar) {
            field.setStringValue(&NSString::new());
        }
    }

    pub fn focus_workspace_view(&self) {
        if self.window.isKeyWindow() && self.window.attachedSheet().is_none() {
            self.window.makeFirstResponder(Some(&self.render_view));
        }
    }

    /// Begin typing in the toolbar's search field. Find brings back a
    /// hidden toolbar and a search field removed by customization, as Finder
    /// does, since the list has no other search field on macOS.
    pub fn focus_search(&self) {
        if !self.target.ivars().state.borrow().can_search {
            return;
        }
        if !self.toolbar.isVisible() {
            self.toolbar.setVisible(true);
        }
        let search = search_field(&self.toolbar).or_else(|| {
            let items = self.toolbar.items();
            let index = items.len();
            self.toolbar
                .insertItemWithItemIdentifier_atIndex(&NSString::from_str(SEARCH), index as isize);
            search_field(&self.toolbar)
        });
        if let Some(search) = search {
            focus_search_field(&self.window, &search);
        }
    }

    #[cfg(feature = "native-capture")]
    pub fn window_id(&self) -> Option<u32> {
        u32::try_from(self.window.windowNumber())
            .ok()
            .filter(|id| *id != 0)
    }

    /// Exercise the attached controls without posting input outside ArcForge.
    #[cfg(feature = "native-capture")]
    pub fn capture_pane_input(&self, input: PaneCaptureInput) -> Result<(), String> {
        let app = NSApplication::sharedApplication(self.target.mtm());
        if self.window.attachedSheet().is_some()
            || !self.window.isKeyWindow()
            || !app
                .mainMenu()
                .is_some_and(|menu| std::ptr::eq(&*menu, &*self.menu_observer.ivars().menu))
        {
            return Err("pane capture needs the owned key window and its installed menu".into());
        }
        let queued_before = self.target.ivars().queue.borrow().len();
        let expected = match input {
            PaneCaptureInput::FavoritesMenu => {
                let (menu, index) = self
                    .target
                    .ivars()
                    .menu_items
                    .borrow()
                    .iter()
                    .filter(|(action, item)| {
                        *action as isize == Action::Favorites as isize && item.isEnabled()
                    })
                    .find_map(|(_, item)| self.menu_location(item))
                    .ok_or("the installed View menu has no enabled Favorites item")?;
                menu.performActionForItemAtIndex(index);
                Command::ToggleFavorites
            }
            PaneCaptureInput::FavoritesShortcut => {
                let key = NSString::from_str("b");
                let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown, NSPoint::new(0.0, 0.0), NSEventModifierFlags::Command,
                    0.0, self.window.windowNumber(), None, &key, &key, false, 0x0b,
                ).ok_or("AppKit did not create the Command-B key event")?;
                if !self.menu_observer.ivars().menu.performKeyEquivalent(&event) {
                    return Err("the installed menu did not match Command-B".into());
                }
                Command::ToggleFavorites
            }
            PaneCaptureInput::FavoritesToolbar => {
                let expected_width = self.target.ivars().state.borrow().favorites_width;
                let split = self
                    .target
                    .ivars()
                    .split_view
                    .get()
                    .ok_or("Sidebar capture needs the attached split view")?;
                // SAFETY: The split controller supplies the actual
                // NSSplitView and retains its sidebar item.
                let (arranged, collapsed): (Retained<NSArray<NSView>>, bool) = unsafe {
                    (
                        msg_send![&**split, arrangedSubviews],
                        msg_send![&*self.favorites_split_item, isCollapsed],
                    )
                };
                let sidebar = arranged
                    .iter()
                    .next()
                    .ok_or("the attached split view has no sidebar")?;
                let sidebar_frame = sidebar.frame();
                let split_bounds = split.bounds();
                // The toolbar tracks the trailing edge of the arranged item.
                // AppKit may inset the controller's content inside this slot.
                let actual_width = if collapsed {
                    0.0
                } else {
                    sidebar_frame.origin.x + sidebar_frame.size.width - split_bounds.origin.x
                };
                if (actual_width - f64::from(expected_width)).abs() > 2.0 {
                    // SAFETY: Divider zero belongs to the attached sidebar.
                    let (minimum, maximum): (f64, f64) = unsafe {
                        (
                            msg_send![&**split, minPossiblePositionOfDividerAtIndex: 0isize],
                            msg_send![&**split, maxPossiblePositionOfDividerAtIndex: 0isize],
                        )
                    };
                    return Err(format!(
                        "the native Sidebar divider is at {actual_width:.1}, expected {expected_width}; range {minimum:.1}..{maximum:.1}, sidebar {sidebar_frame:?}, split {split_bounds:?}, render {:?}",
                        self.render_view.frame()
                    ));
                }
                let item = self
                    .toolbar
                    .visibleItems()
                    .and_then(|items| {
                        items
                            .into_iter()
                            .find(|item| is_sidebar_toggle(item) && item.isEnabled())
                    })
                    .ok_or("the installed toolbar has no visible enabled Sidebar item")?;
                let action = item
                    .action()
                    .ok_or("the Sidebar item has no native action")?;
                let target = item.target();
                // SAFETY: AppKit provided the installed item's selector and
                // target. The split controller routes it to the command queue.
                if !unsafe { app.sendAction_to_from(action, target.as_deref(), Some(&item)) } {
                    return Err("AppKit rejected the Sidebar toolbar action".into());
                }
                Command::ToggleFavorites
            }
            PaneCaptureInput::InspectorToolbar => {
                let toolbar = self
                    .window
                    .toolbar()
                    .filter(|toolbar| {
                        toolbar.isVisible() && std::ptr::eq(&**toolbar, &*self.toolbar)
                    })
                    .ok_or("the owned toolbar is not visible")?;
                let item = toolbar
                    .visibleItems()
                    .and_then(|items| {
                        items.into_iter().find_map(|item| {
                            if matches!(
                                item.itemIdentifier().to_string().as_str(),
                                INSPECTOR | INSPECTOR_GROUP
                            ) && item
                                .downcast_ref::<NSToolbarItemGroup>()
                                .is_some_and(|group| {
                                    group.selectionMode()
                                        == NSToolbarItemGroupSelectionMode::SelectAny
                                })
                            {
                                return Some(item);
                            }
                            let enabled_inspector = |item: &NSToolbarItem| {
                                item.tag() == Action::Inspector as isize && item.isEnabled()
                            };
                            if enabled_inspector(&item) {
                                return Some(item);
                            }
                            item.downcast_ref::<NSToolbarItemGroup>()?
                                .subitems()
                                .into_iter()
                                .find(|subitem| enabled_inspector(subitem))
                        })
                    })
                    .ok_or("the installed toolbar has no visible enabled Inspector item")?;
                if let Some(group) = item.downcast_ref::<NSToolbarItemGroup>() {
                    let visible = self.target.ivars().state.borrow().inspector_visible;
                    let items = group.subitems().to_vec();
                    let combined = group.itemIdentifier().to_string() == INSPECTOR_GROUP;
                    if items.len() != 1 + usize::from(combined) {
                        return Err("the native Inspector group has the wrong segment count".into());
                    }
                    if group.isSelectedAtIndex(0) != visible
                        || !items[0].isEnabled()
                        || (combined
                            && (group.isSelectedAtIndex(1)
                                || items[1].isEnabled()
                                    != Action::ShareArchive
                                        .enabled(&self.target.ivars().state.borrow())))
                    {
                        return Err(
                            "the native Inspector and Share selection is out of sync".into()
                        );
                    }
                    group.setSelected_atIndex(!visible, 0);
                }
                let expected_action = if item.downcast_ref::<NSToolbarItemGroup>().is_some() {
                    sel!(toggleGroupedInspector:)
                } else {
                    sel!(runToolbarCommand:)
                };
                let action = item
                    .action()
                    .filter(|action| *action == expected_action)
                    .ok_or_else(|| {
                        format!(
                            "the Inspector toolbar item has unexpected action {:?}",
                            item.action()
                        )
                    })?;
                let target = item
                    .target()
                    .filter(|target| {
                        Retained::as_ptr(target).cast::<()>()
                            == Retained::as_ptr(&self.target).cast::<()>()
                    })
                    .ok_or("the Inspector toolbar item has an unexpected target")?;
                // SAFETY: The installed toolbar item and retained ShellTarget
                // carry the checked one-object selector used by the group.
                if !unsafe { app.sendAction_to_from(action, Some(&target), Some(&item)) } {
                    return Err("AppKit rejected the Inspector toolbar action".into());
                }
                Command::ToggleInspector
            }
        };
        let queue = self.target.ivars().queue.borrow();
        if queue.len() == queued_before + 1 && queue.back() == Some(&expected) {
            Ok(())
        } else {
            Err(format!(
                "native pane input {input:?} did not enqueue its action exactly once"
            ))
        }
    }

    #[cfg(feature = "native-capture")]
    fn menu_location(&self, item: &NSMenuItem) -> Option<(Retained<NSMenu>, isize)> {
        self.menu_observer
            .ivars()
            .menu
            .itemArray()
            .into_iter()
            .filter_map(|header| header.submenu())
            .find_map(|menu| {
                let index = menu.indexOfItem(item);
                (index >= 0 && index < menu.numberOfItems()).then_some((menu, index))
            })
    }

    /// Select the installed native Edit-menu item during a bounded capture.
    /// Normal target-action and native editor ownership remain in effect.
    #[cfg(feature = "native-capture")]
    pub fn capture_history_menu_action(&self, redo: bool) -> Result<(), String> {
        let action = if redo { Action::Redo } else { Action::Undo };
        let expected = if redo { Command::Redo } else { Command::Undo };
        let name = if redo { "Redo" } else { "Undo" };
        let app = NSApplication::sharedApplication(self.target.mtm());
        let sheet = self
            .window
            .attachedSheet()
            .map(|sheet| sheet.windowNumber());
        let menu_owned = app
            .mainMenu()
            .is_some_and(|menu| std::ptr::eq(&*menu, &*self.menu_observer.ivars().menu));
        let state = self.target.ivars().state.borrow().clone();
        let queued_before = self.target.ivars().queue.borrow().len();
        let diagnostic = format!(
            "action={name} window={} active={} key={} main={} sheet={sheet:?} menu_owned={menu_owned} can_undo={} can_redo={} queued_before={queued_before}",
            self.window.windowNumber(),
            app.isActive(),
            self.window.isKeyWindow(),
            self.window.isMainWindow(),
            state.can_undo,
            state.can_redo,
        );
        eprintln!("arcforge native capture: {diagnostic}");
        let failure = |reason: &str| format!("{reason}: {diagnostic}");
        if sheet.is_some() {
            return Err(failure(
                "native history menu is blocked by an attached sheet",
            ));
        }
        if !menu_owned {
            return Err(failure("native history menu ownership changed"));
        }
        if !action.enabled(&state) {
            return Err(failure("native history action is unavailable"));
        }
        let item = self
            .target
            .ivars()
            .menu_items
            .borrow()
            .iter()
            .find_map(|(candidate, item)| {
                (*candidate as isize == action as isize).then(|| item.clone())
            })
            .ok_or_else(|| failure("native history menu item is missing"))?;
        if !item.isEnabled() {
            return Err(failure("native history menu item is disabled"));
        }
        let (menu, index) = self
            .menu_location(&item)
            .ok_or_else(|| failure("native history item is not in the installed menu"))?;
        // No RefCell borrow survives the AppKit callback below.
        menu.performActionForItemAtIndex(index);
        let queued = self
            .target
            .ivars()
            .queue
            .borrow()
            .iter()
            .skip(queued_before)
            .any(|command| command == &expected);
        if !queued {
            let first_responder = self
                .window
                .firstResponder()
                .map(|responder| responder.class().name());
            let native_target = action.edit_selector().and_then(|selector| {
                // SAFETY: This is the standard edit selector and sender that
                // runMenuCommand: uses to resolve the native target.
                unsafe { app.targetForAction_to_from(selector, None, Some(&item)) }
                    .map(|target| target.class().name())
            });
            return Err(format!(
                "native history menu action did not reach the workspace: {diagnostic} first_responder={first_responder:?} native_target={native_target:?}"
            ));
        }
        eprintln!("arcforge native capture: native-menu {name} queued=true");
        Ok(())
    }

    #[cfg(feature = "native-capture")]
    fn owned_file_panel(&self) -> Option<Retained<NSSavePanel>> {
        let sheet = self
            .window
            .attachedSheet()?
            .downcast::<NSSavePanel>()
            .ok()?;
        let parent = sheet.sheetParent()?;
        std::ptr::eq(&*parent, &*self.window).then_some(sheet)
    }

    #[cfg(feature = "native-capture")]
    pub fn active_file_panel(&self) -> Option<FilePanelInfo> {
        let panel = self.owned_file_panel()?;
        let window_id = u32::try_from(panel.windowNumber())
            .ok()
            .filter(|id| *id != 0)?;
        let (formats, selected_format) = save_panel::format_items(&panel).map_or_else(
            || (Vec::new(), None),
            |(items, selected)| (items, Some(selected)),
        );
        Some(FilePanelInfo {
            window_id,
            parent_window_id: self.window_id()?,
            is_open: panel.downcast_ref::<NSOpenPanel>().is_some(),
            formats,
            selected_format,
        })
    }

    /// A sheet attached to this exact window that is not a file panel: a
    /// document alert or review that `show_alert`, `review_inputs` or
    /// `ask_password` presents with `beginSheetModalForWindow:`.
    #[cfg(feature = "native-capture")]
    fn owned_alert_sheet(&self) -> Option<Retained<NSWindow>> {
        let mut owner = self.window.clone();
        let mut sheet = owner.attachedSheet()?;
        if form::is_form(&sheet) {
            // The questions of a form are sheets on it.
            owner = sheet;
            sheet = owner.attachedSheet()?;
        }
        if sheet.downcast_ref::<NSSavePanel>().is_some()
            || self
                .target
                .ivars()
                .extraction_form
                .get()
                .is_some_and(|form| form.owns(&sheet))
            || self
                .target
                .ivars()
                .extraction_conflicts
                .get()
                .is_some_and(|form| form.owns_window(&sheet))
            || self
                .target
                .ivars()
                .extraction_progress
                .get()
                .is_some_and(|form| form.owns_window(&sheet))
        {
            return None;
        }
        let parent = sheet.sheetParent()?;
        std::ptr::eq(&*parent, &*owner).then_some(sheet)
    }

    #[cfg(feature = "native-capture")]
    pub fn active_alert_sheet(&self) -> Option<AlertSheetInfo> {
        let sheet = self.owned_alert_sheet()?;
        let window_id = u32::try_from(sheet.windowNumber())
            .ok()
            .filter(|id| *id != 0)?;
        Some(AlertSheetInfo {
            window_id,
            parent_window_id: u32::try_from(sheet.sheetParent()?.windowNumber()).ok()?,
            // The button AppKit draws with the accent fill and Return
            // chooses.
            default_button: sheet
                .defaultButtonCell()
                .map(|cell| cell.title().to_string()),
        })
    }

    /// End the attached alert sheet as if its button at `index` (0 for the
    /// first) was chosen. The alert's own completion handler receives that
    /// response, as with a click.
    #[cfg(feature = "native-capture")]
    pub fn answer_alert_sheet(&self, expected_window_id: u32, index: isize) -> bool {
        // NSAlertFirstButtonReturn; later buttons follow in order.
        const FIRST_BUTTON: isize = 1000;
        let Some(sheet) = self.owned_alert_sheet() else {
            return false;
        };
        if expected_window_id == 0
            || u32::try_from(sheet.windowNumber()).ok() != Some(expected_window_id)
            || !(0..3).contains(&index)
        {
            return false;
        }
        let Some(owner) = sheet.sheetParent() else {
            return false;
        };
        owner.endSheet_returnCode(&sheet, FIRST_BUTTON + index);
        true
    }

    /// Let the owned sheet's default action handle Return.
    #[cfg(feature = "native-capture")]
    pub fn return_alert_sheet(&self, expected_window_id: u32) -> bool {
        const RETURN_KEY_CODE: u16 = 0x24;
        self.send_alert_sheet_key(expected_window_id, "\r", RETURN_KEY_CODE)
    }

    /// Let the owned sheet's close action handle Escape.
    #[cfg(feature = "native-capture")]
    pub fn escape_alert_sheet(&self, expected_window_id: u32) -> bool {
        const ESCAPE_KEY_CODE: u16 = 0x35;
        self.send_alert_sheet_key(expected_window_id, ESCAPE, ESCAPE_KEY_CODE)
    }

    /// Dispatch to the exact attached alert so its native key handling
    /// chooses the action.
    #[cfg(feature = "native-capture")]
    fn send_alert_sheet_key(&self, expected_window_id: u32, key: &str, key_code: u16) -> bool {
        let Some(sheet) = self.owned_alert_sheet() else {
            return false;
        };
        if expected_window_id == 0
            || u32::try_from(sheet.windowNumber()).ok() != Some(expected_window_id)
        {
            return false;
        }
        let application = NSApplication::sharedApplication(self.window.mtm());
        let timestamp = application
            .currentEvent()
            .map_or(0.0, |event| event.timestamp());
        let key = NSString::from_str(key);
        let Some(event) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::new(0.0, 0.0),
            NSEventModifierFlags::empty(),
            timestamp,
            sheet.windowNumber(),
            None,
            &key,
            &key,
            false,
            key_code,
        ) else {
            return false;
        };
        application.sendEvent(&event);
        true
    }

    #[cfg(feature = "native-capture")]
    pub fn cancel_file_panel(&self, expected_window_id: u32) -> bool {
        let Some(panel) = self.owned_file_panel() else {
            return false;
        };
        if expected_window_id == 0
            || u32::try_from(panel.windowNumber()).ok() != Some(expected_window_id)
        {
            return false;
        }
        // SAFETY: The retained object was checked to be this exact window's
        // attached NSSavePanel and still has the requested window number. nil is
        // the documented optional sender for the standard cancel: action.
        unsafe { panel.cancel(None) };
        true
    }
}

fn monitor_history_swipes(window: &NSWindow, target: &ShellTarget) -> Option<Retained<AnyObject>> {
    let window = window.retain();
    let target = target.retain();
    let handler = RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| {
        // SAFETY: AppKit gives the monitor a live event for this callback.
        let swipe = unsafe { event.as_ref() };
        let dx = swipe.deltaX();
        if window.isKeyWindow()
            && window.attachedSheet().is_none()
            && !target.ivars().menu_open.get()
            && swipe
                .window(target.mtm())
                .is_none_or(|owner| std::ptr::eq(&*owner, &*window))
            && dx.is_finite()
            && dx != 0.0
        {
            target.enqueue(Command::SwipeHistory { back: dx > 0.0 });
            std::ptr::null_mut()
        } else {
            event.as_ptr()
        }
    });
    // SAFETY: AppKit invokes local monitors on the main thread. The handler
    // returns its live input event or null, and Drop unregisters the token.
    unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::Swipe, &handler) }
}

/// Link the AppKit controls over the workspace into one key view loop. They are
/// not in the content view, so AppKit does not link them itself. It passes over
/// the hidden ones, and when a control is hidden while it has the keyboard, the
/// keyboard goes along the loop, at the latest to the workspace.
fn link_key_views(window: &NSWindow, workspace: &NSView, controls: &[&NSView]) {
    window.setAutorecalculatesKeyViewLoop(false);
    let ring = std::iter::once(workspace).chain(controls.iter().copied());
    let next = controls.iter().copied().chain(std::iter::once(workspace));
    for (view, next) in ring.zip(next) {
        // SAFETY: AppKit does not retain the next key view, and clears the
        // link itself when that view is deallocated.
        unsafe { view.setNextKeyView(Some(next)) };
    }
}

/// Tab and Shift-Tab in an AppKit control over the workspace. The workspace is
/// one view to AppKit, with many stops of its own, and only it knows which one
/// is next to the control (#718). The search field takes these keys in its
/// field editor instead. Return activates just the focused preview button
/// without making it the default for the entire document.
fn monitor_control_keys(
    window: &NSWindow,
    target: &ShellTarget,
    controls: [(WorkspaceControl, Retained<NSView>); 9],
) -> Option<Retained<AnyObject>> {
    const TAB: u16 = 48;
    const RETURN: u16 = 36;
    let window = window.retain();
    let target = target.retain();
    let handler = RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| {
        // SAFETY: AppKit gives the monitor a live event for this callback.
        let key = unsafe { event.as_ref() };
        let modifiers = key.modifierFlags();
        let others = NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Command;
        let forward = !modifiers.contains(NSEventModifierFlags::Shift);
        let code = key.keyCode();
        let focused = ((code == TAB || (code == RETURN && forward))
            && !modifiers.intersects(others)
            && key
                .window(target.mtm())
                .is_some_and(|owner| std::ptr::eq(&*owner, &*window)))
        .then(|| window.firstResponder())
        .flatten()
        .and_then(|responder| responder.downcast::<NSView>().ok());
        let Some(focused) = focused else {
            return event.as_ptr();
        };
        let control = controls
            .iter()
            .find(|(_, control)| focused.isDescendantOf(control));
        if code == RETURN {
            let Some((WorkspaceControl::InspectorPreview, view)) = control else {
                return event.as_ptr();
            };
            if !std::ptr::eq(&*focused, &**view)
                || !window.isKeyWindow()
                || window.attachedSheet().is_some()
                || view.isHidden()
                || !view
                    .downcast_ref::<NSButton>()
                    .is_some_and(|button| button.isEnabled())
            {
                return event.as_ptr();
            }
            if !key.isARepeat() {
                target.enqueue(Command::OpenPreviewWindow);
            }
            return std::ptr::null_mut();
        }
        if let Some((control, _)) = control {
            target.enqueue(Command::LeaveControl {
                control: *control,
                forward,
            });
            std::ptr::null_mut()
        } else if target.tab_in_toolbar(&window, &focused, forward) {
            std::ptr::null_mut()
        } else {
            event.as_ptr()
        }
    });
    // SAFETY: AppKit invokes local monitors on the main thread. The handler
    // returns its live input event or null, and Drop unregisters the token.
    unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler) }
}

impl Drop for NativeShell {
    fn drop(&mut self) {
        // SAFETY: This observer was registered on the default center for the
        // retained NSWindow, and is still alive until after this call.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(&self.menu_observer) };
        quit_event::unroute(self.quit_route);
        self.close_quick_look();
        for monitor in [self.swipe_monitor.take(), self.tab_monitor.take()]
            .into_iter()
            .flatten()
        {
            // SAFETY: This is the token returned by the matching registration.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        self.update_extraction_form(None);
        self.update_extraction_conflicts(None);
        self.update_extraction_progress(None);
        self.update_filename_review(None);
        let open_path_window = self
            .target
            .ivars()
            .open_path
            .borrow()
            .as_ref()
            .map(open_path::OpenPathPrompt::window);
        if let Some(sheet) = open_path_window
            && sheet.sheetParent().is_some()
        {
            self.window
                .endSheet_returnCode(&sheet, NSModalResponseCancel);
        }
        // SAFETY: nil ends the key view loop of `link_key_views`.
        unsafe { self.render_view.setNextKeyView(None) };
        self.files_search.removeFromSuperview();
        self.files_refresh.removeFromSuperview();
        self.archive_path.removeFromSuperview();
        self.path_selection.field.removeFromSuperview();
        self.inspector_tabs.removeFromSuperview();
        self.inspector_preview.removeFromSuperview();
        self.inspector_hex_copy.removeFromSuperview();
        self.inspector_metadata.removeFromSuperview();
        self.inspector_encoding.removeFromSuperview();
        self.remove_pdf_preview_control();
        for button in &self.startup_buttons {
            button.removeFromSuperview();
        }
        self.split_view.removeFromSuperview();
        // SAFETY: split_controller is an NSViewController retained by
        // NativeShell and is not installed as the window's content controller.
        unsafe {
            let _: () = msg_send![&*self.split_controller, removeFromParentViewController];
        }
        // Detach while the weak delegate/targets still have a strong owner.
        if self
            .window
            .toolbar()
            .is_some_and(|current| std::ptr::eq(&*current, &*self.toolbar))
        {
            self.window.setToolbar(self.previous_toolbar.as_deref());
            self.window.setToolbarStyle(self.previous_toolbar_style);
            self.window.setSubtitle(&NSString::from_str(""));
            self.window
                .setTitleVisibility(self.previous_title_visibility);
            self.window
                .setTitlebarAppearsTransparent(self.previous_titlebar_transparent);
            self.window
                .setTitlebarSeparatorStyle(self.previous_titlebar_separator);
        }
        if let Some(background) = &self.previous_background {
            self.window.setBackgroundColor(Some(background));
        }
        self.toolbar.setDelegate(None);
        let app = NSApplication::sharedApplication(self.target.mtm());
        app.removeWindowsItem(&self.window);
        if app
            .mainMenu()
            .is_some_and(|current| std::ptr::eq(&*current, &*self.menu_observer.ivars().menu))
        {
            app.setMainMenu(self.previous_menu.as_deref());
            app.setWindowsMenu(self.previous_windows_menu.as_deref());
            app.setHelpMenu(self.previous_help_menu.as_deref());
        }
    }
}

/// Ask Finder to select the entire set together. Called on a worker.
pub fn reveal_files(files: &[std::path::PathBuf]) -> Result<(), String> {
    use objc2_foundation::NSURL;
    if files.is_empty() {
        return Err("There are no files to show.".into());
    }
    if let [file] = files {
        return crate::reveal(file);
    }
    objc2::rc::autoreleasepool(|_| {
        let urls = files
            .iter()
            .map(|file| {
                std::fs::symlink_metadata(file).map_err(|error| error.to_string())?;
                NSURL::from_file_path(file).ok_or_else(|| "The path is not a file URL.".to_owned())
            })
            .collect::<Result<Vec<_>, String>>()?;
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&urls));
        Ok(())
    })
}

/// See [`crate::trash`].
pub(crate) fn trash(path: &std::path::Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSURL};
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or("The path is not a file URL")?;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| error.localizedDescription().to_string())
    })
}

/// See [`crate::applications_for`].
pub(crate) fn applications_for(name: &str) -> Result<Vec<crate::Application>, String> {
    use objc2_foundation::{NSFileManager, NSURL};
    use objc2_uniform_type_identifiers::UTType;
    use std::path::Path;

    if !objc2::available!(macos = 12.0) {
        return Err("Needs macOS 12 or later".into());
    }
    // A worker thread has no autorelease pool of its own.
    objc2::rc::autoreleasepool(|_| {
        let name = Path::new(name);
        let extension = name.extension().and_then(std::ffi::OsStr::to_str);
        let content_type = extension
            .and_then(|extension| UTType::typeWithFilenameExtension(&NSString::from_str(extension)))
            .or_else(|| UTType::typeWithIdentifier(&NSString::from_str("public.data")))
            .ok_or("The file type is unknown")?;
        let workspace = NSWorkspace::sharedWorkspace();
        // Launch Services can recognize a filename such as Makefile even
        // without an extension. Query an empty stand-in in a private directory.
        // No archive data is read, written, or passed to another application.
        let probe = if extension.is_none() || content_type.isDynamic() {
            tempfile::tempdir().ok()
        } else {
            None
        };
        let file_url = probe.as_ref().and_then(|probe| {
            let path = probe.path().join(name.file_name()?);
            std::fs::File::create_new(&path).ok()?;
            NSURL::from_file_path(&path)
        });
        let (default, urls) = file_url
            .as_ref()
            .map(|url| {
                (
                    workspace.URLForApplicationToOpenURL(url),
                    workspace.URLsForApplicationsToOpenURL(url),
                )
            })
            .filter(|(default, urls)| default.is_some() || !urls.is_empty())
            .unwrap_or_else(|| {
                (
                    workspace.URLForApplicationToOpenContentType(&content_type),
                    workspace.URLsForApplicationsToOpenContentType(&content_type),
                )
            });
        let default_path = default.as_ref().and_then(|url| url.path());
        let manager = NSFileManager::defaultManager();
        let mut seen = std::collections::HashSet::new();
        let applications = default
            .into_iter()
            .chain(urls)
            .filter_map(|url| {
                let path = url.path()?;
                if !seen.insert(path.to_string()) {
                    return None;
                }
                // Finder's name: localized, without .app.
                let shown = manager.displayNameAtPath(&path).to_string();
                let name = shown.strip_suffix(".app").unwrap_or(&shown).to_owned();
                Some(crate::Application {
                    default: default_path.as_deref() == Some(&path),
                    path: path.to_string().into(),
                    name,
                })
            })
            .collect();
        Ok(applications)
    })
}

pub(crate) fn desktop_setup() -> Vec<&'static str> {
    use objc2_foundation::NSBundle;

    let Some(bundle) = crate::own_bundle() else {
        return vec![
            "Finder integration is unavailable outside ArcForge.app. Open the installed application bundle.",
        ];
    };
    let path = bundle.canonicalize().unwrap_or(bundle);
    let open_with = match applications_for("Archive.zip") {
        Ok(applications)
            if applications.iter().any(|app| {
                app.path
                    .canonicalize()
                    .is_ok_and(|candidate| candidate == path)
            }) =>
        {
            "ZIP Open With offers this copy of ArcForge."
        }
        Ok(_) => {
            "ZIP Open With does not offer this copy. Open ArcForge from Applications to register its bundle."
        }
        Err(_) => {
            "ArcForge could not check ZIP Open With on this version of macOS. Check Finder's Open With menu."
        }
    };
    let finder = objc2::rc::autoreleasepool(|_| {
        let declared = NSBundle::mainBundle()
            .objectForInfoDictionaryKey(&NSString::from_str("NSServices"))
            .is_some();
        if declared {
            "Finder Services are included. If hidden, enable them in System Settings > Keyboard > Keyboard Shortcuts > Services."
        } else {
            "This bundle does not register Finder Services. Use Open With and the commands in ArcForge."
        }
    });
    let mut report = vec![open_with, finder];
    if !cfg!(arcforge_variant = "unpacker-free") {
        report.push(quick_look_setup(&path));
    }
    report
}

/// Check the installed files without invoking or enabling an extension.
fn quick_look_setup(bundle: &std::path::Path) -> &'static str {
    use std::os::unix::fs::PermissionsExt;
    let contents = bundle.join("Contents/PlugIns/ArcForgeQuickLook.appex/Contents");
    if contents.join("Info.plist").is_file()
        && contents
            .join("MacOS/arcforge-quicklook")
            .metadata()
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
    {
        "Quick Look is included. If previews are missing, check Quick Look extensions in System Settings."
    } else {
        "The Quick Look extension is missing or incomplete. Reinstall ArcForge."
    }
}

/// See [`crate::make_default`].
pub(crate) fn make_default(
    application: &std::path::Path,
    names: &[String],
    sandboxed: bool,
) -> Result<(), String> {
    use objc2_foundation::NSURL;
    use objc2_uniform_type_identifiers::UTType;

    if !objc2::available!(macos = 12.0) {
        return Err("it needs macOS 12 or later".into());
    }
    objc2::rc::autoreleasepool(|_| {
        let application =
            NSURL::from_file_path(application).ok_or("the application has no file URL")?;
        // A type that no application declares has no default to change.
        let mut types: Vec<Retained<UTType>> = Vec::new();
        for name in names {
            let extension = std::path::Path::new(name).extension();
            let Some(found) = extension
                .and_then(std::ffi::OsStr::to_str)
                .and_then(|extension| {
                    UTType::typeWithFilenameExtension(&NSString::from_str(extension))
                })
                .filter(|found| !found.isDynamic())
            else {
                continue;
            };
            if !types.contains(&found) {
                types.push(found);
            }
        }
        if types.is_empty() {
            return Err("macOS does not know this file type".into());
        }
        for_every_type(types, |content_type| {
            let (sender, answer) = std::sync::mpsc::channel();
            let done = RcBlock::new(move |error: *mut NSError| {
                // SAFETY: AppKit passes null or an error that lives for the
                // call.
                let error = unsafe { error.as_ref() };
                let _ = sender.send(
                    error.map_or(Ok(()), |error| Err(Unchanged::from_error(error, sandboxed))),
                );
            });
            NSWorkspace::sharedWorkspace()
                .setDefaultApplicationAtURL_toOpenContentType_completionHandler(
                    &application,
                    &content_type,
                    Some(&done),
                );
            answer
                .recv()
                .unwrap_or_else(|_| Err(Unchanged::Failed("macOS did not answer".into())))
        })
    })
}

/// Why a type still has another default application.
enum Unchanged {
    /// The user kept the other application when macOS asked.
    Kept,
    Failed(String),
}

impl Unchanged {
    /// Launch Services can wrap the actionable status in a generic Cocoa
    /// error. Check the domain and code before interpreting either outcome.
    fn from_error(error: &NSError, sandboxed: bool) -> Self {
        const USER_CANCELED: isize = -128;
        const PERMISSION_DENIED: isize = -54; // permErr in MacErrors.h.
        // SAFETY: Foundation exports this immutable NSString constant.
        let status = unsafe { NSOSStatusErrorDomain };
        let underlying = error.underlyingErrors();
        let has_status = |code| {
            let matches =
                |error: &NSError| error.code() == code && error.domain().isEqualToString(status);
            matches(error) || underlying.iter().any(|below| matches(&below))
        };
        if has_status(USER_CANCELED) {
            Self::Kept
        } else if sandboxed && has_status(PERMISSION_DENIED) {
            Self::Failed(
                "macOS denied the change. In Finder, select a file of this type and choose File > Get Info. Under Open with, select this app and click Change All."
                    .into(),
            )
        } else {
            Self::Failed(error.localizedDescription().to_string())
        }
    }
}

/// Change every type, also after one that failed: macOS asks the user about
/// each on its own. A failure of the system counts before a refusal.
fn for_every_type<T>(
    types: Vec<T>,
    mut change: impl FnMut(T) -> Result<(), Unchanged>,
) -> Result<(), String> {
    let mut kept = false;
    let mut failed = None;
    for content_type in types {
        match change(content_type) {
            Ok(()) => {}
            Err(Unchanged::Kept) => kept = true,
            Err(Unchanged::Failed(reason)) => {
                failed.get_or_insert(reason);
            }
        }
    }
    match failed {
        Some(reason) => Err(reason),
        None if kept => Err("You kept the other application.".into()),
        None => Ok(()),
    }
}

/// A pasteboard of its own for one test. Tests run on several threads, and
/// AppKit can give two threads the same unique name when they ask at once.
/// One test then read the files of the other.
#[cfg(test)]
fn test_pasteboard() -> Retained<objc2_app_kit::NSPasteboard> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    objc2_app_kit::NSPasteboard::pasteboardWithUniqueName()
}

#[cfg(test)]
mod tests {
    use objc2_foundation::NSUnderlyingErrorKey;

    use super::*;

    #[test]
    fn history_menu_follows_the_document_except_in_a_text_editor() {
        for can_undo in [false, true] {
            for can_redo in [false, true] {
                let state = State {
                    can_undo,
                    can_redo,
                    ..State::default()
                };
                for (action, enabled) in [(Action::Undo, can_undo), (Action::Redo, can_redo)] {
                    assert_eq!(
                        action.enabled(&state) || action.allows_native_edit(false),
                        enabled
                    );
                    assert!(action.allows_native_edit(true));
                }
            }
        }
        assert!(Action::Copy.allows_native_edit(false));
        assert!(!Action::Delete.allows_native_edit(true));
    }

    #[test]
    fn share_reference_cannot_follow_a_replacement_after_the_worker_returns() {
        let folder = tempfile::tempdir().unwrap();
        let saved = folder.path().join("Saved.zip");
        let moved = folder.path().join("Moved.zip");
        std::fs::write(&saved, b"saved document").unwrap();
        let input = saved.clone();
        let (file, resolved) = std::thread::spawn(move || ShareFile::bind(&input).unwrap())
            .join()
            .unwrap();
        assert_eq!(std::fs::read(resolved).unwrap(), b"saved document");
        std::fs::rename(&saved, &moved).unwrap();
        std::fs::write(&saved, b"unrelated file").unwrap();
        let target = file.0.filePathURL().unwrap().to_file_path().unwrap();
        assert_eq!(std::fs::read(target).unwrap(), b"saved document");
        assert!(file.0.isFileReferenceURL());
    }

    #[test]
    fn installer_menu_offers_one_action_per_component() {
        for cli in [false, true] {
            for spotlight in [false, true] {
                let hidden = |action| installer_hidden(action, cli, spotlight);
                assert_eq!(hidden(Action::InstallCli), Some(cli));
                assert_eq!(hidden(Action::RemoveCli), Some(!cli));
                assert_eq!(hidden(Action::InstallSpotlight), Some(spotlight));
                assert_eq!(hidden(Action::RemoveSpotlight), Some(!spotlight));
                assert_eq!(hidden(Action::Settings), None);
                assert_eq!(hidden(Action::ShowLevels), None);
            }
        }
    }

    #[test]
    fn quick_look_setup_checks_the_bundle_without_running_or_installing_anything() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let bundle = tempfile::tempdir().unwrap();
        let contents = bundle
            .path()
            .join("Contents/PlugIns/ArcForgeQuickLook.appex/Contents");
        let program = contents.join("MacOS/arcforge-quicklook");
        let status = || quick_look_setup(bundle.path());
        assert!(status().contains("Reinstall"));
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, b"fixture").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(contents.join("Info.plist"), b"<plist/>").unwrap();
        assert!(status().contains("Reinstall"));
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(status().contains("Quick Look is included"));
        assert!(!status().contains(&*bundle.path().to_string_lossy()));
        fs::remove_file(contents.join("Info.plist")).unwrap();
        assert!(status().contains("Reinstall"));
        assert_eq!(fs::read(program).unwrap(), b"fixture");
    }

    #[test]
    fn a_document_exiting_full_screen_can_fill_the_visible_desktop_instead_of_its_launch_frame() {
        let frame = |x, y, w, h| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        let screen = frame(0.0, 0.0, 1024.0, 768.0);
        let visible = frame(0.0, 58.0, 1024.0, 680.0);
        let launch = frame(0.0, 60.0, 1024.0, 678.0);
        let original = frame(62.0, 94.0, 900.0, 580.0);
        let pending = Cell::new(Some((original, screen, std::time::Instant::now())));
        assert_eq!(
            take_return_frame(&pending, launch, visible, true, Some(visible)),
            None
        );
        // A later zoom, or closing a viewer, does not get this exception.
        assert_eq!(
            take_return_frame(&pending, launch, visible, false, None),
            None
        );
        let changed = frame(0.0, 59.0, 1024.0, 679.0);
        assert_eq!(
            take_return_frame(&pending, launch, changed, false, Some(visible)),
            None
        );
        assert_eq!(
            take_return_frame(&pending, launch, visible, false, Some(visible)),
            Some((original, screen))
        );
        assert!(pending.get().is_none());
    }

    #[test]
    fn a_late_resize_can_reach_the_launch_size_before_it_finishes() {
        let frame = |x, y, w, h| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        let display = frame(0.0, 0.0, 1280.0, 960.0);
        let original = frame(94.0, 147.0, 1092.0, 666.0);
        let launch = frame(128.0, 254.0, 1024.0, 681.0);
        let pending = Cell::new(Some((original, display, std::time::Instant::now())));
        assert_eq!(
            take_return_frame(&pending, launch, original, false, None),
            None
        );
        assert_eq!(
            take_return_frame(&pending, launch, launch, true, None),
            None
        );
        assert_eq!(
            take_return_frame(&pending, launch, launch, false, None),
            Some((original, display))
        );
        assert_eq!(
            take_return_frame(&pending, launch, launch, false, None),
            None
        );
    }

    #[test]
    fn a_full_screen_image_cannot_leave_its_owning_document_beyond_the_display() {
        let frame = |x, y, w, h| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        let visible = frame(0.0, 58.0, 1024.0, 679.0);
        let original = frame(62.0, 94.0, 900.0, 580.0);
        let reset = frame(-128.0, -16.0, 1280.0, 800.0);
        assert_eq!(fit_document_frame(reset, visible), visible);
        assert_eq!(fit_document_frame(original, visible), original);
        let secondary = frame(-1280.0, 40.0, 1280.0, 890.0);
        let saved = frame(-1200.0, 160.0, 1092.0, 666.0);
        assert_eq!(fit_document_frame(saved, secondary), saved);
        assert_eq!(
            fit_document_frame(reset, secondary),
            frame(-1280.0, 40.0, 1280.0, 800.0)
        );
    }

    #[test]
    fn macos_path_bar_gives_up_size_then_count_before_it_loses_navigation() {
        assert_eq!(selection_width(520.0, 130.0, 55.0), 130.0);
        assert_eq!(selection_width(200.0, 130.0, 55.0), 55.0);
        assert_eq!(selection_width(115.0, 130.0, 55.0), 0.0);
        assert_eq!(selection_width(0.0, 130.0, 55.0), 0.0);
    }

    #[test]
    fn path_bar_uses_a_square_icon_even_while_the_worker_is_busy() {
        let symbol = PathIcon::Archive.image().expect("path placeholder");
        assert_eq!(symbol.size(), NSSize::new(16., 16.));
    }

    #[test]
    fn path_bar_uses_template_symbols_instead_of_waiting_for_file_icons() {
        for part in [PathIcon::Archive, PathIcon::Folder, PathIcon::File] {
            let image = part.image().expect("a path symbol is available");
            assert!(image.isTemplate(), "{:?} is a file icon", image.name());
        }
    }

    fn association_error(domain: &str, code: isize, below: Option<&NSError>) -> Retained<NSError> {
        let domain = NSString::from_str(domain);
        // SAFETY: The methods have these signatures. The dictionary has
        // an NSError under NSUnderlyingErrorKey, as Foundation expects.
        unsafe {
            let info: Option<Retained<AnyObject>> = below.map(|below| {
                msg_send![objc2::class!(NSDictionary), dictionaryWithObject: below, forKey: NSUnderlyingErrorKey]
            });
            msg_send![objc2::class!(NSError), errorWithDomain: &*domain, code: code, userInfo: info.as_deref()]
        }
    }

    /// The error of macOS 26.7.3 after "Keep", read on a hosted runner.
    #[test]
    fn a_kept_default_application_is_not_a_failure_of_the_system() {
        let error = association_error;
        let canceled = error("NSOSStatusErrorDomain", -128, None);
        let kept = error("NSCocoaErrorDomain", 256, Some(&canceled));
        assert!(matches!(
            Unchanged::from_error(&kept, true),
            Unchanged::Kept
        ));
        assert!(matches!(
            Unchanged::from_error(&canceled, true),
            Unchanged::Kept
        ));

        let missing = error("NSOSStatusErrorDomain", -10814, None);
        for other in [
            error("NSCocoaErrorDomain", 256, Some(&missing)),
            error("NSCocoaErrorDomain", 256, None),
            error("NSPOSIXErrorDomain", -128, None),
        ] {
            let Unchanged::Failed(reason) = Unchanged::from_error(&other, true) else {
                panic!("{other:?} is not a refusal");
            };
            assert_eq!(reason, other.localizedDescription().to_string());
        }
    }

    #[test]
    fn sandboxed_association_permission_denial_gives_finder_steps() {
        let denied = association_error("NSOSStatusErrorDomain", -54, None);
        let wrapped = association_error("NSCocoaErrorDomain", 256, Some(&denied));
        for sandbox_error in [&denied, &wrapped] {
            let Unchanged::Failed(reason) = Unchanged::from_error(sandbox_error, true) else {
                panic!("a sandbox denial must be reported as a failure");
            };
            assert!(
                reason.contains("Get Info") && reason.contains("Change All"),
                "The denial has no Finder instructions: {reason}"
            );
        }

        let same_code = association_error("NSCocoaErrorDomain", -54, None);
        for (error, sandboxed) in [(&denied, false), (&wrapped, false), (&same_code, true)] {
            let Unchanged::Failed(reason) = Unchanged::from_error(error, sandboxed) else {
                panic!("the original failure should be reported");
            };
            assert_eq!(reason, error.localizedDescription().to_string());
        }
    }

    #[test]
    fn every_type_is_asked_after_a_refusal() {
        let mut asked = Vec::new();
        let mut run = |answers: [Result<(), Unchanged>; 3]| {
            asked.clear();
            let result =
                for_every_type(answers.into_iter().enumerate().collect(), |(at, answer)| {
                    asked.push(at);
                    answer
                });
            assert_eq!(asked, [0, 1, 2]);
            result
        };
        let failed = || Err(Unchanged::Failed("no disk".into()));
        assert_eq!(run([Ok(()), Ok(()), Ok(())]), Ok(()));
        let kept = Err("You kept the other application.".to_owned());
        assert_eq!(run([Err(Unchanged::Kept), Ok(()), Ok(())]), kept);
        assert_eq!(
            run([Err(Unchanged::Kept), failed(), Ok(())]),
            Err("no disk".into())
        );
    }

    #[test]
    fn native_recent_actions_use_the_selected_path_not_its_display_name() {
        let first = std::env::temp_dir().join("first/notes.zip");
        let second = std::env::temp_dir().join("second/notes.zip");
        let state = State {
            recent_archives: vec![
                (first.clone(), "notes.zip".into()),
                (second.clone(), "notes.zip".into()),
            ],
            ..State::default()
        };
        let command = |tag| {
            Action::from_tag(tag).and_then(|action| {
                action
                    .tagged_command(tag, &state)
                    .or_else(|| action.command())
            })
        };
        assert_eq!(
            command(OPEN_RECENT_TAG + 1),
            Some(Command::OpenRecentArchive(second))
        );
        assert_eq!(
            command(REMOVE_RECENT_TAG),
            Some(Command::RemoveRecentArchive(first))
        );
        assert_eq!(command(OPEN_RECENT_TAG + 2), None);
        assert_eq!(
            command(Action::ClearRecentArchives as isize),
            Some(Command::ClearRecentArchives)
        );
    }

    #[test]
    fn purchases_and_privacy_dispatch_their_own_menu_actions() {
        for (action, expected) in [
            (Action::ShowLevels, Command::ShowLevels),
            (
                Action::HelpPrivacyPolicy,
                Command::Help(HelpItem::PrivacyPolicy),
            ),
        ] {
            assert_eq!(
                Action::from_tag(action as isize).and_then(Action::command),
                Some(expected)
            );
        }
    }

    #[test]
    fn tagged_menu_items_name_their_column_or_inspector_page() {
        let state = State::default();
        let command =
            |tag| Action::from_tag(tag).and_then(|action| action.tagged_command(tag, &state));
        let columns = isize::try_from(crate::ARCHIVE_COLUMNS.len()).unwrap();
        assert_eq!(command(SORT_COLUMN_TAG + 2), Some(Command::SortBy(Some(2))));
        assert_eq!(command(SORT_COLUMN_TAG + columns), None);
        assert_eq!(
            command(TOGGLE_COLUMN_TAG + columns - 1),
            Some(Command::ToggleColumn(13))
        );
        for page in 0..3 {
            assert_eq!(
                command(INSPECTOR_PAGE_TAG + isize::from(page)),
                Some(Command::SelectInspectorTab(page))
            );
        }
        assert_eq!(command(INSPECTOR_PAGE_TAG + 3), None);
        assert_eq!(
            command(MOVE_PLACE_TAG + 31),
            Some(Command::MoveArchive(MoveItem::Added(31)))
        );
        assert_eq!(
            command(CREATE_PRESET_TAG),
            Some(Command::NewArchiveWith(None))
        );
        assert_eq!(
            command(CREATE_PRESET_TAG + 100),
            Some(Command::NewArchiveWith(Some(99)))
        );
        assert_eq!(command(CREATE_PRESET_TAG + 101), None);
        assert_eq!(
            command(EXTRACT_PRESET_TAG + 1),
            Some(Command::ExtractWith(Some(0)))
        );
    }
}
