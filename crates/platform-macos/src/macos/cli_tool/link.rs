//! Manage the link to the CLI in a direct-download bundle.
//!
//! All file and process work happens on a worker. Inspection never requests
//! authorization, and the system operation has a fixed destination.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const TOOL: &str = "afc";
/// The name of the link before #860. Only one with ArcForge's receipt is
/// removed.
pub(super) const OLD_TOOL: &str = "arcforge-cli";
const SCRIPT: &str = include_str!("link.sh");
const AUTHORIZE: &str = include_str!("authorize.applescript");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scope {
    User,
    System,
}

#[derive(Clone)]
pub(super) struct Link {
    pub scope: Scope,
    pub folder: PathBuf,
    source: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Problem {
    Folder,
    Transient,
    NotInApplications,
    NoTool,
    Conflict,
    Canceled,
    Failed,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum State {
    Missing,
    Current(String),
    Stale(String),
    Other(String),
    /// No link, and the `arcforge-cli` link of an earlier version.
    Old(String),
}

#[derive(Clone)]
pub(super) enum Change {
    Install,
    Repair(String),
    Remove(String),
    /// Remove only the `arcforge-cli` link of an earlier version.
    Retire(String),
}

impl Link {
    pub fn new(scope: Scope) -> Result<Self, Problem> {
        let bundle = crate::own_bundle().ok_or(Problem::NoTool)?;
        let folder = match scope {
            Scope::User => std::env::home_dir()
                .filter(|home| home.is_absolute())
                .ok_or(Problem::Folder)?
                .join(".local/bin"),
            Scope::System => PathBuf::from("/usr/local/bin"),
        };
        Ok(Self {
            scope,
            folder,
            source: bundle.join("Contents/MacOS").join(TOOL),
        })
    }

    pub fn path(&self) -> PathBuf {
        self.folder.join(TOOL)
    }

    #[cfg(test)]
    pub fn old_path(&self) -> PathBuf {
        self.folder.join(OLD_TOOL)
    }

    /// The program in the app, which works without a link.
    pub fn source(&self) -> &std::path::Path {
        &self.source
    }

    /// The first `afc` that a shell with this `PATH` runs, when it is not
    /// this link.
    pub fn shadowed_by(&self, path: &OsStr) -> Option<PathBuf> {
        let own = self.path();
        std::env::split_paths(path)
            .map(|folder| folder.join(TOOL))
            .find(|candidate| {
                *candidate == own
                    || fs::metadata(candidate)
                        .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
            })
            .filter(|first| *first != own)
    }

    /// What is in the place of the link, in a few words, when it is not
    /// ArcForge's.
    pub fn occupant(&self) -> Option<String> {
        let path = self.path();
        let info = fs::symlink_metadata(&path).ok()?;
        Some(if info.is_symlink() {
            match fs::read_link(&path) {
                Ok(target) => format!("a link to {}", target.display()),
                Err(_) => "a link".into(),
            }
        } else if info.is_dir() {
            "a folder".into()
        } else {
            "a file".into()
        })
    }

    pub fn in_path(&self, path: &OsStr) -> bool {
        std::env::split_paths(path).any(|folder| folder == self.folder)
    }

    /// A link to a moved or different app needs the Install and Repair path.
    /// A legacy receipt can be retired even when there is no afc yet.
    pub fn installed(&self) -> bool {
        matches!(self.inspect(), Ok(State::Current(_) | State::Old(_)))
    }

    pub fn inspect(&self) -> Result<State, Problem> {
        let output = self.run("inspect", "")?;
        if output == "missing" {
            return Ok(State::Missing);
        }
        let (kind, id) = output.split_once(' ').ok_or(Problem::Failed)?;
        match kind {
            "current" => Ok(State::Current(id.into())),
            "stale" => Ok(State::Stale(id.into())),
            "other" => Ok(State::Other(id.into())),
            "old" => Ok(State::Old(id.into())),
            _ => Err(Problem::Failed),
        }
    }

    pub fn check_source(&self) -> Result<(), Problem> {
        if self
            .source
            .iter()
            .any(|part| part == "AppTranslocation" || part == ".Trash")
        {
            return Err(Problem::Transient);
        }
        if self.scope == Scope::System && !self.source.starts_with("/Applications") {
            return Err(Problem::NotInApplications);
        }
        if !fs::symlink_metadata(&self.source)
            .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        {
            return Err(Problem::NoTool);
        }
        Ok(())
    }

    /// Make the change. `true` when the `arcforge-cli` link of an earlier
    /// version was removed with it.
    pub fn apply(&self, change: &Change) -> Result<bool, Problem> {
        if matches!(change, Change::Install | Change::Repair(_)) {
            self.check_source()?;
        }
        let (action, expected) = match change {
            Change::Install => ("install", ""),
            Change::Repair(id) => ("repair", id.as_str()),
            Change::Remove(id) => ("remove", id.as_str()),
            Change::Retire(id) => ("retire", id.as_str()),
        };
        match self.run(action, expected)?.as_str() {
            "done" => Ok(false),
            "done old" => Ok(true),
            _ => Err(Problem::Failed),
        }
    }

    fn run(&self, action: &str, expected: &str) -> Result<String, Problem> {
        let mut command = if self.scope == Scope::System && action != "inspect" {
            let mut command = Command::new("/usr/bin/osascript");
            command.args(["-e", AUTHORIZE, SCRIPT, action]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command
                .env_clear()
                .args(["-c", SCRIPT, TOOL, action])
                .arg(&self.folder);
            command
        };
        let output = command
            .arg(&self.source)
            .arg(expected)
            .output()
            .map_err(|_| Problem::Failed)?;
        if !output.status.success() {
            return Err(Problem::Failed);
        }
        parse_answer(std::str::from_utf8(&output.stdout).map_err(|_| Problem::Failed)?)
    }
}

fn parse_answer(output: &str) -> Result<String, Problem> {
    match output.trim() {
        "canceled" => Err(Problem::Canceled),
        "conflict" => Err(Problem::Conflict),
        "folder" => Err(Problem::Folder),
        "no-tool" => Err(Problem::NoTool),
        "" => Err(Problem::Failed),
        result => Ok(result.into()),
    }
}

#[cfg(test)]
mod tests;
