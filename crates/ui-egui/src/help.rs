//! The Help menu (#148): the documentation, the release notes and notices,
//! an issue report with the version filled in, diagnostics to copy, and the
//! settings file in the file manager. Nothing leaves the computer unless
//! the user sends it, and nothing names the user's files or folders.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use arcforge_core::BuildVariant;
use arcforge_core::settings::Appearance;

use super::ArchiveWorkspace;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// The user guide, among the documents every bundle carries.
const GUIDE: &str = "docs/zip-browser.md";
/// What ArcForge Unpacker Free is, and what ArcForge adds to it.
const UNPACKER: &str = "docs/unpacker-free.md";
const RELEASE_NOTES: &str = "docs/release-notes.md";
const NOTICES: &str = "THIRD_PARTY_NOTICES.md";
const BUILD_INFO: &str = "BUILD-INFO.json";
/// Most bytes read from the bundle's build record.
const BUILD_INFO_LIMIT: u64 = 16 * 1024;

/// An item of the Help menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HelpItem {
    Documentation,
    ReleaseNotes,
    Notices,
    ReportIssue,
    CopyDiagnostics,
    RevealSettings,
    /// Where ArcForge itself is described, in an edition that creates no
    /// archive (#643). Nothing is bought or counted there.
    CreatingArchives,
}

impl HelpItem {
    /// The items in menu order; `true` marks the items a separator comes
    /// before.
    pub const MENU: [(Self, bool); 7] = [
        (Self::Documentation, false),
        (Self::ReleaseNotes, true),
        (Self::Notices, false),
        (Self::ReportIssue, true),
        (Self::CopyDiagnostics, false),
        (Self::RevealSettings, true),
        (Self::CreatingArchives, true),
    ];

    /// The title in the platform's words and capitalization: title case on
    /// macOS and GNOME, sentence case on Windows.
    pub fn title(self) -> &'static str {
        let windows = cfg!(windows);
        match self {
            Self::Documentation if cfg!(target_os = "macos") => {
                if matches!(BuildVariant::CURRENT, BuildVariant::UnpackerFree) {
                    "ArcForge Unpacker Free Help"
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
            Self::ReportIssue if windows => "Report an issue…",
            Self::ReportIssue => "Report an Issue…",
            Self::CopyDiagnostics if windows => "Copy diagnostics",
            Self::CopyDiagnostics => "Copy Diagnostics",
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
    /// The operating system's name and version, such as "macOS 26.1",
    /// without the computer's or the user's name.
    fn system(&self) -> String;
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
}

impl Default for Help {
    fn default() -> Self {
        let (sender, results) = mpsc::channel();
        Self {
            desktop: None,
            sender,
            results,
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
            _ => true,
        }
    }

    pub(super) fn run_help(&mut self, item: HelpItem, context: &egui::Context) {
        if !self.help_item_enabled(item) {
            return;
        }
        match item {
            HelpItem::Documentation => self.open_location(Location::Url(online(GUIDE))),
            HelpItem::ReleaseNotes => self.open_location(bundled_or_online(RELEASE_NOTES)),
            HelpItem::Notices => self.open_location(bundled_or_online(NOTICES)),
            HelpItem::ReportIssue => {
                let url = issue_url(&self.system_name(), BuildVariant::CURRENT);
                self.open_location(Location::Url(url));
            }
            HelpItem::CopyDiagnostics => {
                context.copy_text(self.diagnostics(context));
                self.status =
                    "Diagnostics copied to the clipboard. Review them before you share them."
                        .into();
            }
            HelpItem::RevealSettings => self.reveal_settings(context),
            HelpItem::CreatingArchives => self.open_location(Location::Url(online(UNPACKER))),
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

    /// Facts for a bug report: versions, the system, the renderer and the
    /// settings that differ from their defaults. No paths, no file or
    /// archive names, no user or computer names.
    pub fn diagnostics(&self, context: &egui::Context) -> String {
        let report = arcforge_core::diagnostics();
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
                "Renderer: eframe glow (OpenGL), {} pixels per point",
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
        lines.push(format!(
            "Settings changed from the defaults: {}",
            if changed.is_empty() {
                "none".to_owned()
            } else {
                changed.join(", ")
            }
        ));
        lines.join("\n") + "\n"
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
    fn the_issue_form_carries_only_the_version_and_the_system() {
        let url = issue_url("macOS 26.1", BuildVariant::Full);
        assert!(url.starts_with(&format!("{REPOSITORY}/issues/new?body=")));
        assert!(url.contains("macOS%2026.1"));
        assert!(url.contains(arcforge_core::application_info().version));
        assert!(!url.contains(' ') && !url.contains('\n'));
        assert!(!url.contains("App%20Store"));
        assert!(
            issue_url("macOS 26.1", BuildVariant::AppStore).contains("%2C%20Mac%20App%20Store%0A")
        );
        assert_eq!(percent_encode("a b/ü?"), "a%20b%2F%C3%BC%3F");
    }
}
