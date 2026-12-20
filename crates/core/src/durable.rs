//! Flushing a file to stable storage before a step that relies on it, such
//! as publishing a saved archive or removing the original of a moved one.
//!
//! `File::sync_all` on macOS is `fcntl(F_FULLFSYNC)`, which also empties the
//! drive's cache, and std does not fall back when a file system refuses it.
//! SMB mounts refuse it with `ENOTSUP`, so every save to such a share failed
//! at its flush. As SQLite and Go do, a refused full flush falls back to a
//! plain `fsync`, which still reaches the server.

use std::io;

/// A file that [`sync_all`] can flush: std's and cap-std's.
pub(crate) trait SyncFile {
    /// The platform's full flush, as `File::sync_all` performs it.
    fn full_sync(&self) -> io::Result<()>;
    /// A plain `fsync`, for a file system that refuses the full flush.
    fn plain_sync(&self) -> io::Result<()>;
}

impl SyncFile for std::fs::File {
    fn full_sync(&self) -> io::Result<()> {
        self.sync_all()
    }

    fn plain_sync(&self) -> io::Result<()> {
        plain_sync(self, || self.sync_data())
    }
}

impl SyncFile for cap_std::fs::File {
    fn full_sync(&self) -> io::Result<()> {
        self.sync_all()
    }

    fn plain_sync(&self) -> io::Result<()> {
        plain_sync(self, || self.sync_data())
    }
}

#[cfg(unix)]
fn plain_sync(
    file: impl std::os::fd::AsFd,
    _other: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    rustix::fs::fsync(file).map_err(io::Error::from)
}

#[cfg(not(unix))]
fn plain_sync<F>(_file: F, other: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    other()
}

/// Flush `file` to stable storage, as `File::sync_all` does, and with a
/// plain `fsync` where the file system refuses the full flush.
pub(crate) fn sync_all(file: &impl SyncFile) -> io::Result<()> {
    #[cfg(test)]
    FULL_SYNCS.with(|count| count.set(count.get() + 1));
    #[cfg(test)]
    if FAIL_NEXT_SYNC.take() {
        return Err(io::Error::other("test failure flushing the staged file"));
    }
    match file.full_sync() {
        Err(error) if full_sync_refused(&error) => file.plain_sync(),
        result => result,
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_NEXT_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The full flushes this thread asked for, for tests that count them.
    pub(crate) static FULL_SYNCS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Flush one of several files written in turn, before any of them is
/// relied on: its data with a plain `fsync`, and for the `last` file the
/// full flush, which on macOS also empties the drive's cache and so covers
/// the files flushed before it. A full flush of each file costs a drive
/// cache flush per file, seconds for a split into a thousand small parts.
/// Elsewhere both are the same flush.
pub(crate) fn sync_in_turn(file: &impl SyncFile, last: bool) -> io::Result<()> {
    if last {
        sync_all(file)
    } else {
        file.plain_sync()
    }
}

/// Whether the file system refused `F_FULLFSYNC` rather than failing to
/// write: SMB says `ENOTSUP`, and some others `ENOTTY` or `EINVAL`.
#[cfg(target_vendor = "apple")]
fn full_sync_refused(error: &io::Error) -> bool {
    use rustix::io::Errno;
    [Errno::NOTSUP, Errno::NOTTY, Errno::INVAL]
        .iter()
        .any(|refused| error.raw_os_error() == Some(refused.raw_os_error()))
}

#[cfg(not(target_vendor = "apple"))]
fn full_sync_refused(_error: &io::Error) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A file whose full flush fails with the OS error `full`.
    struct Failing {
        full: i32,
        plain_called: Cell<bool>,
    }

    impl SyncFile for Failing {
        fn full_sync(&self) -> io::Result<()> {
            Err(io::Error::from_raw_os_error(self.full))
        }

        fn plain_sync(&self) -> io::Result<()> {
            self.plain_called.set(true);
            Ok(())
        }
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_refused_full_flush_falls_back_to_a_plain_one() {
        for refused in [
            rustix::io::Errno::NOTSUP,
            rustix::io::Errno::NOTTY,
            rustix::io::Errno::INVAL,
        ] {
            let file = Failing {
                full: refused.raw_os_error(),
                plain_called: Cell::new(false),
            };
            sync_all(&file).unwrap();
            assert!(file.plain_called.get());
        }
    }

    #[test]
    fn a_write_error_from_the_full_flush_is_reported() {
        // EIO on Unix, ERROR_ACCESS_DENIED on Windows: neither is a refusal.
        let file = Failing {
            full: 5,
            plain_called: Cell::new(false),
        };
        assert!(sync_all(&file).is_err());
        assert!(!file.plain_called.get());
    }

    #[test]
    fn a_local_file_is_flushed() {
        let path = std::env::temp_dir().join(format!(
            "arcforge-durable-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let file = std::fs::File::create(&path).unwrap();
        sync_all(&file).unwrap();
        drop(file);
        std::fs::remove_file(&path).unwrap();
    }
}
