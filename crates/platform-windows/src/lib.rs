//! Native Windows presentation, independent of the archive model and renderer.
//!
//! Requests and answers cross the boundary as owned Rust values. See the
//! crate README for the audited Win32 boundary.

#[cfg(any(windows, test))]
mod archive_icons;
#[cfg(any(test, all(windows, feature = "winui")))]
mod dialog_label;
#[cfg(any(windows, test))]
mod form_sync;
#[cfg(any(windows, test))]
mod password_dialog;
#[cfg(any(windows, test))]
mod save_name;
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

#[cfg(windows)]
pub use archive_icons::Style as ArchiveIconStyle;

/// Read or change this per-user installation's icon family. Returns None
/// for mixed styles. Call on a worker thread.
#[cfg(windows)]
pub fn archive_icons(choice: Option<ArchiveIconStyle>) -> Result<Option<ArchiveIconStyle>, String> {
    windows::archive_icons::archive_icons(choice)
}

#[cfg(windows)]
pub use windows::archive_folders;
#[cfg(windows)]
pub use windows::desktop_open;
#[cfg(all(windows, feature = "winui"))]
pub use windows::winui;

#[cfg(windows)]
pub use windows::{
    ArchiveDrag, DesktopMenuBar, DropCompletion, ExtractionConflictChange,
    ExtractionConflictChoice, ExtractionConflictEvent, ExtractionConflictExit,
    ExtractionConflictForm, ExtractionConflictRow, ExtractionConflictUpdate, ExtractionForm,
    ExtractionFormChange, ExtractionFormEvent, ExtractionFormExit, ExtractionPolicyControl,
    ExtractionProgressEvent, ExtractionProgressForm, FormWindow, PreparedDrop, SessionEnd,
    VirtualContent, VirtualFile, WindowSpace, attach_command_line_console, file_type_icon,
    open_path, reduce_motion, show_extraction_conflicts, show_extraction_form,
    show_extraction_progress, system_contrast_colors, system_frame_moving, window_space,
};

/// Text in the path entry when the native dialog closes.
#[cfg(windows)]
pub struct OpenPathAnswer {
    pub draft: std::ffi::OsString,
    pub accepted: bool,
}

/// Semantic RGB colors from the active Windows contrast theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContrastColors {
    pub window: [u8; 3],
    pub window_text: [u8; 3],
    pub control: [u8; 3],
    pub control_text: [u8; 3],
    pub selection: [u8; 3],
    pub selected_text: [u8; 3],
    pub disabled_text: [u8; 3],
    pub hyperlink: [u8; 3],
    pub caption_text: [u8; 3],
    pub inactive_caption_text: [u8; 3],
}

/// The task dialog's main icon. The Windows guidelines give a question no
/// icon, a warning the warning icon and an error the error icon.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AlertIcon {
    #[default]
    None,
    Warning,
    Error,
}

/// A task dialog that asks one question, as Windows apps ask before closing
/// a document with unsaved changes, or reports a problem.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Alert {
    /// The window caption, such as "ArcForge".
    pub caption: String,
    /// The question, shown as the main instruction in the larger font.
    pub instruction: String,
    /// The consequence, shown under the question.
    pub content: String,
    /// The buttons from left to right, before Cancel. An `&` before a letter
    /// makes it the access key. A question has at least one; a report can
    /// have none.
    pub buttons: Vec<String>,
    /// The label of the Cancel button every alert ends with. Escape and the
    /// close box choose it too. ArcForge passes its own label, so the
    /// dialog is in one language rather than taking the system's word for
    /// Cancel next to English buttons.
    pub cancel: String,
    /// The index in `buttons` that Enter activates; None makes Cancel the
    /// default, for a choice that loses data.
    pub default_button: Option<usize>,
    pub icon: AlertIcon,
    /// Technical text under See details, collapsed at first.
    pub details: Option<String>,
}

/// What the user chose in an [`Alert`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    /// The index of the chosen button in `Alert::buttons`.
    Button(usize),
    /// Cancel, Escape, or the close box.
    Cancel,
    /// The dialog could not be shown; the reason is for the log.
    Unavailable(String),
}

/// The owner window, as the `HWND` value of a raw window handle.
pub type OwnerWindow = isize;

/// An application Windows offers for a file type, as Explorer's Open with
/// submenu lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Application {
    /// The handler's name (`IAssocHandler::GetName`): a program's path, or
    /// a packaged app's identity.
    pub id: String,
    /// The name Explorer shows (`GetUIName`).
    pub name: String,
    /// Windows opens the type with it by default.
    pub default: bool,
    /// A square premultiplied BGRA image from the Windows Shell.
    pub icon: Option<std::sync::Arc<[u8]>>,
}

/// The applications Windows recommends for a file named `name`, from
/// `SHAssocEnumHandlers`, and which one is the default. A name without an
/// extension has none. Supply the native icon side length (16–80 pixels)
/// when menu images are needed. Blocks while the Shell reads its associations,
/// so call it off the event loop.
pub fn applications_for(name: &str, icon_pixels: Option<u16>) -> Result<Vec<Application>, String> {
    #[cfg(windows)]
    {
        windows::applications_for(name, icon_pixels)
    }
    #[cfg(not(windows))]
    {
        let _ = (name, icon_pixels);
        Err("Open with is only on Windows".into())
    }
}

