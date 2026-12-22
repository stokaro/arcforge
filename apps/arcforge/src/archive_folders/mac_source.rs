//! The bytes of a disk image: a computed HFS+ volume around the files of an
//! archive. The helper has no password store and never asks for a password.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use arcforge_core::archive::folder_index::{FolderIndex, FolderPlatform, ItemId};
use arcforge_core::archive::folder_volume::{FolderVolume, VolumeLabel, VolumePart};
use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, CacheLimits, CancellationToken, DecodedCache, EntryId,
    ExtractionLimits, FilenamePolicy, FolderReaders, FolderStream, FolderStreams, PositionedMember,
    PositionedReads, StreamLimits, StreamWindow, open_archive,
};
use arcforge_platform_macos::archive_volumes::Source;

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
    /// None until the first read has chosen one.
    mode: Mutex<Option<Mode>>,
}

/// What a decoder thread needs.
struct Decoder {
    volume: FolderVolume,
    readers: FolderReaders,
}

pub(super) struct Archive {
    decoder: Arc<Decoder>,
    reads: PositionedReads,
    streams: FolderStreams<ArchiveError>,
    recent: Mutex<VecDeque<Arc<File>>>,
    omitted: u64,
    /// Ends the reads of today. Later ones get a new token.
    cancel: Mutex<CancellationToken>,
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
        let limits = ArchiveLimits::user_started();
        let snapshot = open_archive(path, &FilenamePolicy::default(), &limits, cancel)
            .map_err(io::Error::other)?;
        if let Some((revision, interpretation)) = expected {
            let current = snapshot
                .location
                .as_ref()
                .and_then(|loc| loc.current())
                .map(|layer| layer.interpretation.id.as_str());
            if revision != snapshot.metadata_revision || current != interpretation {
                return Err(io::Error::other("The archive changed. Open it again."));
            }
        }
        if snapshot.names_encrypted() {
            return Err(io::Error::other(
                "Use Extract for password-protected names.",
            ));
        }
        let plan = ExtractionLimits::default();
        let index = FolderIndex::build(&snapshot, FolderPlatform::MacOs, &plan, cancel)
            .map_err(io::Error::other)?;
        let cache =
            DecodedCache::for_folder(snapshot, CACHE, &limits, cancel).map_err(io::Error::other)?;
        let modified = std::fs::metadata(path)?.modified()?;
        let modified = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut identity = DefaultHasher::new();
        index.revision().hash(&mut identity);
        let label = VolumeLabel {
            name: &path.file_name().unwrap_or_default().to_string_lossy(),
            identity: identity.finish(),
            modified: modified.as_secs() as i64,
        };
        let omitted = index.omissions().len() as u64;
        let volume = FolderVolume::new(index, &label, cancel).map_err(io::Error::other)?;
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
            cancel: Mutex::default(),
        })
    }

    pub(super) fn omitted(&self) -> u64 {
        self.omitted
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
        if offset != 0 || file.size <= SMALLEST_STREAM || ready {
            return Ok(Mode::Copy);
        }
        let (decoder, item) = (Arc::clone(&self.decoder), file.item);
        let stream = self.streams.start(move |output| {
            let (limits, mut sink) = (StreamLimits::for_folders(), output.from_start());
            let index = decoder.volume.index();
            let cancel = output.cancel();
            let readers = &decoder.readers;
            readers.stream(index, item, &limits, cancel, &mut |_| {}, &mut sink)
        });
        Ok(stream.map_or(Mode::Copy, |stream| Mode::Stream(Arc::new(stream))))
    }

    fn read_file(&self, item: ItemId, offset: u64, length: usize) -> Result<Vec<u8>, ArchiveError> {
        let cancel = lock(&self.cancel).clone();
        self.reads.check_source()?;
        let file = self.file(item).ok_or(ArchiveError::SourceChanged)?;
        let limits = ArchiveLimits::default();
        let mode = {
            let mut mode = lock(&file.mode);
            match &*mode {
                Some(mode) => mode.clone(),
                None => mode.insert(self.choose(&file, offset, &cancel)?).clone(),
            }
        };
        match mode {
            Mode::Direct(member) => return member.read_at(offset, length, &limits, &cancel),
            Mode::Stream(stream) => {
                if let Some(bytes) = stream.read(offset, length, file.size, &cancel)? {
                    return Ok(bytes);
                }
                // The other reads finish with the stream. Later ones do not
                // start another.
                *lock(&file.mode) = Some(Mode::Copy);
            }
            Mode::Copy => {}
        }
        let index = self.decoder.volume.index();
        let limits_of_decode = StreamLimits::for_folders();
        let read =
            |cache: &mut DecodedCache| cache.read_at(file.entry, offset, length, &limits, &cancel);
        self.decoder
            .readers
            .read(index, item, &limits_of_decode, &cancel, &mut |_| {}, read)
            .and_then(|bytes| bytes)?
            .ok_or(ArchiveError::SourceChanged)
    }
}

impl Source for Archive {
    fn current(&self) -> bool {
        self.reads.check_source().is_ok()
    }

    fn size(&self) -> u64 {
        self.decoder.volume.len()
    }

    fn read(&self, offset: u64, limit: usize) -> io::Result<Vec<u8>> {
        match self.decoder.volume.part(offset, limit) {
            Some(VolumePart::Bytes(bytes)) => Ok(bytes),
            Some(VolumePart::File {
                item,
                offset,
                length,
            }) => self
                .read_file(item, offset, length)
                .map_err(io::Error::other),
            None => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    fn interrupt(&self) {
        std::mem::take(&mut *lock(&self.cancel)).cancel();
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
        let volume = &archive.decoder.volume;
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
    fn an_interrupted_volume_reads_on_and_a_changed_archive_does_not() {
        let work = Work::new();
        work.write(&[("One.txt", b"one"), ("Two.txt", b"two")]);
        work.run("/usr/bin/zip", &["-q", "Both.zip", "One.txt", "Two.txt"]);
        let archive = work.load("Both.zip");
        let found = files(&archive);
        assert_eq!(read(&archive, found["One.txt"].0, 3).unwrap(), b"one");
        let before = lock(&archive.cancel).clone();
        archive.interrupt();
        assert!(before.is_cancelled());
        assert_eq!(read(&archive, found["Two.txt"].0, 3).unwrap(), b"two");
        assert!(archive.current());
        work.run("/usr/bin/zip", &["-q", "Other.zip", "Two.txt"]);
        std::fs::rename(work.0.join("Other.zip"), work.0.join("Both.zip")).unwrap();
        assert!(!archive.current());
        assert!(read(&archive, found["One.txt"].0, 3).is_err());
    }

    #[test]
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
