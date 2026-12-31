//! Native macOS presentation, independent of the archive model and renderer.
//!
//! Commands cross the boundary as owned Rust values. AppKit windows and callbacks
//! stay on the main thread. The file-type icon lookup uses an isolated bitmap
//! context on its caller's worker thread. See the crate README for the audited
//! Objective-C boundary and ownership requirements.

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;

#[cfg(target_os = "macos")]
pub mod archive_volumes;
mod file_url;

/// Whether this is a direct download. The editions of the Mac App Store
/// install nothing outside of their bundle and never ask for an
/// administrator (App Review guidelines 2.4.5 (ii) and (v)). They offer no
/// such command, and with this constant the compiler leaves its code out too:
/// `cargo xtask package` checks it.
#[cfg(target_os = "macos")]
const DIRECT_DOWNLOAD: bool = cfg!(not(any(
    arcforge_variant = "app-store",
    arcforge_variant = "unpacker-free"
)));

#[cfg(all(target_os = "macos", feature = "native-capture"))]
pub use macos::PaneCaptureInput;
#[cfg(target_os = "macos")]
pub use macos::{
    ArchiveDrag, ArchivePathItem, EmbeddedQuickLook, FilePromise, FormWindow, LoadStep, LoadWatch,
    NativeShell, PathIcon, PromiseDelivery, ShareFile, discard_marked_text, disclosure_icons,
    file_path_icon, file_type_icon, folder_with_subfolders_icon, generic_file_icon,
    increase_contrast, permits_pdf_preview, persistent_scrollbars, reduce_motion, reveal_files,
    review_inputs, show_alert, supports_native_shell, title_bar_height,
};
#[cfg(target_os = "macos")]
pub use macos::{ScopedAccess, ask_access, create_bookmark, start_bookmark};
#[cfg(target_os = "macos")]
pub use macos::{ask_password, decode_preview_thumbnail};
#[cfg(target_os = "macos")]
pub use macos::{copy_hex_if_current, copy_support_report, pasteboard_revision};
#[cfg(target_os = "macos")]
pub use macos::{copy_panel, save_panel};

/// The operation selected in Finder or another supported system entry point.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OpenIntent {
    #[default]
    OpenArchives,
    Compress,
    Extract,
    Test,
}

/// An open-documents Apple event or a Finder service request. macOS sends
/// these instead of command-line arguments at launch and while the app runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenRequest {
    /// The files in the order the event lists them, as native paths.
    pub paths: Vec<std::path::PathBuf>,
    /// How many of the event's files could not be found: a bookmark to a
    /// file deleted since, or on a volume that is not mounted.
    pub unresolved: usize,
    /// ArcForge was active when the event arrived: the sender brought it to
    /// the front, as Finder, the Dock and a plain `open -a` do. A
    /// background open (`open -g`, `NSWorkspace` with `activates` off)
    /// leaves it where it was. Explicit Finder services also activate it.
    pub activated: bool,
    /// What the user asked ArcForge to do with these paths.
    pub intent: OpenIntent,
}

/// Let the application have more files open than the 256 that macOS gives a
/// program from Finder. Each open archive keeps its file, a set of volumes
/// several, so some fifty windows used up the 256.
///
/// Call it before the first archive opens. A failure leaves the limit as it
/// is. The programs that ArcForge starts inherit the higher one, unless
/// [`with_usual_open_files`] prepares them.
#[cfg(target_os = "macos")]
pub fn allow_many_open_files() {
    macos::open_files::allow_many_open_files();
}

/// Start `command` with the limit of open files that ArcForge itself got from
/// macOS. A program can rely on it, such as one that closes every possible file
/// or waits with `select`, which takes no more than 1024.
#[cfg(target_os = "macos")]
pub fn with_usual_open_files(command: &mut std::process::Command) {
    macos::open_files::with_usual_open_files(command);
}

/// Whether the desktop application is hidden. Query on the main thread
/// before creating native document windows for background open requests.
/// The user logs out, restarts or shuts down, and ArcForge quits for that.
#[cfg(target_os = "macos")]
pub fn session_ends() -> bool {
    macos::quit_event::session_ends()
}

/// The user kept ArcForge open, so the session goes on.
#[cfg(target_os = "macos")]
pub fn session_goes_on() {
    macos::quit_event::session_goes_on();
}

#[cfg(target_os = "macos")]
pub fn application_is_hidden() -> bool {
    macos::open_documents::application_is_hidden()
}

/// Receives [`OpenRequest`]s for the whole life of the process.
///
/// Start it on the main thread before the event loop runs, so the event
/// that launched the application is not missed. The main thread only reads
/// each event; a thread of its own resolves the files, which reads the file
/// system, and queues the request until [`OpenRequests::take`]. The waker
/// runs on that thread after each request arrives. The handle is not
/// `Send`: the desktop takes the requests on the main thread.
#[cfg(target_os = "macos")]
pub struct OpenRequests {
    _main_thread: std::marker::PhantomData<*const ()>,
}

#[cfg(target_os = "macos")]
impl OpenRequests {
    /// Begin receiving open-documents events. A second call returns another
    /// handle to the same queue.
    pub fn listen() -> Result<Self, ListenError> {
        macos::open_documents::listen()?;
        Ok(Self {
            _main_thread: std::marker::PhantomData,
        })
    }

    /// Wake the desktop after an open request resolves or AppKit unhides the
    /// application. The callback can run on the resolver or the main thread.
    /// Registering it also wakes the desktop if an open request is waiting.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        macos::open_documents::set_waker(std::sync::Arc::new(wake));
    }

    /// The requests that arrived since the last call, oldest first.
    pub fn take(&self) -> Vec<OpenRequest> {
        macos::open_documents::take()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListenError {
    NotMainThread,
    /// The thread that resolves the files could not start.
    NoResolver,
}

impl std::fmt::Display for ListenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NotMainThread => "open requests must be received on the macOS main thread",
            Self::NoResolver => "the thread that finds the files of open requests did not start",
        })
    }
}

impl std::error::Error for ListenError {}

/// A document alert that [`show_alert`] shows as an `NSAlert` of ArcForge:
/// a sheet on the archive window, or modal to the application when there
/// is no window. It is never a system notification alert, which belongs to
/// the system and stays on screen after ArcForge exits.
#[cfg(target_os = "macos")]
pub struct Alert<'a> {
    /// The message text, in bold.
    pub question: &'a str,
    /// The informative text below it.
    pub detail: &'a str,
    /// Technical text, such as the reason a file did not open, behind a
    /// closed Details disclosure (#504).
    pub details: Option<&'a str>,
    /// The buttons besides the dismiss button, in the caller's order.
    pub actions: &'a [&'a str],
    /// The button every alert ends with: Cancel, or OK after a report.
    pub dismiss: &'a str,
    /// Return chooses the dismiss button instead of the first action:
    /// the choice loses data, or the alert is a report.
    pub dismiss_is_default: bool,
    /// The warning style instead of the informational one. Both show the
    /// application icon.
    pub warning: bool,
    /// The action that deletes data, drawn in red as AppKit's own alerts
    /// draw Delete (#503).
    pub destructive: Option<usize>,
    /// View > Appearance, for an alert without a window to follow.
    pub appearance: Appearance,
    /// Setting it ends the alert as dismissed.
    pub close_requested: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

/// What a button of an AppKit alert answers.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AlertButton {
    /// The caller's action at this index.
    Action(usize),
    /// Cancel, or OK after a report.
    Dismiss,
}

/// The buttons of an alert with `actions` buttons besides Cancel or OK, in
/// the order they are added to an `NSAlert`. AppKit puts the first at the
/// trailing edge, where Return chooses it, the second next to it and the
/// rest further along, and gives Escape to a button titled Cancel. The
/// first action is the default and Cancel sits next to it, as in the Save,
/// Cancel, Don't Save document alert. When Cancel or OK is the default it
/// comes first and the actions follow in order (#434).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn alert_buttons(actions: usize, dismiss_is_default: bool) -> Vec<AlertButton> {
    let leading = usize::from(actions > 0 && !dismiss_is_default);
    (0..leading)
        .map(AlertButton::Action)
        .chain(std::iter::once(AlertButton::Dismiss))
        .chain((leading..actions).map(AlertButton::Action))
        .collect()
}

