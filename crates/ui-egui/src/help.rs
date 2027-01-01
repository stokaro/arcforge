//! The Help menu (#148): the documentation, the release notes and notices,
//! an issue report with the version filled in, diagnostics to copy, and the
//! settings file in the file manager. Nothing leaves the computer unless
//! the user sends it, and nothing names the user's files or folders.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use arcforge_core::BuildVariant;
use arcforge_core::settings::Appearance;

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{ArchiveWorkspace, PickerRepaint};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// The guide to browsing and editing archives.
const GUIDE: &str = "docs/zip-browser.md";
/// What ArcForge Unpacker is, and what ArcForge adds to it.
const UNPACKER: &str = "docs/unpacker.md";
/// What ArcForge, ArcForge Pro and ArcForge Ultimate have.
const LEVELS: &str = "docs/levels.md";
const RELEASE_NOTES: &str = "docs/release-notes.md";
const NOTICES: &str = "THIRD_PARTY_NOTICES.md";
/// The policy of the apps in the Mac App Store. A test compares it with the
/// address in `appstore/listing.json` and `free-listing.json`.
const PRIVACY_POLICY: &str =
    "https://github.com/stokaro/arcforge/blob/main/appstore/privacy-policy.md";
const BUILD_INFO: &str = "BUILD-INFO.json";
/// Most bytes read from the bundle's build record.
const BUILD_INFO_LIMIT: u64 = 16 * 1024;

/// An item of the Help menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HelpItem {
    #[cfg(windows)]
    About,
    Documentation,
    ReleaseNotes,
    Notices,
    ReportIssue,
    CopyDiagnostics,
    DesktopSetup,
    RevealSettings,
    /// The privacy policy, which App Review wants within reach in every app of
    /// the store (guideline 5.1.1 (i)).
    PrivacyPolicy,
    /// Where ArcForge itself is described, in an edition that creates no
    /// archive (#643). Nothing is bought or counted there.
    CreatingArchives,
}

impl HelpItem {
    /// The items in menu order; `true` marks the items a separator comes
    /// before.
    pub const MENU: [(Self, bool); 9] = [
        (Self::Documentation, false),
        (Self::ReleaseNotes, true),
        (Self::Notices, false),
        (Self::PrivacyPolicy, false),
        (Self::ReportIssue, true),
        (Self::CopyDiagnostics, false),
        (Self::DesktopSetup, false),
        (Self::RevealSettings, true),
        (Self::CreatingArchives, true),
    ];

    /// The title in the platform's words and capitalization: title case on
    /// macOS and GNOME, sentence case on Windows.
    pub fn title(self) -> &'static str {
        let windows = cfg!(windows);
        match self {
            #[cfg(windows)]
            Self::About => "About ArcForge",
            Self::Documentation if cfg!(target_os = "macos") => {
                if matches!(BuildVariant::CURRENT, BuildVariant::UnpackerFree) {
                    "ArcForge Unpacker Help"
                } else {
                    "ArcForge Help"
                }
            }
            Self::Documentation if windows => "View help",
            Self::Documentation => "Help",
            Self::ReleaseNotes if windows => "Release notes",
            Self::ReleaseNotes => "Release Notes",
            Self::Notices if windows => "License and notices",
            Self::Notices => "License and Notices",
            Self::PrivacyPolicy if windows => "Privacy policy",
            Self::PrivacyPolicy => "Privacy Policy",
            Self::ReportIssue if windows => "Report an issue…",
            Self::ReportIssue => "Report an Issue…",
            Self::CopyDiagnostics if windows => "Copy diagnostics",
            Self::CopyDiagnostics => "Copy Diagnostics",
            Self::DesktopSetup if windows => "Desktop setup…",
            Self::DesktopSetup => "Desktop Setup…",
            // Finder's Show in Finder, Explorer's Open file location.
            Self::RevealSettings if cfg!(target_os = "macos") => "Show Settings File in Finder",
            Self::RevealSettings if windows => "Open settings file location",
            Self::RevealSettings => "Show Settings File",
            Self::CreatingArchives if windows => "Create archives with ArcForge",
            Self::CreatingArchives => "Create Archives with ArcForge",
        }
    }
}

