//! Archives as read-only volumes in Finder. macOS attaches a disk image whose
//! bytes come from this process over the loopback address. See
//! `docs/decisions/finder-archive-volume.md`.
//!
//! No archive parser runs here. A [`Source`] computes the bytes.

mod image;
mod owner;
mod pin;
mod server;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpStream};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

pub use pin::Pin;

use image::Image;
use server::Server;

/// The bytes of one disk image. Reads arrive on several threads.
pub trait Source: Send + Sync + 'static {
    /// Whether the archive is still the one that was opened, also under
    /// another name.
    fn current(&self) -> bool;
    /// The size of the image. It never changes.
    fn size(&self) -> u64;
    /// The bytes at `offset`, at least one and at most `limit`. A program
    /// waits up to ten minutes for them. The work for a read should go on
    /// after that, so that the next attempt finds the data.
    fn read(&self, offset: u64, limit: usize) -> io::Result<Vec<u8>>;
    /// End the running reads with an error, and refuse others until
    /// [`resume`](Self::resume). A program that waits for one would keep the
    /// volume busy for as long.
    fn pause(&self);
    /// Without a pause before it, this changes nothing.
    fn resume(&self);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Folder {
    pub id: u64,
    pub label: String,
    pub path: PathBuf,
}

struct View {
    folder: Folder,
    image: Image,
    source: Arc<dyn Source>,
    server: Server,
    watch: Watch,
    /// When the volume of a lost archive could not be ejected.
    refused: Option<Instant>,
}

/// Look at an archive this often.
const LOOK: Duration = Duration::from_secs(2);
/// A disk or a server can be gone for a moment. The archive is lost after
/// this many looks without it.
const LOOKS: u32 = 5;
/// Try again to eject the volume of a lost archive while a program uses it.
const AGAIN: Duration = Duration::from_secs(10);

/// Notices that an archive is gone. Its place may not answer for a long
/// time, so this has a thread of its own.
struct Watch {
    lost: Arc<AtomicBool>,
    /// The thread ends with it.
    _running: mpsc::Sender<()>,
}

impl Watch {
    fn start(source: Arc<dyn Source>, look: Duration) -> io::Result<Self> {
        let lost = Arc::new(AtomicBool::new(false));
        let (running, stopped) = mpsc::channel();
        let found = Arc::clone(&lost);
        thread::Builder::new()
            .name("archive-volume-watch".into())
            .spawn(move || {
                let mut missing = 0;
                while stopped.recv_timeout(look) == Err(mpsc::RecvTimeoutError::Timeout) {
                    missing = if source.current() { 0 } else { missing + 1 };
                    found.store(missing >= LOOKS, Ordering::Release);
                }
            })?;
        Ok(Self {
            lost,
            _running: running,
        })
    }
}

const PREFIX: &str = "arcforge-volumes-";
const LOCK: &str = "lock";
/// A process makes the lock right after its folder.
const STARTING: Duration = Duration::from_secs(60);

/// `diskimagesiod` reads an image from a server since macOS 13.
pub fn supported() -> bool {
    objc2::available!(macos = 13.0)
}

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

