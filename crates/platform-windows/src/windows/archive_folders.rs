//! Windows Cloud Files boundary for the out-of-process archive reader.
//! A single helper owns one registration. No archive parser runs in Explorer.

mod access;
mod fill;
mod members;
mod read;
mod registration;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use windows_api::Win32::System::Com::CoCreateGuid;

use self::registration::Registration;

/// How long closing a folder waits for its files to go. A large folder
/// takes longer and goes in the background.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(8);
/// How long the cleanup works on one folder before it turns to the next.
const CLEANUP_TURN: Duration = Duration::from_secs(1);
/// A program without delete sharing still reads a file of the folder.
const ERROR_SHARING_VIOLATION: i32 = 32;

/// Entry numbers are opaque for Windows. The source maps them back to its
/// checked archive listing, including hard link targets.
pub struct Entry {
    pub id: u64,
    pub name: String,
    /// None identifies a directory. Empty files have Some(0).
    pub size: Option<u64>,
    pub modified: Option<i64>,
    /// A directory without children never needs a look at the source.
    pub empty: bool,
}

/// A source sends pieces of this size, and a shorter one only at the end.
pub const TRANSFER_CHUNK: usize = 1 << 20;

/// One request of Windows for a file.
pub trait Transfer {
    /// An independent flag that only ever becomes true.
    fn canceled(&self) -> Arc<AtomicBool>;
    /// Work beside the delivery, in bytes that the source decodes.
    fn decoding(&self, done: u64, total: u64);
    /// Hand over the next piece. No program can read any of them before
    /// the last one arrives, so that one has to wait until all are checked.
    fn send(&self, bytes: &[u8]) -> io::Result<()>;
}

/// Requests arrive on several threads and end independently.
pub trait Source: Send + Sync + 'static {
    fn current(&self) -> bool;
    fn children(&self, parent: u64) -> io::Result<Vec<Entry>>;
    /// Send all `length` bytes of a file from its start.
    fn read(&self, id: u64, length: u64, out: &dyn Transfer) -> io::Result<()>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Folder {
    pub id: u64,
    pub label: String,
    pub path: PathBuf,
}

struct View {
    folder: Folder,
    source: Arc<dyn Source>,
}

/// A per-root worker. Drop and join before disconnecting Cloud Files.
struct Worker {
    wake: Option<mpsc::Sender<()>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    /// Run `poll` after each interval, at once when woken, and again
    /// without a pause while it has more to do.
    fn start(
        name: &str,
        interval: Duration,
        mut poll: impl FnMut() -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let (wake, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let mut more = false;
                while !matches!(
                    rx.recv_timeout(if more { Duration::ZERO } else { interval }),
                    Err(mpsc::RecvTimeoutError::Disconnected)
                ) {
                    more = poll();
                }
            })?;
        Ok(Self {
            wake: Some(wake),
            handle: Some(handle),
        })
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.send(());
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.wake.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// A closed folder whose files are not all gone yet.
struct Retiring {
    path: PathBuf,
    /// None until the first attempt.
    failed: Option<io::Error>,
    next: Instant,
    delay: Duration,
}

#[derive(Default)]
struct Views {
    active: Mutex<BTreeMap<u64, View>>,
    retiring: Mutex<BTreeMap<u64, Retiring>>,
    /// An attempt to remove a retiring folder has ended.
    attempted: Condvar,
}

impl Views {
    fn active(&self) -> MutexGuard<'_, BTreeMap<u64, View>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn retiring(&self) -> MutexGuard<'_, BTreeMap<u64, Retiring>> {
        self.retiring.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// End all requests now. The cleanup worker removes the files. Never
    /// list a detached view, even while a reader still holds a file.
    fn retire(&self, id: u64, path: PathBuf) {
        read::STATE.detach(id);
        let retiring = Retiring {
            path,
            failed: None,
            next: Instant::now(),
            delay: FIRST_RETRY,
        };
        self.retiring().insert(id, retiring);
    }

    fn close(&self, id: u64) -> io::Result<()> {
        let mut active = self.active();
        let view = active.remove(&id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The archive folder is no longer open.",
            )
        })?;
        // Keep the lock, so that the folder is always in one of the lists.
        self.retire(id, view.folder.path);
        Ok(())
    }

    /// Wait a moment for the files of a closed folder. A reader or a large
    /// folder delays their removal, which is no failure.
    fn removed(&self, id: u64) -> io::Result<()> {
        let untried = |all: &mut BTreeMap<u64, Retiring>| {
            all.get(&id).is_some_and(|one| one.failed.is_none())
        };
        let mut all = self
            .attempted
            .wait_timeout_while(self.retiring(), CLOSE_WAIT, untried)
            .unwrap_or_else(|e| e.into_inner())
            .0;
        match all.get_mut(&id).and_then(|one| one.failed.as_ref()) {
            Some(error) if error.raw_os_error() != Some(ERROR_SHARING_VIOLATION) => {
                Err(io::Error::other(error.to_string()))
            }
            _ => Ok(()),
        }
    }

