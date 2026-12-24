//! Open With (#163): the applications the platform offers for a file's
//! type, and its own chooser for any other.
//!
//! The desktop shell supplies the platform's lists through
//! [`Applications`]. A worker caches lists by file type and native icon size.
//! A menu built before its list arrives shows that it is still looking.
//! The chosen application receives the same temporary copy as Open in
//! Default App, with the same download mark.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, mpsc};
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use arcforge_core::archive::{CancellationToken, EntryId};

use super::new_archive::platform_case;
use super::row_menu::{MenuCommand, MenuEntry};
use super::{AlertParent, PickerRepaint};

/// An application the platform offers for a type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Application {
    /// How the platform finds the application again: an app bundle path on
    /// macOS, the handler's name on Windows, a desktop file on Linux.
    pub id: String,
    /// The name the platform shows for it.
    pub name: String,
    /// The platform's default application for the type.
    pub default: bool,
    #[cfg(windows)]
    pub windows_icon: Option<std::sync::Arc<[u8]>>,
}

/// The result of the platform's application chooser.
pub enum ChooserOutcome {
    Opened,
    Canceled,
    /// The desktop may have handed off the file despite a lost reply.
    Unconfirmed(String),
}

/// Shows the platform's chooser for a temporary copy on a worker thread.
pub type Chooser =
    Box<dyn Fn(&Path, &CancellationToken) -> Result<ChooserOutcome, String> + Send + Sync>;

/// Prepares the chooser on the window's event loop. Its future can use
/// thread-local window handles to obtain an owned parent identifier.
pub type ChooserFuture = Pin<Box<dyn Future<Output = Chooser>>>;

pub(super) struct PendingChooser {
    pub entry: EntryId,
    generation: u64,
    preparation: Option<ChooserFuture>,
    waker: Waker,
}

impl PendingChooser {
    pub fn new(entry: EntryId, generation: u64, context: &egui::Context) -> Self {
        Self {
            entry,
            generation,
            preparation: None,
            waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
        }
    }
}

pub use arcforge_form::ArchiveIconStyle;

/// Shared by the Settings windows in this process. A change to the
/// installed types invalidates other windows' snapshots, including on
/// failure (a partial rollback may have left mixed styles).
pub struct ArchiveIconPicker {
    apply: fn(Option<ArchiveIconStyle>) -> Result<Option<ArchiveIconStyle>, String>,
    revision: std::sync::atomic::AtomicU64,
}

impl ArchiveIconPicker {
    /// None reads the installed style, Some changes it. Return None if the
    /// types have different styles. Called on a worker thread.
    pub const fn new(
        apply: fn(Option<ArchiveIconStyle>) -> Result<Option<ArchiveIconStyle>, String>,
    ) -> Self {
        Self {
            apply,
            revision: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn run(
        &self,
        choice: Option<ArchiveIconStyle>,
    ) -> (u64, Result<Option<ArchiveIconStyle>, String>) {
        let before = self.revision();
        let outcome = (self.apply)(choice);
        let change = u64::from(choice.is_some());
        if change != 0 {
            self.revision
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        // If another window changed the registry during our operation,
        // our result is stale too. The next frame will request a read.
        (before.wrapping_add(change), outcome)
    }
}

/// The platform's applications for a file type. `list` and `open` run on
/// worker threads, never during a frame.
pub trait Applications: Send + Sync {
    /// Names that the platform guarantees have interchangeable handler
    /// lists may share a cache entry. This method runs on the UI thread.
    fn list_key(&self, name: &str) -> String {
        type_key(name)
    }

    /// The applications for a file named `name`, the default first. An
    /// error is a short reason shown in the menu, such as "No desktop
    /// portal". Windows uses `icon_pixels` as the icon side length in native
    /// screen pixels when the caller needs menu images.
    fn list(&self, name: &str, icon_pixels: Option<u16>) -> Result<Vec<Application>, String>;

    /// Open the file at `path` with `application`, which `list` returned
    /// for the name `listed_for`. That is usually the file's own name; it
    /// differs when a file is opened by its content, such as a PDF named
    /// "report.zip" opened with the application listed for "document.pdf".
    /// Windows finds the application again among the handlers of that
    /// name's extension.
    fn open(&self, path: &Path, listed_for: &str, application: &Application) -> Result<(), String>;

    /// The platform's own chooser for the window `parent`, prepared on the
    /// UI thread. None where the platform has no chooser to offer here; on
    /// macOS the workspace shows an Open panel of applications instead.
    fn chooser(&self, parent: AlertParent) -> Option<ChooserFuture>;

    /// Whether `chooser` offers one, so the menu can leave Other… out.
    fn has_chooser(&self) -> bool {
        true
    }

    /// Whether `application` is ArcForge.
    fn is_arcforge(&self, _application: &Application) -> bool {
        false
    }

    /// Present only on platforms that offer per-user archive icon styles.
    fn archive_icon_picker(&self) -> Option<&'static ArchiveIconPicker> {
        None
    }

    /// How the platform lets ArcForge become the default application.
    fn default_change(&self) -> DefaultChange {
        DefaultChange::Unavailable
    }

    /// Make ArcForge the default application for files named as one of
    /// `names`, or open the system's settings for it. Runs on a worker
    /// thread; an error is a short reason.
    fn make_default(&self, _names: &[String]) -> Result<(), String> {
        Err("this system has no way to change it".into())
    }
}

/// How the default application for a type is changed (#144).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefaultChange {
    /// The platform has no way for an application to do it.
    Unavailable,
    /// ArcForge asks for it, and the system may ask the user.
    Direct,
    /// Only the user can do it, in the system's settings. The title of the
    /// button that opens them.
    SystemSettings(&'static str),
}

/// Most lists kept. The least recently asked is dropped. The Formats page
/// asks for a list per format on every frame, and every extension of the
/// selected one. With less room than that it would ask for ever.
const MAX_LISTS: usize = 256;
pub(super) const BASE_ICON_PIXELS: u16 = 16;
const MAX_ICON_PIXELS: u16 = 80;
/// How long a native menu waits for a list that is being looked up.
pub(super) const MENU_WAIT: Duration = Duration::from_millis(300);

/// A type's list, as far as it is known.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Listing {
    Looking,
    Found(Vec<Application>),
    Unavailable(String),
}

/// On Windows the same file type can be requested on monitors with
/// different scales while a Shell lookup is still running.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ListKey {
    file_type: String,
    icon_pixels: u16,
}

