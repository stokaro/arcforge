//! The bytes of a disk image: a computed HFS+ volume around the files of an
//! archive. The helper has no password store and never asks for a password.

use std::collections::{BTreeMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use arcforge_core::archive::folder_index::{FolderIndex, FolderPlatform, ItemId};
use arcforge_core::archive::folder_volume::{FolderVolume, VolumeLabel, VolumePart};
use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, CacheLimits, CancellationToken, DecodedCache, EntryId,
    ExtractionLimits, FilenamePolicy, FolderReadProgress, FolderReaders, FolderStream,
    FolderStreams, PositionedMember, PositionedReads, StreamLimits, StreamWindow, open_archive,
};
use arcforge_platform_macos::archive_volumes::{Pin, Source};

/// Private copies for programs that jump in a file, and for small files.
const CACHE: CacheLimits = CacheLimits {
    max_files: 64,
    max_bytes: 1024 * 1024 * 1024,
};

/// Files that decode at the same time. Each takes a decoder's memory.
const READERS: usize = 3;

/// A smaller file is decoded in a moment. As a copy it also serves jumps.
const SMALLEST_STREAM: u64 = 8 << 20;

/// The kernel asks for the parts of a file in any order. They were at most
/// 12 MiB apart on macOS 13 and 27.
const WINDOW: StreamWindow = StreamWindow {
    behind: 16 << 20,
    ahead: 16 << 20,
};

/// A disk image has no open or close. Remember how these files are read.
const RECENT: usize = 64;

/// The desktop names a file that a program has waited for this long.
const LONG: Duration = Duration::from_secs(2);

/// A program can go on asking for a file that the user stopped. It gets
/// errors until it has not asked for this long.
const QUIET: Duration = Duration::from_secs(5);

/// A file that a program waits for.
struct Wait {
    entry: EntryId,
    readers: usize,
    /// The last time that a read of this file ended.
    since: Instant,
    decoded: u64,
    total: u64,
    cancel: CancellationToken,
}

/// The files that programs wait for, and those that the user stopped.
#[derive(Default)]
struct Waits {
    running: BTreeMap<ItemId, Wait>,
    stopped: BTreeMap<ItemId, Instant>,
}

/// One read of a file.
struct Waiting<'a> {
    waits: &'a Mutex<Waits>,
    item: ItemId,
    cancel: CancellationToken,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut waits = lock(self.waits);
        if let Some(wait) = waits.running.get_mut(&self.item) {
            wait.readers -= 1;
            // The kernel asks for several parts at a time. A copy that goes
            // on is no wait.
            wait.since = Instant::now();
            if wait.readers == 0 {
                waits.running.remove(&self.item);
            }
        }
    }
}

impl Waits {
    /// Count a read in, unless the user has just stopped this file.
    fn begin<'a>(
        waits: &'a Mutex<Self>,
        item: ItemId,
        entry: EntryId,
        cancel: &CancellationToken,
        now: Instant,
    ) -> Result<Waiting<'a>, ArchiveError> {
        let mut all = lock(waits);
        all.refuse(item, now)?;
        let wait = all.running.entry(item).or_insert_with(|| Wait {
            entry,
            readers: 0,
            since: now,
            decoded: 0,
            total: 0,
            cancel: cancel.child(),
        });
        wait.readers += 1;
        // An eject can come first. Some decoders see only their own token.
        if cancel.is_cancelled() {
            wait.cancel.cancel();
        }
        let cancel = wait.cancel.clone();
        Ok(Waiting {
            waits,
            item,
            cancel,
        })
    }

    /// Fail for a file that the user has just stopped.
    fn refuse(&mut self, item: ItemId, now: Instant) -> Result<(), ArchiveError> {
        self.stopped
            .retain(|_, last| now.duration_since(*last) < QUIET);
        match self.stopped.get_mut(&item) {
            Some(last) => {
                *last = now;
                Err(ArchiveError::Cancelled)
            }
            None => Ok(()),
        }
    }

    fn report(&mut self, item: ItemId, at: &FolderReadProgress<'_>) {
        if let Some(wait) = self.running.get_mut(&item) {
            (wait.decoded, wait.total) = (at.decoded, at.total);
        }
    }

    fn cancel_all(&self) {
        for wait in self.running.values() {
            wait.cancel.cancel();
        }
    }
}

