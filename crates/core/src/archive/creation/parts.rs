//! Write a new archive in several parts.
//!
//! The parts go into a private stage beside the destination, each written
//! once and never larger than the chosen size, so a volume whose files have
//! a size limit, such as FAT32, takes an archive of any size. They are read
//! back there as the one archive they are and compared with the inputs. Only
//! then do they get their names together, as the volumes of a RAR do: a
//! name that is taken, a failure or Cancel leaves none of them.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};

use same_file::Handle;

use super::volumes::VolumeSet;
use super::{CreateOptions, CreateReport, CreatedArchive, VolumeOptions};
use crate::archive::destination::DestinationParent;
use crate::archive::free_space::{self, SpaceChecked};
use crate::archive::provider::StagingZip;
use crate::archive::source::{FileKey, ReadSource, TraversalBudget, TraversalLimits};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, FilenamePolicy, MetadataPolicy,
};

/// The folder and the names of a new archive in parts, checked before
/// anything is written.
pub(in crate::archive) struct PartsTarget {
    /// The folder, opened as the parent of the first part, or of the last
    /// one of a split ZIP: the file that opens the archive.
    pub target: DestinationParent,
    pub set: VolumeSet,
    pub size: u64,
}

impl PartsTarget {
    /// The parts that `options` ask for, of the archive `destination`.
    /// Refused beside a file that could be one of them.
    pub(in crate::archive) fn new(
        destination: &Path,
        options: &CreateOptions,
    ) -> Result<Self, ArchiveError> {
        let volumes = options
            .volumes
            .ok_or_else(|| ArchiveError::Unsupported("the archive has no part size".into()))?;
        // The name the user chose is checked before a number follows it.
        let folder = DestinationParent::open_file(destination, CHOOSE)?;
        Self::with(&folder, destination, volumes)
    }

    /// The parts of the archive `name` in the folder of `folder`.
    pub(in crate::archive) fn beside(
        folder: &DestinationParent,
        name: &str,
        options: &CreateOptions,
    ) -> Result<Self, ArchiveError> {
        let volumes = options
            .volumes
            .ok_or_else(|| ArchiveError::Unsupported("the archive has no part size".into()))?;
        Self::with(folder, Path::new(name), volumes)
    }

    fn with(
        folder: &DestinationParent,
        archive: &Path,
        volumes: VolumeOptions,
    ) -> Result<Self, ArchiveError> {
        let set = VolumeSet::new(archive, volumes.kind)?;
        let target = folder.sibling(set.name(1, 1))?;
        target.refuse_stage_name(&target.leaf)?;
        let parts = Self {
            target,
            set,
            size: volumes.size,
        };
        parts.refuse_earlier()?;
        Ok(parts)
    }

    fn refuse_earlier(&self) -> Result<(), ArchiveError> {
        let taken = self.set.taken(&self.target)?;
        if taken.is_empty() {
            return Ok(());
        }
        Err(ArchiveError::EarlierVolumes {
            paths: taken
                .into_iter()
                .map(|name| {
                    self.target
                        .parent_path
                        .join(name)
                        .to_string_lossy()
                        .into_owned()
                })
                .collect(),
        })
    }
}

const CHOOSE: &str = "choose a name for the archive in an existing folder";

/// Refuse a set of at least `bytes` bytes that would not leave the
/// reserve of the destination's volume free. A format that compresses gives
/// no such bound: its writer stops at the reserve instead.
pub(in crate::archive) fn check_room(
    target: &DestinationParent,
    bytes: u64,
) -> Result<(), ArchiveError> {
    free_space::check_needed(free_space::volume_space(&target.parent), bytes)
}

/// A part in the stage. Its identity is taken once it is written: see
/// [`StagingZip::create_file`].
#[derive(Clone, Debug)]
pub(in crate::archive) struct StagedPart {
    pub name: PathBuf,
    pub key: FileKey,
    pub length: u64,
}

/// Writes one run of bytes into parts in the stage, each closed as soon as
/// it is full. The start of the first part can be written again, which a
/// 7z needs: its first record says where the last one is.
pub(in crate::archive) struct PartsWriter<'s, 'a> {
    staging: &'s StagingZip<'a>,
    set: &'s VolumeSet,
    size: u64,
    /// The parts that are complete.
    done: Vec<StagedPart>,
    /// The first part once it is complete, which stays open.
    first: Option<File>,
    current: Option<Current>,
    /// The bytes of all parts so far, and where the next write goes.
    end: u64,
    at: u64,
}