type Reply = (ListKey, Result<Vec<Application>, String>);

pub(super) fn menu_icon_pixels(context: &egui::Context) -> u16 {
    // The popup is drawn by Windows. The app's egui zoom does not scale it.
    if !cfg!(windows) {
        return BASE_ICON_PIXELS;
    }
    let scale = context
        .native_pixels_per_point()
        .filter(|scale| scale.is_finite() && *scale > 0.0)
        .unwrap_or(1.0);
    (f32::from(BASE_ICON_PIXELS) * scale)
        .round()
        .clamp(f32::from(BASE_ICON_PIXELS), f32::from(MAX_ICON_PIXELS)) as u16
}

/// The lists, and the thread that looks them up.
pub(super) struct OpenWith {
    pub provider: Arc<dyn Applications>,
    lists: HashMap<ListKey, Listing>,
    recent: VecDeque<ListKey>,
    requests: Option<mpsc::Sender<(ListKey, String)>>,
    replies: Option<mpsc::Receiver<Reply>>,
}

/// The key a file's list is kept under: its lowercase extension, or its
/// whole name when it has none.
pub(super) fn type_key(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    preferred_key(base).map_or_else(|| base.to_lowercase(), |extension| format!(".{extension}"))
}

/// Persistent choices use only an extension, including on an encrypted archive.
pub(super) fn preferred_key(name: &str) -> Option<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let (stem, extension) = base.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_lowercase())
}

impl OpenWith {
    pub fn new(provider: Arc<dyn Applications>) -> Self {
        Self {
            provider,
            lists: HashMap::new(),
            recent: VecDeque::new(),
            requests: None,
            replies: None,
        }
    }

    /// The list for a file named `name`, asking for it when it is not known.
    pub fn listing(&mut self, name: &str, context: &egui::Context) -> Listing {
        self.listing_at(name, menu_icon_pixels(context), context)
    }

    pub(super) fn listing_at(
        &mut self,
        name: &str,
        icon_pixels: u16,
        context: &egui::Context,
    ) -> Listing {
        let key = ListKey {
            file_type: self.provider.list_key(name),
            icon_pixels,
        };
        if let Some(listing) = self.lists.get(&key) {
            let listing = listing.clone();
            self.recent.retain(|recent| recent != &key);
            self.recent.push_back(key);
            return listing;
        }
        if self.requests.is_none() {
            self.start(context);
        }
        let sent = self
            .requests
            .as_ref()
            .is_some_and(|requests| requests.send((key.clone(), name.to_owned())).is_ok());
        let listing = if sent {
            Listing::Looking
        } else {
            Listing::Unavailable("Applications could not be listed".into())
        };
        if self.lists.len() >= MAX_LISTS
            && let Some(oldest) = self.recent.pop_front()
        {
            self.lists.remove(&oldest);
        }
        self.lists.insert(key.clone(), listing.clone());
        self.recent.push_back(key);
        listing
    }