/// The width of an alert's Details text, in points.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const DETAILS_WIDTH: f64 = 300.0;
/// The height of the Details disclosure row, and the gap below it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const DETAILS_ROW: f64 = 20.0;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const DETAILS_GAP: f64 = 6.0;
/// One line of the small system font, and the characters that fit one
/// line of the Details text.
const DETAILS_LINE: f64 = 14.0;
const DETAILS_COLUMNS: usize = 46;

/// The height of the Details text for `details`: three to ten lines of the
/// small system font, wrapped at its width, and a scroller beyond that.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn details_text_height(details: &str) -> f64 {
    let lines: usize = details
        .lines()
        .map(|line| line.chars().count().div_ceil(DETAILS_COLUMNS).max(1))
        .sum();
    lines.clamp(3, 10) as f64 * DETAILS_LINE + 10.0
}

/// The height of the Details accessory and the bottom of its disclosure
/// row, closed or open over text `text_height` high.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn details_frame(open: bool, text_height: f64) -> (f64, f64) {
    if open {
        (
            DETAILS_ROW + DETAILS_GAP + text_height,
            DETAILS_GAP + text_height,
        )
    } else {
        (DETAILS_ROW, 0.0)
    }
}

/// The position among `buttons`, as they are added to an `NSAlert`, of the
/// `destructive` action, if it has a button.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn destructive_button(
    buttons: &[AlertButton],
    destructive: Option<usize>,
) -> Option<usize> {
    let action = destructive?;
    buttons
        .iter()
        .position(|button| *button == AlertButton::Action(action))
}

/// The action that `response` from an `NSAlert` with `buttons` stands
/// for, or None for Cancel or OK, Escape, a close request and anything
/// else.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn alert_answer(buttons: &[AlertButton], response: isize) -> Option<usize> {
    // NSAlertFirstButtonReturn; the later buttons follow in order.
    const FIRST_BUTTON: isize = 1000;
    let index = usize::try_from(response.checked_sub(FIRST_BUTTON)?).ok()?;
    match buttons.get(index)? {
        AlertButton::Action(action) => Some(*action),
        AlertButton::Dismiss => None,
    }
}

/// An open sheet that asks the user to allow one file or folder, for an
/// edition in the App Sandbox (#634). Choosing it there is what allows it.
/// [`ask_access`] shows it.
#[cfg(target_os = "macos")]
pub struct AccessPanel<'a> {
    pub path: &'a std::path::Path,
    /// Whether `path` is a folder. The panel then opens in it, so its button
    /// allows it without a selection.
    pub folder: bool,
    /// Whether a folder grant would be broader than this operation needs.
    pub exact_file: bool,
    /// What it is for, above the files.
    pub message: &'a str,
    /// The button that allows it: "Allow".
    pub button: &'a str,
    /// What another choice is told.
    pub correction: &'a str,
}

/// Whether the choice names the requested item or an allowed enclosing folder.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn permits_access_choice(
    chosen: &std::path::Path,
    asked: &std::path::Path,
    exact_file: bool,
) -> bool {
    let matches = |chosen: &std::path::Path, asked: &std::path::Path| {
        if exact_file {
            chosen == asked
        } else {
            asked.starts_with(chosen)
        }
    };
    (!exact_file || chosen.is_file())
        && (matches(chosen, asked)
            || matches!(
                (chosen.canonicalize(), asked.canonicalize()),
                (Ok(chosen), Ok(asked)) if matches(&chosen, &asked)
            ))
}

/// Whether Finder hides `path` or a folder around it for its name, so that
/// the panel has to show hidden files.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn is_hidden(path: &std::path::Path) -> bool {
    path.iter()
        .any(|name| name.as_encoded_bytes().starts_with(b"."))
}

/// A save sheet for one file type with an operation-specific default button.
#[cfg(target_os = "macos")]
pub struct CopyPanel<'a> {
    pub title: &'a str,
    pub directory: Option<&'a std::path::Path>,
    pub name: &'a str,
    pub extension: &'a str,
    pub prompt: &'a str,
    pub message: &'a str,
}

/// A save sheet that chooses the new file's type in a Format pop-up below
/// the file browser, as Archive Utility's and Preview's do (#502).
/// [`save_panel`] shows it.
#[cfg(target_os = "macos")]
pub struct SavePanel<'a> {
    /// The panel's window title, which VoiceOver reads; a sheet shows none.
    pub title: &'a str,
    /// The folder the panel opens in, or the last one it showed.
    pub directory: Option<&'a std::path::Path>,
    /// The suggested name, ending in the selected type's suffix.
    pub name: &'a str,
    /// The label before the pop-up: "Format:".
    pub label: &'a str,
    pub formats: &'a [SaveType<'a>],
    /// The type selected when the panel opens.
    pub selected: usize,
    /// The name of the one file the new file is made of, when it is one,
    /// which keeps its own suffix before a single-file type's: a gzip file
    /// of Notes.tar is Notes.tar.gz.
    pub input: Option<&'a str>,
}

/// One type of a [`SavePanel`]'s Format pop-up.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaveType<'a> {
    /// The item's name, such as "ZIP archive". The pop-up adds the suffix.
    pub name: &'a str,
    /// The suffix without its dot; a compressed TAR's stays whole: tar.gz.
    pub extension: &'a str,
    /// A separator comes before this type, to group it with the next ones.
    pub separated: bool,
}

/// `name` with the suffix of `extensions[chosen]` after the Format pop-up
/// changed from `extensions[previous]`, as the pop-up changes the name
/// field, by the rule every platform's save panel follows
/// ([`arcforge_save_name::SaveTypes::name_for`]).
pub fn name_for_type(
    name: &str,
    extensions: &[&str],
    input: Option<&str>,
    previous: usize,
    chosen: usize,
) -> String {
    arcforge_save_name::SaveTypes { extensions, input }.name_for(name, Some(previous), chosen)
}

/// A native document sheet for reviewing archive changes.
#[cfg(target_os = "macos")]
pub struct InputReview<'a> {
    pub heading: &'a str,
    pub summary: &'a str,
    pub entries: &'a str,
    /// Require a separate check for each item before accepting action zero.
    pub approvals: &'a [&'a str],
    pub actions: &'a [&'a str],
    pub dismiss: &'a str,
    /// Return chooses Cancel, or OK at the end of a report.
    pub dismiss_is_default: bool,
    pub warning: bool,
    pub close_requested: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

/// A document sheet asking for an archive password: an alert with a secure
/// text field, and a second one when a new password must be typed twice.
/// [`ask_password`] shows it.
#[cfg(target_os = "macos")]
pub struct PasswordPrompt<'a> {
    /// The alert's message text.
    pub heading: &'a str,
    /// The alert's informative text.
    pub detail: &'a str,
    /// The placeholder and accessibility label of the password field.
    pub field: &'a str,
    /// For a new password: the placeholder and accessibility label of a
    /// second secure field below the first.
    pub confirm: Option<&'a str>,
    /// The default button, chosen by Return.
    pub accept: &'a str,
    /// The button chosen by Escape. Name it Cancel.
    pub cancel: &'a str,
    /// Asked again after a wrong password: the alert shows the warning style.
    pub retry: bool,
    /// Setting it ends the sheet with [`PasswordReply::Cancel`].
    pub close_requested: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// A check box below the fields, such as "Remember this password in my
    /// keychain", and whether it starts checked.
    pub remember: Option<(&'a str, bool)>,
    /// For a new password: a Show Password check box, a live line saying
    /// whether the fields match, and a button that fills both fields with
    /// a suggested passphrase. Return chooses the default button only once
    /// the fields match.
    pub new_password: Option<NewPasswordControls<'a>>,
}

