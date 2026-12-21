//! Windows Cloud Files boundary for the out-of-process archive reader.
//! A single helper owns one registration. No archive parser runs in Explorer.

mod access;
mod members;
mod read;
mod registration;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use windows_api::Win32::System::Com::CoCreateGuid;

use self::registration::Registration;

/// Entry numbers are opaque for Windows. The source maps them back to its
/// checked archive listing, including hard link targets.
pub struct Entry {
    pub id: u64,
    pub name: String,
    /// None identifies a directory. Empty files have Some(0).
    pub size: Option<u64>,
    pub modified: Option<i64>,
}

/// Each request has an independent, monotonic cancellation flag.
pub trait Source: Send + Sync + 'static {
    fn current(&self) -> bool;
    fn children(&self, parent: u64) -> io::Result<Vec<Entry>>;
    fn read(
        &self,
        id: u64,
        offset: u64,
        count: usize,
        canceled: Arc<AtomicBool>,
    ) -> io::Result<Vec<u8>>;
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
    stop: mpsc::Sender<()>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    fn start(
        name: &str,
        interval: Duration,
        mut poll: impl FnMut() + Send + 'static,
    ) -> io::Result<Self> {
        let (stop, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(interval) {
                    poll();
                }
            })?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Default)]
struct Views {
    active: Mutex<BTreeMap<u64, View>>,
    retiring: Mutex<BTreeMap<u64, PathBuf>>,
}

impl Views {
    fn active(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, View>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn retiring(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, PathBuf>> {
        self.retiring.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn retire(&self, folder: Folder) -> io::Result<()> {
        read::STATE.detach(folder.id);
        // Never list a detached view. A reader without delete sharing
        // can keep the placeholder alive until its last handle closes.
        if let Err(error) = members::remove(&folder.path, folder.id) {
            self.retiring().insert(folder.id, folder.path);
            if error.raw_os_error() != Some(32) {
                return Err(error);
            }
        }
        Ok(())
    }

    fn close(&self, id: u64) -> io::Result<()> {
        let view = self.active().remove(&id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The archive folder is no longer open.",
            )
        })?;
        self.retire(view.folder)
    }

    fn retry(&self) {
        let paths = self.retiring().clone();
        for (id, path) in paths {
            if members::remove(&path, id).is_ok() {
                self.retiring().remove(&id);
            }
        }
    }

    fn poll(&self) {
        // Do not block list or publication on filesystem checks.
        let sources: Vec<_> = self
            .active()
            .iter()
            .map(|(&id, view)| (id, view.source.clone()))
            .collect();
        for (id, source) in sources {
            if !source.current() {
                let _ = self.close(id);
            }
        }
        self.retry();
    }
}

/// Use on the helper's command thread. Cloud callbacks own references to
/// active sources, never the surrounding desktop window or its handles.
pub struct Root {
    monitor: Worker,
    progress: Worker,
    views: Arc<Views>,
    registration: Registration,
}

impl Root {
    pub fn start() -> io::Result<Self> {
        let registration = Registration::start()?;
        let views = Arc::new(Views::default());
        let observer = views.clone();
        let monitor = Worker::start(
            "archive-folder-monitor",
            Duration::from_millis(250),
            move || observer.poll(),
        )?;
        let progress = Worker::start("archive-folder-progress", Duration::from_secs(5), || {
            read::STATE.report()
        })?;
        Ok(Self {
            monitor,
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

    pub fn count(&self) -> usize {
        self.views.active().len() + self.views.retiring().len()
    }

    pub fn open(
        &mut self,
        label: &str,
        source: Arc<dyn Source>,
        canceled: &dyn Fn() -> bool,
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
        let build = members::publish(base, &folder, source.as_ref(), canceled).and_then(|()| {
            if canceled() || !source.current() {
                Err(io::Error::other(
                    "The archive changed or opening was canceled.",
                ))
            } else {
                Ok(())
            }
        });
        if let Err(error) = build {
            let _ = self.views.retire(folder);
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
        self.views.close(id)
    }

    pub fn stop(mut self) -> io::Result<()> {
        drop(self.monitor);
        let mut result = Ok(());
        let ids: Vec<_> = self.views.active().keys().copied().collect();
        for id in ids {
            if let Err(error) = self.views.close(id) {
                result = Err(error);
            }
        }
        self.views.retry();
        drop(self.progress);
        let stopped = self.registration.stop();
        result.and(stopped)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}