/// Open `file` with the handler `application` (an [`Application::id`]
/// from `applications_for`), as Explorer's Open with does.
/// Off the event loop, like [`applications_for`].
pub fn open_with(
    file: &std::path::Path,
    listed_for: &str,
    application: &str,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::open_with(file, listed_for, application)
    }
    #[cfg(not(windows))]
    {
        let _ = (file, listed_for, application);
        Err("Open with is only on Windows".into())
    }
}

/// Report the Explorer registrations visible to this Windows user.
#[cfg(windows)]
pub fn desktop_setup() -> Vec<&'static str> {
    windows::desktop_setup()
}

/// Open the page of Windows' Settings where the user chooses what
/// `application` opens by default, as it is named in
/// `Software\RegisteredApplications`. An application that is not installed
/// gets the list of all of them. Off the event loop.
pub fn open_default_apps(application: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::open_default_apps(application)
    }
    #[cfg(not(windows))]
    {
        let _ = application;
        Err("Windows' Settings are only on Windows".into())
    }
}

/// The Windows version, such as "Windows 11 (build 26100)".
pub fn system_name() -> String {
    #[cfg(windows)]
    {
        windows::system_name()
    }
    #[cfg(not(windows))]
    {
        "Windows".to_owned()
    }
}

/// Move `path` to the Recycle Bin, as Explorer's Delete does. Off the event
/// loop.
pub fn recycle(path: &std::path::Path, owner: Option<OwnerWindow>) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::recycle(path, owner)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, owner);
        Err("The Recycle Bin is only on Windows".into())
    }
}

/// Why no notification can be shown here, or `None` when one can.
pub fn notifications_unavailable() -> Option<String> {
    #[cfg(windows)]
    {
        windows::notifications_unavailable()
    }
    #[cfg(not(windows))]
    {
        Some("The notification area is only on Windows".into())
    }
}

/// Show a notification of ArcForge. A click on it brings the archive window
/// to the front. Windows cuts a title after 63 characters and a body after
/// 255.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    notify_for_window(title, body, None)
}

/// Show a completion notification for an archive window. A click restores
/// that window if it still exists, or another archive window if it closed.
pub fn notify_for_window(
    title: &str,
    body: &str,
    owner: Option<OwnerWindow>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::notify(title, body, owner)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body, owner);
        Err("The notification area is only on Windows".into())
    }
}

/// Take the icons of the notifications away before the process ends.
pub fn remove_notifications() {
    #[cfg(windows)]
    windows::remove_notifications();
}

/// Show `path` selected in an Explorer window, as Open file location does.
/// Off the event loop: Explorer may take a moment to start.
pub fn reveal(path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::reveal(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Explorer is only on Windows".into())
    }
}

/// A Save dialog whose "Save as type" list chooses the file type.
#[derive(Clone, Copy, Debug)]
pub struct SaveDialog<'a> {
    pub title: &'a str,
    pub directory: Option<&'a std::path::Path>,
    /// The suggested name, ending in the selected type's suffix.
    pub name: &'a str,
    /// Each type's name as the list shows it, with its pattern, such as
    /// "ZIP archive (*.zip)", and its suffix without the dot, such as `zip`
    /// or `tar.gz`.
    pub types: &'a [(&'a str, &'a str)],
    /// The index in `types` of the type chosen when the dialog opens.
    pub selected: usize,
    /// The name of the one file the new file is made of, when it is one,
    /// which keeps its own suffix before a single-file type's: a gzip file
    /// of Notes.tar is Notes.tar.gz.
    pub input: Option<&'a str>,
}

impl SaveDialog<'_> {
    /// Refuse what the dialog cannot show as asked: no types, a selection
    /// outside them, a NUL in any text, or a suffix that is empty, starts
    /// with a dot or holds a wildcard, list separator or path separator,
    /// any of which would change the pattern `*.<suffix>`.
    fn check(&self) -> Result<(), String> {
        if self.types.is_empty() || self.selected >= self.types.len() {
            return Err("the Save dialog needs file types and a selected type among them".into());
        }
        let nul = |text: &str| text.contains('\0');
        if nul(self.title)
            || nul(self.name)
            || self.input.is_some_and(nul)
            || self
                .directory
                .is_some_and(|directory| nul(&directory.to_string_lossy()))
            || self.types.iter().any(|(name, _)| nul(name))
        {
            return Err("the Save dialog text contains a null character".into());
        }
        if self.types.iter().any(|(_, extension)| {
            extension.is_empty()
                || extension.starts_with('.')
                || extension
                    .chars()
                    .any(|c| matches!(c, '\0' | '*' | '?' | ';' | '/' | '\\'))
        }) {
            return Err("a Save dialog file type has an invalid suffix".into());
        }
        Ok(())
    }
}

/// Show the common item Save dialog modal to `owner` and wait for the
/// answer. The "Save as type" list offers `dialog.types`; when the user
/// picks another type, the name's suffix follows it, as in Windows' own
/// applications. Blocks the calling thread in the dialog's modal loop, so
/// run it off the event loop, as [`show_alert`]. Returns the chosen path
/// and the index of the chosen type, or `None` when the user canceled.
pub fn save_file(
    owner: Option<OwnerWindow>,
    dialog: &SaveDialog<'_>,
) -> Result<Option<(std::path::PathBuf, usize)>, String> {
    dialog.check()?;
    #[cfg(windows)]
    {
        windows::save_file(owner, dialog)
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        Err("the Windows save dialog is unavailable".into())
    }
}