/// The controls of a new-password sheet besides its two fields.
#[cfg(target_os = "macos")]
pub struct NewPasswordControls<'a> {
    /// The button that fills both fields, such as "Suggest Password".
    pub suggest: &'a str,
    /// The check box that shows the fields' text: "Show Password".
    pub reveal: &'a str,
    /// The line below the fields while they agree, and while they differ.
    pub matching: &'a str,
    pub differing: &'a str,
    /// Makes a suggestion and passes its text to the function given, which
    /// puts it in both fields; `false` when no suggestion could be made.
    /// The caller owns and zeroes the text; AppKit's copies in the fields
    /// are emptied when the sheet ends.
    pub make_suggestion: MakeSuggestion,
}

/// Makes a suggested passphrase and hands its text to the function given;
/// `false` when no suggestion could be made.
pub type MakeSuggestion = Box<dyn Fn(&dyn Fn(&str)) -> bool>;

/// How a [`PasswordPrompt`] ended. The text is read once the sheet has
/// ended, and the fields are emptied before the alert is released.
#[cfg(target_os = "macos")]
pub enum PasswordReply {
    /// The default button: the text typed, and the second field's when the
    /// prompt asks for confirmation.
    Typed {
        password: String,
        confirmation: Option<String>,
        /// The remember check box was shown and checked.
        remember: bool,
    },
    /// Cancel, Escape, or a close request.
    Cancel,
}

#[cfg(target_os = "macos")]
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
        }
    }
}

/// An application Launch Services offers for a file type, as Finder's
/// Open With lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Application {
    /// The application bundle.
    pub path: std::path::PathBuf,
    /// Its name as Finder shows it.
    pub name: String,
    /// Launch Services opens the type with it by default.
    pub default: bool,
}

/// The applications that open a file named `name`, from Launch Services:
/// those that claim its type, and which one is the default. The type comes
/// from the name's extension, as for a file that is not yet on disk. It
/// needs macOS 12 or later, and may be called from any thread; it touches
/// no window or other main-thread object.
pub fn applications_for(name: &str) -> Result<Vec<Application>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::applications_for(name)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = name;
        Err("Launch Services is only on macOS".into())
    }
}

/// The items of the menu bar as [menu, title, shortcut], and the tags of
/// the commands without an item. For the test of `docs/commands.md`, on the
/// main thread.
#[doc(hidden)]
pub fn menu_bar_items(edition: Edition<'_>) -> Result<(Vec<[String; 3]>, Vec<isize>), String> {
    #[cfg(target_os = "macos")]
    {
        macos::menu_bar_items(edition, None)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = edition;
        Err("AppKit menus are only on macOS".into())
    }
}

/// The same after the edition changed while the menus were there: `then` says which
/// commands it has now.
#[doc(hidden)]
pub fn menu_bar_items_after(
    edition: Edition<'_>,
    then: &dyn Fn(&Command) -> bool,
) -> Result<(Vec<[String; 3]>, Vec<isize>), String> {
    #[cfg(target_os = "macos")]
    {
        macos::menu_bar_items(edition, Some(then))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (edition, then);
        Err("AppKit menus are only on macOS".into())
    }
}

/// The title and height in points of each menu in the menu bar. For a test,
/// on the main thread.
#[doc(hidden)]
pub fn menu_heights() -> Result<Vec<(String, f64)>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::menu_heights()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("AppKit menus are only on macOS".into())
    }
}

/// The commands that the menu bar and the toolbar send. For a test of the
/// editions, on any thread.
#[doc(hidden)]
pub fn menu_commands() -> Vec<Command> {
    #[cfg(target_os = "macos")]
    {
        macos::command_tags().map(|(_, command)| command).collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// The labels the toolbar presents, each with its buttons and the items
/// of their menus. For a test, on the main thread.
#[doc(hidden)]
pub fn toolbar_items(edition: Edition<'_>) -> Result<Vec<(String, Vec<String>)>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::toolbar_items(edition)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = edition;
        Err("AppKit toolbars are only on macOS".into())
    }
}

/// The buttons of the toolbar's groups that have no menu: the title, whether
/// the button is enabled, and whether its item in the overflow menu is. For a
/// test, on the main thread.
#[doc(hidden)]
pub fn overflow_items(state: &State) -> Result<Vec<(String, bool, bool)>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::overflow_items(state)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        Err("AppKit menus are only on macOS".into())
    }
}

/// Whether the shell finds an overflow button in the default toolbar, for each
/// width of a window that is never shown. Each width has some seconds to give
/// the answer in `expected`. For a test, on the main thread.
#[doc(hidden)]
pub fn overflow_button_found(expected: &[(f64, bool)]) -> Result<Vec<bool>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::overflow_button_found(expected)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = expected;
        Err("AppKit toolbars are only on macOS".into())
    }
}

/// The titles of the toolbar's Move menu and whether each is enabled, as
/// `first` made it and `then` changed it. For a test, on the main thread.
#[doc(hidden)]
pub fn move_menu_items(first: &State, then: &State) -> Result<Vec<(String, bool)>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::move_menu_items(first, then)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (first, then);
        Err("AppKit menus are only on macOS".into())
    }
}

/// The titles of a menu and what each item does.
#[doc(hidden)]
pub type MenuCommands = Vec<(String, Option<Command>)>;

/// The presets and what follows them in File > New Archive with Preset, in
/// Archive > Extract with Preset and in the toolbar's Extract menu, after each
/// of `states` in turn. For a test, on the main thread.
#[doc(hidden)]
pub fn preset_menu_items(edition: Edition, states: &[State]) -> Result<Vec<MenuCommands>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::preset_menu_items(edition, states, None)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (edition, states);
        Err("AppKit menus are only on macOS".into())
    }
}

/// The same after the edition changed: `then` says which commands it has now.
#[doc(hidden)]
pub fn preset_menu_items_after(
    edition: Edition<'_>,
    states: &[State],
    then: &dyn Fn(&Command) -> bool,
) -> Result<Vec<MenuCommands>, String> {
    #[cfg(target_os = "macos")]
    {
        macos::preset_menu_items(edition, states, Some(then))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (edition, states, then);
        Err("AppKit menus are only on macOS".into())
    }
}

/// The application bundle this process runs from, if it runs from one.
pub fn own_bundle() -> Option<std::path::PathBuf> {
    let program = std::env::current_exe().ok()?;
    bundle_of(&program).map(std::path::Path::to_owned)
}

fn bundle_of(program: &std::path::Path) -> Option<&std::path::Path> {
    program
        .ancestors()
        .find(|folder| folder.extension().is_some_and(|name| name == "app"))
}

/// Check ZIP Open With, Finder Services and the included Quick Look files
/// without registering an application or running an extension.
#[cfg(target_os = "macos")]
pub fn desktop_setup() -> Vec<&'static str> {
    macos::desktop_setup()
}

/// Make the application bundle at `application` the default for files named
/// as one of `names`. It needs macOS 12 or later. macOS may ask the user
/// about each type, so this waits for the answers, off the event loop. After
/// an error some types can have changed. App Sandbox builds give the
/// Finder instructions if Launch Services refuses permission.
pub fn make_default(
    application: &std::path::Path,
    names: &[String],
    sandboxed: bool,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::make_default(application, names, sandboxed)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (application, names, sandboxed);
        Err("Launch Services is only on macOS".into())
    }
}

/// Open `file` with the application bundle at `application`, as
/// `open -a` does. The file keeps its own quarantine mark.
pub fn open_with(file: &std::path::Path, application: &std::path::Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(application)
        .arg("--")
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("/usr/bin/open: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("/usr/bin/open returned {status}"))
    }
}

/// Move `path` to the Trash, as Finder's Move to Trash does, so Put Back
/// can restore it. Usable from any thread.
pub fn trash(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::trash(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Err("The Trash is only on macOS".into())
    }
}

/// Show `path` selected in a Finder window, as Show in Finder does.
pub fn reveal(path: &std::path::Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let status = Command::new("/usr/bin/open")
        .arg("-R")
        .arg("--")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("/usr/bin/open: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("/usr/bin/open returned {status}"))
    }
}

