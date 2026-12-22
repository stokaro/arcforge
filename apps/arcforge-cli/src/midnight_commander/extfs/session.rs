//! Lifetime of the private profile of one `mc open-view` session.
//!
//! The profile holds copies of both executables, so a session that ends
//! without its launcher, after a crash, a kill or a closed terminal, must
//! not leave it behind for good. The launcher holds a lock on a file in
//! the profile, and Midnight Commander inherits it. A later launch removes
//! a profile whose lock nobody holds.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Child, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, MetadataExt as _, OpenOptions as DirOpenOptions};
use rustix::fs::OFlags;
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::process::{Pid, Signal, kill_process};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use tempfile::TempDir;

pub(super) const PREFIX: &str = "arcforge-mc-view-";
const LOCK: &str = "session.lock";

/// How old a profile must be before a later launch may remove it.
#[derive(Clone, Copy)]
pub(super) struct Ages {
    /// A profile whose lock is free. The delay covers the moment between
    /// creating a profile and locking it.
    pub unlocked: Duration,
    /// A profile with no lock file, made by a version before the lock.
    /// Such a session may still run, so only a day-old one is a leftover.
    pub without_lock: Duration,
}

pub(super) const AGES: Ages = Ages {
    unlocked: Duration::from_secs(60),
    without_lock: Duration::from_secs(24 * 60 * 60),
};

pub(super) struct Session {
    // Dropped first: the profile goes, then the lock is released.
    profile: TempDir,
    _lock: File,
}

impl Session {
    pub(super) fn path(&self) -> &Path {
        self.profile.path()
    }
}

/// Removes leftover profiles in `temp`, then creates and locks a new one.
pub(super) fn start(temp: &Path) -> io::Result<Session> {
    sweep(temp, AGES);
    let profile = tempfile::Builder::new()
        .prefix(PREFIX)
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(temp)?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(OFlags::NOFOLLOW.bits() as i32)
        .open(profile.path().join(LOCK))?;
    lock.try_lock().map_err(io::Error::from)?;
    // Midnight Commander inherits the descriptor, so the profile stays
    // while the session runs even if the launcher is gone.
    fcntl_setfd(&lock, FdFlags::empty())?;
    Ok(Session {
        profile,
        _lock: lock,
    })
}

/// Removes this user's profiles in `temp` that no session holds. Errors
/// leave a profile in place: cleanup never stops a launch.
pub(super) fn sweep(temp: &Path, ages: Ages) -> usize {
    let Ok(dir) = Dir::open_ambient_dir(temp, ambient_authority()) else {
        return 0;
    };
    let Ok(entries) = dir.entries() else {
        return 0;
    };
    let user = rustix::process::geteuid().as_raw();
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(PREFIX))
        })
        .filter(|entry| remove_if_left_over(&dir, &entry.file_name(), user, ages).unwrap_or(false))
        .count()
}

fn remove_if_left_over(
    temp: &Dir,
    name: &std::ffi::OsStr,
    user: u32,
    ages: Ages,
) -> io::Result<bool> {
    let named = temp.symlink_metadata(name)?;
    if !named.is_dir() || named.uid() != user || named.mode() & 0o7777 != 0o700 {
        return Ok(false);
    }
    let profile = temp.open_dir_nofollow(name)?;
    let held = profile.dir_metadata()?;
    if held.dev() != named.dev() || held.ino() != named.ino() {
        return Ok(false);
    }
    let modified = UNIX_EPOCH + Duration::from_secs(u64::try_from(held.mtime()).unwrap_or(0));
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default();
    let mut options = DirOpenOptions::new();
    options.write(true).follow(FollowSymlinks::No);
    // Keep the lock until the profile is gone, so no session can start
    // using it in between.
    let _lock = match profile.open_with(LOCK, &options) {
        Ok(lock) => {
            let lock = lock.into_std();
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(false),
                Err(TryLockError::Error(error)) => return Err(error),
            }
            if age < ages.unlocked {
                return Ok(false);
            }
            Some(lock)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if age < ages.without_lock {
                return Ok(false);
            }
            None
        }
        Err(error) => return Err(error),
    };
    profile.remove_open_dir_all()?;
    Ok(true)
}