/// Show Windows' "How do you want to open this file?" chooser for `file`,
/// as Explorer's Choose another app does, and open the file with the
/// application picked there. False means the user canceled. Blocks until
/// the chooser closes, so call it off the event loop.
pub fn choose_application(
    file: &std::path::Path,
    owner: Option<OwnerWindow>,
) -> Result<bool, String> {
    #[cfg(windows)]
    {
        windows::choose_application(file, owner)
    }
    #[cfg(not(windows))]
    {
        let _ = (file, owner);
        Err("Open with is only on Windows".into())
    }
}

/// A line of a popup menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuItem {
    Item {
        /// The title without an access key; `show_menu` assigns one.
        title: String,
        /// Shortcut text for a menu-bar item. Context menus omit it.
        shortcut: Option<String>,
        enabled: bool,
        checked: bool,
        /// One of a run of adjacent choices that exclude each other; the
        /// checked one gets a radio dot rather than a check mark.
        radio: bool,
        /// The bold default item, the action a double-click takes.
        default: bool,
        /// A square premultiplied BGRA image from the Windows Shell.
        icon: Option<std::sync::Arc<[u8]>>,
        /// The standard access key for this command, as Explorer uses
        /// (`t` for Cut, `c` for Copy). It is used when the title contains
        /// it and no other item has it.
        access_key: Option<char>,
    },
    /// A submenu, as Explorer's Open with is. Its items follow it in the
    /// numbering that reports a choice: the menu is walked in order, a
    /// submenu's items right after the submenu, every line counted.
    Submenu {
        title: String,
        enabled: bool,
        /// As for an item; Explorer's Open with uses `h`.
        access_key: Option<char>,
        items: Vec<MenuItem>,
    },
    Separator,
}

impl MenuItem {
    fn title(&self) -> Option<&str> {
        match self {
            Self::Item { title, .. } | Self::Submenu { title, .. } => Some(title),
            Self::Separator => None,
        }
    }

    fn access_key(&self) -> Option<char> {
        match self {
            Self::Item { access_key, .. } | Self::Submenu { access_key, .. } => *access_key,
            Self::Separator => None,
        }
    }

    /// This line and every line inside it.
    fn lines(&self) -> usize {
        match self {
            Self::Submenu { items, .. } => 1 + lines(items),
            Self::Item { .. } | Self::Separator => 1,
        }
    }
}

/// The lines of `items` and of every submenu in them.
pub fn lines(items: &[MenuItem]) -> usize {
    items.iter().map(MenuItem::lines).sum()
}

/// The position of each of `items` in the walk that numbers a menu's
/// lines, for a level whose first line is at `first`.
pub fn positions(items: &[MenuItem], first: usize) -> Vec<usize> {
    let mut next = first;
    items
        .iter()
        .map(|item| {
            let position = next;
            next += item.lines();
            position
        })
        .collect()
}

/// The menu text for each item of one menu level, with an `&` before its
/// access key, as Windows menus give every item one. Standard keys are
/// placed first; any other item gets a letter of its title that no item at
/// its level uses. The first letter of a word is preferred, so that a title
/// in sentence case, such as "Search archive", marks the start of a word.
/// A literal `&` is doubled.
pub fn menu_texts(items: &[MenuItem]) -> Vec<Option<String>> {
    fn fold(letter: char) -> char {
        letter.to_lowercase().next().unwrap_or(letter)
    }
    /// The first letter `wanted` accepts, at the start of a word if one is.
    fn find(title: &str, wanted: impl Fn(char) -> bool) -> Option<(usize, char)> {
        let mut previous = None;
        let letters: Vec<_> = title
            .char_indices()
            .map(|(at, letter)| {
                let initial = previous.is_none_or(char::is_whitespace);
                previous = Some(letter);
                (at, letter, initial)
            })
            .collect();
        letters
            .iter()
            .find(|(_, letter, initial)| *initial && wanted(*letter))
            .or_else(|| letters.iter().find(|(_, letter, _)| wanted(*letter)))
            .map(|(at, letter, _)| (*at, *letter))
    }
    let mut keys: Vec<Option<usize>> = vec![None; items.len()];
    let mut used: Vec<char> = Vec::new();
    for (slot, item) in keys.iter_mut().zip(items) {
        if let (Some(title), Some(key)) = (item.title(), item.access_key()) {
            let key = fold(key);
            if !used.contains(&key)
                && let Some((at, _)) = find(title, |letter| fold(letter) == key)
            {
                *slot = Some(at);
                used.push(key);
            }
        }
    }
    for (slot, item) in keys.iter_mut().zip(items) {
        let Some(title) = item.title() else {
            continue;
        };
        if slot.is_some() {
            continue;
        }
        if let Some((at, letter)) = find(title, |letter| {
            letter.is_alphanumeric() && !used.contains(&fold(letter))
        }) {
            *slot = Some(at);
            used.push(fold(letter));
        }
    }
    items
        .iter()
        .zip(keys)
        .map(|(item, key)| {
            let title = item.title()?;
            let mut text = String::new();
            for (index, letter) in title.char_indices() {
                if key == Some(index) {
                    text.push('&');
                }
                if letter == '&' {
                    text.push('&');
                }
                text.push(letter);
            }
            if let MenuItem::Item {
                shortcut: Some(shortcut),
                ..
            } = item
            {
                text.push('\t');
                text.push_str(shortcut);
            }
            Some(text)
        })
        .collect()
}