    /// Ask the system again: the user can change a default application at
    /// any time. An answer that is still on its way finds no list to fill.
    pub(super) fn forget_lists(&mut self) {
        self.lists.clear();
        self.recent.clear();
    }

    /// The system has not answered every list asked for yet.
    #[cfg(test)]
    pub(crate) fn looks_up(&self) -> bool {
        self.lists
            .values()
            .any(|listing| *listing == Listing::Looking)
    }

    pub fn looking(&self, name: &str, context: &egui::Context) -> bool {
        let key = ListKey {
            file_type: self.provider.list_key(name),
            icon_pixels: menu_icon_pixels(context),
        };
        self.lists.get(&key) == Some(&Listing::Looking)
    }

    /// Take the lists found since the last frame. True when one arrived.
    pub fn poll(&mut self) -> bool {
        let Some(replies) = &self.replies else {
            return false;
        };
        let mut changed = false;
        for (key, result) in replies.try_iter() {
            if let Some(listing) = self.lists.get_mut(&key) {
                *listing = match result {
                    Ok(applications) => Listing::Found(applications),
                    Err(reason) => Listing::Unavailable(reason),
                };
                changed = true;
            }
        }
        changed
    }

    fn start(&mut self, context: &egui::Context) {
        let (requests, incoming) = mpsc::channel::<(ListKey, String)>();
        let (outgoing, replies) = mpsc::channel();
        let provider = self.provider.clone();
        let context = context.clone();
        let started = std::thread::Builder::new()
            .name("arcforge-open-with".into())
            .spawn(move || {
                while let Ok((key, name)) = incoming.recv() {
                    let mut result = provider.list(&name, Some(key.icon_pixels));
                    if let Ok(applications) = &mut result {
                        order(applications);
                    }
                    if outgoing.send((key, result)).is_err() {
                        return;
                    }
                    context.request_repaint();
                }
            });
        if started.is_ok() {
            self.requests = Some(requests);
            self.replies = Some(replies);
        }
    }
}