/// Why ArcForge cannot show a notification, or `None` when it can. The first
/// one can still wait for the user: macOS asks then. Blocks until macOS
/// answers, so call it off the main thread.
pub fn notifications_unavailable() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::notifications_unavailable()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some("Notification Center is only on macOS".into())
    }
}

/// Show a notification of ArcForge, also while it is in front. macOS asks the
/// user before the first one, and this waits for the answer for half a
/// minute, or until `stopped`. Call it off the main thread.
pub fn notify(title: &str, body: &str, stopped: &dyn Fn() -> bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::notify(title, body, stopped)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (title, body, stopped);
        Err("Notification Center is only on macOS".into())
    }
}

/// Intent from an actual AppKit menu, toolbar control, or search field.
/// Colors in sRGB, resolved against the owning AppKit window's appearance.
pub struct WorkspaceColors {
    pub list_text: [u8; 4],
    pub selected_background: [u8; 4],
    pub selected_text: [u8; 4],
    pub disclosure: [u8; 4],
    pub separator: [u8; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FilenameReviewAction {
    Scope(usize),
    Encoding(usize),
    Recovery(bool),
    Remember(bool),
    Reset,
    Forget,
    Apply,
    Cancel,
}

pub type ReviewPath = dyn Fn(usize, bool) -> Option<String>;
pub type ReviewDetail = dyn Fn(usize) -> Option<String>;

pub struct FilenameReviewRows {
    pub identity: usize,
    pub count: usize,
    pub path: Box<ReviewPath>,
    pub detail: Box<ReviewDetail>,
}

pub struct FilenameReviewForm<'a> {
    pub conversion: bool,
    pub scopes: &'a [String],
    pub scope: usize,
    pub encodings: &'a [String],
    pub encoding: usize,
    pub recovery: bool,
    pub can_recover: bool,
    pub remember: bool,
    pub can_remember: bool,
    pub can_forget: bool,
    pub applying: bool,
    pub can_apply: bool,
    pub summary: &'a str,
    pub rows: Option<FilenameReviewRows>,
}

/// Selector values are interpreted by the host that supplied the form.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExtractionFormAction {
    EditFilter,
    RemoveFilter,
    FilterChoice(usize),
    Include(String),
    Exclude(String),
    ApplyFilter,
    EditAfter,
    RevealAfter(bool),
    NotifyAfter(bool),
    ProgramsAfter(bool),
    ApplyAfter,
    Options(bool),
    ScopeAll(bool),
    NewFolder(bool),
    FolderName(String),
    Flatten(bool),
    SkipEmptyFolders(bool),
    KeepDownloadMark(bool),
    ShowLimits(bool),
    ConflictChoice { slot: usize, choice: usize },
    ChooseParent,
    ShowAll,
    Continue,
    Cancel,
}

pub struct ExtractionPolicyControl<'a> {
    pub slot: usize,
    pub title: &'a str,
    pub choices: &'a [&'a str],
    pub selected: usize,
}

pub struct ExtractionFilter<'a> {
    pub names: &'a [String],
    pub selected: usize,
    pub include: &'a str,
    pub exclude: &'a str,
}

pub struct ExtractionAfter {
    pub reveal: bool,
    pub notify: bool,
    pub programs: Option<bool>,
}

pub struct ExtractionForm<'a> {
    pub can_choose_after: bool,
    pub after: Option<ExtractionAfter>,
    pub filter_active: bool,
    pub can_filter: bool,
    pub filter: Option<ExtractionFilter<'a>>,
    pub expanded: bool,
    pub serial: u64,
    pub title: &'a str,
    pub parent: &'a str,
    pub parent_name: &'a str,
    pub all: bool,
    pub selected: usize,
    pub total: usize,
    pub new_folder: bool,
    pub folder_name: &'a str,
    pub flatten: bool,
    pub skip_empty_folders: bool,
    pub keep_download_mark: bool,
    pub show_limits: bool,
    pub policies: &'a [ExtractionPolicyControl<'a>],
    pub note: &'a str,
    pub folder_error: Option<&'a str>,
    pub limits: &'a str,
    pub action: &'a str,
    pub can_continue: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractionConflictChoice {
    Replace,
    KeepNewer,
    KeepBoth,
    Skip,
    Merge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractionConflictIntent {
    Choose {
        row: usize,
        choice: ExtractionConflictChoice,
    },
    ApplyToAll(ExtractionConflictChoice),
    Back,
    Cancel,
    Continue,
}

pub struct ExtractionConflictRow {
    pub path: String,
    /// Why the item needs a choice.
    pub reason: &'static str,
    pub allowed: Vec<ExtractionConflictChoice>,
    pub choice: Option<ExtractionConflictChoice>,
}

pub struct ExtractionConflictRows {
    pub serial: u64,
    pub revision: u64,
    pub count: usize,
    pub row: Box<dyn Fn(usize) -> Option<ExtractionConflictRow>>,
}

pub struct ExtractionConflictForm<'a> {
    pub heading: &'a str,
    pub destination: &'a str,
    pub summary: &'a str,
    pub notice: &'a str,
    pub chosen: &'a str,
    pub action: &'a str,
    pub can_continue: bool,
    pub bulk: [bool; 3],
    pub rows: ExtractionConflictRows,
}

pub struct ExtractionProgressForm<'a> {
    pub serial: u64,
    pub heading: &'a str,
    pub destination: &'a str,
    pub phase: &'a str,
    pub fraction: Option<u16>,
    pub counts: Option<&'a str>,
    pub item: Option<&'a str>,
    pub notice: &'a str,
    pub can_cancel: bool,
    pub can_background: bool,
}

/// The archive list's columns in the workspace's order, as View > Sort By
/// and View > Columns list them. The Name column cannot be hidden.
pub const ARCHIVE_COLUMNS: [&str; 14] = [
    "Name",
    "Modified",
    "Size",
    "Kind",
    "Packed",
    "Ratio",
    "Attributes",
    "Path",
    "CRC-32",
    "Comment",
    "Index",
    "Status",
    "Total Size",
    "Method",
];

/// An AppKit control that the shell places over the workspace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceControl {
    FilesSearch,
    FilesRefresh,
    ArchivePath,
    InspectorTabs,
    InspectorPreview,
    InspectorHexCopy,
    InspectorMetadata,
    InspectorEncoding,
    OpenArchive,
    NewArchive,
    /// The button AppKit adds to a toolbar with hidden buttons. It is in the
    /// title bar and not over the workspace.
    ToolbarOverflow,
}

/// What a folder's submenu offers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FolderItem {
    Show,
    Eject,
    /// Give the programs that wait for its slowest file an error.
    StopRead,
}