/// Remove a base folder. Never look into a mounted volume, and never delete
/// anything but empty folders and the lock. The lock goes last, because
/// nobody takes away a volume without one.
fn remove(base: &Path) -> io::Result<()> {
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        if path.file_name().is_some_and(|name| name != LOCK) {
            match fs::remove_dir(&path) {
                // The system may have removed it already.
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    let _ = fs::remove_file(base.join(LOCK));
    fs::remove_dir(base)
}

/// The base folder that is part of an address, and the server's port.
fn origin(url: &str) -> Option<(&str, u16)> {
    let (port, path) = url.strip_prefix("http://127.0.0.1:")?.split_once('/')?;
    let (base, _) = path.split_once('/')?;
    base.starts_with(PREFIX)
        .then_some((base, port.parse().ok()?))
}

/// Whether the process that made a base folder has ended.
fn is_abandoned(base: &Path) -> bool {
    match File::open(base.join(LOCK)) {
        Ok(lock) => lock.try_lock().is_ok(),
        // Its process is still starting, unless that was long ago.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let made = fs::metadata(base).and_then(|data| data.modified());
            made.is_ok_and(|made| made.elapsed().is_ok_and(|age| age > STARTING))
        }
        Err(_) => false,
    }
}

/// Take away what a killed process left behind.
fn recover(parent: &Path) {
    let Ok(mut images) = image::attached() else {
        return;
    };
    images.retain(Image::is_own);
    let entries = fs::read_dir(parent).into_iter().flatten().flatten();
    for entry in entries {
        let name = entry.file_name();
        let ours = name.to_string_lossy().starts_with(PREFIX);
        if !ours || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let base = entry.path();
        let free = is_abandoned(&base);
        images.retain(|image| {
            let here = origin(&image.url).is_some_and(|(base, _)| name == base);
            if here && free {
                let _ = image.detach();
            }
            !here
        });
        if free {
            let _ = remove(&base);
        }
    }
    // The others have no folder any more, or it is somewhere else.
    for image in images {
        let Some((_, port)) = origin(&image.url) else {
            continue;
        };
        if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err() {
            let _ = image.detach();
        }
    }
}

/// A folder for the volume. Finder hides one with a dot in front, and a file
/// system has names of up to 255 bytes.
fn folder_name(label: &str) -> String {
    let label = label.trim_start_matches('.').replace('/', ":");
    let mut end = label.len().min(240);
    while !label.is_char_boundary(end) {
        end -= 1;
    }
    match &label[..end] {
        "" | LOCK => "Archive".into(),
        name => name.into(),
    }
}

fn eject(view: &View, force: bool) -> io::Result<()> {
    let point = &view.folder.path;
    if force || !image::is_mounted(point) {
        view.source.pause();
        return view.image.detach();
    }
    // The eject would fail, but only after its reads were lost.
    let busy = |text: String| io::Error::new(io::ErrorKind::ResourceBusy, text);
    let user = image::user(point, Instant::now() + image::LOOK_UP);
    if let Ok(image::Use::Program(program)) = &user {
        return Err(busy(format!(
            "\u{201c}{program}\u{201d} is using the archive folder."
        )));
    }
    view.source.pause();
    if matches!(user, Ok(image::Use::Service)) {
        return view.image.detach();
    }
    // Without an answer the eject finds out by itself.
    image::eject(point).or_else(|error| {
        // Finder can be faster.
        if image::is_mounted(point) {
            Err(busy(error.to_string()))
        } else {
            view.image.detach()
        }
    })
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
        self.views.retain(|_, view| {
            let mounted = image::is_mounted(&view.folder.path);
            if !mounted {
                // Finder's eject took the image too, a plain unmount did not.
                let _ = view.image.detach();
                let _ = fs::remove_dir(&view.folder.path);
            }
            mounted
        });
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
        let name = folder_name(label);
        let mut path = self.base.join(&name);
        for n in 2..=1000 {
            if !path.try_exists()? {
                break;
            }
            path = self.base.join(format!("{name} ({n})"));
        }
        let base = self.base.file_name().unwrap_or_default().to_string_lossy();
        let server = Server::start(Arc::clone(&source), &base)?;
        DirBuilder::new().mode(0o700).create(&path)?;
        let attached = image::attach(&server.url(), &path, &|pid| server.admit(pid), canceled);
        let image = match attached {
            Ok(image) => image,
            Err(error) => {
                source.pause();
                drop(server);
                let _ = fs::remove_dir(&path);
                return Err(error);
            }
        };
        server.attached();
        let watch = match Watch::start(Arc::clone(&source), LOOK) {
            Ok(watch) => watch,
            Err(error) => {
                source.pause();
                image.detach()?;
                let _ = fs::remove_dir(&path);
                return Err(error);
            }
        };
        let folder = Folder {
            id: number()?,
            label: label.to_owned(),
            path,
        };
        let view = View {
            folder: folder.clone(),
            image,
            source,
            server,
            watch,
            refused: None,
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
        if let Err(error) = eject(&view, force) {
            view.source.resume();
            self.views.insert(view.folder.id, view);
            return Err(error);
        }
        drop(view.server);
        let _ = fs::remove_dir(&view.folder.path);
        Ok(())
    }

    /// The volumes that a program uses, each with the program's name. None
    /// stands for a volume that may have one.
    pub fn users(&self) -> Vec<(String, Option<String>)> {
        let end = Instant::now() + image::LOOK_UP;
        let user = |view: &View| {
            let program = match image::user(&view.folder.path, end) {
                Ok(image::Use::Program(program)) => Some(program),
                Ok(_) => return None,
                Err(_) => None,
            };
            Some((view.folder.label.clone(), program))
        };
        self.views.values().filter_map(user).collect()
    }

    /// Whether the archive is still the file that the volume shows.
    pub fn is_current(&self, id: u64) -> bool {
        self.views
            .get(&id)
            .is_some_and(|view| view.source.current())
    }

    /// Volumes that can only show errors, because somebody deleted or
    /// changed the archive.
    pub fn lost(&self) -> Vec<u64> {
        let lost = |view: &View| view.watch.lost.load(Ordering::Acquire);
        let rows = self.views.iter();
        rows.filter_map(|(id, view)| lost(view).then_some(*id))
            .collect()
    }

    /// Eject the volumes of lost archives. A program that uses one keeps it
    /// until then.
    pub fn close_lost(&mut self) {
        let lost = |view: &View| {
            view.watch.lost.load(Ordering::Acquire)
                && view.refused.is_none_or(|since| since.elapsed() >= AGAIN)
        };
        let ids: Vec<_> = self
            .views
            .iter()
            .filter_map(|(id, view)| lost(view).then_some(*id))
            .collect();
        for id in ids {
            if self.close(id).is_err()
                && let Some(view) = self.views.get_mut(&id)
            {
                view.refused = Some(Instant::now());
            }
        }
    }

    /// Fails while a program has a file of the volume open.
    pub fn close(&mut self, id: u64) -> io::Result<()> {
        self.close_with(id, false)
    }

    /// Take the volume away from the programs that use it. Only the user
    /// can decide that.
    pub fn close_by_force(&mut self, id: u64) -> io::Result<()> {
        self.close_with(id, true)
    }

    fn close_with(&mut self, id: u64, force: bool) -> io::Result<()> {
        let view = self.views.remove(&id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The archive folder is no longer open.",
            )
        })?;
        self.end(view, force)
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
        let mut result = Ok(());
        for (id, view) in std::mem::take(&mut self.views) {
            if self.end(view, false).is_err()
                && let Some(view) = self.views.remove(&id)
                && let Err(error) = self.end(view, true)
            {
                // The others can still go. The next start tries this again.
                result = Err(error);
            }
        }
        result.and_then(|()| remove(&self.base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_archive_name_gives_a_visible_folder() {
        for (label, expected) in [
            ("Field Kit.zip", "Field Kit.zip"),
            (".backup.zip", "backup.zip"),
            ("...", "Archive"),
            ("lock", "Archive"),
            ("a/b.zip", "a:b.zip"),
        ] {
            assert_eq!(folder_name(label), expected);
        }
        let long = "\u{1f4e6}".repeat(63) + ".7z";
        assert_eq!(folder_name(&long).len(), 240);
    }

    #[test]
    fn an_archive_is_lost_only_after_several_looks_without_it() {
        struct Gone(AtomicBool);
        impl Source for Gone {
            fn current(&self) -> bool {
                !self.0.load(Ordering::Acquire)
            }
            fn size(&self) -> u64 {
                0
            }
            fn read(&self, _: u64, _: usize) -> io::Result<Vec<u8>> {
                Err(io::ErrorKind::Unsupported.into())
            }
            fn pause(&self) {}
            fn resume(&self) {}
        }
        let source = Arc::new(Gone(AtomicBool::new(false)));
        let watch = Watch::start(source.clone(), Duration::from_millis(20)).unwrap();
        thread::sleep(Duration::from_millis(200));
        assert!(!watch.lost.load(Ordering::Acquire));
        source.0.store(true, Ordering::Release);
        assert!(!watch.lost.load(Ordering::Acquire));
        let end = Instant::now() + Duration::from_secs(20);
        while !watch.lost.load(Ordering::Acquire) {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        source.0.store(false, Ordering::Release);
        while watch.lost.load(Ordering::Acquire) {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        drop(watch);
        while Arc::strong_count(&source) > 1 {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_base_folder_keeps_its_lock_until_everything_else_is_gone() {
        let work = tempfile::tempdir().unwrap();
        let base = work.path().join("base");
        let held = base.join("Archive.zip/file");
        fs::create_dir_all(&held).unwrap();
        // Its process may be starting.
        assert!(!is_abandoned(&base));
        let lock = File::create(base.join(LOCK)).unwrap();
        lock.lock().unwrap();
        assert!(!is_abandoned(&base));
        drop(lock);
        // A child process started by another test can briefly inherit
        // either the owner's lock or the one taken by the first probe.
        let wait_for_release = || {
            let end = Instant::now() + Duration::from_secs(10);
            while !is_abandoned(&base) {
                assert!(Instant::now() < end);
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for_release();
        assert!(remove(&base).is_err());
        assert!(held.is_dir());
        assert!(base.join(LOCK).is_file());
        wait_for_release();
        fs::remove_dir(held).unwrap();
        remove(&base).unwrap();
        assert!(!base.exists());
        fs::create_dir(&base).unwrap();
        let long_ago = std::time::SystemTime::now() - 2 * STARTING;
        File::open(&base).unwrap().set_modified(long_ago).unwrap();
        assert!(is_abandoned(&base));
    }

    #[test]
    fn an_address_tells_whose_image_it_is() {
        let url = "http://127.0.0.1:49152/arcforge-volumes-00ff/1234.img";
        assert_eq!(origin(url), Some(("arcforge-volumes-00ff", 49152)));
        for other in [
            "http://127.0.0.1:49152/arcforge-volumes-00ff.img",
            "http://127.0.0.1:49152/images/1234.img",
            "http://127.0.0.1:99999/arcforge-volumes-00ff/1234.img",
            "http://example.test:80/arcforge-volumes-00ff/1234.img",
        ] {
            assert_eq!(origin(other), None, "{other}");
        }
    }
}
