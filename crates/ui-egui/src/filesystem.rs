//! Bounded, nonrecursive filesystem navigation independent of archive jobs.
//!
//! Hosts opt in by constructing `FilesystemBrowser`. Tests that only render the
//! workspace never need to discover or scan the real user's directories.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::time::{Duration, Instant, SystemTime};

use arcforge_core::access::{Access, Use};
use arcforge_core::settings::{FavoritePlace, is_not_archive};

const MAX_CACHE: usize = 32;
const MAX_PENDING: usize = 16;
const INITIAL_VISIBLE_ENTRIES: usize = 512;
pub(super) const MAX_VISIBLE_ENTRIES: usize = 4096;
const MAX_PATH_BYTES: usize = 128 * 1024;
const WATCH_INTERVAL: Duration = Duration::from_secs(1);
/// Most bytes read from a folder's `.hidden` list on Linux.
const MAX_HIDDEN_LIST_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub label: String,
    pub custom: bool,
    pub status: PlaceStatus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlaceStatus {
    Checking,
    Available,
    Missing,
    Unavailable(String),
}

impl PlaceStatus {
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Checking => Some("Checking…"),
            Self::Available => None,
            Self::Missing => Some("Location is unavailable"),
            Self::Unavailable(error) => Some(error),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilesystemEntry {
    pub path: PathBuf,
    pub label: String,
    pub is_directory: bool,
    /// A regular file with a .zip extension, not a claim that its ZIP is valid.
    pub is_supported_archive: bool,
}

#[derive(Clone, Debug)]
pub struct DirectoryListing {
    pub entries: Vec<FilesystemEntry>,
    pub truncated: bool,
    pub more: bool,
    pub error: Option<String>,
    /// The App Sandbox keeps the folder from this edition until the user
    /// allows it.
    pub refused: bool,
    pub generation: u64,
}

impl DirectoryListing {
    /// An observed count for a complete immediate directory scan only.
    pub fn supported_archive_count(&self) -> Option<usize> {
        (!self.truncated && self.error.is_none()).then(|| {
            self.entries
                .iter()
                .filter(|entry| entry.is_supported_archive)
                .count()
        })
    }
}

#[derive(Clone, Copy)]
struct ScanLimits {
    entries: usize,
    metadata_bytes: usize,
    elapsed: Duration,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            entries: INITIAL_VISIBLE_ENTRIES,
            metadata_bytes: 1024 * 1024,
            elapsed: Duration::from_millis(500),
        }
    }
}

/// What a listing has besides folders and archives.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Show {
    /// Entries the platform hides.
    hidden: bool,
    /// The later volumes of a set whose first volume is listed.
    every_volume: bool,
    /// Extensions of files that are not listed, though they hold archives.
    not_archives: Arc<Vec<String>>,
}

#[derive(Default)]
struct Roots {
    places: Vec<Place>,
    error: Option<String>,
}

struct Request {
    path: PathBuf,
    generation: u64,
    cancelled: Arc<AtomicBool>,
    entry_limit: usize,
    show: Show,
    access: Access,
}

enum Reply {
    Roots(Roots),
    Listing {
        path: PathBuf,
        listing: DirectoryListing,
    },
    Watched {
        generation: u64,
        observations: Vec<(PathBuf, PathObservation, bool)>,
    },
}

struct Cached {
    generation: u64,
    entry_limit: usize,
    listing: Option<DirectoryListing>,
    pending: bool,
    cancelled: Arc<AtomicBool>,
}

struct Worker {
    requests: SyncSender<Request>,
    replies: Receiver<Reply>,
    watches: mpsc::Sender<WatchSet>,
}

struct WatchSet {
    generation: u64,
    paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PathObservation {
    Available {
        modified: Option<SystemTime>,
        len: u64,
    },
    Missing,
    Unavailable(String),
}

pub struct FilesystemBrowser {
    roots: Roots,
    system_places: Vec<Place>,
    custom_places: Vec<Place>,
    roots_pending: bool,
    worker: Option<Worker>,
    shutdown: Arc<AtomicBool>,
    cache: BTreeMap<PathBuf, Cached>,
    recent: VecDeque<PathBuf>,
    pending: VecDeque<Request>,
    generation: u64,
    watch_generation: u64,
    watched: BTreeSet<PathBuf>,
    show: Show,
    access: Access,
}

impl FilesystemBrowser {
    /// Starts one independent filesystem worker. No filesystem I/O runs here.
    pub fn new(context: egui::Context) -> std::io::Result<Self> {
        Self::start(context, discover_roots)
    }

