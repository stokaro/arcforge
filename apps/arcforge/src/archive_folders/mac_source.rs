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
    PositionedReads, StreamLimits, open_archive,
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

/// A disk image has no open or close. Remember how these files are read.
const RECENT: usize = 64;

/// How macOS reads one file.
enum Mode {
    /// Stored as it is.
    Direct(Box<PositionedMember>),
    /// In order, while it is decoded.
    Stream(FolderStream<ArchiveError>),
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
            streams: FolderStreams::new(READERS - 1, |error| error),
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
            return Ok(Mode::Direct(Box::new(member)));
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
        Ok(stream.map_or(Mode::Copy, Mode::Stream))
    }

    fn read_file(&self, item: ItemId, offset: u64, length: usize) -> Result<Vec<u8>, ArchiveError> {
        let cancel = lock(&self.cancel).clone();
        self.reads.check_source()?;
        let file = self.file(item).ok_or(ArchiveError::SourceChanged)?;
        let limits = ArchiveLimits::default();
        let mut mode = lock(&file.mode);
        if mode.is_none() {
            *mode = Some(self.choose(&file, offset, &cancel)?);
        }
        match &*mode {
            Some(Mode::Direct(member)) => {
                return member.read_at(offset, length, &limits, &cancel);
            }
            Some(Mode::Stream(stream)) => {
                if let Some(bytes) = stream.read(offset, length, file.size, &cancel)? {
                    return Ok(bytes);
                }
                *mode = Some(Mode::Copy);
            }
            _ => {}
        }
        drop(mode);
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