/// Waits for the host. The launcher stays alive for a hang-up or a
/// termination request and passes it on, so it can remove the profile
/// after Midnight Commander exits. Ctrl+C and Ctrl+\ reach Midnight
/// Commander from the terminal and do not stop the launcher.
pub(super) fn wait(mut child: Child, signals: &Signals) -> io::Result<ExitStatus> {
    let pid = Pid::from_child(&child);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        for (flag, signal) in [
            (&signals.hangup, Signal::HUP),
            (&signals.terminate, Signal::TERM),
        ] {
            if flag.swap(false, Ordering::Relaxed) {
                let _ = kill_process(pid, signal);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Signal flags registered before the host starts, so there is no moment
/// when a signal ends the launcher with the profile in place.
pub(super) struct Signals {
    hangup: Arc<AtomicBool>,
    terminate: Arc<AtomicBool>,
    registered: Vec<signal_hook::SigId>,
}

impl Signals {
    pub(super) fn register() -> io::Result<Self> {
        let hangup = Arc::new(AtomicBool::new(false));
        let terminate = Arc::new(AtomicBool::new(false));
        let ignored = Arc::new(AtomicBool::new(false));
        let mut signals = Self {
            hangup: Arc::clone(&hangup),
            terminate: Arc::clone(&terminate),
            registered: Vec::new(),
        };
        for (signal, flag) in [
            (SIGHUP, hangup),
            (SIGTERM, terminate),
            (SIGINT, Arc::clone(&ignored)),
            (SIGQUIT, ignored),
        ] {
            signals
                .registered
                .push(signal_hook::flag::register(signal, flag)?);
        }
        Ok(signals)
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for id in self.registered.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Ages = Ages {
        unlocked: Duration::ZERO,
        without_lock: Duration::from_secs(24 * 60 * 60),
    };

    fn age(path: &Path, seconds: u64) {
        File::open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(seconds))
            .unwrap();
    }

    // Production intentionally lets Midnight Commander inherit this descriptor.
    // Parallel tests can spawn unrelated children in the same interval. Model
    // an ended session explicitly, even if a child still has a duplicate.
    fn leave_unlocked(session: Session) -> std::path::PathBuf {
        session._lock.unlock().unwrap();
        session.profile.keep()
    }

    #[test]
    fn a_profile_whose_lock_is_free_is_removed_and_a_held_one_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let held = start(temp.path()).unwrap();
        let ended = start(temp.path()).unwrap();
        std::fs::write(ended.path().join("left"), b"x").unwrap();
        let _inherited = ended._lock.try_clone().unwrap();
        let ended_path = leave_unlocked(ended);

        assert_eq!(sweep(temp.path(), NOW), 1);
        assert!(!ended_path.exists());
        assert!(held.path().exists());
        drop(held);
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_new_profile_and_a_profile_without_a_lock_wait_before_removal() {
        let temp = tempfile::tempdir().unwrap();
        let ended = start(temp.path()).unwrap();
        let path = leave_unlocked(ended);
        assert_eq!(sweep(temp.path(), AGES), 0, "a minute has not passed");
        age(&path, 120);
        assert_eq!(sweep(temp.path(), AGES), 1);

        let old = temp.path().join(format!("{PREFIX}old"));
        std::fs::create_dir(&old).unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o700)).unwrap();
        age(&old, 120);
        assert_eq!(sweep(temp.path(), AGES), 0, "an earlier version may run");
        age(&old, 2 * 24 * 60 * 60);
        assert_eq!(sweep(temp.path(), AGES), 1);
    }

    #[test]
    fn other_names_links_and_open_folders_are_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let other = temp.path().join("other");
        std::fs::create_dir(&other).unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
        let target = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(target.path(), temp.path().join(format!("{PREFIX}link")))
            .unwrap();
        let shared = temp.path().join(format!("{PREFIX}shared"));
        std::fs::create_dir(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        for path in [&other, &shared] {
            age(path, 3 * 24 * 60 * 60);
        }
        assert_eq!(sweep(temp.path(), NOW), 0);
        assert!(other.exists() && shared.exists() && target.path().exists());
    }
}
