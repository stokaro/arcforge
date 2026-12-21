//! Accept a move only for one regular file whose descriptor we kept.
//! The normal provider checks stay path-bound. Never look for archives
//! by name, or treat a matching listing as proof of unchanged contents.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::ErrorKind;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::OFlags;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, Reader, WatchFlags};

pub(super) struct Pin {
    file: File,
    original: PathBuf,
    current: PathBuf,
    initial: Metadata,
    events: OwnedFd,
    watch: i32,
}

fn descriptor(file: &File) -> PathBuf {
    format!("/proc/self/fd/{}", file.as_raw_fd()).into()
}

fn missing(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

impl Pin {
    /// Start observing before opening the provider. Unavailable inotify,
    /// procfs, aliases or an unsupported file retain strict path checks.
    pub(super) fn start(path: &Path) -> Option<Self> {
        let path = std::path::absolute(path).ok()?;
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(&path)
            .ok()?;
        let initial = file.metadata().ok()?;
        if !initial.is_file() || initial.nlink() != 1 {
            return None;
        }
        let proc = descriptor(&file);
        if fs::read_link(&proc).ok()? != path {
            return None;
        }
        let events = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
        let watch = inotify::add_watch(
            &events,
            &proc,
            WatchFlags::MOVE_SELF
                | WatchFlags::ATTRIB
                | WatchFlags::CLOSE_WRITE
                | WatchFlags::MODIFY
                | WatchFlags::DELETE_SELF,
        )
        .ok()?;
        Some(Self {
            file,
            current: path.clone(),
            original: path,
            initial,
            events,
            watch,
        })
    }

    fn same_file(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|m| {
            let a = &self.initial;
            m.is_file()
                && m.nlink() == 1
                && m.dev() == a.dev()
                && m.ino() == a.ino()
                && m.mode() == a.mode()
                && m.uid() == a.uid()
                && m.gid() == a.gid()
                && m.len() == a.len()
                && m.mtime() == a.mtime()
                && m.mtime_nsec() == a.mtime_nsec()
        })
    }

    // Reject a write (including a restored mtime), a status change, a
    // removed watch, overflow or any ambiguity. Events may coalesce.
    fn events_match(&self, expect_move: bool) -> bool {
        let mut buf = [MaybeUninit::uninit(); 512];
        let mut reader = Reader::new(&self.events, &mut buf);
        let mut moved = false;
        for _ in 0..32 {
            match reader.next() {
                Ok(event) if event.wd() == self.watch && event.events() == ReadFlags::MOVE_SELF => {
                    moved = true;
                }
                Err(rustix::io::Errno::AGAIN) => return expect_move == moved,
                _ => return false,
            }
        }
        false
    }

    pub(super) fn attached(&self) -> bool {
        self.same_file(&self.current) && self.events_match(false)
    }

    pub(super) fn original_free(&self) -> bool {
        self.current == self.original || missing(&self.original)
    }

    pub(super) fn moved_to(&self) -> Option<PathBuf> {
        let next = fs::read_link(descriptor(&self.file)).ok()?;
        (self.current != next
            && missing(&self.current)
            && self.same_file(&next)
            && self.events_match(true))
        .then_some(next)
    }

    /// Check both ends again after the new provider has opened.
    pub(super) fn confirm(&mut self, next: &Path) -> bool {
        if self.current != next && !missing(&self.current) {
            return false;
        }
        if !self.same_file(next)
            || !fs::read_link(descriptor(&self.file)).is_ok_and(|p| p == next)
            || !self.events_match(false)
        {
            return false;
        }
        self.current = next.to_owned();
        self.original_free()
    }
}