struct Current {
    name: PathBuf,
    file: BufWriter<SpaceChecked<File>>,
    length: u64,
}

/// What each part gathers before a write.
const BUFFER: usize = 128 * 1024;

impl<'s, 'a> PartsWriter<'s, 'a> {
    pub(in crate::archive) fn new(
        staging: &'s StagingZip<'a>,
        set: &'s VolumeSet,
        size: u64,
    ) -> Self {
        Self {
            staging,
            set,
            size,
            done: Vec::new(),
            first: None,
            current: None,
            end: 0,
            at: 0,
        }
    }

    /// The bytes that still fit into the part being written.
    pub(in crate::archive) fn room(&self) -> u64 {
        self.current
            .as_ref()
            .map_or(0, |part| self.size - part.length)
    }

    /// The number of the part being written, from 0, and the bytes in it.
    pub(in crate::archive) fn place(&self) -> (u64, u64) {
        match &self.current {
            Some(part) => (self.done.len() as u64, part.length),
            None => (self.done.len() as u64, 0),
        }
    }

    /// End the part being written, and start the next one.
    pub(in crate::archive) fn start_part(&mut self) -> io::Result<()> {
        self.close_part()?;
        // The last part of a split ZIP gets its own name at the end.
        let index = self.done.len() as u64 + 1;
        let name = PathBuf::from(self.set.name(index, u64::MAX));
        let file = self.staging.create_named(&name).map_err(io::Error::other)?;
        self.current = Some(Current {
            name,
            file: BufWriter::with_capacity(BUFFER, SpaceChecked::new(file)),
            length: 0,
        });
        Ok(())
    }

    fn close_part(&mut self) -> io::Result<()> {
        let Some(part) = self.current.take() else {
            return Ok(());
        };
        let file = part
            .file
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .finish()
            .map_err(io::Error::other)?;
        self.done.push(StagedPart {
            name: part.name,
            key: FileKey::of(&file).map_err(io::Error::other)?,
            length: part.length,
        });
        if self.done.len() == 1 {
            self.first = Some(file);
        }
        Ok(())
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.room() == 0 {
            self.start_part()?;
        }
        let room = usize::try_from(self.room()).unwrap_or(usize::MAX);
        let bytes = &bytes[..bytes.len().min(room)];
        let part = self
            .current
            .as_mut()
            .ok_or_else(|| io::Error::other("no part is being written"))?;
        part.file.write_all(bytes)?;
        part.length += bytes.len() as u64;
        self.end += bytes.len() as u64;
        self.at = self.end;
        Ok(bytes.len())
    }

    /// Write `bytes` again at `self.at`, which only the first part takes.
    fn patch(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let length = match (&self.current, self.done.first()) {
            (_, Some(first)) => first.length,
            (Some(part), None) => part.length,
            (None, None) => 0,
        };
        let left = usize::try_from(length.saturating_sub(self.at)).unwrap_or(usize::MAX);
        if left == 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "only the first part of an archive can be written again",
            ));
        }
        let bytes = &bytes[..bytes.len().min(left)];
        let mut file = match (&mut self.current, &self.first) {
            (_, Some(first)) => first,
            (Some(part), None) => {
                part.file.flush()?;
                &*part.file.get_mut().get_mut()
            }
            (None, None) => return Err(io::Error::other("no part is open")),
        };
        file.seek(SeekFrom::Start(self.at))?;
        file.write_all(bytes)?;
        if self.first.is_none() {
            file.seek(SeekFrom::Start(length))?;
        }
        self.at += bytes.len() as u64;
        Ok(bytes.len())
    }

    /// Flush every part to the disk, and give the last part of a split ZIP
    /// its name in the stage.
    pub(in crate::archive) fn finish(
        mut self,
        cancel: &CancellationToken,
    ) -> Result<Vec<StagedPart>, ArchiveError> {
        self.close_part()?;
        drop(self.first.take());
        let mut parts = self.done;
        let total = parts.len();
        for (index, part) in parts.iter_mut().enumerate() {
            cancel.check()?;
            let file = self.staging.open_named_to_sync(&part.name)?;
            if FileKey::of(&file)? != part.key || file.metadata()?.len() != part.length {
                return Err(ArchiveError::DestinationChanged);
            }
            crate::durable::sync_in_turn(&file, index + 1 == total)?;
            drop(file);
            let name = PathBuf::from(self.set.name(index as u64 + 1, total as u64));
            if name != part.name {
                self.staging.rename_named(&part.name, &name)?;
                // Windows gives a renamed FAT file a new file ID.
                let renamed = self.staging.open_named(&name)?;
                if renamed.metadata()?.len() != part.length {
                    return Err(ArchiveError::DestinationChanged);
                }
                part.key = FileKey::of(&renamed)?;
                part.name = name;
            }
        }
        Ok(parts)
    }
}

