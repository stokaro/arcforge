//! macOS permits writes to an unlinked file. A drag handoff needs an
//! ownership check before a quit decision and again before moving or
//! discarding the offered version.

use std::fs::{File, TryLockError};
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::process::{self, Command, Stdio};
use std::time::{Duration, Instant};

use cap_fs_ext::DirExt as _;
use cap_std::fs::Dir;

use super::{RemoveFailure, TemporaryCopy, Written, observed_file, open_regular_at};

impl TemporaryCopy {
    pub(super) fn offer_drag_edit(&mut self, started: Instant) -> Result<(), RemoveFailure> {
        self.details.offered = None;
        if self.handed_off && self.details.record.dragged_out_at.is_some() {
            let dir = self.session.dir().map_err(|_| unknown())?;
            self.details.offered = Some(inspect(&dir, &self.payload(), started)?);
        }
        Ok(())
    }

    /// Check the version the user was asked about, on the file worker.
    /// Use the same start time for all copies in a decision.
    pub fn check_drag_edit(&self, started: Instant) -> Result<(), RemoveFailure> {
        if let Some(expected) = &self.details.offered {
            let dir = self.session.dir().map_err(|_| unknown())?;
            recheck(&dir, &self.payload(), expected, started)?;
            let folder = dir
                .open_dir_nofollow(&self.directory)
                .map_err(|_| unknown())?;
            super::super::scan::check_payload_count(&folder, &self.details.relative, 1, started)?;
        }
        Ok(())
    }
}

fn unknown() -> RemoveFailure {
    RemoveFailure::Failed(
        "ArcForge could not check whether another app still has the file open.".into(),
    )
}

fn changed() -> RemoveFailure {
    RemoveFailure::Failed(
        "The file changed while ArcForge was waiting. Review the latest changes before deciding."
            .into(),
    )
}

pub(in crate::archive::temporary) fn version(
    dir: &Dir,
    path: &Path,
) -> Result<Written, RemoveFailure> {
    open_regular_at(dir, path)
        .and_then(|file| observed_file(&file))
        .map_err(|_| unknown())
}

pub(in crate::archive::temporary) fn recheck(
    dir: &Dir,
    path: &Path,
    expected: &Written,
    started: Instant,
) -> Result<(), RemoveFailure> {
    if inspect(dir, path, started)? != *expected {
        return Err(changed());
    }
    Ok(())
}

pub(in crate::archive::temporary) fn inspect(
    dir: &Dir,
    path: &Path,
    started: Instant,
) -> Result<Written, RemoveFailure> {
    let file = open_regular_at(dir, path).map_err(|_| unknown())?;
    let before = observed_file(&file).map_err(|_| unknown())?;
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => return Err(RemoveFailure::Locked),
        Err(TryLockError::Error(_)) => return Err(unknown()),
        // Do not block a writer while checking for other processes.
        Ok(()) => file.unlock().map_err(|_| unknown())?,
    }
    if !crate::BuildVariant::CURRENT.is_sandboxed() {
        check_owners(&file, started)?;
    }
    // TextEdit can replace the file atomically while the first handle
    // remains open. Check the current name through the private directory.
    if version(dir, path)? != before {
        return Err(changed());
    }
    Ok(before)
}

// An editor need not take an advisory lock. Ask for PIDs only and name
// the open inode through /.vol so no private name reaches a command line.
fn check_owners(file: &File, started: Instant) -> Result<(), RemoveFailure> {
    let deadline = (started + Duration::from_secs(8)).min(Instant::now() + Duration::from_secs(4));
    if Instant::now() >= deadline {
        return Err(unknown());
    }
    let meta = file.metadata().map_err(|_| unknown())?;
    let mut child = Command::new("/usr/sbin/lsof")
        .args(["-n", "-P", "-w", "-t", "--"])
        .arg(format!("/.vol/{}/{}", meta.dev(), meta.ino()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| unknown())?;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(unknown());
            }
        }
    }
    let output = child.wait_with_output().map_err(|_| unknown())?;
    let list = std::str::from_utf8(&output.stdout).map_err(|_| unknown())?;
    // Our open descriptor is a positive control for the lookup.
    if !output.status.success() || list.is_empty() {
        return Err(unknown());
    }
    for line in list.lines() {
        let pid = line.parse::<u32>().map_err(|_| unknown())?;
        if pid != process::id() {
            return Err(RemoveFailure::Locked);
        }
    }
    Ok(())
}