/// The default application first, then the rest by name, without
/// repeating an application the platform lists twice.
fn order(applications: &mut Vec<Application>) {
    let mut seen = std::collections::HashSet::new();
    applications.retain(|application| seen.insert(application.id.clone()));
    applications.sort_by(|left, right| {
        right
            .default
            .cmp(&left.default)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    // A platform names one default at most.
    let mut defaults = 0;
    for application in applications.iter_mut() {
        if application.default {
            defaults += 1;
            application.default = defaults == 1;
        }
    }
}

/// The submenu's title, which Windows writes in sentence case, Open with,
/// as Explorer does (#502).
pub(super) const TITLE: &str = "Open With";

/// The chooser item in the platform's words: Finder's, Explorer's, and
/// GTK's application chooser button's.
pub(super) const OTHER: &str = if cfg!(target_os = "macos") {
    "Other…"
} else if cfg!(windows) {
    "Choose another app"
} else {
    "Other Application…"
};

/// Finder and GNOME mark the default application; Explorer lists it first
/// without a mark.
const MARKS_DEFAULT: bool = !cfg!(windows);

/// The dimmed line of a type no application opens, on a desktop without a
/// chooser, as GTK's application chooser says it.
pub(super) const NONE_FOUND: &str = "No Applications Found";

/// The submenu's lines for `entry` with the list as it stands.
pub(super) fn entries(entry: EntryId, listing: &Listing, chooser: bool) -> Vec<MenuEntry> {
    let line = |title: String, enabled: bool, command: MenuCommand| MenuEntry::Item {
        title,
        enabled,
        checked: None,
        radio: false,
        shortcut: None,
        command,
    };
    let mut lines = Vec::new();
    match listing {
        // Windows writes the submenu's own lines in sentence case (#502);
        // application names stay as they are.
        Listing::Looking => lines.push(line(
            platform_case("Looking for Applications…"),
            false,
            MenuCommand::OpenWithOther(entry),
        )),
        Listing::Unavailable(reason) => lines.push(line(
            reason.clone(),
            false,
            MenuCommand::OpenWithOther(entry),
        )),
        Listing::Found(applications) => {
            let mut previous_default = false;
            for application in applications {
                if previous_default && !application.default {
                    lines.push(MenuEntry::Separator);
                }
                previous_default = application.default;
                let title = if application.default && MARKS_DEFAULT {
                    format!("{} (default)", application.name)
                } else {
                    application.name.clone()
                };
                lines.push(line(
                    title,
                    true,
                    MenuCommand::OpenWith {
                        entry,
                        application: application.clone(),
                    },
                ));
            }
        }
    }
    if chooser {
        if !lines.is_empty() {
            lines.push(MenuEntry::Separator);
        }
        lines.push(line(
            platform_case(OTHER),
            true,
            MenuCommand::OpenWithOther(entry),
        ));
    } else if lines.is_empty() {
        // A submenu is never empty: say why there is nothing to choose.
        lines.push(line(
            platform_case(NONE_FOUND),
            false,
            MenuCommand::OpenWithOther(entry),
        ));
    }
    lines
}

/// The entry a submenu opens files of, when it is Open With's.
pub(super) fn submenu_entry(entries: &[MenuEntry]) -> Option<EntryId> {
    entries.iter().find_map(|line| match line {
        MenuEntry::Item {
            command: MenuCommand::OpenWithOther(entry) | MenuCommand::OpenWith { entry, .. },
            ..
        } => Some(*entry),
        _ => None,
    })
}

pub(super) fn preferred_submenu_entry(entries: &[MenuEntry]) -> Option<EntryId> {
    match entries.first() {
        Some(MenuEntry::Item {
            command: MenuCommand::SetPreferredEditor { entry, .. },
            ..
        }) => Some(*entry),
        _ => None,
    }
}

pub(super) fn preferred_entries(
    entry: EntryId,
    listing: &Listing,
    preferred: Option<&str>,
) -> Vec<MenuEntry> {
    let choice = |title: String, application: Option<Application>, checked: bool, enabled: bool| {
        MenuEntry::Item {
            title,
            enabled,
            checked: enabled.then_some(checked),
            radio: enabled,
            shortcut: None,
            command: MenuCommand::SetPreferredEditor { entry, application },
        }
    };
    let mut entries = vec![
        choice(
            platform_case("System Default"),
            None,
            preferred.is_none(),
            true,
        ),
        MenuEntry::Separator,
    ];
    match listing {
        Listing::Found(applications) if !applications.is_empty() => {
            entries.extend(applications.iter().map(|app| {
                choice(
                    app.name.clone(),
                    Some(app.clone()),
                    preferred == Some(app.id.as_str()),
                    true,
                )
            }));
        }
        listing => {
            let title = match listing {
                Listing::Looking => platform_case("Looking for Applications…"),
                Listing::Unavailable(reason) => reason.clone(),
                Listing::Found(_) => platform_case(NONE_FOUND),
            };
            entries.push(choice(title, None, false, false));
        }
    }
    entries
}

/// When a native menu that waits for a list gives up.
pub(super) fn wait_over(opened: Instant) -> bool {
    opened.elapsed() >= MENU_WAIT
}

impl super::ArchiveWorkspace {
    pub(super) fn preferred_editor(&self, name: &str) -> Option<&str> {
        self.preferred_editors
            .get(&preferred_key(name)?)
            .map(String::as_str)
    }

    pub(super) fn set_preferred_editor(
        &mut self,
        entry: EntryId,
        application: Option<Application>,
        context: &egui::Context,
    ) {
        let Some(extension) = self
            .document
            .as_ref()
            .and_then(|document| document.entry(entry))
            .and_then(|entry| preferred_key(&entry.name.display))
        else {
            return;
        };
        let id = application.map(|app| app.id);
        if let Some(id) = &id {
            self.preferred_editors.insert(extension.clone(), id.clone());
        } else {
            self.preferred_editors.remove(&extension);
        }
        self.save_setting(
            super::preferences::Change::PreferredEditor { extension, id },
            context,
        );
    }

    /// Offer Open With with the platform's applications.
    pub fn set_applications(&mut self, applications: Arc<dyn Applications>) {
        self.open_with = Some(OpenWith::new(applications));
    }

    /// Take the lists that arrived, and ask early for the list of a single
    /// selected file, so its menu rarely has to wait.
    pub(super) fn poll_open_with(&mut self, context: &egui::Context) {
        if self.open_with.is_none() {
            return;
        }
        if self.open_with_context.is_none() {
            self.open_with_context = Some(context.clone());
        }
        let arrived = self.open_with.as_mut().is_some_and(OpenWith::poll);
        if arrived {
            context.request_repaint();
        }
        let selected = self
            .selected
            .filter(|_| self.selection_count() == 1)
            .and_then(|id| self.document.as_ref()?.entry(id))
            .filter(|entry| !entry.is_directory)
            .map(|entry| entry.name.display.clone());
        if let (Some(name), Some(open_with)) = (selected, &mut self.open_with) {
            open_with.listing(&name, context);
        }
    }

    /// Prepare the platform's chooser for Other… with the window, then
    /// extract the copy and show it.
    pub(super) fn service_open_with_chooser(
        &mut self,
        parent: AlertParent,
        context: &egui::Context,
    ) {
        let Some(mut pending) = self.open_with_chooser.take() else {
            return;
        };
        if pending.generation != self.generation || !self.workspace_idle() {
            return;
        }
        let (Some(document), Some(open_with)) = (self.document.clone(), &self.open_with) else {
            return;
        };
        let Some(mut preparation) = pending
            .preparation
            .take()
            .or_else(|| open_with.provider.chooser(parent))
        else {
            self.error = Some("This desktop offers no application chooser.".into());
            return;
        };
        match preparation
            .as_mut()
            .poll(&mut TaskContext::from_waker(&pending.waker))
        {
            Poll::Pending => {
                pending.preparation = Some(preparation);
                self.open_with_chooser = Some(pending);
            }
            Poll::Ready(chooser) => self.submit_open_file(
                document,
                pending.entry,
                Arc::new(super::open_file::Handoff::Chooser(chooser)),
                "Preparing a temporary copy for the application chooser…",
                context,
            ),
        }
    }

    /// macOS Other…: the application picked in the Open panel.
    pub(super) fn open_with_picked(
        &mut self,
        entry: EntryId,
        path: &Path,
        context: &egui::Context,
    ) {
        let name = path.file_stem().map_or_else(
            || path.display().to_string(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let application = Application {
            id: path.to_string_lossy().into_owned(),
            name,
            default: false,
            #[cfg(windows)]
            windows_icon: None,
        };
        self.open_file_in(
            entry,
            super::open_file::OpenTarget::Application(application),
            context,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, default: bool) -> Application {
        Application {
            id: id.into(),
            name: name.into(),
            default,
            #[cfg(windows)]
            windows_icon: None,
        }
    }

    #[test]
    fn a_type_is_kept_by_its_lowercase_extension() {
        assert_eq!(type_key("docs/Report.JSON"), ".json");
        assert_eq!(type_key("Makefile"), "makefile");
        assert_eq!(type_key(".bashrc"), ".bashrc");
        assert_eq!(type_key("archive.tar.gz"), ".gz");
    }

    #[test]
    fn the_default_comes_first_and_the_rest_by_name_once() {
        let mut applications = vec![
            app("b", "Zed", false),
            app("a", "atom", false),
            app("c", "TextEdit", true),
            app("a", "atom", false),
            app("d", "Other default", true),
        ];
        order(&mut applications);
        let names: Vec<(&str, bool)> = applications
            .iter()
            .map(|application| (application.name.as_str(), application.default))
            .collect();
        assert_eq!(
            names,
            [
                ("Other default", true),
                ("TextEdit", false),
                ("atom", false),
                ("Zed", false)
            ]
        );
    }

    #[test]
    fn the_submenu_lists_the_default_apart_then_the_chooser() {
        let entry: EntryId = 3;
        let listing = Listing::Found(vec![app("t", "TextEdit", true), app("x", "Xcode", false)]);
        let titles: Vec<String> = entries(entry, &listing, true)
            .iter()
            .map(|line| match line {
                MenuEntry::Item { title, .. } | MenuEntry::Submenu { title, .. } => title.clone(),
                MenuEntry::Separator => "-".into(),
            })
            .collect();
        let default = if cfg!(windows) {
            "TextEdit"
        } else {
            "TextEdit (default)"
        };
        assert_eq!(titles, [default, "-", "Xcode", "-", OTHER]);
        assert_eq!(submenu_entry(&entries(entry, &listing, true)), Some(entry));
    }

    #[test]
    fn an_unavailable_list_shows_its_reason_dimmed_and_never_invents_apps() {
        let entry: EntryId = 1;
        let lines = entries(
            entry,
            &Listing::Unavailable("No desktop portal".into()),
            false,
        );
        assert_eq!(lines.len(), 1);
        assert!(matches!(
            &lines[0],
            MenuEntry::Item { title, enabled: false, .. } if title == "No desktop portal"
        ));
        assert!(matches!(
            &entries(entry, &Listing::Found(Vec::new()), true)[..],
            [MenuEntry::Item { title, enabled: true, .. }] if *title == platform_case(OTHER)
        ));
        let none = entries(entry, &Listing::Found(Vec::new()), false);
        assert!(matches!(
            &none[..],
            [MenuEntry::Item { title, enabled: false, .. }] if *title == platform_case(NONE_FOUND)
        ));
        assert_eq!(submenu_entry(&none), Some(entry));
    }
}