    /// The same worker without the platform's places, so a test lists only
    /// the folders it pins and never the user's own.
    #[cfg(test)]
    pub(crate) fn without_platform_places(context: egui::Context) -> std::io::Result<Self> {
        Self::start(context, |_| Roots::default())
    }

    /// The same worker with `places` as the platform's places.
    #[cfg(test)]
    pub(crate) fn with_places(context: egui::Context, places: Vec<Place>) -> std::io::Result<Self> {
        Self::start(context, move |_| Roots {
            places,
            ..Roots::default()
        })
    }

    fn start(
        context: egui::Context,
        discover: impl FnOnce(&AtomicBool) -> Roots + Send + 'static,
    ) -> std::io::Result<Self> {
        let (requests, incoming) = mpsc::sync_channel::<Request>(1);
        let (outgoing, replies) = mpsc::sync_channel(1);
        let (watches, watch_updates) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("arcforge-filesystem".into())
            .spawn(move || {
                let roots = discover(&worker_shutdown);
                if worker_shutdown.load(Ordering::Relaxed)
                    || outgoing.send(Reply::Roots(roots)).is_err()
                {
                    return;
                }
                context.request_repaint();
                run_requests(incoming, watch_updates, outgoing, &worker_shutdown, || {
                    context.request_repaint();
                });
            })?;
        // Drop/closed channels stop the worker without blocking a native UI frame.
        drop(thread);
        Ok(Self {
            roots: Roots::default(),
            system_places: Vec::new(),
            custom_places: Vec::new(),
            roots_pending: true,
            worker: Some(Worker {
                requests,
                replies,
                watches,
            }),
            shutdown,
            cache: BTreeMap::new(),
            recent: VecDeque::new(),
            pending: VecDeque::new(),
            generation: 0,
            watch_generation: 0,
            watched: BTreeSet::new(),
            show: Show::default(),
            access: Access::default(),
        })
    }

    /// The folders the user allows a sandboxed edition to list.
    pub fn set_access(&mut self, access: Access) {
        self.access = access;
    }

    /// List entries the platform hides, or leave them out. Every cached
    /// folder is scanned again, so a hidden entry counts toward a folder's
    /// entry limit only while it is shown.
    pub fn set_show_hidden(&mut self, show: bool) {
        self.set_show(Show {
            hidden: show,
            ..self.show.clone()
        });
    }

    /// List every volume of a set, or only the first one.
    pub fn set_list_every_volume(&mut self, every: bool) {
        self.set_show(Show {
            every_volume: every,
            ..self.show.clone()
        });
    }

    /// Leave out files with these extensions, as documents.
    pub fn set_not_archives(&mut self, extensions: Arc<Vec<String>>) {
        self.set_show(Show {
            not_archives: extensions,
            ..self.show.clone()
        });
    }

    fn set_show(&mut self, show: Show) {
        if self.show == show {
            return;
        }
        self.show = show;
        if self.worker.is_none() {
            return;
        }
        let paths: Vec<PathBuf> = self.cache.keys().cloned().collect();
        // At most MAX_CACHE folders, so the queue stays bounded without the
        // per-request limit that protects against repeated user requests.
        for path in paths {
            if self.enqueue(path).is_err() {
                break;
            }
        }
        self.flush();
    }

    pub fn roots(&self) -> &[Place] {
        &self.roots.places
    }

    /// Replace user-managed roots without touching platform roots. Paths and
    /// labels have already been validated by the settings model; filesystem
    /// availability is observed asynchronously by the same bounded worker.
    pub fn set_custom_places(&mut self, places: &[FavoritePlace]) -> Result<(), String> {
        let previous: BTreeMap<PathBuf, PlaceStatus> = self
            .custom_places
            .iter()
            .map(|place| (place.path.clone(), place.status.clone()))
            .collect();
        let next: Vec<Place> = places
            .iter()
            .map(|place| Place {
                path: place.path.clone(),
                label: place.label.clone(),
                custom: true,
                status: previous
                    .get(&place.path)
                    .cloned()
                    .unwrap_or(PlaceStatus::Checking),
            })
            .collect();
        let retained: BTreeSet<PathBuf> = next.iter().map(|place| place.path.clone()).collect();
        for removed in self
            .custom_places
            .iter()
            .filter(|place| !retained.contains(&place.path))
        {
            if let Some(cached) = self.cache.remove(&removed.path) {
                cached.cancelled.store(true, Ordering::Relaxed);
            }
            self.pending.retain(|request| request.path != removed.path);
            self.recent.retain(|path| path != &removed.path);
        }
        self.custom_places = next;
        self.rebuild_roots();
        self.configure_watches()
    }