impl Write for PartsWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if self.at < self.end {
            return self.patch(bytes);
        }
        while self.end < self.at {
            // A writer that goes past the end leaves zeros, as in a file.
            let at = self.at;
            let gap = usize::try_from(at - self.end).unwrap_or(usize::MAX);
            self.append(&[0; 512][..gap.min(512)])?;
            self.at = at;
        }
        self.append(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.current {
            Some(part) => part.file.flush(),
            None => Ok(()),
        }
    }
}

impl Seek for PartsWriter<'_, '_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let to = match position {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.end.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = to.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a seek before the first part")
        })?;
        Ok(self.at)
    }
}

/// What [`PartsSink`] sends.
enum Piece {
    Data(Vec<u8>),
    /// Everything is written. Without it the parts are given up.
    End,
}

/// Takes the bytes of an archive for a [`PartsWriter`] on another thread.
/// An encoder that keeps its sink on a thread of its own cannot borrow the
/// stage, and this borrows nothing.
pub(in crate::archive) struct PartsSink {
    sender: SyncSender<Piece>,
    buffer: Vec<u8>,
}

impl PartsSink {
    fn send(&mut self, piece: Piece) -> io::Result<()> {
        self.sender
            .send(piece)
            .map_err(|_| io::Error::other("the parts of the archive are not written any more"))
    }

    fn send_buffer(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let full = std::mem::replace(&mut self.buffer, Vec::with_capacity(BUFFER));
        self.send(Piece::Data(full))
    }
}

impl Write for PartsSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len().min(BUFFER - self.buffer.len());
        self.buffer.extend_from_slice(&bytes[..count]);
        if self.buffer.len() == BUFFER {
            self.send_buffer()?;
        }
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Write the parts of an archive that `write` writes into the sink it gets
/// and returns.
pub(in crate::archive) fn write_through<T>(
    staging: &StagingZip<'_>,
    place: &PartsTarget,
    cancel: &CancellationToken,
    write: impl FnOnce(PartsSink) -> Result<(PartsSink, T), ArchiveError>,
) -> Result<(Vec<StagedPart>, T), ArchiveError> {
    let (sender, receiver) = sync_channel(4);
    #[cfg(test)]
    let space = free_space::test_space::get();
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> Result<Vec<StagedPart>, ArchiveError> {
            // The space that a test reports is one of its thread.
            #[cfg(test)]
            let _space = space.map(|space| free_space::test_space::set(space.available));
            let mut parts = PartsWriter::new(staging, &place.set, place.size);
            for piece in receiver {
                match piece {
                    Piece::Data(bytes) => parts.write_all(&bytes)?,
                    Piece::End => return parts.finish(cancel),
                }
            }
            Err(ArchiveError::Cancelled)
        });
        let written = write(PartsSink {
            sender,
            buffer: Vec::with_capacity(BUFFER),
        })
        .and_then(|(mut sink, result)| {
            sink.send_buffer()?;
            sink.send(Piece::End)?;
            Ok(result)
        });
        let parts = writer
            .join()
            .unwrap_or_else(|_| Err(ArchiveError::Io("the writer of the parts stopped".into())));
        match (written, parts) {
            (Ok(result), parts) => Ok((parts?, result)),
            // The sink says only that the writer ended, and the writer why.
            // It gives up without a reason of its own when `write` failed.
            (Err(error), Err(ArchiveError::Cancelled) | Ok(_)) => Err(error),
            (Err(_), Err(reason)) => Err(reason),
        }
    })
}