/// What the desktop does for ArcForge outside its window, supplied by the
/// platform shell.
pub trait Desktop: Send + Sync {
    /// Show `path` selected in the platform's file manager. Called off the
    /// event loop.
    fn reveal(&self, path: &Path) -> Result<(), String>;
    /// Ask Finder to select one published set in a single request.
    #[cfg(target_os = "macos")]
    fn reveal_files(&self, files: &[PathBuf]) -> Result<(), String> {
        match files {
            [file] => self.reveal(file),
            _ => Err("This desktop cannot select several files together.".into()),
        }
    }
    /// The operating system's name and version, such as "macOS 26.1",
    /// without the computer's or the user's name.
    fn system(&self) -> String;
    /// Ask AppKit to write a prepared local report or checksum on the main thread.
    #[cfg(target_os = "macos")]
    fn copy_support_report(&self, _text: &str) -> bool {
        false
    }
    /// The change count at the start of a deferred copy, without reading any item.
    #[cfg(target_os = "macos")]
    fn pasteboard_revision(&self) -> Option<isize> {
        None
    }
    /// None means the pasteboard changed and the new contents take precedence.
    #[cfg(target_os = "macos")]
    fn copy_hex_if_current(&self, text: &str, revision: isize) -> Option<bool> {
        (self.pasteboard_revision()? == revision).then(|| self.copy_support_report(text))
    }
    /// The renderer selected by the desktop at startup.
    #[cfg(target_os = "macos")]
    fn renderer_name(&self) -> &'static str {
        "unavailable"
    }
    /// Obtain the read-only installation check to run off the event loop.
    /// Its report must omit machine names, user names, and paths.
    fn desktop_setup_probe(&self) -> Option<fn() -> Vec<String>> {
        None
    }
    /// Prepare a move to the Trash, or the Recycle Bin on Windows, for the
    /// window a confirmation from the system belongs to. Prepared on the UI
    /// thread and run off it.
    fn trash(&self, parent: Option<raw_window_handle::RawWindowHandle>) -> TrashFile;
    /// What the actions after an archive operation use (#64). `None` where
    /// the desktop has no such thing.
    fn post_actions(&self) -> Option<super::post_actions::SharedPostActionHost> {
        None
    }
}

/// A prepared move to the Trash; see [`Desktop::trash`].
pub type TrashFile = Box<dyn FnOnce(&Path) -> Result<(), String> + Send>;

/// The Help menu's state: the desktop hooks and what finished off the UI
/// thread.
pub(super) struct Help {
    pub(super) desktop: Option<Arc<dyn Desktop>>,
    pub(super) sender: mpsc::Sender<String>,
    results: mpsc::Receiver<String>,
    dialog: Option<HelpDialog>,
    #[cfg(target_os = "macos")]
    notice: Option<CopyNotice>,
}

#[cfg(target_os = "macos")]
struct CopyNotice {
    detail: &'static str,
    short: &'static str,
    until: std::time::Instant,
}

enum HelpDialog {
    #[cfg(windows)]
    About(String),
    Checking(mpsc::Receiver<String>),
    Setup(String),
    Showing {
        report: String,
        future: NativeAlertFuture,
        waker: Waker,
        #[cfg(windows)]
        editor: Option<(u64, super::desktop_menu::MenuReturnFocus)>,
    },
}

impl Default for Help {
    fn default() -> Self {
        let (sender, results) = mpsc::channel();
        Self {
            desktop: None,
            sender,
            results,
            dialog: None,
            #[cfg(target_os = "macos")]
            notice: None,
        }
    }
}

/// A document or page to open in its default application.
enum Location {
    File(PathBuf),
    Url(String),
}

impl Location {
    fn target(&self) -> OsString {
        match self {
            Self::File(path) => path.clone().into_os_string(),
            Self::Url(url) => url.into(),
        }
    }
}

