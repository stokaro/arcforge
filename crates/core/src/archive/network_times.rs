//! The times of files that were just written to a network volume (#1064).
//!
//! After a write, the client of a network volume goes on showing the time at
//! which it wrote the file, by the clock of this computer. The server gives
//! the file its own time, a few milliseconds later or, with another clock,
//! any time. The client finds that out when its copy of the attributes
//! expires or when the file is opened again. So a plan that looks at the
//! name keeps the first time, the writer that opens the file finds the
//! second, and a file that nobody touched looks changed.
//!
//! Measured with a file that one program wrote and closed:
//!
//! - SMB on macOS 27.3: the name keeps the client's time for about 2.5 s. A
//!   new handle has the server's time at once.
//! - SMB on Linux, with Samba: the client closes the file on the server
//!   about a second after the program did, and Samba gives the file its last
//!   time then, a second after the write. A flush lets Samba set it at once,
//!   and a forced look at the attributes shows it. The time of a folder also
//!   needs the forced look.
//! - NFS and FUSE on both: no difference once the file is closed.
//!
//! So the plan asks the server, before it keeps the time of a file. There is
//! nothing to wait for, and the checks that the writer makes stay as strict
//! as on a local disk.

use std::borrow::Borrow;
use std::fs::File;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Dir, Metadata, MetadataExt as _, OpenOptions, OpenOptionsExt as _};

use super::network_flush::Volume;

/// A file modified longer ago has the server's time by now. NFS keeps
/// attributes for at most a minute unless a mount asks for more, and SMB for
/// a few seconds.
const RECENT: Duration = Duration::from_secs(120);

/// The metadata `found` of the file or folder `name` in the folder that
/// `parent` opens, at `path`, as the server has it. Only what was modified a
/// moment ago on a network volume is opened for it. When that fails, or
/// something else has the name by now, `found` stays: whoever opens the file
/// next reports it.
pub(super) fn settled<D: Borrow<Dir>>(
    found: Metadata,
    path: &Path,
    parent: impl FnOnce() -> io::Result<D>,
    name: &std::ffi::OsStr,
) -> Metadata {
    let kind = found.file_type();
    if !(kind.is_file() || kind.is_dir())
        || !modified_recently(&found)
        || Volume::at(path) == Volume::Local
    {
        return found;
    }
    let asked = parent().and_then(|parent| {
        let parent: &Dir = parent.borrow();
        let file = if kind.is_dir() {
            parent.open_dir_nofollow(name)?.into_std_file()
        } else {
            let mut options = OpenOptions::new();
            // A pipe that took the name must not block the open.
            options
                .read(true)
                .follow(FollowSymlinks::No)
                .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
            parent.open_with(name, &options)?.into_std()
        };
        #[cfg(test)]
        test_server::asked(path);
        ask_server(&file, kind.is_file());
        file.metadata().map(Metadata::from_just_metadata)
    });
    match asked {
        Ok(now) if (now.dev(), now.ino()) == (found.dev(), found.ino()) => now,
        _ => found,
    }
}

fn modified_recently(metadata: &Metadata) -> bool {
    metadata.modified().is_ok_and(|modified| {
        // A time that is still to come is one of another clock.
        SystemTime::now()
            .duration_since(modified.into_std())
            .map_or(true, |age| age < RECENT)
    })
}

/// Have the client of the volume read the attributes of `file` again.
/// Outside Linux the open did that.
fn ask_server(file: &File, flush: bool) {
    #[cfg(target_os = "linux")]
    {
        refresh(file);
        if flush && super::network_flush::is_smb(file) {
            flush_once(file);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (file, flush);
}

/// Let the SMB server set the last time of `file` now, not when the client
/// closes the file there. The program that wrote the file closed it, which
/// wrote its data to the server, so there is no more than the request to
/// wait for. As long as the client has the file open there, each flush sets
/// the time once more, so a file that still has the time of its last flush
/// is not flushed again: an earlier plan may hold that time.
#[cfg(target_os = "linux")]
fn flush_once(file: &File) {
    use std::collections::HashMap;
    use std::os::unix::fs::MetadataExt as _;
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::time::Instant;

    type Flushed = HashMap<(u64, u64), (SystemTime, Instant)>;
    static FLUSHED: Mutex<Option<Flushed>> = Mutex::new(None);

    fn flushed() -> MutexGuard<'static, Option<Flushed>> {
        FLUSHED.lock().unwrap_or_else(PoisonError::into_inner)
    }
    let time = || -> io::Result<_> {
        let metadata = file.metadata()?;
        Ok(((metadata.dev(), metadata.ino()), metadata.modified()?))
    };
    let known = time().is_ok_and(|(key, now)| {
        flushed()
            .as_ref()
            .and_then(|flushed| flushed.get(&key))
            .is_some_and(|(last, _)| *last == now)
    });
    if known {
        return;
    }
    let _ = rustix::fs::fsync(file);
    refresh(file);
    if let Ok((key, now)) = time() {
        let mut flushed = flushed();
        let flushed = flushed.get_or_insert_default();
        if flushed.len() >= 4096 {
            // By then the client has closed the file on the server, unless a
            // mount asks for more than the usual second.
            flushed.retain(|_, (_, at)| at.elapsed() < RECENT);
        }
        flushed.insert(key, (now, Instant::now()));
    }
}

/// Have the client of the volume read the attributes of `file` from the
/// server again. On a local volume it reads them as they are.
///
/// Also for a file that ArcForge wrote: when the last handle that wrote it
/// closes, the client of SMB on Linux shows the time of the close, and takes
/// the server's time a second later. And FUSE counts a hard link that was
/// removed for up to a second more.
#[cfg(target_os = "linux")]
pub(super) fn refresh(file: &File) {
    use rustix::fs::{AtFlags, StatxFlags, statx};
    let _ = statx(
        file,
        "",
        AtFlags::EMPTY_PATH | AtFlags::STATX_FORCE_SYNC,
        StatxFlags::BASIC_STATS,
    );
}

/// A server that gives a file its time when the file is first opened.
#[cfg(test)]
pub(in crate::archive) mod test_server {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;

    thread_local! {
        static PENDING: RefCell<Vec<(PathBuf, SystemTime)>> = const { RefCell::new(Vec::new()) };
    }

    /// Give the file at `path` the time `time` once it is opened.
    pub(in crate::archive) fn will_set(path: &Path, time: SystemTime) {
        PENDING.with_borrow_mut(|pending| pending.push((path.to_path_buf(), time)));
    }

    /// The files that have not been opened yet.
    pub(in crate::archive) fn pending() -> usize {
        PENDING.with_borrow(Vec::len)
    }

    /// The file at `path` is opened.
    pub(in crate::archive) fn asked(path: &Path) {
        PENDING.with_borrow_mut(|pending| {
            pending.retain(|(file, time)| {
                if file == path {
                    File::open(path).unwrap().set_modified(*time).unwrap();
                }
                file != path
            });
        });
    }
}