/// How macOS reads one file.
#[derive(Clone)]
enum Mode {
    /// Stored as it is.
    Direct(Arc<PositionedMember>),
    /// In order, while it is decoded.
    Stream(Arc<FolderStream<ArchiveError>>),
    /// From a private copy.
    Copy,
}

struct File {
    item: ItemId,
    entry: EntryId,
    size: u64,
    /// How far a stream has brought its program.
    seen: AtomicU64,
    /// None until the next read chooses one.
    mode: Mutex<Option<Mode>>,
}

impl File {
    /// The same file in an archive that has moved. A program that reads it
    /// in order goes on like that.
    fn moved(&self) -> Self {
        let copy = matches!(&*lock(&self.mode), Some(Mode::Copy));
        Self {
            seen: AtomicU64::new(self.seen.load(Ordering::Relaxed)),
            mode: Mutex::new(copy.then_some(Mode::Copy)),
            ..*self
        }
    }

    /// Replace a stream that is of no use any more.
    fn leave(&self, old: &Arc<FolderStream<ArchiveError>>, next: Option<Mode>) {
        let mut mode = lock(&self.mode);
        if matches!(&*mode, Some(Mode::Stream(stream)) if Arc::ptr_eq(stream, old)) {
            *mode = next;
        }
    }
}

/// What a decoder thread needs.
struct Decoder {
    volume: FolderVolume,
    readers: FolderReaders,
}

/// An archive and the volume around it. The user can rename the archive or
/// move it, as they can with the file of a disk image.
pub(super) struct Archive {
    /// The volume keeps the first name.
    name: String,
    pin: Pin,
    opened: RwLock<Arc<Opened>>,
    /// Held by the read that opens the archive at its new place.
    moving: Mutex<()>,
    /// Canceled while the volume is ejected.
    cancel: Mutex<CancellationToken>,
    waits: Arc<Mutex<Waits>>,
}

/// The file that a program has waited for longest.
pub(super) struct LongRead {
    pub entry: EntryId,
    pub name: String,
    pub decoded: u64,
    pub total: u64,
}