/// Each run of adjacent radio items that has a checked one, as the menu
/// IDs (position plus one) of its first and last item and of the checked
/// one, for a top-level menu.
pub fn radio_groups(items: &[MenuItem]) -> Vec<(u32, u32, u32)> {
    radio_groups_at(items, &positions(items, 0))
}

/// [`radio_groups`] for one menu level whose items are at `positions`.
pub fn radio_groups_at(items: &[MenuItem], positions: &[usize]) -> Vec<(u32, u32, u32)> {
    let id = |index: usize| u32::try_from(positions[index] + 1).unwrap_or(u32::MAX);
    let mut groups = Vec::new();
    let mut index = 0;
    while index < items.len() {
        let start = index;
        let mut chosen = None;
        while let Some(MenuItem::Item {
            radio: true,
            checked,
            ..
        }) = items.get(index)
        {
            if *checked && chosen.is_none() {
                chosen = Some(index);
            }
            index += 1;
        }
        if index == start {
            index += 1;
        } else if let Some(chosen) = chosen {
            groups.push((id(start), id(index - 1), id(chosen)));
        }
    }
    groups
}

/// Bitmap measurements from inside the Win32 menu's owning process.
#[cfg(all(windows, feature = "native-capture"))]
pub struct MenuBitmapEvidence {
    pub parent_menu_handle: u64,
    pub menu_handle: u64,
    pub application_dpi: u32,
    pub bitmaps: Vec<(u32, [i32; 2])>,
}

/// A popup menu to open with [`open_menu`].
pub struct MenuRequest {
    pub owner: OwnerWindow,
    pub items: Vec<MenuItem>,
    /// Where the menu opens, in client pixels of `owner`.
    pub point: (i32, i32),
    /// Polled about every 50 ms while the menu is open; the menu closes as
    /// dismissed once it returns true. The capture harness closes the menu
    /// this way after taking its picture.
    pub dismiss: Option<Box<dyn Fn() -> bool>>,
    /// Polled about every 50 ms while the menu is open; when it returns
    /// true, `owner` is painted at once. The menu's modal loop delivers
    /// neither winit's redraw requests nor its wake-ups, so this keeps the
    /// window drawing under the menu.
    pub wants_frame: Option<Box<dyn Fn() -> bool>>,
    /// Called while the native menu and the attached Open with bitmaps are live.
    #[cfg(all(windows, feature = "native-capture"))]
    pub inspect_open_with: Option<std::rc::Rc<dyn Fn(MenuBitmapEvidence)>>,
    /// Receives the index of the chosen item, or None when the menu was
    /// dismissed or could not open.
    pub done: Box<dyn FnOnce(Option<usize>)>,
}

/// Open a popup menu once the window message being handled now returns: a
/// message posted to a message-only window starts it from the thread's
/// message loop. The menu runs its own modal loop; starting it there keeps
/// that loop out of the caller's event handler, which goes on receiving
/// events while the menu is open. Call it on the thread that owns
/// `owner`. A request that has not opened yet is replaced and dropped
/// without an answer, so its None cannot be taken for the newer menu's.
pub fn open_menu(request: MenuRequest) {
    #[cfg(windows)]
    windows::open_menu(request);
    #[cfg(not(windows))]
    (request.done)(None);
}

/// The appearance of this process's popup menus. The caller resolves the
/// system's choice itself: uxtheme's own "allow dark" mode applies only to
/// windows that opt in through another unnamed export, which the window
/// library does not call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAppearance {
    System,
    Light,
    Dark,
}

/// Give this process's popup menus `appearance`. Win32 menus are light
/// unless the process asks for dark ones, which Windows allows only through
/// two uxtheme functions it exports by number: `SetPreferredAppMode` and
/// `FlushMenuThemes`, the calls Explorer and Notepad make. They exist from
/// Windows 10 version 1903 (build 18362); on older builds, or where the
/// exports are missing, menus stay light and this returns false. Menus
/// opened afterwards take the new appearance.
pub fn set_menu_appearance(appearance: MenuAppearance) -> bool {
    #[cfg(windows)]
    {
        windows::set_menu_appearance(appearance)
    }
    #[cfg(not(windows))]
    {
        let _ = appearance;
        false
    }
}

/// Show `alert` modal to `owner` and wait for the answer. Blocks the calling
/// thread, so run it off the event loop, as rfd does.
pub fn show_alert(
    alert: &Alert,
    owner: Option<OwnerWindow>,
    close_requested: Option<&std::sync::atomic::AtomicBool>,
) -> Answer {
    if alert.cancel.is_empty()
        || alert
            .default_button
            .is_some_and(|index| index >= alert.buttons.len())
    {
        return Answer::Unavailable("the alert has no Cancel button or no valid default".into());
    }
    #[cfg(windows)]
    {
        windows::show_alert(alert, owner, close_requested)
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, close_requested);
        Answer::Unavailable("task dialogs exist only on Windows".into())
    }
}

/// Report a problem that ends the program, such as a window that could not
/// start, in a task dialog whose only button is `report.cancel`. Blocks
/// until the user closes it. A report has no other buttons and no default.
/// Nothing is shown when the process has no visible window station, as for
/// a service or a task that runs without a logon: the answer is then
/// Unavailable at once, so nothing waits for a dialog no one can see.
pub fn show_report(report: &Alert) -> Answer {
    if !report.buttons.is_empty() || report.cancel.is_empty() || report.default_button.is_some() {
        return Answer::Unavailable("a report has only its Close button".into());
    }
    #[cfg(windows)]
    {
        if !windows::window_station_is_visible() {
            return Answer::Unavailable("the window station is not visible".into());
        }
        windows::show_alert(report, None, None)
    }
    #[cfg(not(windows))]
    {
        Answer::Unavailable("task dialogs exist only on Windows".into())
    }
}

