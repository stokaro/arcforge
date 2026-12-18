//! User-level management of Midnight Commander profile integration.

mod association;
mod discovery;
mod menu;
mod ownership;
mod storage;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use arcforge_core::archive::escape_display;

use super::super::Output;
use crate::cli::commands::{McMenu, McMenuChange, McProfile, McViewInstall};
use discovery::Profile;
use ownership::Edit;

pub(super) const MENU_PROTOCOL: u8 = 1;
struct Options {
    target: Target,
    apply: bool,
    install: bool,
    mc: OsString,
    config: Option<PathBuf>,
    data: Option<PathBuf>,
}

enum Target {
    Menu,
    View(Option<(PathBuf, PathBuf)>),
}

impl From<McMenu> for Options {
    fn from(menu: McMenu) -> Self {
        let (change, install) = match menu {
            McMenu::Install(change) => (change, true),
            McMenu::Uninstall(change) => (change, false),
        };
        Self::new(Target::Menu, install, change.dry_run, change.profile)
    }
}

impl Options {
    fn new(target: Target, install: bool, dry_run: bool, profile: McProfile) -> Self {
        Self {
            target,
            apply: !dry_run,
            install,
            mc: profile.mc.unwrap_or_else(|| OsString::from("mc")),
            config: profile.config_dir,
            data: profile.data_dir,
        }
    }
}

/// What a run changed, or would change.
struct Change {
    done: &'static str,
    planned: &'static str,
}

/// `text` with the result of the run. A preview says first that nothing was
/// changed, so that it cannot be taken for an applied change.
fn outcome(text: String, change: Option<&Change>, applied: bool, next: &str) -> String {
    let mut lines = String::new();
    if !applied {
        lines.push_str("Preview. No changes made.\n");
    }
    lines.push_str(&text);
    lines.push_str(match change {
        None => "The profile already matches this action. Nothing to change.",
        Some(change) if applied => change.done,
        Some(change) => change.planned,
    });
    lines.push('\n');
    if change.is_some() {
        lines.push_str(if applied {
            next
        } else {
            "Run the same command without --dry-run to apply this."
        });
        lines.push('\n');
    }
    lines
}

pub(in crate::midnight_commander) fn escape(value: &str) -> String {
    escape_display(value)
}

fn display(path: &Path) -> String {
    escape(&path.to_string_lossy())
}

/// `mc menu …`.
pub(crate) fn menu(menu: McMenu) -> Output {
    run(Options::from(menu))
}

/// `mc view install`.
pub(crate) fn install_view(install: McViewInstall) -> Output {
    let target = Target::View(Some((install.host, install.qualification)));
    run(Options::new(target, true, install.dry_run, install.profile))
}

/// `mc view uninstall`, which uses the installed rule.
pub(crate) fn uninstall_view(uninstall: McMenuChange) -> Output {
    let target = Target::View(None);
    run(Options::new(
        target,
        false,
        uninstall.dry_run,
        uninstall.profile,
    ))
}

fn run(options: Options) -> Output {
    match configure(options) {
        Ok(text) => Output { code: 0, text },
        Err(error) => Output {
            code: 1,
            text: format!("error: {}\n", escape(&error)),
        },
    }
}