    /// Observe custom roots and currently expanded folders. This remains a
    /// bounded, nonrecursive metadata check; changes request a fresh scan under
    /// a new generation rather than mutating a cached listing in place.
    pub fn watch(&mut self, expanded: &BTreeSet<PathBuf>) -> Result<(), String> {
        self.watched = expanded.iter().take(MAX_CACHE).cloned().collect();
        self.configure_watches()
    }

    fn configure_watches(&mut self) -> Result<(), String> {
        let Some(worker) = &self.worker else {
            return Err("Filesystem worker is unavailable.".into());
        };
        let generation = self
            .watch_generation
            .checked_add(1)
            .ok_or("Filesystem watch generation limit reached.")?;
        let mut paths: BTreeSet<PathBuf> = self
            .custom_places
            .iter()
            .map(|place| place.path.clone())
            .collect();
        paths.extend(self.watched.iter().cloned());
        paths = paths.into_iter().take(MAX_CACHE).collect();
        worker
            .watches
            .send(WatchSet {
                generation,
                paths: paths.into_iter().collect(),
            })
            .map_err(|_| "Filesystem worker is unavailable.".to_owned())?;
        self.watch_generation = generation;
        Ok(())
    }

    fn rebuild_roots(&mut self) {
        let mut places = self.system_places.clone();
        for custom in &self.custom_places {
            if !places.iter().any(|place| place.path == custom.path) {
                places.push(custom.clone());
            }
        }
        self.roots.places = places;
    }

    pub fn roots_pending(&self) -> bool {
        self.roots_pending
    }

    pub fn roots_error(&self) -> Option<&str> {
        self.roots.error.as_deref()
    }

    pub fn listing(&self, path: &Path) -> Option<&DirectoryListing> {
        self.cache.get(path)?.listing.as_ref()
    }

    pub fn pending(&self, path: &Path) -> bool {
        self.cache.get(path).is_some_and(|cached| cached.pending)
    }

    /// Load an uncached directory. Repeated requests retain the cached result;
    /// use `refresh` for an explicit retry or a new observation of the directory.
    pub fn request(&mut self, path: PathBuf) -> Result<(), String> {
        if self.cache.contains_key(&path) {
            self.touch(&path);
            return Ok(());
        }
        self.refresh(path)
    }

    /// Supersedes only this directory's previous request, never archive work or
    /// another directory's scan. Stale replies cannot replace the new generation.
    pub fn refresh(&mut self, path: PathBuf) -> Result<(), String> {
        if self.worker.is_none() {
            return Err("Filesystem worker is unavailable.".into());
        }
        if path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES
        {
            return Err("Filesystem path is empty or exceeds the navigation limit.".into());
        }
        let queued_for_path = self
            .pending
            .iter()
            .filter(|request| request.path == path)
            .count();
        if self.pending.len() - queued_for_path >= MAX_PENDING {
            return Err(
                "Too many filesystem folders are pending; wait for a scan to finish.".into(),
            );
        }
        if !self.cache.contains_key(&path) && self.cache.len() == MAX_CACHE {
            self.evict_one()?;
        }
        self.enqueue(path)?;
        self.flush();
        if self.worker.is_some() {
            Ok(())
        } else {
            Err("Filesystem worker is unavailable.".into())
        }
    }

    fn evict_one(&mut self) -> Result<(), String> {
        let victim = self
            .recent
            .iter()
            .find(|path| self.cache.get(*path).is_some_and(|cached| !cached.pending))
            .cloned()
            .ok_or("Filesystem cache is busy; wait for a scan to finish.")?;
        if let Some(previous) = self.cache.remove(&victim) {
            previous.cancelled.store(true, Ordering::Relaxed);
        }
        self.recent.retain(|path| path != &victim);
        Ok(())
    }