/// The archive at one place.
struct Opened {
    decoder: Arc<Decoder>,
    reads: PositionedReads,
    streams: FolderStreams<ArchiveError>,
    recent: Mutex<VecDeque<Arc<File>>>,
    omitted: u64,
    waits: Arc<Mutex<Waits>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Archive {
    pub(super) fn load(
        path: &Path,
        expected: Option<(&str, Option<&str>)>,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        let pin = Pin::new(path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let waits = Arc::default();
        let opened =
            Opened::load(path, &name, expected, &waits, cancel).map_err(io::Error::other)?;
        if !pin.is_at(path) {
            return Err(io::Error::other("The archive changed. Open it again."));
        }
        Ok(Self {
            name: name.into_owned(),
            pin,
            opened: RwLock::new(Arc::new(opened)),
            moving: Mutex::default(),
            cancel: Mutex::default(),
            waits,
        })
    }

    /// A file whose data comes late in the archive can take minutes.
    pub(super) fn long_read(&self, now: Instant) -> Option<LongRead> {
        let waits = lock(&self.waits);
        let (item, wait) = waits
            .running
            .iter()
            .filter(|(_, wait)| now.duration_since(wait.since) >= LONG)
            .min_by_key(|(_, wait)| wait.since)?;
        let opened = self.opened();
        let name = opened.decoder.volume.index().item(*item)?.name().to_owned();
        Some(LongRead {
            entry: wait.entry,
            name,
            decoded: wait.decoded,
            total: wait.total,
        })
    }

    /// Give the programs that wait for this file an error.
    pub(super) fn stop_read(&self, entry: EntryId, now: Instant) {
        let mut waits = lock(&self.waits);
        let Waits { running, stopped } = &mut *waits;
        for (item, wait) in running {
            if wait.entry == entry {
                wait.cancel.cancel();
                stopped.insert(*item, now);
            }
        }
    }

    pub(super) fn omitted(&self) -> u64 {
        self.opened().omitted
    }

    fn opened(&self) -> Arc<Opened> {
        Arc::clone(&self.opened.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// Open the same archive again after a move. The provider reads by name.
    fn follow(
        &self,
        before: &Arc<Opened>,
        cancel: &CancellationToken,
    ) -> Result<Arc<Opened>, ArchiveError> {
        let _moving = lock(&self.moving);
        let now = self.opened();
        if !Arc::ptr_eq(&now, before) {
            return Ok(now);
        }
        let path = self.pin.path().ok_or(ArchiveError::SourceChanged)?;
        let next = Opened::load(&path, &self.name, None, &self.waits, cancel)?;
        let (old, new) = (&now.decoder.volume, &next.decoder.volume);
        if !new.index().same_listing(old.index())
            || new.len() != old.len()
            || !self.pin.is_at(&path)
        {
            return Err(ArchiveError::SourceChanged);
        }
        let known = lock(&now.recent)
            .iter()
            .map(|f| Arc::new(f.moved()))
            .collect();
        *lock(&next.recent) = known;
        let next = Arc::new(next);
        *self.opened.write().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&next);
        Ok(next)
    }
}

impl Opened {
    fn load(
        path: &Path,
        name: &str,
        expected: Option<(&str, Option<&str>)>,
        waits: &Arc<Mutex<Waits>>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let limits = ArchiveLimits::user_started();
        let snapshot = open_archive(path, &FilenamePolicy::default(), &limits, cancel)?;
        if let Some((revision, interpretation)) = expected {
            let current = snapshot
                .location
                .as_ref()
                .and_then(|loc| loc.current())
                .map(|layer| layer.interpretation.id.as_str());
            if revision != snapshot.metadata_revision || current != interpretation {
                return Err(ArchiveError::SourceChanged);
            }
        }
        if snapshot.names_encrypted() {
            return Err(ArchiveError::PasswordRequired { entry_id: None });
        }
        let plan = ExtractionLimits::default();
        let index = FolderIndex::build(&snapshot, FolderPlatform::MacOs, &plan, cancel)?;
        let cache = DecodedCache::for_folder(snapshot, CACHE, &limits, cancel)?;
        let modified = std::fs::metadata(path)?.modified()?;
        let modified = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut identity = DefaultHasher::new();
        index.revision().hash(&mut identity);
        let label = VolumeLabel {
            name,
            identity: identity.finish(),
            modified: modified.as_secs() as i64,
        };
        let omitted = index.omissions().len() as u64;
        let volume = FolderVolume::new(index, &label, cancel)?;
        Ok(Self {
            omitted: omitted + volume.omitted(),
            reads: cache.direct_reads().clone(),
            decoder: Arc::new(Decoder {
                volume,
                readers: FolderReaders::new(cache, READERS),
            }),
            // One decoder always remains for other files.
            streams: FolderStreams::new(READERS - 1, WINDOW, |error| error),
            recent: Mutex::default(),
            waits: Arc::clone(waits),
        })
    }

    fn file(&self, item: ItemId) -> Option<Arc<File>> {
        let mut recent = lock(&self.recent);
        let known = recent.iter().position(|file| file.item == item);
        let file = match known.and_then(|at| recent.remove(at)) {
            Some(file) => file,
            None => {
                let row = self.decoder.volume.index().item(item)?;
                Arc::new(File {
                    item,
                    entry: row.data_entry?,
                    size: row.size?,
                    seen: AtomicU64::new(0),
                    mode: Mutex::default(),
                })
            }
        };
        recent.push_back(Arc::clone(&file));
        if recent.len() > RECENT {
            // Dropping it ends its decoder.
            recent.pop_front();
        }
        Some(file)
    }

    fn choose(
        &self,
        file: &File,
        offset: u64,
        cancel: &CancellationToken,
    ) -> Result<Mode, ArchiveError> {
        let limits = ArchiveLimits::default();
        if let Some(member) = self.reads.open(file.entry, &limits, cancel)? {
            if member.size() != file.size {
                return Err(ArchiveError::SourceChanged);
            }
            return Ok(Mode::Direct(Arc::new(member)));
        }
        let ready = self.decoder.readers.holds(file.entry);
        // The first requests for a file arrive together, in any order.
        let seen = file.seen.load(Ordering::Relaxed);
        let start = seen.saturating_sub(WINDOW.behind as u64);
        let near = (start..seen + WINDOW.ahead as u64).contains(&offset);
        if !near || file.size <= SMALLEST_STREAM || ready {
            return Ok(Mode::Copy);
        }
        let (decoder, item) = (Arc::clone(&self.decoder), file.item);
        let waits = Arc::clone(&self.waits);
        let stream = self.streams.start_at(start, move |output| {
            let (limits, mut sink) = (StreamLimits::for_folders(), output.from_start());
            let index = decoder.volume.index();
            let cancel = output.cancel();
            let readers = &decoder.readers;
            let mut report = |at: FolderReadProgress<'_>| lock(&waits).report(item, &at);
            readers.stream(index, item, &limits, cancel, &mut report, &mut sink)
        });
        Ok(stream.map_or(Mode::Copy, |stream| Mode::Stream(Arc::new(stream))))
    }

    fn read(
        &self,
        item: ItemId,
        offset: u64,
        length: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.reads.check_source()?;
        let file = self.file(item).ok_or(ArchiveError::SourceChanged)?;
        let limits = ArchiveLimits::default();
        let mode = {
            let mut mode = lock(&file.mode);
            match &*mode {
                Some(mode) => mode.clone(),
                None => {
                    // A decoder starts here.
                    lock(&self.waits).refuse(item, Instant::now())?;
                    mode.insert(self.choose(&file, offset, cancel)?).clone()
                }
            }
        };
        if let Mode::Direct(member) = mode {
            return member.read_at(offset, length, &limits, cancel);
        }
        let waiting = Waits::begin(&self.waits, item, file.entry, cancel, Instant::now())?;
        let cancel = &waiting.cancel;
        match mode {
            Mode::Direct(_) => {}
            Mode::Stream(stream) => match stream.read(offset, length, file.size, cancel) {
                Ok(Some(bytes)) => {
                    let end = offset + length as u64;
                    file.seen.fetch_max(end, Ordering::Relaxed);
                    return Ok(bytes);
                }
                // The other reads finish with the stream. Later ones do not
                // start another.
                Ok(None) => file.leave(&stream, Some(Mode::Copy)),
                Err(error) => {
                    // A disk can recover, and the user stops only what runs
                    // now. Damaged data stays as it is.
                    if matches!(error, ArchiveError::Io(_) | ArchiveError::Cancelled) {
                        file.leave(&stream, None);
                    }
                    return Err(error);
                }
            },
            Mode::Copy => {}
        }
        let (index, readers) = (self.decoder.volume.index(), &self.decoder.readers);
        let limits = StreamLimits::for_folders();
        let mut report = |at: FolderReadProgress<'_>| lock(&self.waits).report(item, &at);
        readers.read_at(index, item, offset, length, &limits, cancel, &mut report)
    }
}

impl Source for Archive {
    fn current(&self) -> bool {
        self.opened().reads.check_source().is_ok() || self.pin.path().is_some()
    }

    fn size(&self) -> u64 {
        self.opened().decoder.volume.len()
    }

    fn read(&self, offset: u64, limit: usize) -> io::Result<Vec<u8>> {
        let opened = self.opened();
        let (item, offset, length) = match opened.decoder.volume.part(offset, limit) {
            Some(VolumePart::Bytes(bytes)) => return Ok(bytes),
            Some(VolumePart::File {
                item,
                offset,
                length,
            }) => (item, offset, length),
            None => return Err(io::ErrorKind::UnexpectedEof.into()),
        };
        let cancel = lock(&self.cancel).clone();
        let bytes = match opened.read(item, offset, length, &cancel) {
            Err(ArchiveError::SourceChanged) => self
                .follow(&opened, &cancel)
                .and_then(|opened| opened.read(item, offset, length, &cancel)),
            other => other,
        };
        bytes.map_err(io::Error::other)
    }

    fn pause(&self) {
        lock(&self.cancel).cancel();
        lock(&self.waits).cancel_all();
    }

    fn resume(&self) {
        // Without a pause the running reads keep their token. The next pause
        // has to reach them.
        let mut cancel = lock(&self.cancel);
        if cancel.is_cancelled() {
            *cancel = CancellationToken::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering};

    const LARGE: usize = 3 * SMALLEST_STREAM as usize;

    struct Work(PathBuf);

    impl Work {
        fn new() -> Self {
            static NUMBER: AtomicU32 = AtomicU32::new(0);
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            let name = format!("arcforge-mac-source-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn write(&self, files: &[(&str, &[u8])]) {
            for (name, data) in files {
                std::fs::write(self.0.join(name), data).unwrap();
            }
        }

        fn run(&self, program: &str, args: &[&str]) {
            let mut command = Command::new(program);
            command.args(args).current_dir(&self.0);
            // Otherwise tar adds a file for each extended attribute.
            command.env("COPYFILE_DISABLE", "1");
            assert!(command.output().unwrap().status.success(), "{program}");
        }

        fn load(&self, name: &str) -> Archive {
            Archive::load(&self.0.join(name), None, &CancellationToken::new()).unwrap()
        }
    }

    impl Drop for Work {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The files of the volume, each with the place of its first byte.
    fn files(archive: &Archive) -> BTreeMap<String, (u64, u64)> {
        let opened = archive.opened();
        let volume = &opened.decoder.volume;
        let mut found = BTreeMap::new();
        let mut at = 0;
        while at < archive.size() {
            at += match volume.part(at, 4096).unwrap() {
                VolumePart::File { item, .. } => {
                    let row = volume.index().item(item).unwrap();
                    let size = row.size.unwrap();
                    found.insert(row.name().to_owned(), (at, size));
                    size.next_multiple_of(4096)
                }
                VolumePart::Bytes(bytes) => bytes.len() as u64,
            };
        }
        found
    }

    fn item(archive: &Archive, at: u64) -> ItemId {
        match archive.opened().decoder.volume.part(at, 1) {
            Some(VolumePart::File { item, .. }) => item,
            _ => panic!("no file is there"),
        }
    }

    /// The disk image server asks like this, with short answers.
    fn read(archive: &Archive, at: u64, length: u64) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        while (out.len() as u64) < length {
            let left = (length - out.len() as u64).min(1 << 20) as usize;
            out.extend(archive.read(at + out.len() as u64, left)?);
        }
        Ok(out)
    }

    fn noise(length: usize) -> Vec<u8> {
        let mut state = 1_u32;
        let next = |_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        };
        (0..length).map(next).collect()
    }

    #[test]
    fn files_read_the_same_in_order_out_of_order_and_after_a_jump() {
        let work = Work::new();
        let large = noise(LARGE);
        work.write(&[("Large.bin", &large), ("Small.txt", b"small")]);
        work.run(
            "/usr/bin/tar",
            &["-czf", "Packed.tar.gz", "Large.bin", "Small.txt"],
        );
        work.run(
            "/usr/bin/zip",
            &["-q", "-0", "Stored.zip", "Large.bin", "Small.txt"],
        );
        work.run(
            "/usr/bin/zip",
            &["-q", "-1", "Packed.zip", "Large.bin", "Small.txt"],
        );
        for name in ["Packed.tar.gz", "Stored.zip", "Packed.zip"] {
            let archive = work.load(name);
            assert_eq!(archive.omitted(), 0);
            let found = files(&archive);
            let (at, size) = found["Large.bin"];
            assert_eq!(size, LARGE as u64);
            // Two halves of the file at the same time, as the kernel does it.
            let half = 4 << 20;
            for start in (0..size).step_by(2 * half as usize) {
                let archive = &archive;
                let read = move |from: u64| read(archive, at + from, half).unwrap();
                std::thread::scope(|scope| {
                    let later = scope.spawn(move || read(start + half));
                    let mut both = read(start);
                    both.extend(later.join().unwrap());
                    assert!(both == large[start as usize..][..both.len()], "{name}");
                });
            }
            let middle = LARGE / 2 - 3;
            let jump = read(&archive, at + middle as u64, 100).unwrap();
            assert_eq!(jump, large[middle..][..100], "{name}");
            let (at, size) = found["Small.txt"];
            assert_eq!(read(&archive, at, size).unwrap(), b"small");
        }
    }

    #[test]
    fn a_large_file_needs_no_copy_whatever_comes_first() {
        let work = Work::new();
        let large = noise(2 * LARGE);
        work.write(&[("Large.bin", &large)]);
        work.run("/usr/bin/zip", &["-q", "-1", "Packed.zip", "Large.bin"]);
        let mut archive = work.load("Packed.zip");
        let (at, size) = files(&archive)["Large.bin"];
        let streams = |archive: &Archive| {
            let opened = archive.opened();
            let recent = lock(&opened.recent);
            matches!(&*lock(&recent[0].mode), Some(Mode::Stream(_)))
        };
        let piece = 1 << 20;
        for part in [2, 0, 1, 9, 3] {
            let found = read(&archive, at + part * piece, piece).unwrap();
            assert!(found == large[(part * piece) as usize..][..piece as usize]);
            assert!(streams(&archive), "{part}");
        }
        let front = read(&archive, at, size - 8 * piece).unwrap();
        // A move in the middle of the file.
        std::fs::rename(work.0.join("Packed.zip"), work.0.join("Other.zip")).unwrap();
        let rest = read(&archive, at + size - 8 * piece, 8 * piece).unwrap();
        assert!([front, rest].concat() == large);
        assert!(streams(&archive));
        // A jump over most of the file.
        archive = work.load("Other.zip");
        let last = read(&archive, at + size - piece, piece).unwrap();
        assert!(last == large[(size - piece) as usize..]);
        assert!(!streams(&archive));
    }

    #[test]
    fn a_paused_volume_reads_on_and_a_changed_archive_does_not() {
        let work = Work::new();
        work.write(&[("One.txt", b"one"), ("Two.txt", b"two")]);
        work.run("/usr/bin/zip", &["-q", "Both.zip", "One.txt", "Two.txt"]);
        let archive = work.load("Both.zip");
        let found = files(&archive);
        assert_eq!(read(&archive, found["One.txt"].0, 3).unwrap(), b"one");
        archive.pause();
        assert!(read(&archive, found["Two.txt"].0, 3).is_err());
        archive.resume();
        assert_eq!(read(&archive, found["Two.txt"].0, 3).unwrap(), b"two");
        assert!(archive.current());
        work.run("/usr/bin/zip", &["-q", "Other.zip", "Two.txt"]);
        std::fs::rename(work.0.join("Other.zip"), work.0.join("Both.zip")).unwrap();
        assert!(!archive.current());
        assert!(read(&archive, found["One.txt"].0, 3).is_err());
    }

    #[test]
    fn a_pause_reaches_reads_that_began_before_a_refused_eject() {
        let work = Work::new();
        work.write(&[("Read me.txt", b"hello")]);
        work.run("tar", &["-czf", "Tape.tar.gz", "Read me.txt"]);
        let archive = work.load("Tape.tar.gz");
        let running = lock(&archive.cancel).clone();
        // A refused eject gives the volume back without a pause.
        archive.resume();
        archive.pause();
        assert!(running.is_cancelled());
        archive.resume();
        assert!(!lock(&archive.cancel).is_cancelled());
    }

    #[test]
    fn a_copy_that_goes_on_is_no_wait() {
        let work = Work::new();
        work.write(&[("One.txt", b"one")]);
        work.run("/usr/bin/zip", &["-q", "One.zip", "One.txt"]);
        let archive = work.load("One.zip");
        let item = item(&archive, files(&archive)["One.txt"].0);
        let waits = Mutex::new(Waits::default());
        let cancel = CancellationToken::new();
        let begin = || Waits::begin(&waits, item, 0, &cancel, Instant::now()).unwrap();
        let since = || lock(&waits).running[&item].since;
        let first = begin();
        let start = since();
        std::thread::sleep(Duration::from_millis(5));
        let second = begin();
        assert_eq!(since(), start);
        // The kernel has asked for the next part before it gets this one.
        drop(first);
        assert!(since() > start);
        drop(second);
        assert!(lock(&waits).running.is_empty());
    }

    #[test]
    fn a_stopped_file_starts_no_decoder_until_its_program_gives_up() {
        let work = Work::new();
        let large = noise(LARGE);
        work.write(&[("Large.bin", &large)]);
        work.run("/usr/bin/zip", &["-q", "-1", "Packed.zip", "Large.bin"]);
        let archive = work.load("Packed.zip");
        let (at, _) = files(&archive)["Large.bin"];
        let item = item(&archive, at);
        let file = archive.opened().file(item).unwrap();
        let start = Instant::now();
        let cancel = CancellationToken::new();
        let wait = Waits::begin(&archive.waits, item, file.entry, &cancel, start).unwrap();
        assert!(archive.long_read(start).is_none());
        let long = archive.long_read(start + LONG).unwrap();
        assert_eq!((long.entry, long.name.as_str()), (file.entry, "Large.bin"));
        archive.stop_read(file.entry, start);
        assert!(wait.cancel.is_cancelled() && !cancel.is_cancelled());
        drop(wait);
        assert!(archive.long_read(start + LONG).is_none());
        // The program asks again at once.
        assert!(archive.read(at, 1 << 20).is_err());
        assert!(lock(&file.mode).is_none());
        lock(&archive.waits).stopped.clear();
        assert!(archive.read(at, 1 << 20).unwrap() == large[..1 << 20]);
    }

    #[test]
    fn a_volume_follows_its_archive_to_another_name_and_folder() {
        let work = Work::new();
        let large = noise(LARGE);
        work.write(&[("Large.bin", &large), ("Small.txt", b"small")]);
        for (name, program, args) in [
            ("Tape.tar.gz", "/usr/bin/tar", ["-czf"].as_slice()),
            ("Pack.zip", "/usr/bin/zip", &["-q", "-1"]),
            ("Whole.zip", "/usr/bin/zip", &["-q", "-0"]),
        ] {
            let args = [args, &[name, "Large.bin", "Small.txt"]].concat();
            work.run(program, &args);
            let archive = work.load(name);
            let found = files(&archive);
            let (at, size) = found["Large.bin"];
            let half = size / 2;
            let first = read(&archive, at, half).unwrap();
            let folder = work.0.join("Later");
            std::fs::create_dir(&folder).unwrap();
            std::fs::rename(work.0.join(name), folder.join("Other name")).unwrap();
            // Another file under the old name does not matter.
            work.write(&[(name, b"another")]);
            assert!(archive.current());
            let rest = read(&archive, at + half, size - half).unwrap();
            assert!([first, rest].concat() == large, "{name}");
            let (at, size) = found["Small.txt"];
            assert_eq!(read(&archive, at, size).unwrap(), b"small");
            assert_eq!(files(&archive), found);
            // Finder's tags change the file, but not the archive.
            let tag = ["-w", "tag", "red", "Later/Other name"];
            work.run("/usr/bin/xattr", &tag);
            assert_eq!(read(&archive, at, size).unwrap(), b"small");
            std::fs::remove_dir_all(&folder).unwrap();
            assert!(!archive.current());
            assert!(read(&archive, at, size).is_err());
        }
    }

    #[test]
    #[cfg_attr(
        arcforge_variant = "unpacker-free",
        ignore = "it opens no protected archive"
    )]
    fn a_locked_file_is_left_out_and_counted() {
        let work = Work::new();
        work.write(&[("Open.txt", b"open"), ("Locked.txt", b"locked")]);
        work.run("/usr/bin/zip", &["-q", "Mixed.zip", "Open.txt"]);
        work.run(
            "/usr/bin/zip",
            &["-q", "-P", "test", "Mixed.zip", "Locked.txt"],
        );
        let archive = work.load("Mixed.zip");
        assert_eq!(archive.omitted(), 1);
        assert_eq!(
            files(&archive).into_keys().collect::<Vec<_>>(),
            ["Open.txt"]
        );
    }
}
