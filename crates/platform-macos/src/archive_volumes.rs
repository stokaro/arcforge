//! Archives as read-only volumes in Finder. macOS attaches a disk image whose
//! bytes come from this process over the loopback address. See
//! `docs/decisions/finder-archive-volume.md`.
//!
//! No archive parser runs here. A [`Source`] computes the bytes.

mod image;
mod owner;
mod server;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use server::Server;

/// The bytes of one disk image. Reads arrive on several threads.
pub trait Source: Send + Sync + 'static {
    /// Whether the archive is still the one that was opened.
    fn current(&self) -> bool;
    /// The size of the image. It never changes.
    fn size(&self) -> u64;
    /// The bytes at `offset`, at least one and at most `limit`. macOS gives
    /// up after 60 seconds and tells the program about an error. It repeats
    /// a slow request, so the work for it should go on.
    fn read(&self, offset: u64, limit: usize) -> io::Result<Vec<u8>>;
    /// End the running reads with an error. A program that waits for one
    /// would keep the volume busy.
    fn interrupt(&self);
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
    server: Server,
}

const PREFIX: &str = "arcforge-volumes-";
const LOCK: &str = "lock";

/// The volumes of one process, in a folder that no other account can enter.
pub struct Root {
    base: PathBuf,
    /// Held as long as this process lives.
    _lock: File,
    views: BTreeMap<u64, View>,
}

fn number() -> io::Result<u64> {
    let mut bytes = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(u64::from_ne_bytes(bytes))
}

/// Remove a base folder and what is mounted in it. Never look into a mounted
/// volume, and never delete anything but empty folders and the lock.
fn remove(base: &Path) -> io::Result<()> {
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        if path.file_name().is_some_and(|name| name != LOCK) {
            image::eject(&path, true)?;
            // The system may have removed it already.
            let _ = fs::remove_dir(&path);
        }
    }
    let _ = fs::remove_file(base.join(LOCK));
    fs::remove_dir(base)
}

/// Take away what a killed process left behind.
fn recover(parent: &Path) {
    let entries = fs::read_dir(parent).into_iter().flatten().flatten();
    for entry in entries {
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX);
        if !ours || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let base = entry.path();
        // Without a lock file its process is still starting.
        let lock = File::open(base.join(LOCK));
        if lock.is_ok_and(|lock| lock.try_lock().is_ok()) {
            let _ = remove(&base);
        }
    }
}

impl Root {
    pub fn start() -> io::Result<Self> {
        // The folder of this account, unless somebody changed it.
        let parent = std::env::temp_dir().canonicalize()?;
        recover(&parent);
        let base = parent.join(format!("{PREFIX}{:016x}", number()?));
        DirBuilder::new().mode(0o700).create(&base)?;
        let lock = File::create_new(base.join(LOCK))?;
        lock.lock()?;
        Ok(Self {
            base,
            _lock: lock,
            views: BTreeMap::new(),
        })
    }

    /// The volumes that are still there. The user can eject one in Finder.
    pub fn folders(&mut self) -> Vec<Folder> {
        self.views
            .retain(|_, view| image::is_mounted(&view.folder.path));
        let folders = self.views.values().map(|view| view.folder.clone());
        folders.collect()
    }

    /// Volumes, including those the user has ejected since the last look.
    pub fn count(&self) -> usize {
        self.views.len()
    }

    /// Nothing is counted here. The system lists a folder when it needs it.
    pub fn open(
        &mut self,
        label: &str,
        source: Arc<dyn Source>,
        canceled: &dyn Fn() -> bool,
        _progress: &dyn Fn(u64, u64),
    ) -> io::Result<Folder> {
        if label.is_empty() || label == LOCK || label.starts_with('.') || label.contains('/') {
            return Err(io::Error::other("Invalid archive name."));
        }
        let mut path = self.base.join(label);
        for n in 2..=1000 {
            if !path.try_exists()? {
                break;
            }
            path = self.base.join(format!("{label} ({n})"));
        }
        let server = Server::start(Arc::clone(&source))?;
        DirBuilder::new().mode(0o700).create(&path)?;
        let attached = image::attach(&server.url(), &path, &|pid| server.admit(pid), canceled);
        if let Err(error) = attached {
            source.interrupt();
            drop(server);
            let _ = fs::remove_dir(&path);
            return Err(error);
        }
        server.attached();
        let folder = Folder {
            id: number()?,
            label: label.to_owned(),
            path,
        };
        let view = View {
            folder: folder.clone(),
            source,
            server,
        };
        if canceled() || !view.source.current() {
            self.end(view, true)?;
            return Err(io::Error::other(
                "The archive changed or opening was canceled.",
            ));
        }
        self.views.insert(folder.id, view);
        Ok(folder)
    }

    /// Eject the volume, or give it back if a program uses it.
    fn end(&mut self, view: View, force: bool) -> io::Result<()> {
        view.source.interrupt();
        if let Err(error) = image::eject(&view.folder.path, force) {
            self.views.insert(view.folder.id, view);
            return Err(error);
        }
        drop(view.server);
        let _ = fs::remove_dir(&view.folder.path);
        Ok(())
    }

    /// Fails while a program has a file of the volume open.
    pub fn close(&mut self, id: u64) -> io::Result<()> {
        let view = self.views.remove(&id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The archive folder is no longer open.",
            )
        })?;
        self.end(view, false)
    }

    /// Show the volume in Finder.
    pub fn show(&self, id: u64, _canceled: &dyn Fn() -> bool) -> io::Result<()> {
        let view = self
            .views
            .get(&id)
            .ok_or_else(|| io::Error::other("The archive folder is no longer open."))?;
        if !view.source.current() {
            return Err(io::Error::other("The archive changed. Open it again."));
        }
        let status = Command::new("/usr/bin/open")
            .arg(&view.folder.path)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("Finder did not open the archive folder."));
        }
        Ok(())
    }

    /// Eject everything. Nobody can read a volume after this process, so a
    /// program that still uses one loses it.
    pub fn stop(mut self) -> io::Result<()> {
        for (_, view) in std::mem::take(&mut self.views) {
            let id = view.folder.id;
            if self.end(view, false).is_err()
                && let Some(view) = self.views.remove(&id)
            {
                self.end(view, true)?;
            }
        }
        remove(&self.base)
    }
}