impl ArchiveWorkspace {
    /// Let the Help menu show files in the platform's file manager and name
    /// the operating system.
    pub fn set_desktop(&mut self, desktop: Arc<dyn Desktop>) {
        self.help.desktop = Some(desktop);
    }

    /// Whether the Help item can run here.
    pub fn help_item_enabled(&self, item: HelpItem) -> bool {
        match item {
            HelpItem::RevealSettings => self.help.desktop.is_some() && self.settings_path.is_some(),
            #[cfg(windows)]
            HelpItem::About => self.help.dialog.is_none() && self.workspace_idle(),
            HelpItem::DesktopSetup => self.help.dialog.is_none() && self.help.desktop.is_some(),
            _ => true,
        }
    }

    /// The table of the levels, for an app without a store.
    pub(super) fn open_levels_page(&mut self) {
        self.open_location(Location::Url(online(LEVELS)));
    }

    pub(super) fn run_help(&mut self, item: HelpItem, context: &egui::Context) {
        if !self.help_item_enabled(item) {
            return;
        }
        match item {
            HelpItem::Documentation => {
                self.open_location(Location::Url(online(user_guide(self.edition().variant))))
            }
            HelpItem::ReleaseNotes => self.open_location(bundled_or_online(RELEASE_NOTES)),
            HelpItem::Notices => self.open_location(bundled_or_online(NOTICES)),
            HelpItem::PrivacyPolicy => self.open_location(Location::Url(PRIVACY_POLICY.into())),
            HelpItem::ReportIssue => {
                let url = issue_url(&self.system_name(), BuildVariant::CURRENT);
                self.open_location(Location::Url(url));
            }
            HelpItem::CopyDiagnostics => {
                self.copy_support_report(
                    context,
                    self.diagnostics(context),
                    "Diagnostics copied to the clipboard. Review them before you share them.",
                    "Diagnostics copied",
                );
            }
            #[cfg(windows)]
            HelpItem::About => {
                let info = arcforge_core::application_info();
                let edition = self.edition_now();
                let product = match edition.level {
                    arcforge_core::Level::Free => "ArcForge Free",
                    other => other.product(),
                };
                let arch = match std::env::consts::ARCH {
                    "x86_64" => "x64",
                    "aarch64" => "ARM64",
                    other => other,
                };
                let detail = format!("{product}\nVersion {} · {arch}", info.version);
                self.help.dialog = Some(HelpDialog::About(detail));
                context.request_repaint();
            }
            HelpItem::DesktopSetup => self.check_desktop_setup(context),
            HelpItem::RevealSettings => self.reveal_settings(context),
            HelpItem::CreatingArchives => self.show_arcforge_page(),
        }
    }

    /// The page of ArcForge, for ArcForge Unpacker (#1163). Nothing is sent, and
    /// nobody counts it.
    pub(super) fn show_arcforge_page(&mut self) {
        self.open_location(Location::Url(super::arcforge_page::ADDRESS.into()));
    }

    fn check_desktop_setup(&mut self, context: &egui::Context) {
        let Some(probe) = self
            .help
            .desktop
            .as_ref()
            .and_then(|desktop| desktop.desktop_setup_probe())
        else {
            return;
        };
        let (send, receive) = mpsc::channel();
        let repaint = context.clone();
        let start = std::thread::Builder::new()
            .name("arcforge-desktop-setup".into())
            .spawn(move || {
                let _ = send.send(probe().join("\n\n"));
                repaint.request_repaint();
            });
        if start.is_ok() {
            self.help.dialog = Some(HelpDialog::Checking(receive));
            self.status = "Checking desktop setup…".into();
        } else {
            self.status = "Desktop setup could not be checked.".into();
        }
    }

    pub(super) fn help_dialog_on_screen(&self) -> bool {
        matches!(self.help.dialog, Some(HelpDialog::Showing { .. }))
    }

