//! macOS permits writes to an unlinked file. A drag handoff needs an
//! ownership check before a quit decision and again before moving or
//! discarding the offered version.

use std::fs::{File, TryLockError};
use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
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
    let (file, before) = open_for_check(dir, path)?;
    if !crate::BuildVariant::CURRENT.is_sandboxed() {
        check_owners(std::slice::from_ref(&file), started)?;
    }
    // TextEdit can replace the file atomically while the first handle
    // remains open. Check the current name through the private directory.
    if version(dir, path)? != before {
        return Err(changed());
    }
    Ok(before)
}

pub(in crate::archive::temporary) fn check_version(
    dir: &Dir,
    path: &Path,
    expected: &Written,
) -> io::Result<()> {
    if open_for_check(dir, path).is_ok_and(|(_, version)| version == *expected) {
        Ok(())
    } else {
        Err(io::Error::other("the working file is busy or has changed"))
    }
}

fn open_for_check(dir: &Dir, path: &Path) -> Result<(File, Written), RemoveFailure> {
    let file = open_regular_at(dir, path).map_err(|_| unknown())?;
    let before = observed_file(&file).map_err(|_| unknown())?;
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => return Err(RemoveFailure::Locked),
        Err(TryLockError::Error(_)) => return Err(unknown()),
        // Do not block a writer while checking for other processes.
        Ok(()) => file.unlock().map_err(|_| unknown())?,
    }
    Ok((file, before))
}

/// Check the Save As siblings under the same deadline. A separate system
/// process for every name could exhaust it even after the editor quit.
pub(in crate::archive::temporary) fn recheck_all(
    dir: &Dir,
    offered: &[(PathBuf, Written)],
    started: Instant,
) -> Result<(), RemoveFailure> {
    for batch in offered.chunks(32) {
        let mut files = Vec::with_capacity(batch.len());
        for (path, expected) in batch {
            let (file, before) = open_for_check(dir, path)?;
            if before != *expected {
                return Err(changed());
            }
            files.push(file);
        }
        if !crate::BuildVariant::CURRENT.is_sandboxed() {
            check_owners(&files, started)?;
        }
    }
    for (path, expected) in offered {
        if version(dir, path)? != *expected {
            return Err(changed());
        }
    }
    Ok(())
}

// An editor need not take an advisory lock. Request PIDs and descriptors
// only. Refer to each open inode through /.vol to keep names private.
//
// A program that ArcForge starts has copies of all its open files until it
// runs, so for that moment it is an owner too. Look again then, and refuse
// only if it stays.
fn check_owners(files: &[File], started: Instant) -> Result<(), RemoveFailure> {
    const LOOKS: u32 = 5;
    let deadline = (started + Duration::from_secs(8)).min(Instant::now() + Duration::from_secs(4));
    for _ in 1..LOOKS {
        if find_owners(files, deadline)? == Owners::ArcForge {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    match find_owners(files, deadline)? {
        Owners::ArcForge => Ok(()),
        Owners::WithChild => Err(RemoveFailure::Locked),
    }
}

/// Who has the files open. Any other process is an error.
#[derive(Debug, PartialEq)]
enum Owners {
    ArcForge,
    /// A process that ArcForge started has them, too.
    WithChild,
}

fn find_owners(files: &[File], deadline: Instant) -> Result<Owners, RemoveFailure> {
    if Instant::now() >= deadline {
        return Err(unknown());
    }
    let mut command = Command::new("/usr/sbin/lsof");
    command.args(["-n", "-P", "-w", "-R", "-FpRf", "--"]);
    for file in files {
        let meta = file.metadata().map_err(|_| unknown())?;
        command.arg(format!("/.vol/{}/{}", meta.dev(), meta.ino()));
    }
    let mut child = command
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
    if !output.status.success() {
        return Err(unknown());
    }
    confirm_owners(
        list,
        process::id(),
        files.iter().map(File::as_raw_fd).collect(),
    )
}

fn confirm_owners(
    list: &str,
    owner: u32,
    mut pending: std::collections::BTreeSet<i32>,
) -> Result<Owners, RemoveFailure> {
    let number = |text: &str| text.parse::<u32>().map_err(|_| unknown());
    // The process of the lines that follow, and the one that started it.
    let mut process = None;
    let mut parent = None;
    let mut found = Owners::ArcForge;
    let mut saw_owner = false;
    for line in list.lines() {
        if let Some(pid) = line.strip_prefix('p') {
            (process, parent) = (Some(number(pid)?), None);
            saw_owner |= process == Some(owner);
        } else if let Some(pid) = line.strip_prefix('R')
            && process.is_some()
        {
            parent = Some(number(pid)?);
        } else if let Some(fd) = line.strip_prefix('f')
            && process.is_some()
        {
            if process == Some(owner) {
                pending.remove(&fd.parse::<i32>().map_err(|_| unknown())?);
            } else if parent == Some(owner) {
                found = Owners::WithChild;
            } else {
                return Err(RemoveFailure::Locked);
            }
        } else {
            return Err(unknown());
        }
    }
    // Each descriptor is a separate positive control for its lookup.
    if saw_owner && pending.is_empty() {
        Ok(found)
    } else {
        Err(unknown())
    }
}

#[test]
fn owner_results_need_every_descriptor_and_no_other_process() {
    let check = |list| confirm_owners(list, 42, [4, 17].into());
    assert!(matches!(check("p42\nf17\nf4\n"), Ok(Owners::ArcForge)));
    assert!(matches!(check("p42\nR1\nf17\nf4\n"), Ok(Owners::ArcForge)));
    // A program that ArcForge is starting, and one of somebody else.
    for child in [
        "p42\nR1\nf4\nf17\np99\nR42\nf4\nf17\n",
        "p9\nR42\nf4\np42\nR1\nf4\nf17\n",
    ] {
        assert!(matches!(check(child), Ok(Owners::WithChild)));
    }
    assert!(matches!(
        check("p42\nR1\nf4\nf17\np99\nR42\nf4\np13\nR1\nf4\n"),
        Err(RemoveFailure::Locked)
    ));
    assert!(matches!(
        check("p42\nf4\nf17\np13\nf4\n"),
        Err(RemoveFailure::Locked)
    ));
    for incomplete in [
        "",
        "p42\n",
        "p42\nf17\nf17\n",
        "f4\np42\nf17\n",
        "p42\nf4\nf17\n?",
        "p42\nR1\nf4\np99\nR42\nf17\n",
    ] {
        assert!(matches!(check(incomplete), Err(RemoveFailure::Failed(_))));
    }
}