/// Reads the bytes of `source` in order, for a decoder that takes a
/// stream.
pub(in crate::archive) struct SourceReader {
    pub source: Arc<dyn ReadSource>,
    pub at: u64,
}

impl Read for SourceReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self
            .source
            .read_at(self.at, buffer)
            .map_err(io::Error::other)?;
        self.at += count as u64;
        Ok(count)
    }
}

/// The budget of reading a set back from the stage: only Cancel ends it.
pub(in crate::archive) fn stage_budget(cancel: &CancellationToken) -> TraversalBudget {
    TraversalBudget::new(
        TraversalLimits {
            time_limit: std::time::Duration::MAX,
            ..TraversalLimits::default()
        },
        cancel,
    )
}

/// The numbered parts in the stage as the one file they are.
pub(in crate::archive) fn joined(
    staging: &StagingZip<'_>,
    parts: &[StagedPart],
    set: &VolumeSet,
    cancel: &CancellationToken,
) -> Result<Arc<dyn ReadSource>, ArchiveError> {
    let VolumeSet::Numbered(name) = set else {
        return Err(ArchiveError::Unsupported(
            "a split ZIP is not joined byte by byte".into(),
        ));
    };
    let first = parts
        .first()
        .ok_or_else(|| ArchiveError::Io("the archive has no parts".into()))?;
    let joined = crate::archive::source::split::open_split(
        &staging.named_path(&first.name),
        name,
        None,
        &stage_budget(cancel),
    )?;
    if joined.joined_parts() != parts.len()
        || joined.len() != parts.iter().map(|part| part.length).sum::<u64>()
    {
        return Err(ArchiveError::DestinationChanged);
    }
    Ok(Arc::new(joined))
}

/// The files of a set that has its names, before it is opened again.
pub(in crate::archive) struct PublishedParts {
    pub paths: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

impl PublishedParts {
    pub(in crate::archive) fn bytes(parts: &[StagedPart]) -> u64 {
        parts.iter().map(|part| part.length).sum()
    }
}

/// Give the verified parts their names, all of them or none. The names are
/// looked for once more first: another program could have written a part of
/// a set with this name since.
pub(in crate::archive) fn publish(
    place: &PartsTarget,
    staging: StagingZip<'_>,
    parts: &[StagedPart],
    cancel: &CancellationToken,
) -> Result<PublishedParts, ArchiveError> {
    place.refuse_earlier()?;
    cancel.check()?;
    // The file that opens the set, held while the names change.
    let opens = match place.set {
        VolumeSet::SplitZip(_) => parts.last(),
        VolumeSet::Numbered(_) => parts.first(),
    }
    .ok_or_else(|| ArchiveError::Io("the archive has no parts".into()))?;
    let held = Handle::from_file(staging.open_named(&opens.name)?)?;
    let files: Vec<(PathBuf, FileKey)> = parts
        .iter()
        .map(|part| (part.name.clone(), part.key))
        .collect();
    drop(staging.publish_all(&files)?);
    let warnings = staging.finish_named(&opens.name, held, &mut |_| Ok(()));
    Ok(PublishedParts {
        paths: parts
            .iter()
            .map(|part| place.target.parent_path.join(&part.name))
            .collect(),
        warnings,
    })
}

/// Open the published set as the one archive it is. Nothing can undo the
/// publication now, so this has no Cancel, and an error says that the parts
/// are there.
pub(in crate::archive) fn open(
    report: CreateReport,
    metadata_policy: MetadataPolicy,
    password: Option<&ArchivePassword>,
) -> Result<CreatedArchive, ArchiveError> {
    let snapshot = crate::archive::open_archive_with_password(
        Path::new(&report.destination),
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        password,
    )
    .map_err(|error| {
        ArchiveError::Io(format!(
            "the archive was created in {} parts as “{}”, but opening it again failed: {error}",
            report.volumes.len(),
            report.destination
        ))
    })?;
    Ok(CreatedArchive {
        report,
        metadata_policy,
        snapshot,
    })
}