/// An archive that is open as a folder in Finder.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpenFolder {
    pub id: u64,
    pub title: String,
    /// A file that a program has waited for long.
    pub waits_for: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    PortableCleanup,
    /// Window > Activity: the log of archive operations (#147).
    ShowActivity,
    NewArchive,
    OpenArchive,
    OpenByPath,
    OpenRecentArchive(std::path::PathBuf),
    RemoveRecentArchive(std::path::PathBuf),
    ClearRecentArchives,
    ConvertArchive,
    /// File > Open As…: open the archive file another way (#53).
    OpenAs,
    /// File > Open as Folder in Finder (#906).
    OpenAsFolder,
    /// File > Archive Folders: what to do with the folder with this ID.
    ArchiveFolder(u64, FolderItem),
    /// Archive > Set Password…: a new password for the open archive's files,
    /// or none (#77).
    ArchivePassword,
    /// Archive > Forget Remembered Password (#49).
    ForgetRememberedPassword,
    /// Archive > Forget All Remembered Passwords… (#49).
    ForgetAllRememberedPasswords,
    OpenPathAnswered {
        draft: String,
        accepted: bool,
    },
    OpenSettings,
    /// ArcForge > ArcForge Pro and Ultimate…, in an app with a store (#1161).
    ShowLevels,
    ZipWriteLimits,
    /// Archive > macOS Metadata in Archives… (#494).
    MacMetadata,
    CloseArchive,
    CloseWindow,
    NewWindow,
    QuitApplication,
    DeleteSelected,
    RenameSelected,
    NewFolder,
    AddFiles,
    AddFolder,
    UpdateFiles,
    UpdateFolder,
    FreshenFiles,
    FreshenFolder,
    SynchronizeFolder,
    Undo,
    Redo,
    Save,
    SaveAs,
    /// Open the current archive from disk again.
    ReopenArchive,
    FilenameEncoding,
    FilenameReview(FilenameReviewAction),
    ExtractionForm {
        serial: u64,
        action: ExtractionFormAction,
    },
    CancelExtractionProgress(u64),
    BackgroundExtractionProgress(u64),
    ExtractionConflict {
        serial: u64,
        intent: ExtractionConflictIntent,
    },
    ConvertFilenamesToUtf8,
    ExportArchiveCsv,
    ExportViewCsv,
    ExportSelectionCsv,
    ExportArchiveText,
    ExportViewText,
    ExportSelectionText,
    /// Archive > Export as EML…: the selected messages of an Outlook file.
    ExportMessages,
    ExtractAll,
    ExtractSelected,
    /// File > New Archive with Preset: a saved preset by its position in
    /// `State::create_presets`, or none of them.
    NewArchiveWith(Option<usize>),
    /// Extract with Preset, by its position in `State::extract_presets`.
    ExtractWith(Option<usize>),
    /// Edit Presets…: Settings at the saved presets.
    EditPresets,
    TestArchive,
    /// Archive > Repair Archive: a repaired copy of the open RAR.
    RepairArchive,
    /// Archive > Rebuild Volumes: rebuild the open RAR set's volumes from its
    /// recovery volumes.
    RebuildVolumes,
    PreviewSelected,
    ViewOutline,
    ViewFlat,
    ViewColumns,
    ViewIcons,
    ViewFlatList,
    OpenPreviewWindow,
    CopyInspectorHex,
    ToggleInspectorMetadata,
    BrowseImagesFullScreen,
    OpenPdfInQuickLook,
    SelectAllPreview,
    CopyPreview,
    ToggleLargeListIcons,
    ToggleFoldersFirst,
    /// View > Sort By: an index into [`ARCHIVE_COLUMNS`], or `None` for
    /// the archive's own order.
    SortBy(Option<u8>),
    SortDescending(bool),
    /// View > Columns: an index into [`ARCHIVE_COLUMNS`].
    ToggleColumn(u8),
    ToggleAutoSizeColumns,
    OpenArchivePathLevel(usize),
    ToggleStagedChanges,
    /// File > Direct Mode (#102).
    ToggleDirectMode,
    /// File > Collect Copied Files (#103).
    ToggleCollectMode,
    /// File > New Archive from Collection…, and the window's Create
    /// Archive… button while it collects.
    NewArchiveFromCollection,
    /// File > Clear Collection.
    ClearCollection,
    GoBack,
    GoForward,
    OpenSelectedFolder,
    GoToEnclosingFolder,
    /// A horizontal AppKit swipe, or a device button mapped to one.
    SwipeHistory {
        back: bool,
    },
    ToggleFavorites,
    ToggleInspector,
    /// Ask the document owner to recheck the saved archive on a worker.
    ShareArchive,
    SelectInspectorTab(u8),
    FocusSearch,
    FocusFilesSearch,
    FocusPreviousPane,
    FocusNextPane,
    SearchQuery(String),
    FilesSearchQuery(String),
    /// Escape, Tab or Shift-Tab left the toolbar's search field.
    LeaveSearch,
    /// Tab (`forward`) or Shift-Tab left an AppKit control over the workspace.
    LeaveControl {
        control: WorkspaceControl,
        forward: bool,
    },
    RefreshSelectedPlace,
    SelectAll,
    ClearSelection,
    /// Edit > Select by Filter….
    SelectByFilter,
    Cut,
    Copy,
    Paste,
    CancelOperation,
    /// The item chosen in the menu from `NativeShell::show_context_menu`, by
    /// its index, or None when the menu was dismissed.
    ContextMenuChoice(Option<usize>),
    /// View > Appearance.
    Appearance(Appearance),
    /// View > Show Hidden Files (Shift-Command-Period, as in Finder and
    /// the Open panel).
    ToggleHiddenFiles,
    /// An item of the Help menu.
    Help(HelpItem),
    /// Move the archive file: the toolbar's Move menu, File > Rename… and
    /// File > Move To….
    MoveArchive(MoveItem),
    /// Edit Places… in the Move menu: the folders it lists.
    EditPlaces,
}

impl Command {
    /// Whether the command shows its work in the archive window. The menu bar
    /// can send any command while that window is in the Dock; these bring the
    /// window back. A window that closes comes back only to ask. The controls
    /// of the archive window and of its preview window can send theirs just
    /// before they are covered, and must not take the screen back.
    #[must_use]
    pub fn needs_window(&self) -> bool {
        !matches!(
            self,
            Self::QuitApplication
                | Self::CloseWindow
                | Self::NewWindow
                | Self::OpenSettings
                | Self::ShowLevels
                | Self::EditPresets
                | Self::EditPlaces
                | Self::ShowActivity
                | Self::Appearance(_)
                | Self::Help(_)
                | Self::ArchiveFolder(_, FolderItem::Show | FolderItem::StopRead)
                | Self::SelectAllPreview
                | Self::CopyPreview
                | Self::OpenPdfInQuickLook
                | Self::ContextMenuChoice(_)
                | Self::SearchQuery(_)
                | Self::FilesSearchQuery(_)
                | Self::LeaveSearch
                | Self::LeaveControl { .. }
                | Self::SwipeHistory { .. }
        )
    }
}

/// What the edition of the app has. The shell has no menu item or toolbar button for
/// a command that is left out, and `NativeShell::update_offers` follows a change.
#[derive(Clone, Copy)]
pub struct Edition<'a> {
    /// Initial label for About ArcForge. Omit for the plain system panel.
    pub name: Option<&'a str>,
    /// The application's name, which the menus use: About, Hide, Quit and
    /// Help.
    pub application: &'a str,
    /// Only direct-download bundles may install a link outside the app.
    pub command_line_tool: bool,
    /// Only direct-download bundles carry the Spotlight importer, which the
    /// user installs in `~/Library/Spotlight` from the ArcForge menu.
    pub spotlight_importer: bool,
    pub offers: &'a dyn Fn(&Command) -> bool,
}

impl Default for Edition<'_> {
    fn default() -> Self {
        Self {
            name: None,
            application: "ArcForge",
            command_line_tool: true,
            spotlight_importer: true,
            offers: &|_| true,
        }
    }
}

/// An item of the Help menu, which AppKit gives its search field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HelpItem {
    /// ArcForge Help (Command-?).
    Documentation,
    ReleaseNotes,
    Notices,
    ReportIssue,
    CopyDiagnostics,
    DesktopSetup,
    RevealSettings,
    /// In the editions of the Mac App Store.
    PrivacyPolicy,
    /// Create Archives with ArcForge, in an edition that creates none.
    CreatingArchives,
}

/// Where the toolbar's Move menu and the File menu move the archive file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoveItem {
    Trash,
    Documents,
    Desktop,
    Downloads,
    /// A folder the user added, by its position in `State::move_places`.
    Added(usize),
    /// Other Folder… and File > Move To….
    OtherFolder,
    /// File > Rename….
    Rename,
}

/// The macOS version, such as "macOS 26.1", from the system's version
/// file.
pub fn system_name() -> String {
    use std::io::Read;
    let mut text = String::new();
    let read = std::fs::File::open("/System/Library/CoreServices/SystemVersion.plist")
        .and_then(|file| file.take(64 * 1024).read_to_string(&mut text));
    let version = read.ok().and_then(|_| {
        let key = text.find("<key>ProductVersion</key>")?;
        let rest = &text[key..];
        let start = rest.find("<string>")? + "<string>".len();
        let end = rest[start..].find("</string>")?;
        Some(rest[start..start + end].trim().to_owned())
    });
    match version {
        Some(version) if !version.is_empty() => format!("macOS {version}"),
        _ => "macOS".to_owned(),
    }
}