    /// Scan `path` again under a new generation, superseding its previous
    /// request.
    /// A folder that is scanned again keeps showing its last listing until
    /// the new one arrives, as the platform file managers do, instead of
    /// flashing Loading in its place.
    fn enqueue(&mut self, path: PathBuf) -> Result<(), String> {
        let limit = self
            .cache
            .get(&path)
            .map_or(INITIAL_VISIBLE_ENTRIES, |cached| cached.entry_limit);
        self.enqueue_scan(path, limit, true)
    }

    pub fn can_load_more(&self, path: &Path) -> bool {
        self.cache.get(path).is_some_and(|cached| {
            cached.entry_limit < MAX_VISIBLE_ENTRIES
                && cached.listing.as_ref().is_some_and(|listing| listing.more)
        })
    }

    pub fn load_more(&mut self, path: PathBuf) -> bool {
        if self.worker.is_none()
            || self.pending.len() >= MAX_PENDING
            || self.pending(&path)
            || !self.can_load_more(&path)
        {
            return false;
        }
        let limit = (self.cache[&path].entry_limit * 2).min(MAX_VISIBLE_ENTRIES);
        if self.enqueue_scan(path, limit, true).is_err() {
            return false;
        }
        self.flush();
        true
    }

    fn enqueue_scan(
        &mut self,
        path: PathBuf,
        entry_limit: usize,
        retain_listing: bool,
    ) -> Result<(), String> {
        let generation = self
            .generation
            .checked_add(1)
            .ok_or("Filesystem request generation limit reached.")?;
        let previous = self.cache.remove(&path);
        if let Some(previous) = &previous {
            previous.cancelled.store(true, Ordering::Relaxed);
        }
        let listing = if retain_listing {
            previous.and_then(|cached| cached.listing)
        } else {
            None
        };
        self.pending.retain(|request| request.path != path);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.generation = generation;
        self.cache.insert(
            path.clone(),
            Cached {
                generation,
                entry_limit,
                listing,
                pending: true,
                cancelled: cancelled.clone(),
            },
        );
        self.touch(&path);
        self.pending.push_back(Request {
            path,
            generation,
            cancelled,
            entry_limit,
            show: self.show.clone(),
            access: self.access.clone(),
        });
        Ok(())
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        // At most the bounded request backlog plus discovery, even if a worker
        // replies very quickly while the UI is collecting completed scans.
        for _ in 0..MAX_PENDING + 3 {
            let Some(result) = self.worker.as_ref().map(|worker| worker.replies.try_recv()) else {
                break;
            };
            match result {
                Ok(reply) => changed |= self.apply(reply),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stopped();
                    changed = true;
                    break;
                }
            }
        }
        changed |= self.flush();
        changed
    }

    fn touch(&mut self, path: &Path) {
        self.recent.retain(|previous| previous != path);
        self.recent.push_back(path.to_path_buf());
    }

    fn apply(&mut self, reply: Reply) -> bool {
        match reply {
            Reply::Roots(roots) => {
                self.system_places = roots.places;
                self.roots.error = roots.error;
                self.rebuild_roots();
                self.roots_pending = false;
                true
            }
            Reply::Listing { path, listing } => {
                if let Some(cached) = self.cache.get_mut(&path)
                    && cached.generation == listing.generation
                    && !cached.cancelled.load(Ordering::Relaxed)
                {
                    cached.listing = Some(listing);
                    cached.pending = false;
                    true
                } else {
                    false
                }
            }
            Reply::Watched {
                generation,
                observations,
            } => {
                if generation != self.watch_generation {
                    return false;
                }
                let mut changed = false;
                let mut invalidate = Vec::new();
                for (path, observation, invalidated) in observations {
                    let status = match observation {
                        PathObservation::Available { .. } => PlaceStatus::Available,
                        PathObservation::Missing => PlaceStatus::Missing,
                        PathObservation::Unavailable(error) => PlaceStatus::Unavailable(error),
                    };
                    if let Some(place) = self
                        .custom_places
                        .iter_mut()
                        .find(|place| place.path == path)
                        && place.status != status
                    {
                        place.status = status;
                        changed = true;
                    }
                    if invalidated && self.cache.contains_key(&path) {
                        invalidate.push(path);
                    }
                }
                if !invalidate.is_empty() {
                    // The scan that replaces a changed folder's listing
                    // cancels the previous one; the listing stays visible.
                    for path in invalidate {
                        let _ = self.refresh(path);
                    }
                    changed = true;
                }
                if changed {
                    self.rebuild_roots();
                }
                changed
            }
        }
    }