    pub(super) fn service_help_dialog<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        self.poll_desktop_setup();
        let ready = match &self.help.dialog {
            Some(HelpDialog::Setup(report)) => Some(("Desktop Setup", report, true)),
            #[cfg(windows)]
            Some(HelpDialog::About(report)) => Some((HelpItem::About.title(), report, false)),
            _ => None,
        };
        if let Some((title, report, copy)) = ready
            && self.workspace_idle()
        {
            let report = report.clone();
            // The caption menu returns focus before About is shown. The
            // modal frame then disables the editor until the dialog closes.
            #[cfg(windows)]
            let editor = matches!(self.help.dialog, Some(HelpDialog::About(_))).then(|| {
                (
                    self.generation,
                    super::desktop_menu::MenuReturnFocus::focused(context),
                )
            });
            self.help.dialog = None;
            let alert = NativeAlert {
                question: title.into(),
                detail: report.clone(),
                details: None,
                actions: if copy {
                    vec![AlertAction {
                        label: "Copy Report".into(),
                        access_key: 'C',
                    }]
                } else {
                    Vec::new()
                },
                loses_data: false,
                destructive: None,
                document_close: false,
                kind: AlertKind::Information,
                dismiss: Dismiss::Ok,
                appearance: self.appearance,
                close_requested: None,
            };
            if copy {
                self.status = "Desktop setup checked.".into();
            }
            if let Some(future) = present_alert(&mut self.native_alerts, alert, parent) {
                self.help.dialog = Some(HelpDialog::Showing {
                    report,
                    #[cfg(windows)]
                    editor,
                    future,
                    waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
                });
            } else {
                self.error = Some(report);
            }
        }
        let Some(HelpDialog::Showing { future, waker, .. }) = &mut self.help.dialog else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        if let Some(HelpDialog::Showing {
            report,
            #[cfg(windows)]
            editor,
            ..
        }) = self.help.dialog.take()
        {
            #[cfg(windows)]
            if let Some((generation, focus)) = editor
                && generation == self.generation
            {
                focus.restore_editor(context);
            }
            match answer {
                NativeAlertAnswer::Action(0) => {
                    self.copy_support_report(
                        context,
                        report,
                        "Desktop setup report copied to the clipboard.",
                        "Report copied",
                    );
                }
                NativeAlertAnswer::Unavailable(_) => self.error = Some(report),
                _ => {}
            }
        }
    }

    fn copy_support_report(
        &mut self,
        context: &egui::Context,
        report: String,
        success: &'static str,
        _short: &'static str,
    ) {
        #[cfg(target_os = "macos")]
        self.copy_with_notice(
            context,
            &report,
            (success, _short),
            (
                "The clipboard did not accept the report. Try again from Help.",
                "Copy failed. Retry in Help.",
            ),
        );
        #[cfg(not(target_os = "macos"))]
        {
            context.copy_text(report);
            self.status = success.into();
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn copy_with_notice(
        &mut self,
        context: &egui::Context,
        text: &str,
        success: (&'static str, &'static str),
        failure: (&'static str, &'static str),
    ) {
        let copied = self
            .help
            .desktop
            .as_ref()
            .is_some_and(|desktop| desktop.copy_support_report(text));
        self.show_copy_notice(context, copied, success, failure);
    }

    #[cfg(target_os = "macos")]
    pub(super) fn show_copy_notice(
        &mut self,
        context: &egui::Context,
        copied: bool,
        success: (&'static str, &'static str),
        failure: (&'static str, &'static str),
    ) {
        let (detail, short) = if copied { success } else { failure };
        let duration = std::time::Duration::from_secs(6);
        self.status = detail.into();
        self.help.notice = Some(CopyNotice {
            detail,
            short,
            until: std::time::Instant::now() + duration,
        });
        context.request_repaint_after(duration);
    }

    #[cfg(target_os = "macos")]
    pub(super) fn copy_notice(&self) -> Option<&'static str> {
        let notice = self.help.notice.as_ref()?;
        (self.status == notice.detail && std::time::Instant::now() < notice.until)
            .then_some(notice.short)
    }

    /// Use the existing path label while there is room for the message.
    /// The status strip handles narrow windows and the empty workspace.
    #[cfg(target_os = "macos")]
    pub fn native_copy_notice(&self) -> Option<&'static str> {
        let message = self.copy_notice()?;
        (self.shows_native_archive_path() && self.native_archive_path_bounds?.width() >= 300.0)
            .then_some(message)
    }

    pub(super) fn poll_desktop_setup(&mut self) {
        let Some(HelpDialog::Checking(receive)) = &self.help.dialog else {
            return;
        };
        match receive.try_recv() {
            Ok(report) => self.help.dialog = Some(HelpDialog::Setup(report)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.help.dialog = None;
                self.status = "Desktop setup could not be checked.".into();
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    #[cfg(test)]
    pub(super) fn desktop_setup_result(&self) -> Option<&str> {
        match &self.help.dialog {
            Some(HelpDialog::Setup(report)) => Some(report),
            _ => None,
        }
    }

    pub(super) fn poll_help(&mut self) {
        if let Some(error) = self.help.results.try_iter().last() {
            self.status = error;
        }
    }

    fn system_name(&self) -> String {
        self.help
            .desktop
            .as_ref()
            .map(|desktop| desktop.system())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| std::env::consts::OS.to_owned())
    }

    /// Open `location` in its default application on a thread of its own.
    fn open_location(&mut self, location: Location) {
        let sender = self.help.sender.clone();
        let context = self.open_with_context.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-help".into())
            .spawn(move || {
                if let Err(error) = super::open_file::open_location(&location.target()) {
                    let _ = sender.send(format!("The page could not be opened: {error}"));
                    if let Some(context) = context {
                        context.request_repaint();
                    }
                }
            });
        if let Err(error) = spawned {
            self.status = format!("The page could not be opened: {error}");
        }
    }

    /// Show the settings file, or the folder it will be saved in when
    /// nothing has been saved yet.
    fn reveal_settings(&mut self, context: &egui::Context) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        let target = if path.is_file() {
            path
        } else if let Some(folder) = path.parent().filter(|folder| folder.is_dir()) {
            self.status =
                "ArcForge has saved no settings yet; its settings folder is shown.".into();
            folder.to_owned()
        } else {
            self.status = "ArcForge has saved no settings yet.".into();
            return;
        };
        self.reveal_path(target, "The settings file", context);
    }

    pub(super) fn reveal_path(
        &mut self,
        target: PathBuf,
        label: &'static str,
        context: &egui::Context,
    ) {
        let Some(desktop) = self.help.desktop.clone() else {
            return;
        };
        let sender = self.help.sender.clone();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-reveal".into())
            .spawn(move || {
                if let Err(error) = desktop.reveal(&target) {
                    let _ = sender.send(format!("{label} could not be shown: {error}"));
                    context.request_repaint();
                }
            });
        if let Err(error) = spawned {
            self.status = format!("{label} could not be shown: {error}");
        }
    }

    /// About and Diagnostics name the live purchase. An open archive
    /// can retain a higher level until the user finishes editing it.
    #[cfg(target_os = "macos")]
    pub fn about_edition(&self) -> &'static str {
        use arcforge_core::Level;
        let edition = self.edition_now();
        match (edition.variant, edition.level) {
            (BuildVariant::UnpackerFree, _) => "Mac App Store · Unpacker",
            (BuildVariant::AppStore, Level::Free) => "Mac App Store · Free",
            (BuildVariant::AppStore, Level::Pro) => "Mac App Store · Pro",
            (BuildVariant::AppStore, Level::Ultimate) => "Mac App Store · Ultimate",
            (BuildVariant::Free, _) => "GitHub release · Free",
            (BuildVariant::Full, Level::Free) => "Direct download · Free",
            (_, Level::Pro) => "Direct download · Pro",
            (_, Level::Ultimate) => "Direct download · Ultimate",
        }
    }

    /// Facts for a bug report: versions, the system, the renderer and the
    /// settings that differ from their defaults. No paths, no file or
    /// archive names, no user or computer names.
    pub fn diagnostics(&self, context: &egui::Context) -> String {
        let report = arcforge_core::diagnostics();
        #[cfg(target_os = "macos")]
        let renderer = self
            .help
            .desktop
            .as_ref()
            .map_or("unavailable", |desktop| desktop.renderer_name());
        #[cfg(not(target_os = "macos"))]
        let renderer = "eframe glow (OpenGL)";
        let mut lines = vec![
            format!(
                "{} {} ({})",
                report.application.name, report.application.version, report.application.stage
            ),
            format!(
                "Build: {}",
                build_commit().map_or("development build".to_owned(), |commit| format!(
                    "source {commit}"
                ))
            ),
            format!("System: {} ({})", self.system_name(), report.architecture),
            format!(
                "Renderer: {renderer}, {} pixels per point",
                context.pixels_per_point()
            ),
            format!(
                "Menus: {}",
                if self.native_context_menus {
                    "native"
                } else {
                    "drawn"
                }
            ),
        ];
        #[cfg(target_os = "macos")]
        lines.push(format!("Edition: {}", self.about_edition()));
        #[cfg(not(target_os = "macos"))]
        if let Some(edition) = BuildVariant::CURRENT.edition() {
            lines.push(format!("Edition: {edition}"));
        }
        if let Some(reason) = self.native_shell_failure() {
            lines.push(format!("Native shell: unavailable ({reason})"));
        }
        lines.push("Providers:".to_owned());
        for provider in &report.providers {
            lines.push(format!(
                "  {} {}: {}",
                provider.name,
                provider.version,
                provider.formats.join(", ")
            ));
        }
        let support = &report.format_support;
        lines.push(format!(
            "Format records: {} (offered: {}; {} pending; {} unavailable here)",
            support.records,
            support.offered.join(", "),
            support.pending,
            support.unavailable_here
        ));
        let mut changed = Vec::new();
        if self.appearance != Appearance::System {
            changed.push(format!("appearance {}", self.appearance.key()));
        }
        if self.show_hidden_files {
            changed.push("hidden files shown".to_owned());
        }
        #[cfg(target_os = "macos")]
        {
            // Report only known switches. Never serialize the profile, which
            // can include bookmarks, editor names, paths and password IDs.
            for (differs, description) in [
                (self.relative_dates, "relative dates"),
                (!self.use_system_viewer_for_previews(), "built-in viewer"),
                (
                    self.stored.opens_archives_as_folders(),
                    "archives as folders in Finder",
                ),
                (self.size_units != Default::default(), "decimal file sizes"),
                (self.large_list_icons, "large icons"),
                (!self.show_desktop_toolbar, "toolbar hidden"),
                (!self.show_sidebar, "sidebar hidden"),
                (!self.show_inspector, "inspector hidden"),
                (self.saved_folders_first, "folders first"),
                (self.list_every_volume, "all volumes listed"),
                (self.leave_out_download_mark, "download mark omitted"),
                (
                    self.activity.retention() != Default::default(),
                    "custom activity retention",
                ),
            ] {
                if differs {
                    changed.push(description.to_owned());
                }
            }
        }
        let heading = if cfg!(target_os = "macos") {
            "Selected settings changed from the defaults"
        } else {
            "Settings changed from the defaults"
        };
        lines.push(format!(
            "{heading}: {}",
            if changed.is_empty() {
                "none".to_owned()
            } else {
                changed.join(", ")
            }
        ));
        lines.join("\n") + "\n"
    }
}