/// Follow the system appearance, or stay light or dark.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// A line of a context menu that AppKit shows.
///
/// A choice is reported by the line's position when the menu is walked in
/// order, a submenu's lines right after the submenu itself, with every
/// line counted, separators included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuItem {
    /// Context menus carry no key equivalents: the menu bar lists the
    /// shortcuts, as the Human Interface Guidelines ask.
    Item {
        title: String,
        enabled: bool,
        checked: bool,
        application_icon: Option<std::path::PathBuf>,
    },
    /// A submenu, as Finder's Open With is.
    Submenu {
        title: String,
        enabled: bool,
        items: Vec<MenuItem>,
    },
    Separator,
}

/// Presentation state obtained from the workspace, never inferred by AppKit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ArchiveView {
    #[default]
    Outline,
    List,
    Columns,
    Icons,
    FlatList,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct State {
    pub title: String,
    /// The current distribution and level, including changes while editing.
    pub about_edition: Option<&'static str>,
    /// Where an archive inside another is, such as "in outer.zip › docs";
    /// empty for a file (#54).
    pub subtitle: String,
    pub dirty: bool,
    pub can_share_archive: bool,
    pub can_delete: bool,
    pub can_rename: bool,
    pub can_new_folder: bool,
    pub can_add: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Save over the opened archive without a panel.
    pub can_save: bool,
    pub can_save_as: bool,
    pub can_convert_archive: bool,
    /// Reopen the current archive from disk (asks before discarding edits).
    pub can_reopen: bool,
    /// The archive file can be read another way, and nothing is staged.
    pub can_open_as: bool,
    /// The open archive's provider changes the password of its files.
    pub can_change_password: bool,
    /// The keychain holds a password ArcForge may remember for the open
    /// archive, and one archive is open.
    pub can_forget_password: bool,
    /// A keychain store is installed.
    pub can_forget_all_passwords: bool,
    pub can_filename_encoding: bool,
    pub can_cleanup: bool,
    pub can_convert_filenames: bool,
    pub can_export_listing: bool,
    pub can_export_listing_selection: bool,
    pub can_export_messages: bool,
    pub can_open: bool,
    pub can_open_by_path: bool,
    pub recent_archives: Vec<(std::path::PathBuf, String)>,
    pub can_open_as_folder: bool,
    /// Why this edition or this Mac has no archive folders.
    pub no_folders: Option<&'static str>,
    pub archive_folders: Vec<OpenFolder>,
    /// No other task blocks the commands of the open folders.
    pub can_use_folders: bool,
    pub can_choose_write_limits: bool,
    pub can_choose_mac_metadata: bool,
    pub can_close: bool,
    pub can_extract_all: bool,
    pub can_extract_selected: bool,
    pub can_test: bool,
    pub can_repair: bool,
    pub can_rebuild_volumes: bool,
    pub can_preview: bool,
    pub can_browse_images: bool,
    /// Whether the preview command can open the selected file.
    pub can_quick_look: bool,
    pub use_system_viewer_for_previews: bool,
    pub can_select_all: bool,
    pub can_clear_selection: bool,
    pub can_select_by_filter: bool,
    pub can_cancel: bool,
    pub can_search: bool,
    pub can_search_files: bool,
    pub can_refresh_files: bool,
    pub can_cycle_panes: bool,
    pub can_change_view: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub can_open_selected_folder: bool,
    pub can_go_to_enclosing_folder: bool,
    pub favorites_visible: bool,
    pub inspector_visible: bool,
    pub window_width: u16,
    pub favorites_width: u16,
    pub favorites_fraction_per_mille: u16,
    pub inspector_width: u16,
    pub inspector_fraction_per_mille: u16,
    pub inspector_in_titlebar: bool,
    pub inspector_has_archive: bool,
    /// Selected native Inspector segment: overview, information, or Hex.
    pub inspector_tab: u8,
    pub archive_view: ArchiveView,
    pub large_list_icons: bool,
    pub can_change_folder_order: bool,
    pub folders_first: bool,
    /// The sorted column, an index into [`ARCHIVE_COLUMNS`], and whether
    /// it is descending; `None` keeps the archive order.
    pub sort: Option<(u8, bool)>,
    /// The shown columns, bit `n` for `ARCHIVE_COLUMNS[n]`.
    pub column_mask: u16,
    pub auto_size_columns: bool,
    pub can_show_changes: bool,
    pub showing_changes: bool,
    pub can_toggle_direct_mode: bool,
    /// Direct Mode is on: File > Direct Mode is checked and its toolbar
    /// segment selected.
    pub direct_mode: bool,
    pub can_toggle_collect: bool,
    /// Collect Mode is on: File > Collect Copied Files is checked, its
    /// toolbar segment selected, and the window's second button creates the
    /// archive of the collection.
    pub collecting: bool,
    pub can_create_from_collection: bool,
    pub can_clear_collection: bool,
    pub search_query: String,
    pub appearance: Appearance,
    pub hidden_files_visible: bool,
    /// Help > Show Settings File in Finder has a file manager and a
    /// settings path to show.
    pub can_reveal_settings: bool,
    /// The archive file can be moved or renamed.
    pub can_move_archive: bool,
    pub can_trash_archive: bool,
    /// The folders the user added, with whether each is there.
    pub move_places: Vec<(String, bool)>,
    /// The saved presets for a new archive and for an extraction.
    pub create_presets: PresetTitles,
    pub extract_presets: PresetTitles,
}

/// The presets a menu lists for one operation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PresetTitles {
    pub titles: Vec<String>,
    /// One of them is the default, so the menu also offers none.
    pub has_default: bool,
}

/// The window's subtitle under its title: "Edited" while changes are
/// unsaved, as document apps show it next to the dot in the close button,
/// and otherwise where an archive inside another is.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn window_subtitle(state: &State) -> &str {
    if state.dirty {
        "Edited"
    } else {
        &state.subtitle
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            title: "ArcForge".into(),
            about_edition: None,
            subtitle: String::new(),
            dirty: false,
            can_share_archive: false,
            can_delete: false,
            can_rename: false,
            can_new_folder: false,
            can_add: false,
            can_undo: false,
            can_redo: false,
            can_save: false,
            can_save_as: false,
            can_convert_archive: false,
            can_reopen: false,
            can_open_as: false,
            can_change_password: false,
            can_forget_password: false,
            can_forget_all_passwords: false,
            can_filename_encoding: false,
            can_cleanup: false,
            can_convert_filenames: false,
            can_export_listing: false,
            can_export_listing_selection: false,
            can_export_messages: false,
            can_open: true,
            can_open_by_path: true,
            recent_archives: Vec::new(),
            can_open_as_folder: false,
            no_folders: None,
            archive_folders: Vec::new(),
            can_use_folders: false,
            can_choose_write_limits: true,
            can_choose_mac_metadata: true,
            can_close: false,
            can_extract_all: false,
            can_extract_selected: false,
            can_test: false,
            can_repair: false,
            can_rebuild_volumes: false,
            can_preview: false,
            can_browse_images: false,
            can_quick_look: false,
            use_system_viewer_for_previews: true,
            can_select_all: false,
            can_clear_selection: false,
            can_select_by_filter: false,
            can_cancel: false,
            can_search: false,
            can_search_files: true,
            can_refresh_files: false,
            can_cycle_panes: false,
            can_change_view: false,
            can_go_back: false,
            can_go_forward: false,
            can_open_selected_folder: false,
            can_go_to_enclosing_folder: false,
            favorites_visible: true,
            inspector_visible: true,
            window_width: 0,
            favorites_width: 0,
            favorites_fraction_per_mille: 0,
            inspector_width: 0,
            inspector_fraction_per_mille: 0,
            inspector_in_titlebar: true,
            inspector_has_archive: false,
            inspector_tab: 0,
            archive_view: ArchiveView::Outline,
            large_list_icons: false,
            can_change_folder_order: false,
            folders_first: false,
            sort: None,
            column_mask: 1,
            auto_size_columns: true,
            can_show_changes: false,
            showing_changes: false,
            can_toggle_direct_mode: false,
            direct_mode: false,
            can_toggle_collect: false,
            collecting: false,
            can_create_from_collection: false,
            can_clear_collection: false,
            search_query: String::new(),
            appearance: Appearance::System,
            hidden_files_visible: false,
            can_reveal_settings: false,
            can_move_archive: false,
            can_trash_archive: false,
            move_places: Vec::new(),
            create_presets: PresetTitles::default(),
            extract_presets: PresetTitles::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachError {
    NotMainThread,
    UnsupportedSystem,
    UnavailableWindowHandle,
    NotAppKitWindow,
    WindowNotFound,
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NotMainThread => "native shell must attach on the macOS main thread",
            Self::UnsupportedSystem => "the unified native shell requires macOS 11 or newer",
            Self::UnavailableWindowHandle => "the desktop window handle is not available",
            Self::NotAppKitWindow => "the desktop handle is not an AppKit view",
            Self::WindowNotFound => "the AppKit window containing the desktop view was not found",
        })
    }
}

