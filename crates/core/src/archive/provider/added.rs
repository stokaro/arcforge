//! Write files staged from disk as entries of a ZIP copy.
//!
//! Adding a file does not copy it. The save opens it again without following
//! a link, and writes it only while it is the file that was staged, with the
//! same length, modification time and permissions before and after reading.
//! A mismatch stops the save before it publishes. The filesystem change
//! stamp must stay the same while the file is read whenever it is available.
//! Windows denies competing write handles during the stream.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata, OpenOptions};
use crc32fast::Hasher;
use flate2::Compression;
use flate2::write::DeflateEncoder;

use super::super::inputs::InputStamp;
use super::super::zip_metadata::EntryTime;
use super::super::{ArchiveEntry, ArchiveError, CancellationToken, StagedInput};
use super::ProviderRecord;
use super::headers::{checked_write_end, classic_u32};
use super::representation::zip64_fields;

/// Compare the supported disk metadata with both headers of a new ZIP entry.
pub(super) fn metadata_matches(
    entry: &ArchiveEntry,
    record: &ProviderRecord,
    time: EntryTime,
    permissions: u32,
) -> bool {
    let mut dos_time = [0; 4];
    dos_time[..2].copy_from_slice(&time.dos_time.to_le_bytes());
    dos_time[2..].copy_from_slice(&time.dos_date.to_le_bytes());
    entry.modified_time.utc_seconds == time.utc_seconds().map(i64::from)
        && record.local.header[10..14] == dos_time
        && record.raw.header[12..16] == dos_time
        && entry.unix_mode
            == Some(super::rewrite::external_attributes(permissions, entry.is_directory) >> 16)
}

pub(super) const STORED: u16 = 0;
pub(super) const DEFLATED: u16 = 8;
const CHUNK: usize = 64 * 1024;

/// The data fields of an entry written from a staged file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct WrittenData {
    pub method: u16,
    pub crc32: u32,
    pub compressed: u64,
    pub size: u64,
}

impl WrittenData {
    /// Local header stores the compressed size before the uncompressed size.
    pub(super) fn local_sizes(self) -> [u8; 8] {
        if classic_u32(self.size) == u32::MAX {
            return [0xff; 8];
        }
        let mut sizes = [0; 8];
        sizes[..4].copy_from_slice(&classic_u32(self.compressed).to_le_bytes());
        sizes[4..].copy_from_slice(&classic_u32(self.size).to_le_bytes());
        sizes
    }

    /// Local ZIP64 stores both sizes, with the uncompressed size first.
    pub(super) fn local_zip64_sizes(self) -> [u8; 16] {
        let mut sizes = [0; 16];
        sizes[..8].copy_from_slice(&self.size.to_le_bytes());
        sizes[8..].copy_from_slice(&self.compressed.to_le_bytes());
        sizes
    }
}

/// The local header fields that do not depend on the data.
pub(super) struct LocalFields<'a> {
    pub flags: u16,
    pub dos_time: u16,
    pub dos_date: u16,
    pub name: &'a [u8],
    pub extra: &'a [u8],
}