    fn flush(&mut self) -> bool {
        while let Some(request) = self.pending.pop_front() {
            let Some(worker) = &self.worker else {
                break;
            };
            match worker.requests.try_send(request) {
                Ok(()) => {}
                Err(TrySendError::Full(request)) => {
                    self.pending.push_front(request);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.stopped();
                    return true;
                }
            }
        }
        false
    }

    fn stopped(&mut self) {
        self.worker = None;
        self.roots_pending = false;
        self.roots.error = Some("Filesystem worker stopped; reopen the desktop to retry.".into());
        self.pending.clear();
        for cached in self.cache.values_mut().filter(|cached| cached.pending) {
            cached.cancelled.store(true, Ordering::Relaxed);
            cached.pending = false;
            cached.listing = Some(DirectoryListing {
                entries: Vec::new(),
                truncated: false,
                more: false,
                error: Some("Filesystem worker stopped before this scan completed.".into()),
                refused: false,
                generation: cached.generation,
            });
        }
    }
}

impl Drop for FilesystemBrowser {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        for cached in self.cache.values() {
            cached.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

fn run_requests(
    incoming: Receiver<Request>,
    watch_updates: Receiver<WatchSet>,
    outgoing: SyncSender<Reply>,
    shutdown: &AtomicBool,
    wake: impl Fn(),
) {
    let mut watcher = Watcher::default();
    loop {
        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        if let Some(update) = watch_updates.try_iter().last() {
            let reply = watcher.configure(update);
            if outgoing.send(reply).is_err() {
                break;
            }
            wake();
        }
        if let Some(reply) = watcher.poll() {
            if outgoing.send(reply).is_err() {
                break;
            }
            wake();
        }
        let wait = watcher.wait().min(WATCH_INTERVAL);
        let request = match incoming.recv_timeout(wait) {
            Ok(request) => request,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // Watching reads the folder's dates, which needs no access.
        let held = request.access.hold([request.path.as_path()]);
        let mut listing = scan_directory(
            &request.path,
            request.generation,
            ScanLimits {
                entries: request.entry_limit,
                ..ScanLimits::default()
            },
            request.show,
            &request.cancelled,
            shutdown,
            || fs::read_dir(&request.path),
        );
        if listing.error.is_some() && !request.access.allows(&request.path, Use::Read) {
            listing.refused = true;
            listing.error = Some("ArcForge is not allowed to show this folder.".into());
        }
        drop(held);
        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        if request.cancelled.load(Ordering::Relaxed) {
            // Consuming a cancelled item frees the bounded request channel.
            // Its replacement may still be in the UI-side queue: without a
            // wake, both sides can wait forever for unrelated user input.
            wake();
            continue;
        }
        if outgoing
            .send(Reply::Listing {
                path: request.path,
                listing,
            })
            .is_err()
        {
            break;
        }
        wake();
    }
}

#[derive(Default)]
struct Watcher {
    generation: u64,
    observations: BTreeMap<PathBuf, PathObservation>,
    checked: Option<Instant>,
}

impl Watcher {
    fn configure(&mut self, update: WatchSet) -> Reply {
        self.generation = update.generation;
        self.observations = update
            .paths
            .into_iter()
            .map(|path| {
                let observation = observe_path(&path);
                (path, observation)
            })
            .collect();
        self.checked = Some(Instant::now());
        Reply::Watched {
            generation: self.generation,
            observations: self
                .observations
                .iter()
                .map(|(path, observation)| (path.clone(), observation.clone(), false))
                .collect(),
        }
    }

    fn wait(&self) -> Duration {
        if self.observations.is_empty() {
            return WATCH_INTERVAL;
        }
        self.checked.map_or(Duration::ZERO, |checked| {
            WATCH_INTERVAL.saturating_sub(checked.elapsed())
        })
    }

    fn poll(&mut self) -> Option<Reply> {
        if self.observations.is_empty() || self.wait() != Duration::ZERO {
            return None;
        }
        self.checked = Some(Instant::now());
        let mut changed = Vec::new();
        for (path, previous) in &mut self.observations {
            let observation = observe_path(path);
            if observation != *previous {
                *previous = observation.clone();
                changed.push((path.clone(), observation, true));
            }
        }
        (!changed.is_empty()).then_some(Reply::Watched {
            generation: self.generation,
            observations: changed,
        })
    }
}

fn observe_path(path: &Path) -> PathObservation {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => PathObservation::Available {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        },
        Ok(_) => PathObservation::Unavailable("Location is not a folder.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => PathObservation::Missing,
        Err(error) => PathObservation::Unavailable(error.to_string()),
    }
}

fn discover_roots(shutdown: &AtomicBool) -> Roots {
    // dirs may read XDG configuration or call the OS; this function runs only
    // on the dedicated worker, never while drawing Favorites.
    let desktop = ("Desktop", dirs::desktop_dir());
    let documents = ("Documents", dirs::document_dir());
    let downloads = ("Downloads", dirs::download_dir());
    let candidates = if cfg!(windows) {
        [downloads, desktop, documents]
    } else {
        [desktop, documents, downloads]
    }
    .map(|(label, path)| (label, path.map(outside_container)));
    let mut roots = existing_roots(candidates, shutdown);
    if roots.places.is_empty() && !shutdown.load(Ordering::Relaxed) {
        let fallback = existing_roots([("Home", user_home())], shutdown);
        roots.places = fallback.places;
        if let Some(error) = fallback.error {
            roots.error = Some(
                roots
                    .error
                    .map_or(error.clone(), |previous| format!("{previous}\n{error}")),
            );
        }
    }
    roots
}

/// The user's home folder.
pub(super) fn user_home() -> Option<PathBuf> {
    dirs::home_dir().map(outside_container)
}

/// `path` in the user's own home folder. In the App Sandbox of macOS the
/// home folder of an application is
/// `~/Library/Containers/<identifier>/Data`, which holds nothing of the
/// user's.
pub(super) fn outside_container(path: PathBuf) -> PathBuf {
    let parts: Vec<_> = path.components().collect();
    let names: Vec<_> = parts.iter().map(|part| part.as_os_str()).collect();
    let Some(library) = names
        .windows(4)
        .position(|names| names[0] == "Library" && names[1] == "Containers" && names[3] == "Data")
    else {
        return path;
    };
    parts[..library]
        .iter()
        .chain(&parts[library + 4..])
        .collect()
}

/// The place Files selects when it starts, and whether it may list that
/// place before the user asks.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct StartupPlace {
    pub path: PathBuf,
    pub list: bool,
}

/// Select Downloads, or else the first place, when Files starts. On macOS,
/// reading a privacy-protected folder makes the system ask the user for
/// access, so Files lists one only once the user opens it, never at start
/// (#671). Windows and Linux ask no such question.
pub(super) fn startup_place(places: &[Place]) -> Option<StartupPlace> {
    startup_place_for(places, user_home().as_deref(), cfg!(target_os = "macos"))
}

pub(super) fn startup_place_for(
    places: &[Place],
    home: Option<&Path>,
    macos: bool,
) -> Option<StartupPlace> {
    let place = places
        .iter()
        .find(|place| place.label == "Downloads")
        .or_else(|| places.first())?;
    Some(StartupPlace {
        path: place.path.clone(),
        list: !(macos && privacy_protected(&place.path, home)),
    })
}

/// Folders that macOS guards (TCC) until the user allows an app to read
/// them: Desktop, Documents, Downloads, iCloud Drive and other File
/// Provider storage, and removable and network volumes, which mount under
/// /Volumes.
fn privacy_protected(path: &Path, home: Option<&Path>) -> bool {
    const HOME_FOLDERS: [&str; 5] = [
        "Desktop",
        "Documents",
        "Downloads",
        "Library/Mobile Documents",
        "Library/CloudStorage",
    ];
    path.starts_with("/Volumes")
        || home.is_some_and(|home| {
            HOME_FOLDERS
                .iter()
                .any(|folder| path.starts_with(home.join(folder)))
        })
}

fn existing_roots<const N: usize>(
    candidates: [(&str, Option<PathBuf>); N],
    shutdown: &AtomicBool,
) -> Roots {
    let mut roots = Roots::default();
    let mut errors = Vec::new();
    for (label, path) in candidates {
        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        let Some(path) = path else {
            continue;
        };
        if path.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES {
            errors.push(format!("{label}: path exceeds the navigation limit."));
            continue;
        }
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => roots.places.push(Place {
                path,
                label: label.into(),
                custom: false,
                status: PlaceStatus::Available,
            }),
            Ok(_) => errors.push(format!("{label}: configured location is not a directory.")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => errors.push(format!("{label}: {error}")),
        }
    }
    if !errors.is_empty() {
        roots.error = Some(errors.join("\n"));
    }
    roots
}

fn scan_directory<Entries: Iterator<Item = std::io::Result<fs::DirEntry>>>(
    path: &Path,
    generation: u64,
    limits: ScanLimits,
    show: Show,
    cancelled: &AtomicBool,
    shutdown: &AtomicBool,
    open: impl FnOnce() -> std::io::Result<Entries>,
) -> DirectoryListing {
    let mut result = DirectoryListing {
        entries: Vec::new(),
        truncated: false,
        more: false,
        error: None,
        refused: false,
        generation,
    };
    let stopped = || cancelled.load(Ordering::Relaxed) || shutdown.load(Ordering::Relaxed);
    if stopped() {
        result.truncated = true;
        return result;
    }
    let mut directory = match open() {
        Ok(directory) => directory.peekable(),
        Err(error) => {
            result.error = Some(error.to_string());
            return result;
        }
    };
    // Opening the directory or starting its enumeration may wait for a
    // system permission prompt. Charge only the scan that follows that wait.
    if !stopped() {
        let _ = directory.peek();
    }
    if stopped() {
        result.truncated = true;
        return result;
    }
    let started = Instant::now();
    let hidden_names = if show.hidden {
        BTreeSet::new()
    } else {
        hidden_list(path)
    };
    let mut metadata_bytes = 0usize;
    loop {
        // A blocking filesystem syscall cannot be preempted. Limits and
        // cancellation are checked between calls; the native UI never waits.
        if stopped() || started.elapsed() >= limits.elapsed {
            result.truncated = true;
            break;
        }
        let entry = match directory.next() {
            Some(Ok(entry)) => entry,
            Some(Err(error)) => {
                result.error = Some(error.to_string());
                break;
            }
            None => break,
        };
        let native_name = entry.file_name();
        let is_archive_name = archive_extension(Path::new(&native_name))
            && !is_not_archive(&show.not_archives, Path::new(&native_name));
        let native_kind = entry.file_type();
        if native_kind.as_ref().is_ok_and(|kind| {
            !kind.is_dir() && !kind.is_symlink() && !(kind.is_file() && is_archive_name)
        }) {
            continue;
        }
        match visibility(&entry, &hidden_names) {
            Visibility::Shown => {}
            Visibility::Hidden if show.hidden => {}
            Visibility::Hidden | Visibility::Protected => continue,
        }
        let path = entry.path();
        // Resolve a symlink only for this immediate entry's kind. There is no
        // recursive traversal; inaccessible/broken links keep their native path
        // with an explicit incomplete-inspection error instead of guessed flags.
        let kind = native_kind.and_then(|kind| {
            if kind.is_symlink() {
                fs::metadata(&path).map(|metadata| metadata.file_type())
            } else {
                Ok(kind)
            }
        });
        let (is_directory, is_supported_archive) = match kind {
            Ok(kind) if kind.is_dir() => (true, false),
            Ok(kind) if kind.is_file() && is_archive_name => (false, true),
            Ok(_) => continue,
            Err(error) => {
                result
                    .error
                    .get_or_insert_with(|| format!("Some entries could not be inspected: {error}"));
                (false, false)
            }
        };
        if result.entries.len() == limits.entries {
            result.truncated = true;
            result.more = true;
            break;
        }
        let label = display_label(&native_name);
        let bytes = path
            .as_os_str()
            .as_encoded_bytes()
            .len()
            .saturating_add(label.len());
        if bytes > limits.metadata_bytes.saturating_sub(metadata_bytes) {
            result.truncated = true;
            break;
        }
        metadata_bytes += bytes;
        result.entries.push(FilesystemEntry {
            path,
            label,
            is_directory,
            is_supported_archive,
        });
    }
    if !show.every_volume {
        drop_follow_up_volumes(&mut result.entries);
    }
    result.entries.sort_by(|left, right| {
        right
            .is_directory
            .cmp(&left.is_directory)
            .then_with(|| left.label.cmp(&right.label))
            .then_with(|| left.path.cmp(&right.path))
    });
    result
}

/// Leave out `name.part2.rar` and later beside `name.part1.rar`: opening any
/// of them opens the same set. A later volume without its first one stays,
/// so a set that lacks it is not lost from view.
fn drop_follow_up_volumes(entries: &mut Vec<FilesystemEntry>) {
    let names: BTreeSet<OsString> = entries
        .iter()
        .filter(|entry| !entry.is_directory)
        .filter_map(|entry| entry.path.file_name().map(OsStr::to_owned))
        .collect();
    entries.retain(|entry| {
        entry.is_directory
            || entry.path.file_name().is_none_or(|name| {
                !arcforge_core::archive::rar::first_volume_of(name)
                    .iter()
                    .any(|first| names.contains(first))
            })
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Visibility {
    Shown,
    /// Hidden until View > Show Hidden Files.
    Hidden,
    /// A protected Windows system file, hidden and system at once, which
    /// Explorer keeps out of view under its own separate option.
    #[cfg_attr(not(windows), allow(dead_code))]
    Protected,
}

/// How the platform's file manager treats `entry`: a leading dot on macOS
/// and Linux, the `UF_HIDDEN` flag on macOS (Finder), a trailing `~` or a
/// name in the folder's `.hidden` list on Linux (GLib, as GNOME Files does),
/// and the Hidden attribute on Windows (Explorer).
fn visibility(entry: &fs::DirEntry, hidden_names: &BTreeSet<OsString>) -> Visibility {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        let _ = hidden_names;
        // A directory entry's metadata comes from the directory listing on
        // Windows, without another call per entry.
        let attributes = entry
            .metadata()
            .map_or(0, |metadata| metadata.file_attributes());
        if attributes & (HIDDEN | SYSTEM) == HIDDEN | SYSTEM {
            Visibility::Protected
        } else if attributes & HIDDEN != 0 {
            Visibility::Hidden
        } else {
            Visibility::Shown
        }
    }
    #[cfg(not(windows))]
    {
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.first() == Some(&b'.') {
            return Visibility::Hidden;
        }
        #[cfg(target_os = "macos")]
        {
            use std::os::macos::fs::MetadataExt;
            const UF_HIDDEN: u32 = 0x8000;
            let _ = hidden_names;
            if entry
                .metadata()
                .is_ok_and(|metadata| metadata.st_flags() & UF_HIDDEN != 0)
            {
                return Visibility::Hidden;
            }
        }
        #[cfg(not(target_os = "macos"))]
        if bytes.last() == Some(&b'~') || hidden_names.contains(&name) {
            return Visibility::Hidden;
        }
        Visibility::Shown
    }
}

/// The names listed in `directory/.hidden`, one per line, which GLib and
/// GNOME Files hide. Only Linux and other XDG desktops read the list.
fn hidden_list(directory: &Path) -> BTreeSet<OsString> {
    if cfg!(any(windows, target_os = "macos")) {
        return BTreeSet::new();
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = fs::File::open(directory.join(".hidden"))
        .and_then(|file| file.take(MAX_HIDDEN_LIST_BYTES).read_to_end(&mut bytes));
    if read.is_err() {
        return BTreeSet::new();
    }
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(os_string_from_bytes)
        .collect()
}

#[cfg(unix)]
fn os_string_from_bytes(bytes: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStrExt;
    OsStr::from_bytes(bytes).to_os_string()
}

#[cfg(not(unix))]
fn os_string_from_bytes(bytes: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(bytes).into_owned())
}

/// A file the sidebar lists: its extension belongs to a format this build
/// opens, such as ZIP, RAR or a compressed stream.
pub(super) fn archive_extension(path: &Path) -> bool {
    path.file_name()
        .is_some_and(arcforge_core::archive::support::opens_name)
}

fn display_label(name: &OsStr) -> String {
    super::native_path::display(Path::new(name))
}

#[cfg(test)]
mod tests;