/// Windows runs on an Arm processor, also when this process is an x64
/// build that Windows emulates.
pub fn runs_on_arm() -> bool {
    #[cfg(windows)]
    {
        windows::runs_on_arm()
    }
    #[cfg(not(windows))]
    {
        cfg!(target_arch = "aarch64")
    }
}

/// A question for an archive password (#49), shown as a modal Win32
/// dialog with password edit controls: the heading in the theme's main
/// instruction style, the detail under it, each field under its label,
/// and the two buttons at the bottom right.
pub struct PasswordPrompt<'a> {
    /// The window caption, such as "ArcForge".
    pub title: &'a str,
    /// The question, such as "Enter the password for “locked.rar”.".
    pub heading: &'a str,
    /// What the password is for, or why it is asked again. Empty for none.
    pub detail: &'a str,
    /// The password field's label. The dialog adds the colon and an access
    /// key.
    pub field: &'a str,
    /// For a new password: the label of a second field that must match.
    pub confirm: Option<&'a str>,
    /// The default button, chosen by Enter.
    pub accept: &'a str,
    /// The button chosen by Escape and the close box.
    pub cancel: &'a str,
    /// Polled about every 100 ms while the dialog is open; once true, the
    /// dialog closes as Cancel.
    pub close_requested: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// A check box above the buttons, such as "Remember in Credential
    /// Manager", and whether it starts checked. The dialog adds an access
    /// key.
    pub remember: Option<(&'a str, bool)>,
    /// For a new password: a "Show password" check box, a line saying
    /// whether the two fields match, and a button that fills both with a
    /// suggested passphrase. OK is enabled only while the fields match.
    pub new_password: Option<NewPasswordControls<'a>>,
}

/// The controls of a new-password dialog besides its two fields.
pub struct NewPasswordControls<'a> {
    /// The button that fills both fields, such as "Suggest".
    pub suggest: &'a str,
    /// The check box that shows the fields' text: "Show password".
    pub reveal: &'a str,
    /// The line below the fields while they agree, and while they differ.
    pub matching: &'a str,
    pub differing: &'a str,
    /// Makes a suggestion and passes its text to the function given, which
    /// puts it in both fields; `false` when no suggestion could be made.
    /// The caller owns and zeroes the text; the edits are scrubbed when
    /// the dialog ends.
    pub make_suggestion: MakeSuggestion<'a>,
}

/// Makes a suggested passphrase and hands its text to the function given;
/// `false` when no suggestion could be made.
pub type MakeSuggestion<'a> = Box<dyn Fn(&dyn Fn(&str)) -> bool + 'a>;

/// What the user did with a [`PasswordPrompt`].
///
/// The typed text is plain `String`s, so that the caller can move each into
/// its own zeroizing type without a copy; do that at once. Debug output
/// never shows them.
pub enum PasswordReply {
    /// The text typed, and the second field's when the prompt confirms.
    Typed {
        password: String,
        confirmation: Option<String>,
        /// The remember check box was shown and checked.
        remember: bool,
    },
    /// Cancel, Escape, the close box, or a dismissal request.
    Cancel,
    /// The dialog could not be shown; the reason is for the log.
    Unavailable(String),
}

impl std::fmt::Debug for PasswordReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Typed {
                confirmation,
                remember,
                ..
            } => f
                .debug_struct("Typed")
                .field("password", &"<redacted>")
                .field("confirmation", &confirmation.as_ref().map(|_| "<redacted>"))
                .field("remember", remember)
                .finish(),
            Self::Cancel => f.write_str("Cancel"),
            Self::Unavailable(reason) => f.debug_tuple("Unavailable").field(reason).finish(),
        }
    }
}

/// XAML can consume the release while OLE is tracking a drag. Wait for
/// two idle ticks with the button up on the same thread-local capture.
/// A native release normally ends the modal loop before the second tick.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Default)]
enum DragRelease {
    #[default]
    Waiting,
    Held(isize, Option<[i32; 2]>),
    Up(isize),
    Done,
}

#[cfg(any(windows, test))]
impl DragRelease {
    fn moved(&mut self, capture: isize, point: [i32; 2]) -> bool {
        let Self::Held(window, last) = self else {
            return false;
        };
        *window == capture && last.replace(point) != Some(point)
    }

    fn sample(&mut self, capture: Option<isize>, down: bool, escape: bool) -> bool {
        let previous = *self;
        *self = Self::Done;
        if escape {
            return false;
        }
        match (previous, capture, down) {
            (Self::Waiting, Some(window), true) => *self = Self::Held(window, None),
            (Self::Waiting, None, true) => *self = Self::Waiting,
            (Self::Held(old, _), Some(window), true) if old == window => *self = previous,
            (Self::Held(old, _), Some(window), false) if old == window => *self = Self::Up(window),
            (Self::Up(old), Some(window), false) if old == window => return true,
            _ => {}
        }
        false
    }
}