/// Write the local header and data of `input` at `offset`, which must be
/// the writer's position. Deflate is used when it makes the data smaller;
/// otherwise the file is read again and stored. Returns the data fields and
/// the number of bytes written; the writer ends after the data.
pub(super) fn write_file<W: Write + Seek>(
    writer: &mut W,
    offset: u64,
    header: &LocalFields<'_>,
    input: &StagedInput,
    check_control: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(WrittenData, u64), ArchiveError> {
    if input.directory {
        return Err(unavailable(input, "is a folder".into()));
    }
    let (mut file, opened) = open_input(input)?;
    let mut local = [0_u8; 30];
    local[..4].copy_from_slice(b"PK\x03\x04");
    // The stored fallback ensures the final compressed size is at most
    // the input size. The latter determines whether to reserve local
    // ZIP64 sizes before writing any payload.
    let wide = classic_u32(input.size) == u32::MAX;
    let extra = if wide {
        zip64_fields(&[], &[0; 16])?
    } else {
        Vec::new()
    };
    let extra_len = u16::try_from(header.extra.len() + extra.len())
        .map_err(|_| ArchiveError::LimitExceeded("ZIP local extra-field bytes".into()))?;
    let version = if wide { 45_u16 } else { 20_u16 };
    local[4..6].copy_from_slice(&version.to_le_bytes());
    local[6..8].copy_from_slice(&header.flags.to_le_bytes());
    local[10..12].copy_from_slice(&header.dos_time.to_le_bytes());
    local[12..14].copy_from_slice(&header.dos_date.to_le_bytes());
    local[26..28].copy_from_slice(&(header.name.len() as u16).to_le_bytes());
    local[28..30].copy_from_slice(&extra_len.to_le_bytes());
    writer.write_all(&local)?;
    writer.write_all(header.name)?;
    writer.write_all(header.extra)?;
    writer.write_all(&extra)?;
    let size = input.size;
    let data_start = checked_write_end(
        offset,
        (local.len() + header.name.len() + usize::from(extra_len)) as u64,
    )?;
    let data = if input.size == 0 {
        let crc32 = read_all(&mut file, input, &check_control, |_| Ok(()))?;
        WrittenData {
            method: STORED,
            crc32,
            compressed: 0,
            size: 0,
        }
    } else {
        let (crc32, compressed) = deflate(&mut file, writer, input, &check_control)?;
        if compressed < input.size {
            WrittenData {
                method: DEFLATED,
                crc32,
                compressed,
                size,
            }
        } else {
            // Compressed data that is not smaller is replaced by the file
            // itself; the caller truncates the output to its final length.
            writer.seek(SeekFrom::Start(data_start))?;
            file.seek(SeekFrom::Start(0))
                .map_err(|error| unreadable(input, &error))?;
            let stored = read_all(&mut file, input, &check_control, |chunk| {
                writer.write_all(chunk)
            })?;
            if stored != crc32 {
                return Err(changed(input));
            }
            WrittenData {
                method: STORED,
                crc32,
                compressed: size,
                size,
            }
        }
    };
    if check_unchanged(&file, input)?.change_time != opened {
        return Err(changed(input));
    }
    let end = checked_write_end(data_start, data.compressed)?;
    writer.seek(SeekFrom::Start(checked_write_end(offset, 8)?))?;
    writer.write_all(&data.method.to_le_bytes())?;
    writer.seek(SeekFrom::Start(checked_write_end(offset, 14)?))?;
    writer.write_all(&data.crc32.to_le_bytes())?;
    writer.write_all(&data.local_sizes())?;
    if wide {
        writer.seek(SeekFrom::Start(data_start - 16))?;
        writer.write_all(&data.local_zip64_sizes())?;
    }
    writer.seek(SeekFrom::Start(end))?;
    Ok((data, end - offset))
}

/// Open a staged file by its path without following a link, and check that
/// it is still the staged version. Returns the file and its change time.
fn open_input(input: &StagedInput) -> Result<(File, Option<(i64, i64)>), ArchiveError> {
    let path = &input.source;
    let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else {
        return Err(unavailable(input, "is not a path to a file".into()));
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let open_error = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => unavailable(input, "no longer exists".into()),
        _ => unreadable(input, &error),
    };
    let directory = Dir::open_ambient_dir(parent, ambient_authority()).map_err(open_error)?;
    // Opening a device or a pipe can block or have effects of its own, so
    // look before opening.
    if !directory
        .symlink_metadata(leaf)
        .map_err(open_error)?
        .is_file()
    {
        return Err(unavailable(input, "is no longer a file".into()));
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(windows)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.share_mode(arcforge_platform_fs::READ_WITHOUT_WRITE_SHARING);
    }
    // A pipe swapped in after the look must not block the open either.
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = directory
        .open_with(leaf, &options)
        .map_err(open_error)?
        .into_std();
    let opened = check_unchanged(&file, input)?.change_time;
    Ok((file, opened))
}

/// Stream a planned disk file into a writer with the same validation as Save.
pub(in crate::archive) fn copy_verified(
    input: &StagedInput,
    cancel: &CancellationToken,
    sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<u32, ArchiveError> {
    let (mut file, opened) = open_input(input)?;
    let crc32 = read_all(&mut file, input, &|| cancel.check(), sink)?;
    if check_unchanged(&file, input)?.change_time != opened {
        return Err(changed(input));
    }
    Ok(crc32)
}

/// A planned disk file read in chunks with the checks of [`copy_verified`],
/// for a writer that pulls its input rather than being handed it.
pub(in crate::archive) struct VerifiedFile {
    file: File,
    opened: Option<(i64, i64)>,
    /// The offset of the next read.
    read: u64,
    hasher: Hasher,
    /// Read from the start to here in order, with no seek, so the hasher
    /// covers every byte before `read`.
    whole: bool,
    ended: bool,
    finished: Option<u32>,
}

impl VerifiedFile {
    pub(in crate::archive) fn open(input: &StagedInput) -> Result<Self, ArchiveError> {
        let (file, opened) = open_input(input)?;
        Ok(Self {
            file,
            opened,
            read: 0,
            hasher: Hasher::new(),
            whole: true,
            ended: false,
            finished: None,
        })
    }

    /// The change time when the file was opened, where the platform has one.
    /// Any write changes it.
    pub(in crate::archive) fn change_time(&self) -> Option<(i64, i64)> {
        self.opened
    }

    /// Continue reading at `offset`. A file read after a seek is still
    /// checked at its end, but gives no CRC-32 of the whole file.
    pub(in crate::archive) fn seek_to(
        &mut self,
        input: &StagedInput,
        offset: u64,
    ) -> Result<(), ArchiveError> {
        if offset == self.read && !self.ended {
            return Ok(());
        }
        if offset > input.size {
            return Err(changed(input));
        }
        self.file
            .seek(io::SeekFrom::Start(offset))
            .map_err(|error| unreadable(input, &error))?;
        self.read = offset;
        self.whole = false;
        self.ended = false;
        Ok(())
    }

    /// Read the next bytes into `buffer`. At the end, which must come at
    /// exactly the staged length, the file is checked again as
    /// [`copy_verified`] checks it, and 0 is returned.
    pub(in crate::archive) fn read(
        &mut self,
        input: &StagedInput,
        buffer: &mut [u8],
    ) -> Result<usize, ArchiveError> {
        if self.ended || buffer.is_empty() {
            return Ok(0);
        }
        // One byte more than staged shows a file that grew.
        let allowance = input.size.saturating_add(1) - self.read;
        let wanted = buffer
            .len()
            .min(usize::try_from(allowance).unwrap_or(usize::MAX));
        let count = loop {
            match self.file.read(&mut buffer[..wanted]) {
                Ok(count) => break count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(unreadable(input, &error)),
            }
        };
        self.read += count as u64;
        if self.read > input.size {
            return Err(changed(input));
        }
        if count == 0 {
            if self.read != input.size
                || check_unchanged(&self.file, input)?.change_time != self.opened
            {
                return Err(changed(input));
            }
            self.ended = true;
            if self.whole {
                self.finished = Some(self.hasher.clone().finalize());
            }
            return Ok(0);
        }
        if self.whole {
            self.hasher.update(&buffer[..count]);
        }
        Ok(count)
    }

    /// The CRC-32 of the whole file, once it has been read in order from its
    /// start to its checked end.
    pub(in crate::archive) fn crc32(&self) -> Option<u32> {
        self.finished
    }
}

/// Validate folder identity and permissions without reading its descendants.
/// The folder time was captured in the review. Its live time can change as
/// the archive's own staging directory is created inside it.
pub(in crate::archive) fn verify_directory(input: &StagedInput) -> Result<(), ArchiveError> {
    let (metadata, stamp) =
        InputStamp::read_path(&input.source).map_err(|error| unreadable(input, &error))?;
    if !metadata.is_dir() || !input.stamp.same_file(stamp) {
        return Err(unavailable(
            input,
            "is no longer the directory selected for review".into(),
        ));
    }
    input.verify_permissions(&metadata)
}

fn check_unchanged(file: &File, input: &StagedInput) -> Result<InputStamp, ArchiveError> {
    let metadata = file
        .metadata()
        .map(Metadata::from_just_metadata)
        .map_err(|error| unreadable(input, &error))?;
    if !metadata.is_file() {
        return Err(unavailable(input, "is no longer a file".into()));
    }
    let stamp =
        InputStamp::from_file(file, &metadata).map_err(|error| unreadable(input, &error))?;
    if !input.stamp.same_file(stamp) {
        return Err(unavailable(
            input,
            "was replaced by another file after it was added".into(),
        ));
    }
    input.verify_permissions(&metadata)?;
    if input.stamp != stamp {
        return Err(changed(input));
    }
    Ok(stamp)
}

/// Read the whole file into `sink` and return its CRC-32. The file must
/// have exactly the staged length.
fn read_all(
    file: &mut File,
    input: &StagedInput,
    check_control: &impl Fn() -> Result<(), ArchiveError>,
    mut sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<u32, ArchiveError> {
    let mut hasher = Hasher::new();
    let mut buffer = vec![0_u8; CHUNK];
    let mut total = 0_u64;
    // One byte more than staged shows a file that grew.
    let allowance = input
        .size
        .checked_add(1)
        .ok_or_else(|| ArchiveError::LimitExceeded("staged file length".into()))?;
    let mut limited = Read::by_ref(file).take(allowance);
    loop {
        check_control()?;
        let read = match limited.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(unreadable(input, &error)),
        };
        total += read as u64;
        if total > input.size {
            return Err(changed(input));
        }
        hasher.update(&buffer[..read]);
        sink(&buffer[..read])?;
    }
    if total != input.size {
        return Err(changed(input));
    }
    Ok(hasher.finalize())
}

fn deflate<W: Write>(
    file: &mut File,
    writer: &mut W,
    input: &StagedInput,
    check_control: &impl Fn() -> Result<(), ArchiveError>,
) -> Result<(u32, u64), ArchiveError> {
    let mut counted = Counted {
        inner: writer,
        count: 0,
    };
    let mut encoder = DeflateEncoder::new(&mut counted, Compression::default());
    let crc32 = read_all(file, input, check_control, |chunk| encoder.write_all(chunk))?;
    encoder.finish()?;
    Ok((crc32, counted.count))
}

struct Counted<'a, W> {
    inner: &'a mut W,
    count: u64,
}

impl<W: Write> Write for Counted<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.count = checked_write_end(self.count, written as u64).map_err(io::Error::other)?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn unavailable(input: &StagedInput, reason: String) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: input.source.to_string_lossy().into_owned(),
        reason,
    }
}

fn unreadable(input: &StagedInput, error: &io::Error) -> ArchiveError {
    unavailable(input, format!("could not be read ({error})"))
}

fn changed(input: &StagedInput) -> ArchiveError {
    unavailable(
        input,
        "changed after it was added; add it again to save its current content".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_another_length_than_staged_is_refused_while_it_is_read() {
        let directory = std::env::temp_dir().join(format!("arcforge-added-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("input.bin");
        let data = vec![7_u8; 100];
        std::fs::write(&path, &data).unwrap();
        let mut input = StagedInput::new_for_test(path.clone());
        let cancel = CancellationToken::new();
        let mut file = File::open(&path).unwrap();
        assert_eq!(
            read_all(&mut file, &input, &|| cancel.check(), |_| Ok(())).unwrap(),
            crc32fast::hash(&data)
        );
        // The file grew or shrank after it was opened.
        for size in [99, 101] {
            input.size = size;
            file.seek(SeekFrom::Start(0)).unwrap();
            let error = read_all(&mut file, &input, &|| cancel.check(), |_| Ok(())).unwrap_err();
            assert!(
                matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.starts_with("changed after it was added")),
                "{error}"
            );
        }
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