    /// Give each folder one turn. True if one of them needs another. Only
    /// one thread at a time calls this.
    fn clean(&self, now: Instant) -> bool {
        let mut more = false;
        let due: Vec<_> = self
            .retiring()
            .iter()
            .filter(|(_, one)| one.next <= now)
            .map(|(&id, one)| (id, one.path.clone()))
            .collect();
        for (id, path) in due {
            fill::FILLS.settle(id);
            let result = members::remove(&path, id, Instant::now() + CLEANUP_TURN);
            let mut all = self.retiring();
            match result {
                Ok(true) => {
                    all.remove(&id);
                }
                Ok(false) => more = true,
                Err(error) => {
                    if let Some(one) = all.get_mut(&id) {
                        one.failed = Some(error);
                        one.next = Instant::now() + one.delay;
                        one.delay = (one.delay * 2).min(LAST_RETRY);
                    }
                }
            }
            drop(all);
            self.attempted.notify_all();
        }
        more
    }

    fn poll(&self) {
        // Do not block list or publication on filesystem checks.
        let sources: Vec<_> = self
            .active()
            .iter()
            .map(|(&id, view)| (id, view.source.clone()))
            .collect();
        for (id, source) in sources {
            if fill::FILLS.failed(id) || !source.current() {
                let _ = self.close(id);
            }
        }
    }
}

/// Use on the helper's command thread. Cloud callbacks own references to
/// active sources, never the surrounding desktop window or its handles.
pub struct Root {
    monitor: Worker,
    cleanup: Worker,
    progress: Worker,
    views: Arc<Views>,
    registration: Registration,
}

impl Root {
    pub fn start() -> io::Result<Self> {
        let registration = Registration::start()?;
        let views = Arc::new(Views::default());
        for (id, path) in members::abandoned(registration.path())? {
            views.retire(id, path);
        }
        let observer = views.clone();
        let monitor = Worker::start(
            "archive-folder-monitor",
            Duration::from_millis(250),
            move || {
                observer.poll();
                false
            },
        )?;
        let retired = views.clone();
        let cleanup = Worker::start("archive-folder-cleanup", FIRST_RETRY, move || {
            retired.clean(Instant::now())
        })?;
        let progress = Worker::start("archive-folder-progress", Duration::from_secs(5), || {
            read::STATE.report();
            false
        })?;
        cleanup.wake();
        Ok(Self {
            monitor,
            cleanup,
            progress,
            views,
            registration,
        })
    }

    pub fn folders(&self) -> Vec<Folder> {
        self.views
            .active()
            .values()
            .map(|view| view.folder.clone())
            .collect()
    }

    /// Folders that still exist, including those on their way out.
    pub fn count(&self) -> usize {
        let active = self.views.active();
        active.len() + self.views.retiring().len()
    }

    /// `progress` counts the items of the folder that Explorer shows first.
    pub fn open(
        &mut self,
        label: &str,
        source: Arc<dyn Source>,
        canceled: &dyn Fn() -> bool,
        progress: &dyn Fn(u64, u64),
    ) -> io::Result<Folder> {
        members::validate(label)?;
        // SAFETY: the OS generates a new identifier with no caller buffers.
        let id = unsafe { CoCreateGuid()? }.to_u128() as u64;
        if id == 0
            || self.views.active().contains_key(&id)
            || self.views.retiring().contains_key(&id)
        {
            return Err(io::Error::other("Could not allocate an archive folder."));
        }
        let base = self.registration.path();
        let mut path = base.join(label);
        for n in 2..=1000 {
            if !path.try_exists()? {
                break;
            }
            path = base.join(format!("{label} ({n})"));
        }
        let folder = Folder {
            id,
            label: label.to_owned(),
            path,
        };
        let session = self.registration.state();
        session.attach(id, source.clone());
        let build =
            members::publish(base, &folder, source.as_ref(), canceled, progress).and_then(|()| {
                if canceled() || !source.current() {
                    Err(io::Error::other(
                        "The archive changed or opening was canceled.",
                    ))
                } else {
                    Ok(())
                }
            });
        if let Err(error) = build {
            self.views.retire(id, folder.path);
            self.cleanup.wake();
            return Err(error);
        }
        self.views.active().insert(
            id,
            View {
                folder: folder.clone(),
                source,
            },
        );
        Ok(folder)
    }

    /// Open only the live placeholder, never an arbitrary path passed
    /// through a shell invocation. Check the source again after queueing.
    pub fn show(&self, id: u64, canceled: &dyn Fn() -> bool) -> io::Result<()> {
        let (folder, source) = self
            .views
            .active()
            .get(&id)
            .map(|view| (view.folder.clone(), view.source.clone()))
            .ok_or_else(|| io::Error::other("The archive folder is no longer open."))?;
        if !source.current() {
            return Err(io::Error::other("The archive changed. Open it again."));
        }
        members::show(&folder, canceled)
    }

    pub fn close(&self, id: u64) -> io::Result<()> {
        self.views.close(id)?;
        self.cleanup.wake();
        self.views.removed(id)
    }

    pub fn stop(mut self) -> io::Result<()> {
        drop(self.monitor);
        let ids: Vec<_> = self.views.active().keys().copied().collect();
        for id in ids {
            let _ = self.views.close(id);
        }
        drop(self.cleanup);
        // Give every folder a last chance, whatever its next turn. The next
        // helper takes over what is left as soon as it asks.
        while self.views.clean(Instant::now() + LAST_RETRY) && !self.registration.wanted() {}
        drop(self.progress);
        let result = match self.views.retiring().values_mut().next() {
            Some(one) => Err(one
                .failed
                .take()
                .unwrap_or_else(|| io::ErrorKind::ResourceBusy.into())),
            None => Ok(()),
        };
        let stopped = self.registration.stop();
        result.and(stopped)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}
