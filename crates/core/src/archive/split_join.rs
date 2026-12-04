//! Split one file into numbered parts, and join numbered parts back into
//! one file (#84), as explicit operations the user starts.
//!
//! Both write into a private stage beside the output, hash every byte as
//! it is read, and read the stage back to check each length and the
//! SHA-256 of the whole before any output file appears. Parts are then
//! given their names in order, never replacing a file: with exclusive hard
//! links, or where the file system has none, as on FAT and exFAT, with an
//! exclusive rename or a rename over an empty placeholder created
//! exclusively under the name. A failure removes the parts
//! already published. Neither operation has a size or time limit: both report
//! progress, stop when cancelled, and stop while the destination volume
//! still has its free-space reserve. Joining checks only the lengths a
//! split must have; it never "repairs" a damaged split or a native
//! multi-volume archive.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::destination::DestinationParent;
use super::free_space::{self, CHECK_INTERVAL};
use super::provider::{SourceStamp, StagingZip};
use super::source::split::{SplitName, open_split};
use super::source::{FileKey, ReadSource, SidecarPolicy, TraversalBudget, TraversalLimits};
use super::{ArchiveError, CancellationToken, WorkPhase, WorkProgressSink};

const CHUNK: usize = 1 << 20;

/// What a split or a join wrote.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SplitReport {
    /// The files written, in order. JSON gives each as a display path and
    /// its native bytes, as the inventory's `source` does.
    #[serde(serialize_with = "super::inventory::native_paths")]
    pub written: Vec<PathBuf>,
    /// The files read, in order, written to JSON as `written` is.
    #[serde(serialize_with = "super::inventory::native_paths")]
    pub read: Vec<PathBuf>,
    pub bytes: u64,
    /// The SHA-256 of the whole file, in lowercase hex.
    pub sha256: String,
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Write `bytes` to a staged file, checking the destination volume's free
/// space every [`CHECK_INTERVAL`] bytes. The caller flushes the file to
/// stable storage before it is published.
struct Guarded {
    file: File,
    unchecked: u64,
}

impl Guarded {
    fn new(file: File) -> Self {
        Self {
            file,
            unchecked: CHECK_INTERVAL,
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        if self.unchecked >= CHECK_INTERVAL {
            self.unchecked = 0;
            if let Some(space) = free_space::volume_space(&self.file)
                && space.available < space.reserve.saturating_add(bytes.len() as u64)
            {
                return Err(ArchiveError::InsufficientSpace {
                    available: space.available,
                    needed: None,
                    reserve: space.reserve,
                });
            }
        }
        self.file.write_all(bytes)?;
        self.unchecked = self.unchecked.saturating_add(bytes.len() as u64);
        Ok(())
    }

    fn finish(self) -> File {
        self.file
    }
}

/// Read a staged file back: its length and SHA-256 must be what was
/// written, and `hasher` takes its bytes for a check across files.
/// `progress` is told the bytes read so far.
fn read_back(
    staging: &StagingZip<'_>,
    name: &Path,
    key: FileKey,
    length: u64,
    hasher: &mut Sha256,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64),
) -> Result<(), ArchiveError> {
    let mut file = staging.open_named(name)?;
    if FileKey::of(&file)? != key {
        return Err(ArchiveError::DestinationChanged);
    }
    let mut buffer = vec![0_u8; CHUNK];
    let mut read = 0_u64;
    loop {
        cancel.check()?;
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        read += count as u64;
        progress(read);
    }
    if read != length {
        return Err(ArchiveError::InvalidArchive(format!(
            "the written “{}” is {read} bytes instead of {length}",
            name.display()
        )));
    }
    Ok(())
}