impl std::error::Error for AttachError {}

/// Identity of an alert sheet (not a file panel) attached to this shell's
/// exact window.
#[cfg(feature = "native-capture")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AlertSheetInfo {
    pub window_id: u32,
    pub parent_window_id: u32,
    /// The title of the sheet's default button, if it has one.
    pub default_button: Option<String>,
}

/// Identity of a filesystem sheet attached to this shell's exact window.
#[cfg(feature = "native-capture")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilePanelInfo {
    pub window_id: u32,
    pub parent_window_id: u32,
    pub is_open: bool,
    /// The types of a save panel's Format pop-up, without separators,
    /// and the selected one; empty for a panel without the pop-up.
    pub formats: Vec<String>,
    pub selected_format: Option<String>,
}

#[cfg(test)]
mod save_panel_tests {
    use super::name_for_type;

    #[test]
    fn the_format_pop_up_replaces_the_longest_known_suffix() {
        let types = ["zip", "tar", "tar.gz", "gz"];
        let change = |name, previous, chosen| name_for_type(name, &types, None, previous, chosen);
        assert_eq!(change("Notes.zip", 0, 2), "Notes.tar.gz");
        assert_eq!(change("Notes.TAR.GZ", 2, 0), "Notes.zip");
        assert_eq!(change("Notes.tar.gz", 2, 1), "Notes.tar");
        assert_eq!(change("notes.txt", 0, 3), "notes.txt.gz");
        assert_eq!(change("Notes.ZIP", 1, 0), "Notes.ZIP");
        assert_eq!(change("Notes", 0, 9), "Notes");
        // The input's own name keeps its suffix before a gzip file's, and
        // stays the stem when the type changes again.
        let notes_tar = |name, previous, chosen| {
            name_for_type(name, &types, Some("Notes.tar"), previous, chosen)
        };
        assert_eq!(notes_tar("Notes.tar.zip", 0, 3), "Notes.tar.gz");
        assert_eq!(notes_tar("Notes.tar.gz", 3, 2), "Notes.tar.tar.gz");
        assert_eq!(notes_tar("Notes.tar.tar.gz", 2, 3), "Notes.tar.gz");
    }

    /// From TAR with gzip to a gzip file, the pop-up left notes.txt.tar.gz,
    /// and a gzip stream was written under the TAR's suffix (#549).
    #[test]
    fn a_gzip_file_never_keeps_the_tar_suffix() {
        let types = ["zip", "7z", "rar", "tar", "tar.gz", "tar.xz", "gz", "xz"];
        let change = |name, previous, chosen| {
            name_for_type(name, &types, Some("notes.txt"), previous, chosen)
        };
        let tar_gz = change("notes.txt.zip", 0, 4);
        assert_eq!(tar_gz, "notes.txt.tar.gz");
        assert_eq!(change(&tar_gz, 4, 6), "notes.txt.gz");
        assert_eq!(change("notes.txt.tar.xz", 5, 7), "notes.txt.xz");
        // Without the input's name, as a typed Backup.tar.gz.
        assert_eq!(
            name_for_type("Backup.tar.gz", &types, None, 4, 6),
            "Backup.gz"
        );
    }
}

#[cfg(test)]
mod subtitle_tests {
    use super::{State, window_subtitle};

    /// An archive inside another says where it is under its name, and an
    /// edited document says so instead (#54).
    #[test]
    fn the_subtitle_names_the_enclosing_archive_unless_edits_are_unsaved() {
        let mut state = State::default();
        assert_eq!(window_subtitle(&state), "");
        state.subtitle = "in outer.zip › docs".into();
        assert_eq!(window_subtitle(&state), "in outer.zip › docs");
        state.dirty = true;
        assert_eq!(window_subtitle(&state), "Edited");
    }
}

#[cfg(test)]
mod alert_tests {
    use super::{
        AlertButton, DETAILS_GAP, DETAILS_ROW, alert_answer, alert_buttons, destructive_button,
        details_frame, details_text_height,
    };
    use AlertButton::{Action, Dismiss};

    /// NSAlertFirstButtonReturn.
    const FIRST: isize = 1000;

    #[test]
    fn the_first_action_is_the_default_and_cancel_sits_next_to_it() {
        // Save, Cancel, Don't Save, as rfd laid out the document alert.
        assert_eq!(alert_buttons(2, false), [Action(0), Dismiss, Action(1)]);
        // Scan for Entries, Cancel, Open in Default App, Show in Finder.
        assert_eq!(
            alert_buttons(3, false),
            [Action(0), Dismiss, Action(1), Action(2)]
        );
        assert_eq!(alert_buttons(1, false), [Action(0), Dismiss]);
        // Nothing but Cancel.
        assert_eq!(alert_buttons(0, false), [Dismiss]);
    }

    /// Details are closed at first, and open over text that grows with
    /// them from three to ten lines and then scrolls (#504).
    #[test]
    fn details_open_below_their_row_and_scroll_when_long() {
        let short = details_text_height("not a ZIP archive");
        assert_eq!(short, details_text_height("a\nb\nc"));
        let wrapped = details_text_height(&"x".repeat(46 * 5));
        assert!(wrapped > short, "a long line wraps");
        let long = details_text_height(&"line\n".repeat(400));
        assert_eq!(long, details_text_height(&"line\n".repeat(10)));
        assert!(long > wrapped);
        assert_eq!(details_frame(false, long), (DETAILS_ROW, 0.0));
        assert_eq!(
            details_frame(true, long),
            (DETAILS_ROW + DETAILS_GAP + long, DETAILS_GAP + long)
        );
    }

    #[test]
    fn the_destructive_action_marks_its_own_button_wherever_it_sits() {
        // Recover…, Cancel, Discard: Discard is the third button added.
        let recovery = alert_buttons(2, false);
        assert_eq!(destructive_button(&recovery, Some(1)), Some(2));
        // Cancel, Delete: Cancel takes Return and Delete follows it.
        let delete = alert_buttons(1, true);
        assert_eq!(destructive_button(&delete, Some(0)), Some(1));
        // Discard and Revert with Cancel first, an action that has no
        // button, and none at all.
        assert_eq!(
            destructive_button(&alert_buttons(1, true), Some(0)),
            Some(1)
        );
        assert_eq!(destructive_button(&recovery, Some(5)), None);
        assert_eq!(destructive_button(&recovery, None), None);
    }

    #[test]
    fn a_default_cancel_or_ok_comes_first_and_the_actions_keep_their_order() {
        // Replace File loses the file, so Cancel takes Return (#434).
        assert_eq!(alert_buttons(1, true), [Dismiss, Action(0)]);
        // A report: OK, Select Damaged Entries.
        assert_eq!(alert_buttons(2, true), [Dismiss, Action(0), Action(1)]);
        assert_eq!(alert_buttons(0, true), [Dismiss]);
    }