fn user_guide(edition: BuildVariant) -> &'static str {
    match edition {
        BuildVariant::UnpackerFree => UNPACKER,
        BuildVariant::Full | BuildVariant::Free | BuildVariant::AppStore => GUIDE,
    }
}

/// `relative` in the repository at the source the build came from.
fn online(relative: &str) -> String {
    let revision = build_commit().unwrap_or_else(|| "main".to_owned());
    format!("{REPOSITORY}/blob/{revision}/{relative}")
}

fn bundled_or_online(relative: &str) -> Location {
    bundled(relative).map_or_else(|| Location::Url(online(relative)), Location::File)
}

/// A file the bundle carries: beside the executables on Windows and Linux;
/// in the macOS application's Resources, or beside the application.
fn bundled(relative: &str) -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let folder = executable.parent()?;
    [
        folder.join(relative),
        folder.join("../Resources").join(relative),
        folder.join("../../..").join(relative),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// The commit a release bundle was built from, from its build record. A
/// development build or a bundle from changed sources has none.
fn build_commit() -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(bundled(BUILD_INFO)?)
        .ok()?
        .take(BUILD_INFO_LIMIT)
        .read_to_string(&mut text)
        .ok()?;
    commit_from_build_info(&text)
}

fn commit_from_build_info(text: &str) -> Option<String> {
    let compact: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .collect();
    if !compact.contains("\"source_dirty\":false") {
        return None;
    }
    let start = compact.find("\"source_commit\":\"")? + "\"source_commit\":\"".len();
    let commit: String = compact[start..]
        .chars()
        .take_while(char::is_ascii_hexdigit)
        .collect();
    (commit.len() == 40 && compact[start + 40..].starts_with('"')).then_some(commit)
}