/// The two-column form needs room for the name and password switch at
/// 150% text size. On a smaller desktop the body scrolls above the buttons.
#[cfg(any(test, all(windows, feature = "winui")))]
fn assistant_bounds(owner: [i32; 4], work: [i32; 4], dpi: u32) -> [i32; 4] {
    use password_dialog::{Frame, centered};

    let frame = |[x, y, width, height]: [i32; 4]| Frame {
        x,
        y,
        width,
        height,
    };
    let pixels = |dips: u32| (dips * dpi.clamp(96, 768) / 96) as i32;
    let width = pixels(784).min(work[2]);
    let height = pixels(608).min(work[3]);
    let (x, y) = centered(
        frame([0, 0, width, height]),
        Some(frame(owner)),
        frame(work),
    );
    [x, y, width, height]
}

/// Closing may race a job cancellation between the button and the next
/// dispatcher tick. A canceled question must never sample either control.
#[cfg(any(test, all(windows, feature = "winui")))]
fn unlock_reply(
    answer: Answer,
    close_requested: Option<&std::sync::atomic::AtomicBool>,
    read: impl FnOnce() -> Result<(String, bool), String>,
) -> PasswordReply {
    if close_requested.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) {
        return PasswordReply::Cancel;
    }
    match answer {
        Answer::Button(0) => match read() {
            Ok((password, remember)) => PasswordReply::Typed {
                password,
                confirmation: None,
                remember,
            },
            Err(reason) => PasswordReply::Unavailable(reason),
        },
        Answer::Unavailable(reason) => PasswordReply::Unavailable(reason),
        _ => PasswordReply::Cancel,
    }
}