    #[test]
    fn responses_map_back_to_the_callers_actions() {
        let save = alert_buttons(2, false);
        assert_eq!(alert_answer(&save, FIRST), Some(0));
        assert_eq!(alert_answer(&save, FIRST + 1), None);
        assert_eq!(alert_answer(&save, FIRST + 2), Some(1));
        let replace = alert_buttons(1, true);
        assert_eq!(alert_answer(&replace, FIRST), None);
        assert_eq!(alert_answer(&replace, FIRST + 1), Some(0));
        let report = alert_buttons(2, true);
        assert_eq!(alert_answer(&report, FIRST + 2), Some(1));
        // A button that does not exist, NSModalResponseCancel (0),
        // NSModalResponseAbort (-1001) and NSModalResponseStop (-1000)
        // dismiss the alert.
        for response in [FIRST + 3, 0, -1001, -1000, isize::MIN, isize::MAX] {
            assert_eq!(alert_answer(&save, response), None, "{response}");
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_folder_around_the_one_asked_for_answers_too() {
        use std::path::Path;
        let asked = Path::new("/Users/Someone/Downloads/a.zip");
        for (chosen, right) in [
            ("/Users/Someone/Downloads/a.zip", true),
            ("/Users/Someone/Downloads", true),
            ("/", true),
            ("/Users/Someone/Downloads/b.zip", false),
            ("/Users/Someone/Down", false),
            ("/Users/Someone/Downloads/a.zip/inner", false),
        ] {
            assert_eq!(
                permits_access_choice(Path::new(chosen), asked, false),
                right,
                "{chosen}"
            );
        }
        let place = tempfile::tempdir().unwrap();
        std::fs::create_dir(place.path().join("real")).unwrap();
        std::os::unix::fs::symlink("real", place.path().join("link")).unwrap();
        assert!(permits_access_choice(
            &place.path().join("real"),
            &place.path().join("link"),
            false,
        ));
        assert!(!is_hidden(asked));
        assert!(is_hidden(Path::new("/Users/Someone/.cache/a.zip")));
    }

    #[test]
    fn permission_to_replace_an_archive_must_choose_the_file() {
        let place = tempfile::tempdir().unwrap();
        let archive = place.path().join("Archive.zip");
        let alias = place.path().join("Alias.zip");
        let other = place.path().join("Other.zip");
        std::fs::write(&archive, b"archive").unwrap();
        std::fs::write(&other, b"other").unwrap();
        std::os::unix::fs::symlink(&archive, &alias).unwrap();
        assert!(permits_access_choice(&archive, &archive, true));
        assert!(permits_access_choice(&alias, &archive, true));
        assert!(!permits_access_choice(&other, &archive, true));
        assert!(!permits_access_choice(place.path(), &archive, true));
        assert!(!permits_access_choice(place.path(), place.path(), true));
    }

    #[test]
    fn search_joins_the_inspector_then_returns_to_standalone_width() {
        let mut state = State {
            window_width: 1_200,
            inspector_width: 380,
            inspector_fraction_per_mille: 1_000,
            ..State::default()
        };
        assert_eq!(macos::search_field_width(&state), 308.0);
        state.inspector_width = 0;
        state.inspector_fraction_per_mille = 0;
        assert_eq!(macos::search_field_width(&state), 216.0);
        state.inspector_width = 190;
        state.inspector_fraction_per_mille = 500;
        assert_eq!(macos::search_field_width(&state), 178.0);
        state.inspector_in_titlebar = false;
        state.inspector_width = 380;
        state.inspector_fraction_per_mille = 1_000;
        assert_eq!(macos::search_field_width(&state), 216.0);
    }

    #[test]
    fn escape_and_command_period_cancel_a_sheet_whose_cancel_takes_return() {
        use objc2_app_kit::NSEventModifierFlags as Flags;
        for (characters, modifiers) in [
            ("\u{1b}", Flags::empty()),
            ("\u{1b}", Flags::CapsLock),
            ("\u{1b}", Flags::Function),
            (".", Flags::Command),
            (".", Flags::Command | Flags::CapsLock),
        ] {
            assert!(
                macos::cancels_dialog(characters, modifiers),
                "{characters:?} {modifiers:?}"
            );
        }
        for (characters, modifiers) in [
            ("\r", Flags::empty()),
            ("\u{1b}", Flags::Option),
            ("\u{1b}", Flags::Command),
            (".", Flags::empty()),
            (".", Flags::Command | Flags::Shift),
            ("w", Flags::Command),
        ] {
            assert!(
                !macos::cancels_dialog(characters, modifiers),
                "{characters:?} {modifiers:?}"
            );
        }
    }

    #[test]
    fn launch_services_lists_textedit_for_text_from_a_worker_thread() {
        let applications = std::thread::spawn(|| applications_for("notes.txt"))
            .join()
            .unwrap()
            .expect("a list on macOS 12 and later");
        assert!(
            applications
                .iter()
                .any(|application| application.path.ends_with("TextEdit.app")
                    && application.name == "TextEdit"),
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
        // Launch Services can recognize a basename without an extension.
        assert!(applications_for("Makefile").is_ok());
    }

    #[test]
    fn password_reply_debug_never_shows_the_typed_text() {
        let reply = PasswordReply::Typed {
            password: "sentinel-macos-password".into(),
            confirmation: Some("sentinel-macos-password".into()),
            remember: true,
        };
        let debug = format!("{reply:?}");
        assert!(!debug.contains("sentinel"), "{debug}");
        assert!(debug.contains("remember: true"), "{debug}");
        assert_eq!(format!("{:?}", PasswordReply::Cancel), "Cancel");
    }

    #[test]
    fn the_bundle_is_the_folder_named_app_above_the_program() {
        let bundle = |path: &str| {
            super::bundle_of(std::path::Path::new(path))
                .map(|found| found.to_string_lossy().into_owned())
        };
        assert_eq!(
            bundle("/Applications/ArcForge.app/Contents/MacOS/arcforge").as_deref(),
            Some("/Applications/ArcForge.app")
        );
        assert_eq!(bundle("/usr/local/bin/arcforge"), None);
    }

    #[test]
    fn an_alert_off_the_main_thread_fails_without_answering() {
        let outcome = std::thread::spawn(|| {
            let answered = std::rc::Rc::new(std::cell::Cell::new(false));
            let flag = answered.clone();
            let alert = Alert {
                question: "Do you want to save the changes?",
                detail: "",
                details: None,
                actions: &["Save", "Don't Save"],
                dismiss: "Cancel",
                dismiss_is_default: false,
                warning: false,
                destructive: None,
                appearance: Appearance::System,
                close_requested: None,
            };
            // Neither a window nor an application alert: the main-thread
            // check comes first.
            let result = show_alert(None, alert, move |_| flag.set(true));
            (result, answered.get())
        })
        .join()
        .unwrap();
        assert!(outcome.0.is_err());
        assert!(!outcome.1, "an error must not also answer");
    }

    #[test]
    fn password_sheet_off_the_main_thread_fails_without_answering() {
        let outcome = std::thread::spawn(|| {
            let answered = std::rc::Rc::new(std::cell::Cell::new(false));
            let flag = answered.clone();
            // The handle is never read: the main-thread check comes first.
            let parent = raw_window_handle::RawWindowHandle::AppKit(
                raw_window_handle::AppKitWindowHandle::new(std::ptr::NonNull::dangling()),
            );
            let prompt = PasswordPrompt {
                heading: "Enter the password",
                detail: "",
                field: "Password",
                confirm: None,
                accept: "OK",
                cancel: "Cancel",
                retry: false,
                close_requested: None,
                remember: Some(("Remember this password in my keychain", false)),
                new_password: None,
            };
            let result = ask_password(parent, prompt, move |_| flag.set(true));
            (result, answered.get())
        })
        .join()
        .unwrap();
        assert!(outcome.0.is_err());
        assert!(!outcome.1, "an error must not also answer");
    }
}
