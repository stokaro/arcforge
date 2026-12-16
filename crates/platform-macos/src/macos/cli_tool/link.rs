//! Manage the link to the CLI in a direct-download bundle.
//!
//! All file and process work happens on a worker. Inspection never requests
//! authorization, and the system operation has a fixed destination.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const TOOL: &str = "arcforge-cli";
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
}

#[derive(Clone)]
pub(super) enum Change {
    Install,
    Repair(String),
    Remove(String),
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

    #[cfg(test)]
    pub fn path(&self) -> PathBuf {
        self.folder.join(TOOL)
    }

    pub fn in_path(&self, path: &OsStr) -> bool {
        std::env::split_paths(path).any(|folder| folder == self.folder)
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

    pub fn apply(&self, change: &Change) -> Result<(), Problem> {
        if !matches!(change, Change::Remove(_)) {
            self.check_source()?;
        }
        let (action, expected) = match change {
            Change::Install => ("install", ""),
            Change::Repair(id) => ("repair", id.as_str()),
            Change::Remove(id) => ("remove", id.as_str()),
        };
        match self.run(action, expected)?.as_str() {
            "done" => Ok(()),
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