/// Split `input` into parts of `part_size` bytes named `base.001`,
/// `base.002` and on, beside `base`. As 7-Zip names them, `base.1000`
/// follows `base.999`; the part count has no limit. `progress` counts the
/// parts as a save counts entries: written, with the bytes written, and
/// then read back and checked, with the bytes read.
pub fn split_file(
    input: &Path,
    base: &Path,
    part_size: u64,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<SplitReport, ArchiveError> {
    if part_size == 0 {
        return Err(ArchiveError::Unsupported(
            "a part must hold at least one byte".into(),
        ));
    }
    // A FIFO or a device is refused without waiting on it.
    let mut source = super::source::open_regular(input)?;
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(ArchiveError::Unsupported("only a file can be split".into()));
    }
    // The input's identity, length and modification and change times, which
    // must be the same once every byte is read: a file rewritten in place
    // keeps its identity and length.
    let input_key = FileKey::of(&source)?;
    let input_stamp = SourceStamp::of(&source)?;
    let total = metadata.len();
    let count = total.div_ceil(part_size);
    if count == 0 {
        return Err(ArchiveError::Unsupported(
            "an empty file has nothing to split".into(),
        ));
    }
    let names: Vec<PathBuf> = (1..=count)
        .map(|index| {
            let mut name = base.as_os_str().to_owned();
            name.push(format!(".{index:03}"));
            PathBuf::from(name)
        })
        .collect();
    let target = DestinationParent::open_file(&names[0], "choose where the parts go")?;
    let leaves: Vec<PathBuf> = names
        .iter()
        .map(|name| PathBuf::from(name.file_name().unwrap_or_default()))
        .collect();
    // No part takes a name ArcForge keeps for its extraction stages. The
    // number after the name already rules one out; this holds the rule
    // should the naming change.
    for leaf in &leaves {
        target.refuse_stage_name(leaf.as_os_str())?;
    }
    free_space::check_needed(free_space::volume_space(&target.parent), total)?;
    let staging = StagingZip::new(&target)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK];
    let mut staged = Vec::with_capacity(leaves.len());
    let mut done = 0_u64;
    for (index, leaf) in leaves.iter().enumerate() {
        let length = part_size.min(total - done);
        let mut output = Guarded::new(staging.create_named(leaf)?);
        let mut left = length;
        while left > 0 {
            cancel.check()?;
            let want = usize::try_from(left).unwrap_or(usize::MAX).min(CHUNK);
            let count = source.read(&mut buffer[..want])?;
            if count == 0 {
                return Err(ArchiveError::SourceChanged);
            }
            hasher.update(&buffer[..count]);
            output.write_all(&buffer[..count])?;
            left -= count as u64;
            done += count as u64;
            progress.step(WorkPhase::Writing, index as u64, count_parts(&leaves), done);
        }
        // The identity is taken once the part is written, from the handle
        // written through, and the handle closed: FAT on macOS numbers an
        // empty file provisionally, and a split of many parts must not
        // hold a handle for each.
        let key = FileKey::of(&output.finish())?;
        staged.push((leaf.clone(), key, length));
    }
    // The input must have been one unchanged file throughout.
    if source.read(&mut buffer[..1])? != 0
        || SourceStamp::of(&source)? != input_stamp
        || SourceStamp::of_path(input).ok().as_ref() != Some(&input_stamp)
        || FileKey::of(&super::source::open_regular(input)?)? != input_key
    {
        return Err(ArchiveError::SourceChanged);
    }
    // Every part reaches stable storage before any is published, flushed
    // once all are written rather than each as it is written: a full flush
    // per part costs a drive cache flush per part.
    for (index, (leaf, key, _)) in staged.iter().enumerate() {
        cancel.check()?;
        let file = staging.open_named_to_sync(leaf)?;
        if FileKey::of(&file)? != *key {
            return Err(ArchiveError::DestinationChanged);
        }
        crate::durable::sync_in_turn(&file, index + 1 == staged.len())?;
    }
    progress.step(
        WorkPhase::Writing,
        count_parts(&leaves),
        count_parts(&leaves),
        done,
    );
    let digest = hasher.finalize();
    let mut check = Sha256::new();
    let mut verified = 0_u64;
    for (index, (leaf, key, length)) in staged.iter().enumerate() {
        read_back(
            &staging,
            leaf,
            *key,
            *length,
            &mut check,
            cancel,
            &mut |read| {
                progress.step(
                    WorkPhase::CheckingWritten,
                    index as u64,
                    count_parts(&leaves),
                    verified + read,
                );
            },
        )?;
        verified += length;
    }
    progress.step(
        WorkPhase::CheckingWritten,
        count_parts(&leaves),
        count_parts(&leaves),
        verified,
    );
    if check.finalize() != digest {
        return Err(ArchiveError::InvalidArchive(
            "the parts read back do not hash to the file that was split".into(),
        ));
    }
    cancel.check()?;
    let files: Vec<(PathBuf, FileKey)> = staged
        .into_iter()
        .map(|(leaf, key, _)| (leaf, key))
        .collect();
    staging.publish_all(&files)?;
    let _ = target.sync_parent();
    Ok(SplitReport {
        written: names
            .iter()
            .map(|name| {
                target
                    .parent_path
                    .join(name.file_name().unwrap_or_default())
            })
            .collect(),
        read: vec![input.to_path_buf()],
        bytes: total,
        sha256: hex(&digest),
    })
}

