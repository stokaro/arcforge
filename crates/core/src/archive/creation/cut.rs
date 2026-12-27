//! Cut an archive that its writer makes as one file into parts.
//!
//! The WIM writer goes back in the file: it drops data that is there
//! already, writes the header last and reads the file for its integrity
//! table. So a WIM is written and checked as one file in the stage. The
//! parts are then taken off its end, last one first, and the file is
//! shortened after each, so the stage never holds more than one part twice.
//! What stays of the file is the first part.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use super::parts::{PartsTarget, StagedPart, check_room, publish};
use super::{CreateOptions, CreatePhase, CreateProgress, CreateReport, CreatedFiles};
use crate::archive::free_space::{SpaceChecked, largest_file, size_label};
use crate::archive::provider::StagingZip;
use crate::archive::source::FileKey;
use crate::archive::{
    ArchiveError, CancellationToken, FILE_TOO_LARGE, MetadataPolicy, NewArchiveInputs,
};

const CHUNK: usize = 1 << 20;

const ONE_FILE_FIRST: &str = "A WIM is written as one file before it is cut into parts. Choose another folder, or a ZIP, 7z or TAR, which are written in parts from the start";

/// Refuse, before anything is written, an archive that the destination
/// surely does not hold: as one file, or with one part twice. What the files
/// need compressed is not known yet, and the writer stores files that are
/// equal once, so files of one size count once here. The writer finds the
/// rest.
pub(super) fn check_one_file(
    place: &PartsTarget,
    inputs: &NewArchiveInputs,
    options: &CreateOptions,
) -> Result<(), ArchiveError> {
    if options.compresses() {
        return Ok(());
    }
    let sizes: BTreeSet<u64> = inputs.staged().map(|(_, input)| input.size).collect();
    let bytes = sizes
        .iter()
        .fold(0, |sum: u64, &size| sum.saturating_add(size));
    if let Some(limit) = largest_file(&place.target.parent).filter(|&limit| bytes > limit) {
        return Err(ArchiveError::InvalidDestination(format!(
            "the file system of “{}” holds no file over {}, and the files to add need at least {}. {ONE_FILE_FIRST}",
            place.target.parent_path.display(),
            size_label(limit),
            size_label(bytes),
        )));
    }
    let twice = bytes.saturating_sub(place.size).min(place.size);
    check_room(&place.target, bytes.saturating_add(twice))
}

/// Create an archive as one file with `create`, which gets its path and
/// checks it as it does for any new archive, and publish it in parts at
/// `place`.
pub(super) fn create_and_cut(
    place: &PartsTarget,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
    create: impl FnOnce(&Path, &mut dyn FnMut(CreateProgress)) -> Result<CreatedFiles, ArchiveError>,
) -> Result<(CreateReport, MetadataPolicy), ArchiveError> {
    let staging = StagingZip::new(&place.target)?;
    let whole = PathBuf::from(place.set.archive());
    let mut last = None;
    let created = create(&staging.named_path(&whole), &mut |sample| {
        last = Some(sample);
        // The archive gets its name in the stage only.
        if sample.phase != CreatePhase::Publishing {
            progress(sample);
        }
    })
    // A volume that does not say what it is, such as a share.
    .map_err(|error| match error {
        ArchiveError::Io(text) if text == FILE_TOO_LARGE => {
            ArchiveError::Io(format!("{text}. {ONE_FILE_FIRST}"))
        }
        error => error,
    })?;
    staging.adopt_named(&whole)?;
    let CreatedFiles {
        mut report,
        metadata_policy,
        snapshot,
    } = created;
    drop(snapshot);
    let mut sample = last.unwrap_or(CreateProgress {
        phase: CreatePhase::Splitting,
        entries_done: 0,
        entries_total: 0,
        bytes_done: 0,
        bytes_total: 0,
    });
    let parts = cut(&staging, place, &whole, cancel, &mut |done, total| {
        sample.phase = CreatePhase::Splitting;
        sample.bytes_done = done;
        sample.bytes_total = total;
        progress(sample);
    })?;
    sample.phase = CreatePhase::Publishing;
    progress(sample);
    let published = publish(place, staging, &parts, cancel)?;
    report.destination = published.paths[0].to_string_lossy().into_owned();
    report.volumes = published.paths;
    report.post_commit_warnings = published.warnings;
    Ok((report, metadata_policy))
}