fn configure(options: Options) -> Result<String, String> {
    let profile = Profile::discover(&options.mc, options.config, options.data, options.install)?;
    if let Target::View(qualification) = &options.target {
        return association::configure(
            &profile,
            qualification
                .as_ref()
                .map(|(host, report)| (host.as_path(), report.as_path())),
            options.apply,
        );
    }
    let file = "menu";
    let target = profile.config.join(file);
    let existing = storage::read_user(&profile.config, file).map_err(|error| {
        format!(
            "could not inspect the user menu at {}: {error}",
            target.display()
        )
    })?;
    let fallback = if existing.is_none() && options.install {
        read_first(
            std::iter::once(profile.home.join("mc.menu")).chain(
                profile
                    .system
                    .iter()
                    .map(|directory| directory.join("mc.menu")),
            ),
            |_| true,
        )?
    } else {
        None
    };
    let associations = read_first(
        std::iter::once(profile.config.join("mc.ext.ini")).chain(
            profile
                .system
                .iter()
                .map(|directory| directory.join("mc.ext.ini")),
        ),
        |bytes| {
            bytes
                .split(|&byte| byte == b'\n')
                .any(|line| line.trim_ascii() == b"[mc.ext.ini]")
        },
    );
    let executable = options
        .install
        .then(|| {
            std::env::current_exe()
                .and_then(fs::canonicalize)
                .map_err(|error| error.to_string())
        })
        .transpose()?;
    let edit = menu::plan(
        existing.as_ref().map(|snapshot| snapshot.bytes.as_slice()),
        fallback.as_ref().map_or(&[], |(_, bytes)| bytes),
        executable.as_deref(),
    )?;
    let backup = storage::backup_name(&profile.config, file, existing.as_ref(), &edit)
        .map_err(|error| error.to_string())?;

    let mut text = format!(
        "Midnight Commander profile ({})\n",
        escape(&profile.version)
    );
    let _ = writeln!(text, "User menu at {}", display(&target));
    if let Some(data) = profile.data {
        let _ = writeln!(text, "User data at {}", display(&data));
    }
    if let Some((path, _)) = &fallback {
        let _ = writeln!(text, "Preserve the fallback menu from {}", display(path));
    } else if existing.is_some() {
        let _ = writeln!(text, "Preserve unowned bytes in the user menu");
    }
    match associations {
        Ok(Some((path, _))) => {
            let _ = writeln!(text, "Active file associations stay at {}", display(&path));
        }
        Ok(None) => {}
        Err(error) => {
            let _ = writeln!(text, "File association inspection: {}", escape(&error));
        }
    }
    if let Some(executable) = &executable {
        let _ = writeln!(text, "F2 will run {}", display(executable));
    }
    if let Some(backup) = &backup {
        let label = if options.apply {
            "Backup at"
        } else {
            "A backup would be at"
        };
        let _ = writeln!(text, "{label} {}", display(&profile.config.join(backup)));
    }
    if let Some(local) = project_menu()? {
        let _ = writeln!(
            text,
            "The project menu at {} takes precedence in this directory.",
            display(&local)
        );
    }
    let change = match edit {
        Edit::None => None,
        Edit::Write(_) if options.install => Some(Change {
            done: "Wrote the ArcForge F2 action and kept the other menu entries.",
            planned: "Would write the ArcForge F2 action and keep the other menu entries.",
        }),
        Edit::Write(_) => Some(Change {
            done: "Removed the ArcForge F2 action and kept the other menu entries.",
            planned: "Would remove the ArcForge F2 action and keep the other menu entries.",
        }),
        Edit::Remove => Some(Change {
            done: "Removed the menu that only ArcForge had written. The fallback menu is in use again.",
            planned: "Would remove the menu that only ArcForge wrote. The fallback menu would be in use again.",
        }),
    };
    if options.apply {
        storage::apply(
            &profile.config,
            file,
            existing.as_ref(),
            &edit,
            backup.as_deref(),
        )
        .map_err(|error| format!("could not update the Midnight Commander menu: {error}"))?;
    }
    let next = "Open F2 again to load the updated menu.";
    Ok(outcome(text, change.as_ref(), options.apply, next))
}

fn read_first(
    candidates: impl IntoIterator<Item = PathBuf>,
    valid: impl Fn(&[u8]) -> bool,
) -> Result<Option<(PathBuf, Vec<u8>)>, String> {
    for path in candidates {
        match storage::read_source(&path) {
            Ok(Some(bytes)) if valid(&bytes) => return Ok(Some((path, bytes))),
            Ok(_) => {}
            Err(error) => return Err(format!("could not inspect {}: {error}", path.display())),
        }
    }
    Ok(None)
}

fn project_menu() -> Result<Option<PathBuf>, String> {
    let local = std::env::current_dir()
        .map_err(|error| error.to_string())?
        .join(".mc.menu");
    match fs::metadata(&local) {
        Ok(meta)
            if meta.is_file()
                && meta.mode() & 0o022 == 0
                && (meta.uid() == 0 || meta.uid() == rustix::process::geteuid().as_raw()) =>
        {
            Ok(Some(local))
        }
        Ok(_) => Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("could not inspect the project menu: {error}")),
    }
}