fn count_parts<T>(parts: &[T]) -> u64 {
    parts.len() as u64
}

/// Join the numbered parts that `part` belongs to into `destination`, a
/// new file. The parts are found beside `part`, or as `sidecars` allows.
/// `progress` counts the parts read into the file with the bytes written,
/// and then the one file read back and checked with the bytes read.
pub fn join_parts(
    part: &Path,
    destination: &Path,
    sidecars: Option<&SidecarPolicy>,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<SplitReport, ArchiveError> {
    let name = SplitName::parse(part).ok_or_else(|| {
        ArchiveError::Unsupported(format!(
            "“{}” is not named as a numbered part, such as name.zip.001",
            part.display()
        ))
    })?;
    let budget = TraversalBudget::new(
        TraversalLimits {
            time_limit: std::time::Duration::MAX,
            ..TraversalLimits::default()
        },
        cancel,
    );
    let joined = open_split(part, &name, sidecars, &budget)?;
    let total = joined.len();
    // Where each part ends in the joined bytes, to count the parts read.
    let ends: Vec<u64> = joined
        .parts()
        .files()
        .iter()
        .scan(0_u64, |end, file| {
            *end += file.len();
            Some(*end)
        })
        .collect();
    let parts_read = |done: u64| ends.iter().take_while(|end| **end <= done).count() as u64;
    let target =
        DestinationParent::open_file(destination, "choose a new file for the joined parts")?;
    target.refuse_stage_name(&target.leaf)?;
    free_space::check_needed(free_space::volume_space(&target.parent), total)?;
    let leaf = PathBuf::from(target.leaf.clone());
    let staging = StagingZip::new(&target)?;
    let mut output = Guarded::new(staging.create_named(&leaf)?);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK];
    let mut done = 0_u64;
    while done < total {
        cancel.check()?;
        let want = usize::try_from(total - done)
            .unwrap_or(usize::MAX)
            .min(CHUNK);
        let count = joined.read_at(done, &mut buffer[..want])?;
        if count == 0 {
            return Err(ArchiveError::SourceChanged);
        }
        hasher.update(&buffer[..count]);
        output.write_all(&buffer[..count])?;
        done += count as u64;
        progress.step(
            WorkPhase::Writing,
            parts_read(done),
            count_parts(&ends),
            done,
        );
    }
    // Taken once written, through the handle written: see split_file.
    let file = output.finish();
    crate::durable::sync_all(&file)?;
    let key = FileKey::of(&file)?;
    drop(file);
    joined.check_unchanged()?;
    let digest = hasher.finalize();
    let mut check = Sha256::new();
    read_back(
        &staging,
        &leaf,
        key,
        total,
        &mut check,
        cancel,
        &mut |read| progress.step(WorkPhase::CheckingWritten, 0, 1, read),
    )?;
    progress.step(WorkPhase::CheckingWritten, 1, 1, total);
    if check.finalize() != digest {
        return Err(ArchiveError::InvalidArchive(
            "the joined file read back does not hash to its parts".into(),
        ));
    }
    cancel.check()?;
    staging.publish_all(&[(leaf, key)])?;
    let _ = target.sync_parent();
    Ok(SplitReport {
        written: vec![target.path.clone()],
        read: joined
            .parts()
            .files()
            .iter()
            .map(|file| file.path().to_path_buf())
            .collect(),
        bytes: total,
        sha256: hex(&digest),
    })
}