/// The project's new-issue form with the version, the system and the
/// architecture filled in, and headings for the user to complete.
fn issue_url(system: &str, variant: BuildVariant) -> String {
    let info = arcforge_core::application_info();
    let body = format!(
        "**What happened**\n\n\n**What you expected**\n\n\n**Steps to reproduce**\n\n\n---\n{} {}{}\n{} ({})\n",
        info.name,
        info.version,
        variant
            .edition()
            .or_else(|| cfg!(target_os = "macos").then_some("Full"))
            .map_or(String::new(), |edition| format!(", {edition}")),
        system,
        std::env::consts::ARCH
    );
    format!("{REPOSITORY}/issues/new?body={}", percent_encode(&body))
}

/// Percent-encode everything but RFC 3986's unreserved characters.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_bundle_names_its_commit_and_a_changed_one_does_not() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let clean = format!(
            "{{\n  \"schema_version\": 1,\n  \"source_commit\": \"{commit}\",\n  \"source_dirty\": false\n}}"
        );
        assert_eq!(commit_from_build_info(&clean).as_deref(), Some(commit));
        assert_eq!(
            commit_from_build_info(&clean.replace("false", "true")),
            None
        );
        assert_eq!(
            commit_from_build_info("{\"source_commit\": null, \"source_dirty\": false}"),
            None
        );
        assert_eq!(commit_from_build_info(&clean.replace(commit, "0123")), None);
    }

    #[test]
    fn help_opens_the_guide_for_the_installed_edition() {
        for edition in [
            BuildVariant::Full,
            BuildVariant::Free,
            BuildVariant::AppStore,
        ] {
            assert_eq!(user_guide(edition), "docs/zip-browser.md");
        }
        assert_eq!(user_guide(BuildVariant::UnpackerFree), "docs/unpacker.md");
    }

    #[test]
    fn the_issue_form_carries_only_the_version_and_the_system() {
        let url = issue_url("macOS 26.1", BuildVariant::Full);
        assert!(url.starts_with(&format!("{REPOSITORY}/issues/new?body=")));
        assert!(url.contains("macOS%2026.1"));
        assert!(url.contains(arcforge_core::application_info().version));
        #[cfg(target_os = "macos")]
        assert!(url.contains("%2C%20Full%0A"));
        assert!(!url.contains(' ') && !url.contains('\n'));
        assert!(!url.contains("App%20Store"));
        assert!(
            issue_url("macOS 26.1", BuildVariant::AppStore).contains("%2C%20Mac%20App%20Store%0A")
        );
        assert_eq!(percent_encode("a b/ü?"), "a%20b%2F%C3%BC%3F");
    }
}