/// Cut the staged file `whole`. `progress` gets the bytes copied and read
/// back, of all of them.
fn cut(
    staging: &StagingZip<'_>,
    place: &PartsTarget,
    whole: &Path,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<StagedPart>, ArchiveError> {
    let mut file = staging.open_named_to_write(whole)?;
    let length = file.metadata()?.len();
    let count = length.div_ceil(place.size).max(1);
    let name = |number: u64| PathBuf::from(place.set.name(number, count));
    let moved = length.saturating_sub(place.size);
    // The most that is there twice at one time.
    check_room(&place.target, moved.min(place.size))?;
    let total = 2 * moved;
    let mut done = 0;
    progress(done, total);
    let mut buffer = vec![0; CHUNK];
    let mut parts = Vec::new();
    for number in (2..=count).rev() {
        let start = (number - 1) * place.size;
        let part = PartCopy {
            staging,
            name: name(number),
            start,
            length: place.size.min(length - start),
        };
        parts.push(part.write(&mut file, &mut buffer, cancel, &mut |bytes| {
            done += bytes;
            progress(done, total);
        })?);
        file.set_len(start)?;
    }
    parts.reverse();
    for (part, _) in &parts {
        cancel.check()?;
        crate::durable::sync_in_turn(&staging.open_named_to_sync(&part.name)?, false)?;
    }
    crate::durable::sync_in_turn(&file, true)?;
    drop(file);
    let first = name(1);
    staging.rename_named(whole, &first)?;
    let renamed = staging.open_named(&first)?;
    let mut staged = vec![StagedPart {
        key: FileKey::of(&renamed)?,
        length: renamed.metadata()?.len(),
        name: first,
    }];
    for (part, checksum) in parts {
        let mut file = staging.open_named(&part.name)?;
        let (length, found) = copy(&mut file, u64::MAX, &mut buffer, cancel, &mut |bytes| {
            done += bytes.len() as u64;
            progress(done, total);
            Ok(())
        })?;
        if FileKey::of(&file)? != part.key {
            return Err(ArchiveError::DestinationChanged);
        }
        if length != part.length || found != checksum {
            return Err(ArchiveError::InvalidArchive(format!(
                "the written “{}” does not hold the bytes of its part",
                part.name.display()
            )));
        }
        staged.push(part);
    }
    Ok(staged)
}

/// A part that is copied out of the archive.
struct PartCopy<'s, 'a> {
    staging: &'s StagingZip<'a>,
    name: PathBuf,
    start: u64,
    length: u64,
}

impl PartCopy<'_, '_> {
    /// Returns the part with the CRC-32 of its bytes.
    fn write(
        self,
        file: &mut File,
        buffer: &mut [u8],
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(StagedPart, u32), ArchiveError> {
        let mut output = SpaceChecked::new(self.staging.create_named(&self.name)?);
        file.seek(SeekFrom::Start(self.start))?;
        let (copied, checksum) = copy(file, self.length, buffer, cancel, &mut |bytes| {
            output.write_all(bytes)?;
            progress(bytes.len() as u64);
            Ok(())
        })?;
        if copied != self.length {
            return Err(ArchiveError::DestinationChanged);
        }
        let output = output.finish()?;
        Ok((
            StagedPart {
                name: self.name,
                key: FileKey::of(&output)?,
                length: self.length,
            },
            checksum,
        ))
    }
}

/// Read up to `length` bytes of `file` into `sink`. Returns how many there
/// were, and their CRC-32.
fn copy(
    file: &mut File,
    length: u64,
    buffer: &mut [u8],
    cancel: &CancellationToken,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
) -> Result<(u64, u32), ArchiveError> {
    let mut checksum = crc32fast::Hasher::new();
    let mut copied = 0;
    while copied < length {
        cancel.check()?;
        let want = usize::try_from(length - copied)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let count = file.read(&mut buffer[..want])?;
        if count == 0 {
            break;
        }
        checksum.update(&buffer[..count]);
        sink(&buffer[..count])?;
        copied += count as u64;
    }
    Ok((copied, checksum.finalize()))
}
