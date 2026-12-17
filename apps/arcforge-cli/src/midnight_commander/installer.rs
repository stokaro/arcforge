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

use super::super::{Output, usage_error};
use discovery::Profile;
use ownership::Edit;

pub(super) const MENU_PROTOCOL: u8 = 1;
const HELP: &str = "Usage: arcforge-cli mc plan|install|uninstall [options]
       arcforge-cli mc plan-view|install-view --host PATH --qualification REPORT [options]
       arcforge-cli mc plan-view --remove | uninstall-view [options]
       arcforge-cli mc prepare-view PRIVATE-DIRECTORY ZIP [filename options]
       arcforge-cli mc open-view DESCRIPTOR --mc PATH --qualification REPORT
       arcforge-cli mc prune-views PRIVATE-DIRECTORY [--all]

  plan                Inspect F2 installation without changing the user profile
  plan --remove       Inspect removal without changing the user profile
  install             Install or update the F2 action
  uninstall           Remove the ArcForge-owned F2 action
  plan-view           Inspect descriptor association changes
  install-view        Install or update the qualified descriptor association
  uninstall-view      Remove the ArcForge-owned descriptor association
  prepare-view        Prepare a read-only descriptor for a qualified extfs host
  open-view           Open a descriptor in a separate qualified MC session
  prune-views         Remove descriptors whose archive is gone or changed
  prune-views --all   Remove every descriptor in the directory

  --mc PATH           Midnight Commander executable (default: mc on PATH)
  --host PATH         Absolute path to a separately qualified MC executable
  --qualification FILE  Absolute path to the local qualification report
  --config-dir DIR    Explicit absolute user config directory
  --data-dir DIR      Explicit absolute user data directory
";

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

impl Options {
    fn parse(args: &[OsString]) -> Result<Self, String> {
        let Some((action, args)) = args.split_first() else {
            return Err("choose Midnight Commander integration commands from mc --help".into());
        };
        let (apply, mut install, is_view) = match action.to_str() {
            Some("plan") => (false, true, false),
            Some("install") => (true, true, false),
            Some("uninstall") => (true, false, false),
            Some("plan-view") => (false, true, true),
            Some("install-view") => (true, true, true),
            Some("uninstall-view") => (true, false, true),
            _ => {
                return Err("choose Midnight Commander integration commands from mc --help".into());
            }
        };
        let (mut mc, mut config, mut data) = (None, None, None);
        let (mut host, mut qualification) = (None, None);
        let mut args = args.iter();
        while let Some(argument) = args.next() {
            if argument == "--remove" && !apply && install {
                install = false;
                continue;
            }
            let take_path = |args: &mut std::slice::Iter<'_, OsString>| {
                args.next()
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .ok_or("profile overrides and qualification inputs require absolute paths")
            };
            match argument.to_str() {
                Some("--mc") if mc.is_none() => {
                    mc = Some(
                        args.next()
                            .filter(|value| !value.is_empty())
                            .ok_or("--mc requires an executable path")?
                            .clone(),
                    );
                }
                Some("--config-dir") if config.is_none() => config = Some(take_path(&mut args)?),
                Some("--data-dir") if data.is_none() => data = Some(take_path(&mut args)?),
                Some("--host") if is_view && host.is_none() => host = Some(take_path(&mut args)?),
                Some("--qualification") if is_view && qualification.is_none() => {
                    qualification = Some(take_path(&mut args)?);
                }
                _ => {
                    return Err(
                        "unknown or repeated Midnight Commander option; run mc --help".into(),
                    );
                }
            }
        }
        let target = match (is_view, install, host, qualification) {
            (false, _, _, _) => Target::Menu,
            (true, true, Some(host), Some(report)) => Target::View(Some((host, report))),
            (true, false, None, None) => Target::View(None),
            (true, true, _, _) => {
                return Err("view installation requires --host and --qualification".into());
            }
            (true, false, _, _) => return Err(
                "view removal uses the installed rule and does not take --host or --qualification"
                    .into(),
            ),
        };
        Ok(Self {
            target,
            apply,
            install,
            mc: mc.unwrap_or_else(|| OsString::from("mc")),
            config,
            data,
        })
    }
}

pub(in crate::midnight_commander) fn escape(value: &str) -> String {
    escape_display(value)
}

fn display(path: &Path) -> String {
    escape(&path.to_string_lossy())
}

pub(crate) fn run(args: &[OsString]) -> Output {
    if args == ["--help"] || args == ["-h"] {
        return Output {
            code: 0,
            text: HELP.into(),
        };
    }
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(error) => return usage_error(&error),
    };
    match configure(options) {
        Ok(text) => Output { code: 0, text },
        Err(error) => Output {
            code: 1,
            text: format!("arcforge-cli: {}\n", escape(&error)),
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
        let _ = writeln!(text, "Backup at {}", display(&profile.config.join(backup)));
    }
    if let Some(local) = project_menu()? {
        let _ = writeln!(
            text,
            "The project menu at {} takes precedence in this directory.",
            display(&local)
        );
    }
    let description = match edit {
        Edit::None => "The profile already matches this action.",
        Edit::Write(_) if options.install => {
            "Write the ArcForge F2 block and preserve the existing menu entries."
        }
        Edit::Write(_) => "Remove the ArcForge F2 block and retain the other menu entries.",
        Edit::Remove => "Remove ArcForge's unchanged user override to restore the fallback menu.",
    };
    text.push_str(description);
    text.push('\n');
    if options.apply {
        storage::apply(
            &profile.config,
            file,
            existing.as_ref(),
            &edit,
            backup.as_deref(),
        )
        .map_err(|error| format!("could not update the Midnight Commander menu: {error}"))?;
        if !matches!(edit, Edit::None) {
            text.push_str("Open F2 again to load the updated menu.\n");
        }
    }
    Ok(text)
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