/// Ask for a password in a dialog modal to `owner`, centered on it, and
/// wait for the answer. The focus starts in the password field; Enter
/// chooses `accept` and Escape `cancel`. Blocks the calling thread in the
/// dialog's modal loop, so run it off the event loop, as [`show_alert`].
pub fn ask_password(owner: Option<OwnerWindow>, prompt: &PasswordPrompt<'_>) -> PasswordReply {
    if prompt.field.is_empty() || prompt.accept.is_empty() || prompt.cancel.is_empty() {
        return PasswordReply::Unavailable(
            "the password prompt needs a field label and both button labels".into(),
        );
    }
    if prompt
        .close_requested
        .as_ref()
        .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire))
    {
        return PasswordReply::Cancel;
    }
    #[cfg(windows)]
    {
        windows::ask_password(owner, prompt)
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        PasswordReply::Unavailable("the Win32 password dialog exists only on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_position_on_the_same_held_capture_updates_the_drop_target() {
        let mut drag = DragRelease::default();
        assert!(!drag.moved(10, [12, 4]));
        assert!(!drag.sample(Some(10), true, false));
        assert!(drag.moved(10, [12, 4]));
        assert!(!drag.sample(Some(10), true, false));
        assert!(!drag.moved(10, [12, 4]));
        assert!(!drag.moved(11, [13, 4]));
        assert!(drag.moved(10, [-40, 4]));
        assert!(!drag.sample(Some(10), false, false));
        assert!(!drag.moved(10, [-41, 5]));
        assert!(drag.sample(Some(10), false, false));
        assert!(!drag.moved(10, [-42, 6]));
    }

    #[test]
    fn only_a_confirmed_release_reaches_the_same_ole_capture_once() {
        let mut drag = DragRelease::default();
        for _ in 0..5 {
            assert!(!drag.sample(Some(10), true, false));
        }
        assert!(!drag.sample(Some(10), false, false));
        assert!(drag.sample(Some(10), false, false));
        assert!(!drag.sample(Some(10), false, false));
        assert!(!drag.sample(Some(10), true, false));
        assert!(!drag.sample(Some(10), false, false));
        assert!(!drag.sample(Some(10), false, false));
    }

    #[test]
    fn a_drag_that_missed_the_press_cannot_consume_the_next_one() {
        let mut drag = DragRelease::default();
        for down in [false, true, false, false] {
            assert!(!drag.sample(Some(10), down, false));
        }
    }

    #[test]
    fn escape_lost_capture_or_a_new_press_cannot_finish_a_previous_drag() {
        for (window, down, escape) in [
            (Some(10), false, true),
            (None, false, false),
            (Some(11), false, false),
            (Some(10), true, false),
        ] {
            let mut drag = DragRelease::default();
            assert!(!drag.sample(None, true, false));
            assert!(!drag.sample(Some(10), true, false));
            assert!(!drag.sample(Some(10), false, false));
            assert!(!drag.sample(window, down, escape));
            assert!(!drag.sample(Some(10), false, false));
            assert!(!drag.sample(Some(10), false, false));
        }
    }

    #[test]
    fn new_archive_has_room_for_larger_text_on_the_owners_monitor() {
        let work = [-1024, 0, 1024, 720];
        let owner = [-1000, 25, 754, 512];
        let [left, top, width, height] = assistant_bounds(owner, work, 96);
        assert!(height >= 590 && width >= 760);
        assert!(left >= -1024 && left + width <= 0);
        assert!(top >= 0 && top + height <= 720);
        assert_eq!(assistant_bounds(owner, work, 144), work);
        let full = [0, 0, 1920, 1080];
        let [left, top, width, height] = assistant_bounds(full, full, 144);
        assert_eq!(width + 2 * left, 1920);
        assert_eq!(height + 2 * top, 1080);
    }

    #[test]
    fn closing_an_unlock_question_does_not_read_the_field_or_remember_choice() {
        let canceled = std::sync::atomic::AtomicBool::new(true);
        for (answer, request) in [
            (Answer::Cancel, None),
            (Answer::Button(1), None),
            (Answer::Button(0), Some(&canceled)),
        ] {
            let reply = unlock_reply(answer, request, || panic!("read after dismissal"));
            assert!(matches!(reply, PasswordReply::Cancel));
        }
        let reply = unlock_reply(Answer::Button(0), None, || Ok(("example".into(), true)));
        assert!(
            matches!(reply, PasswordReply::Typed { password, confirmation: None, remember: true } if password == "example")
        );
    }

    #[test]
    fn password_reply_debug_hides_the_typed_text() {
        let reply = PasswordReply::Typed {
            password: "sentinel-reply".into(),
            confirmation: Some("sentinel-reply".into()),
            remember: false,
        };
        let debug = format!("{reply:?}");
        // No message: a failure must not print the text either.
        assert!(!debug.contains("sentinel"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn ask_password_refuses_missing_labels_and_honors_an_early_dismissal() {
        let mut prompt = PasswordPrompt {
            title: "ArcForge",
            heading: "Enter the password for “locked.rar”.",
            detail: "",
            field: "",
            confirm: None,
            accept: "OK",
            cancel: "Cancel",
            close_requested: None,
            remember: None,
            new_password: None,
        };
        assert!(matches!(
            ask_password(None, &prompt),
            PasswordReply::Unavailable(_)
        ));
        prompt.field = "Password";
        prompt.close_requested = Some(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            true,
        )));
        assert!(matches!(ask_password(None, &prompt), PasswordReply::Cancel));
        #[cfg(not(windows))]
        {
            prompt.close_requested = None;
            assert!(matches!(
                ask_password(None, &prompt),
                PasswordReply::Unavailable(_)
            ));
        }
    }

    fn item(title: &str) -> MenuItem {
        keyed(title, None)
    }

    fn keyed(title: &str, access_key: Option<char>) -> MenuItem {
        MenuItem::Item {
            title: title.into(),
            shortcut: None,
            enabled: true,
            checked: false,
            radio: false,
            default: false,
            icon: None,
            access_key,
        }
    }

    #[test]
    fn menu_texts_give_each_item_its_own_access_key() {
        let texts = menu_texts(&[
            item("Copy"),
            item("Cut"),
            MenuItem::Separator,
            item("R&D notes"),
            item("Paste"),
        ]);
        assert_eq!(
            texts,
            [
                Some("&Copy".into()),
                Some("C&ut".into()),
                None,
                Some("&R&&D notes".into()),
                Some("&Paste".into()),
            ]
        );
    }

    #[test]
    fn menu_bar_shortcut_is_aligned_separately_from_the_access_key() {
        let mut back = item("Back");
        if let MenuItem::Item { shortcut, .. } = &mut back {
            *shortcut = Some("Alt+←".into());
        }
        assert_eq!(menu_texts(&[back]), [Some("&Back\tAlt+←".into())]);
    }

    #[test]
    fn adjacent_radio_items_form_one_group_with_their_checked_item() {
        let radio = |title: &str, checked: bool| MenuItem::Item {
            title: title.into(),
            shortcut: None,
            enabled: true,
            checked,
            radio: true,
            default: false,
            icon: None,
            access_key: None,
        };
        let items = [
            item("Select All"),
            MenuItem::Separator,
            radio("as Outline", false),
            radio("as List", true),
            MenuItem::Separator,
            radio("Unchosen", false),
            item("Properties"),
        ];
        // IDs are the index plus one; a run with nothing checked is left alone.
        assert_eq!(radio_groups(&items), [(3, 4, 4)]);
    }

    #[cfg(windows)]
    #[test]
    fn the_shell_recommends_applications_for_text_from_a_worker_thread() {
        let applications = std::thread::spawn(|| applications_for("notes.txt", Some(16)))
            .join()
            .unwrap()
            .expect("the shell's handlers for .txt");
        assert!(!applications.is_empty(), "Notepad opens text");
        assert!(
            applications
                .iter()
                .all(|application| !application.id.is_empty() && !application.name.is_empty()),
            "{applications:?}"
        );
        assert!(
            applications
                .iter()
                .filter(|application| application.default)
                .count()
                <= 1,
            "{applications:?}"
        );
        assert_eq!(applications_for("Makefile", None), Ok(Vec::new()));
    }

    /// An archive with such a name opens in the window without a question
    /// (#1057), so the shell must not name a program that nobody chose.
    #[cfg(windows)]
    #[test]
    fn the_shell_has_no_application_for_an_extension_that_nothing_registers() {
        assert_eq!(
            applications_for("backup.arcforge-no-such-type", None),
            Ok(Vec::new())
        );
    }

    #[test]
    fn a_submenu_numbers_its_items_after_itself_and_keys_its_own_level() {
        let items = [
            keyed("Open in Default App", Some('o')),
            MenuItem::Submenu {
                title: "Open with".into(),
                enabled: true,
                access_key: Some('h'),
                items: vec![
                    item("Notepad"),
                    item("Paint"),
                    MenuItem::Separator,
                    item("Choose another app"),
                ],
            },
            MenuItem::Separator,
            item("Properties"),
        ];
        assert_eq!(lines(&items), 8);
        assert_eq!(positions(&items, 0), [0, 1, 6, 7]);
        let MenuItem::Submenu { items: inner, .. } = &items[1] else {
            unreachable!()
        };
        assert_eq!(positions(inner, 2), [2, 3, 4, 5]);
        // Explorer's letters; the submenu's own items have a level of
        // their own.
        assert_eq!(
            menu_texts(&items),
            [
                Some("&Open in Default App".to_owned()),
                Some("Open wit&h".to_owned()),
                None,
                Some("&Properties".to_owned()),
            ]
        );
        assert_eq!(
            menu_texts(inner),
            [
                Some("&Notepad".to_owned()),
                Some("&Paint".to_owned()),
                None,
                Some("&Choose another app".to_owned()),
            ]
        );
    }

    #[test]
    fn standard_access_keys_come_first_and_the_rest_take_free_letters() {
        let texts = menu_texts(&[
            keyed("Open in Default App", Some('o')),
            keyed("Preview", Some('v')),
            MenuItem::Separator,
            item("Extract Selected…"),
            keyed("Rename…", Some('m')),
            keyed("New Folder", Some('w')),
            keyed("Cut", Some('t')),
            keyed("Copy", Some('c')),
            keyed("Paste", Some('p')),
            keyed("Delete Selected", Some('d')),
            item("Properties"),
            item("as Outline"),
            keyed("Select All", Some('a')),
        ]);
        let texts: Vec<_> = texts.into_iter().flatten().collect();
        assert_eq!(
            texts,
            [
                "&Open in Default App",
                "Pre&view",
                "&Extract Selected…",
                "Rena&me…",
                "Ne&w Folder",
                "Cu&t",
                "&Copy",
                "&Paste",
                "&Delete Selected",
                "P&roperties",
                // A later item's standard key is reserved before fallbacks.
                "a&s Outline",
                "Select &All",
            ]
        );
        // A standard key the title lacks, or that another item took, falls
        // back to a free letter.
        let texts = menu_texts(&[keyed("Copy", Some('c')), keyed("Cut", Some('c'))]);
        assert_eq!(texts, [Some("&Copy".into()), Some("C&ut".into())]);
    }

    #[test]
    fn access_keys_in_sentence_case_prefer_the_start_of_a_word() {
        // Windows writes menus in sentence case (#502): a free letter that
        // starts a word comes before one inside a word.
        let texts = menu_texts(&[
            keyed("Select all", Some('a')),
            item("Search archive"),
            item("Open folder"),
            item("Open preview window"),
            keyed("Copy path", Some('p')),
        ]);
        let texts: Vec<_> = texts.into_iter().flatten().collect();
        assert_eq!(
            texts,
            [
                "Select &all",
                "&Search archive",
                "&Open folder",
                // P is Copy path's; W starts a word.
                "Open preview &window",
                "Copy &path",
            ]
        );
        let texts = menu_texts(&[item("Select all"), item("Search archive")]);
        assert_eq!(
            texts,
            [Some("&Select all".into()), Some("Search &archive".into())]
        );
    }

    #[test]
    fn an_alert_without_a_valid_default_button_is_refused_before_win32() {
        let mut alert = Alert {
            caption: "report.zip - ArcForge".into(),
            instruction: "Do you want to save the changes?".into(),
            content: "Your changes will be lost if you don't save them.".into(),
            buttons: vec!["&Save".into(), "Do&n't Save".into()],
            cancel: "Cancel".into(),
            default_button: Some(2),
            icon: AlertIcon::None,
            details: None,
        };
        assert!(matches!(
            show_alert(&alert, None, None),
            Answer::Unavailable(_)
        ));
        alert.default_button = Some(0);
        alert.cancel.clear();
        assert!(matches!(
            show_alert(&alert, None, None),
            Answer::Unavailable(_)
        ));
    }

    #[test]
    fn a_report_with_more_than_its_close_button_is_refused_before_win32() {
        // A valid report would open a modal dialog, so a test passes only
        // the reports that are refused before Win32.
        let mut report = Alert {
            caption: "ArcForge".into(),
            instruction: "ArcForge could not open its window".into(),
            content: "Windows did not provide OpenGL 2.0.".into(),
            buttons: vec!["&Retry".into()],
            cancel: "Close".into(),
            default_button: None,
            icon: AlertIcon::Error,
            details: Some("no OpenGL".into()),
        };
        assert!(matches!(show_report(&report), Answer::Unavailable(_)));
        report.buttons.clear();
        report.cancel.clear();
        assert!(matches!(show_report(&report), Answer::Unavailable(_)));
        report.cancel = "Close".into();
        report.default_button = Some(0);
        assert!(matches!(show_report(&report), Answer::Unavailable(_)));
    }

    #[test]
    fn a_save_dialog_without_valid_types_is_refused_before_win32() {
        let types = [
            ("ZIP archive (*.zip)", "zip"),
            ("TAR archive (*.tar.gz)", "tar.gz"),
        ];
        let dialog = SaveDialog {
            title: "Create Archive",
            directory: None,
            name: "Untitled.zip",
            types: &types,
            selected: 0,
            input: None,
        };
        assert_eq!(dialog.check(), Ok(()));
        assert!(
            SaveDialog {
                selected: 2,
                ..dialog
            }
            .check()
            .is_err()
        );
        assert!(
            SaveDialog {
                types: &[],
                ..dialog
            }
            .check()
            .is_err()
        );
        assert!(
            SaveDialog {
                name: "a\0.zip",
                ..dialog
            }
            .check()
            .is_err()
        );
        for suffix in ["", ".zip", "zip;*.exe", "*", "a/b", "a\\b", "z?p", "z\0"] {
            let types = [("Archive", suffix)];
            let dialog = SaveDialog {
                types: &types,
                ..dialog
            };
            assert!(dialog.check().is_err(), "{suffix:?} was accepted");
            assert!(save_file(None, &dialog).is_err());
        }
    }
}
