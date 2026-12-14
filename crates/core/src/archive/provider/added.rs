//! Write files staged from disk as entries of a ZIP copy.
//!
//! Adding a file does not copy it. The save opens it again without following
//! a link, and writes it only while it is the file that was staged, with the
//! same length, modification time and permissions before and after reading.
//! A mismatch stops the save before it publishes. Where the filesystem has
//! a change stamp, a file whose stamp moved while it was read is read again
//! and must give the same bytes, with a steady stamp. Windows denies
//! competing write handles during the stream.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Metadata, OpenOptions};
use crc32fast::Hasher;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use sha2::{Digest, Sha256};

use super::super::folder;
use super::super::inputs::InputStamp;
use super::super::zip_metadata::EntryTime;
use super::super::{ArchiveEntry, ArchiveError, ArchivePassword, CancellationToken, StagedInput};
use super::ProviderRecord;
use super::crypt::{AES_METHOD, AES_VERSION, AesEncoder, AesField, ENCRYPTED_FLAG};
use super::headers::{checked_write_end, classic_u32};
use super::representation::{length, zip64_fields};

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
    /// The method the data is compressed with, under any encryption.
    pub method: u16,
    /// The CRC-32 of the plain data. `None` only for an AE-2 entry encrypted
    /// again, which had none to take over.
    pub crc32: Option<u32>,
    /// The stored bytes, with what the encryption adds.
    pub compressed: u64,
    pub size: u64,
    /// Encrypted with AES-256, as AE-2.
    pub encrypted: bool,
    /// The local header has its sizes in a ZIP64 field.
    pub wide: bool,
}

impl WrittenData {
    const DESCRIPTOR: u16 = 1 << 3;

    /// The same data as the archive stores it, encrypted with AES-256 when
    /// asked to.
    pub(super) fn sealed(mut self, encrypt: bool) -> Result<Self, ArchiveError> {
        if encrypt {
            self.compressed = self
                .compressed
                .checked_add(AesField::written(self.method).overhead())
                .ok_or_else(|| ArchiveError::LimitExceeded("encrypted entry length".into()))?;
        }
        self.encrypted = encrypt;
        self.wide = classic_u32(self.size.max(self.compressed)) == u32::MAX;
        Ok(self)
    }

    /// The method field of both headers.
    pub(super) fn header_method(self) -> u16 {
        if self.encrypted {
            AES_METHOD
        } else {
            self.method
        }
    }

    /// The CRC-32 field of the headers. AE-2 records zero.
    pub(super) fn header_crc32(self) -> u32 {
        if self.encrypted {
            0
        } else {
            self.crc32.unwrap_or(0)
        }
    }

    /// The flags of a record that has `flags` otherwise. Its sizes are in
    /// its local header.
    pub(super) fn flags(self, flags: u16) -> u16 {
        flags & !(ENCRYPTED_FLAG | Self::DESCRIPTOR)
            | if self.encrypted { ENCRYPTED_FLAG } else { 0 }
    }

    /// The version of the format a reader needs (APPNOTE 4.4.3).
    pub(super) fn version(self) -> u16 {
        let method = match self.method {
            0 | 8 => 20,
            9 => 21,
            12 => 46,
            _ => 63,
        };
        method
            .max(if self.wide { 45 } else { 0 })
            .max(if self.encrypted { AES_VERSION } else { 0 })
    }

    /// `fields` and the AES field of encrypted data.
    pub(super) fn with_aes(self, mut fields: Vec<u8>) -> Result<Vec<u8>, ArchiveError> {
        if self.encrypted {
            fields.extend_from_slice(&AesField::written(self.method).extra());
        }
        length(&fields, "extra fields")?;
        Ok(fields)
    }

    /// `fields`, and the AES and ZIP64 fields of a local header.
    pub(super) fn local_extra(self, fields: &[u8]) -> Result<Vec<u8>, ArchiveError> {
        let sizes = self.local_zip64_sizes();
        zip64_fields(
            &self.with_aes(fields.to_vec())?,
            if self.wide { &sizes } else { &[] },
        )
    }

    /// Local header stores the compressed size before the uncompressed size.
    pub(super) fn local_sizes(self) -> [u8; 8] {
        if self.wide {
            return [0xff; 8];
        }
        let mut sizes = [0; 8];
        sizes[..4].copy_from_slice(&classic_u32(self.compressed).to_le_bytes());
        sizes[4..].copy_from_slice(&classic_u32(self.size).to_le_bytes());
        sizes
    }

    /// Local ZIP64 stores both sizes, with the uncompressed size first.
    fn local_zip64_sizes(self) -> [u8; 16] {
        let mut sizes = [0; 16];
        sizes[..8].copy_from_slice(&self.size.to_le_bytes());
        sizes[8..].copy_from_slice(&self.compressed.to_le_bytes());
        sizes
    }
}

/// The local header fields that do not depend on the data.
pub(super) struct LocalFields<'a> {
    /// Write the data as it is, whatever Deflate would save.
    pub stored: bool,
    pub flags: u16,
    pub dos_time: u16,
    pub dos_date: u16,
    pub name: &'a [u8],
    pub extra: &'a [u8],
}

/// Write the local header and data of `input` at `offset`, which must be
/// the writer's position, encrypted when there is a password. Deflate is
/// used when it makes the data smaller; otherwise the file is read again and
/// stored. Returns the data fields and the number of bytes written; the
/// writer ends after the data.
pub(super) fn write_file<W: Write + Seek>(
    writer: &mut W,
    offset: u64,
    header: &LocalFields<'_>,
    input: &StagedInput,
    password: Option<&ArchivePassword>,
    check_control: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(WrittenData, u64), ArchiveError> {
    if input.directory {
        return Err(unavailable(input, "is a folder".into()));
    }
    let (mut file, opened) = open_input(input)?;
    // The stored fallback ensures that the compressed size is at most the
    // input size, so stored data is what the header has to have room for.
    // Its fields have the same length for every other outcome.
    let planned = WrittenData {
        method: STORED,
        crc32: None,
        compressed: input.size,
        size: input.size,
        encrypted: false,
        wide: false,
    }
    .sealed(password.is_some())?;
    let local_header = |data: WrittenData| -> Result<Vec<u8>, ArchiveError> {
        let extra = data.local_extra(header.extra)?;
        let mut local = vec![0_u8; 30];
        local[..4].copy_from_slice(b"PK\x03\x04");
        local[4..6].copy_from_slice(&data.version().to_le_bytes());
        local[6..8].copy_from_slice(&data.flags(header.flags).to_le_bytes());
        local[8..10].copy_from_slice(&data.header_method().to_le_bytes());
        local[10..12].copy_from_slice(&header.dos_time.to_le_bytes());
        local[12..14].copy_from_slice(&header.dos_date.to_le_bytes());
        local[14..18].copy_from_slice(&data.header_crc32().to_le_bytes());
        local[18..26].copy_from_slice(&data.local_sizes());
        local[26..28].copy_from_slice(&(header.name.len() as u16).to_le_bytes());
        local[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        local.extend_from_slice(header.name);
        local.extend_from_slice(&extra);
        Ok(local)
    };
    let placeholder = local_header(planned)?;
    writer.write_all(&placeholder)?;
    let data_start = checked_write_end(offset, placeholder.len() as u64)?;
    let mut data = planned;
    if input.size == 0 {
        data.crc32 = Some(read_all(&mut file, input, &check_control, |_| Ok(()))?);
        if let Some(password) = password {
            data.compressed = AesEncoder::new(&mut *writer, password)?.finish()?.1;
        }
    } else {
        if !header.stored {
            let mut sealed = Sealed::new(writer, password)?;
            let (crc32, deflated) = deflate(&mut file, &mut sealed, input, &check_control)?;
            data.crc32 = Some(crc32);
            if deflated < input.size {
                data.method = DEFLATED;
                data.compressed = sealed.finish(deflated)?;
            } else {
                drop(sealed);
                // Compressed data that is not smaller is replaced by the
                // file itself; the caller truncates the output to its final
                // length.
                writer.seek(SeekFrom::Start(data_start))?;
                file.seek(SeekFrom::Start(0))
                    .map_err(|error| unreadable(input, &error))?;
            }
        }
        if data.method == STORED {
            let mut sealed = Sealed::new(writer, password)?;
            let crc32 = read_all(&mut file, input, &check_control, |chunk| {
                sealed.write_all(chunk)
            })?;
            if data.crc32.is_some_and(|deflated| deflated != crc32) {
                return Err(changed(input));
            }
            data.crc32 = Some(crc32);
            data.compressed = sealed.finish(input.size)?;
        }
    }
    check_read_unchanged(&mut file, input, opened, data.crc32, &check_control)?;
    let end = checked_write_end(data_start, data.compressed)?;
    let finished = local_header(data)?;
    if finished.len() != placeholder.len() {
        return Err(ArchiveError::InvalidArchive(
            "a written ZIP header does not have the length it was planned with".into(),
        ));
    }
    writer.seek(SeekFrom::Start(offset))?;
    writer.write_all(&finished)?;
    writer.seek(SeekFrom::Start(end))?;
    Ok((data, end - offset))
}

/// The writer of one entry's data, encrypted when there is a password.
enum Sealed<'a, W: Write> {
    Plain(&'a mut W),
    // Boxed: the encoder holds AES's key schedule and HMAC state.
    Encrypted(Box<AesEncoder<&'a mut W>>),
}

impl<'a, W: Write> Sealed<'a, W> {
    fn new(writer: &'a mut W, password: Option<&ArchivePassword>) -> Result<Self, ArchiveError> {
        Ok(match password {
            Some(password) => Self::Encrypted(Box::new(AesEncoder::new(writer, password)?)),
            None => Self::Plain(writer),
        })
    }

    /// End the data, of which `given` bytes were written. Returns how many
    /// the archive stores.
    fn finish(self, given: u64) -> Result<u64, ArchiveError> {
        match self {
            Self::Plain(_) => Ok(given),
            Self::Encrypted(encoder) => Ok(encoder.finish()?.1),
        }
    }
}

impl<W: Write> Write for Sealed<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(writer) => writer.write(bytes),
            Self::Encrypted(encoder) => encoder.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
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
    let directory = folder::open(parent).map_err(open_error)?;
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
    let check_control = || cancel.check();
    let crc32 = read_all(&mut file, input, &check_control, sink)?;
    check_read_unchanged(&mut file, input, opened, Some(crc32), &check_control)?;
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
    /// [`copy_verified`] checks it, and 0 is returned. That check may read
    /// the whole file once more; `check_control` is called for every chunk
    /// of it.
    pub(in crate::archive) fn read(
        &mut self,
        input: &StagedInput,
        buffer: &mut [u8],
        check_control: &impl Fn() -> Result<(), ArchiveError>,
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
            if self.read != input.size {
                return Err(changed(input));
            }
            let crc32 = self.whole.then(|| self.hasher.clone().finalize());
            check_read_unchanged(&mut self.file, input, self.opened, crc32, check_control)?;
            self.ended = true;
            self.finished = crc32;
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
    if !input.matches_reviewed_file(stamp) {
        return Err(changed(input));
    }
    Ok(stamp)
}

/// Check `file` again once it was read whole: the bytes it gave have the
/// CRC-32 `crc32`, or are unknown when it was read after a seek. Its change
/// time must be `opened`, the one it had when it was opened.
///
/// A hard link to the file made or removed elsewhere moves the change time
/// too. Pasting files that another ArcForge window or process extracted
/// links them, and that window removes its own links when it closes,
/// possibly while the pasted file is saved. Such a change leaves the bytes
/// as they were, so the file is read again: it is kept only when it gives
/// the same bytes and its change time stays the same during that read.
fn check_read_unchanged(
    file: &mut File,
    input: &StagedInput,
    opened: Option<(i64, i64)>,
    crc32: Option<u32>,
    check_control: &impl Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let now = check_unchanged(file, input)?.change_time;
    if now == opened {
        return Ok(());
    }
    let Some(crc32) = crc32 else {
        return Err(changed(input));
    };
    file.seek(SeekFrom::Start(0))
        .map_err(|error| unreadable(input, &error))?;
    let again = read_all(file, input, check_control, |_| Ok(()))?;
    if again != crc32 || check_unchanged(file, input)?.change_time != now {
        return Err(changed(input));
    }
    Ok(())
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
    let expected_sha256 = input.saved_child_sha256();
    let mut sha256 = expected_sha256.map(|_| Sha256::new());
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
        if let Some(sha256) = &mut sha256 {
            sha256.update(&buffer[..read]);
        }
        sink(&buffer[..read])?;
    }
    if total != input.size {
        return Err(changed(input));
    }
    if let Some(sha256) = sha256
        && Some(<[u8; 32]>::from(sha256.finalize())) != expected_sha256.copied()
    {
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
    #[cfg(unix)]
    use std::path::PathBuf;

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

    /// A new directory with `input.bin` holding `data`.
    #[cfg(unix)]
    fn input_file(name: &str, data: &[u8]) -> (PathBuf, PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("arcforge-added-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("input.bin");
        std::fs::write(&path, data).unwrap();
        (directory, path)
    }

    #[cfg(unix)]
    fn change_time(path: &Path) -> (i64, i64) {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(path).unwrap();
        (metadata.ctime(), metadata.ctime_nsec())
    }

    /// Remove `other`, a hard link to `path`, until the change time of
    /// `path` differs from `before`: it moves with the clock's granularity.
    #[cfg(unix)]
    fn unlink_until_moved(path: &Path, other: &Path, before: (i64, i64)) {
        loop {
            std::fs::remove_file(other).unwrap();
            if change_time(path) != before {
                return;
            }
            std::fs::hard_link(path, other).unwrap();
        }
    }

    /// Bytes that Deflate cannot make smaller.
    #[cfg(unix)]
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect()
    }

    /// Write `data` as a ZIP entry while another link to its file goes.
    #[cfg(unix)]
    fn write_while_unlinked(name: &str, data: &[u8]) -> WrittenData {
        let (directory, path) = input_file(name, data);
        let other = directory.join("other.bin");
        std::fs::hard_link(&path, &other).unwrap();
        let input = StagedInput::new_for_test(path.clone());
        let staged = input.stamp.change_time.unwrap();
        let unlinked = std::cell::Cell::new(false);
        let header = LocalFields {
            stored: false,
            flags: 0,
            dos_time: 0,
            dos_date: 0,
            name: b"input.bin",
            extra: &[],
        };
        let mut writer = io::Cursor::new(Vec::new());
        let (written, _) = write_file(&mut writer, 0, &header, &input, None, || {
            if !unlinked.replace(true) {
                unlink_until_moved(&path, &other, staged);
            }
            Ok(())
        })
        .unwrap();
        assert!(unlinked.get());
        assert_eq!(written.crc32, Some(crc32fast::hash(data)));
        std::fs::remove_dir_all(&directory).unwrap();
        written
    }

    // The case of the failed Linux CI run: a ZIP save of a pasted file.
    #[cfg(unix)]
    #[test]
    fn a_zip_entry_is_written_when_another_link_goes_while_it_is_read() {
        let deflated = write_while_unlinked("zip-deflated", &[7_u8; 300_000]);
        assert_eq!(deflated.method, DEFLATED);
        let stored = write_while_unlinked("zip-stored", &noise(300_000));
        assert_eq!(stored.method, STORED);
        write_while_unlinked("zip-empty", &[]);
    }

    #[cfg(unix)]
    #[test]
    fn a_verified_file_whose_other_link_goes_between_reads_is_kept() {
        let data = noise(300_000);
        let (directory, path) = input_file("verified", &data);
        let other = directory.join("other.bin");
        std::fs::hard_link(&path, &other).unwrap();
        let input = StagedInput::new_for_test(path.clone());
        let staged = input.stamp.change_time.unwrap();
        let mut file = VerifiedFile::open(&input).unwrap();
        let mut buffer = vec![0_u8; 64 * 1024];
        let control = || Ok(());
        assert!(file.read(&input, &mut buffer, &control).unwrap() > 0);
        unlink_until_moved(&path, &other, staged);
        while file.read(&input, &mut buffer, &control).unwrap() != 0 {}
        assert_eq!(file.crc32(), Some(crc32fast::hash(&data)));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// Open `path`, staged with two more links, read it whole and remove the
    /// first link, so that its change time moved since it was opened.
    #[cfg(unix)]
    fn read_and_move(name: &str) -> (PathBuf, StagedInput, File, Option<(i64, i64)>, u32) {
        let data = vec![3_u8; 300_000];
        let (directory, path) = input_file(name, &data);
        for link in ["first.bin", "second.bin"] {
            std::fs::hard_link(&path, directory.join(link)).unwrap();
        }
        let input = StagedInput::new_for_test(path.clone());
        let (mut file, opened) = open_input(&input).unwrap();
        let crc32 = read_all(&mut file, &input, &|| Ok(()), |_| Ok(())).unwrap();
        unlink_until_moved(&path, &directory.join("first.bin"), opened.unwrap());
        (directory, input, file, opened, crc32)
    }

    #[cfg(unix)]
    #[test]
    fn a_change_time_that_moves_again_during_the_second_read_is_refused() {
        let (directory, input, mut file, opened, crc32) = read_and_move("moved-twice");
        let path = directory.join("input.bin");
        let second = directory.join("second.bin");
        let moved = change_time(&path);
        let unlinked = std::cell::Cell::new(false);
        let error = check_read_unchanged(&mut file, &input, opened, Some(crc32), &|| {
            if !unlinked.replace(true) {
                unlink_until_moved(&path, &second, moved);
            }
            Ok(())
        })
        .unwrap_err();
        assert!(unlinked.get());
        assert!(
            matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.starts_with("changed after it was added")),
            "{error}"
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_second_read_stops_when_canceled_and_needs_a_whole_first_read() {
        let (directory, input, mut file, opened, crc32) = read_and_move("moved-canceled");
        let error = check_read_unchanged(&mut file, &input, opened, Some(crc32), &|| {
            Err(ArchiveError::Cancelled)
        })
        .unwrap_err();
        assert!(matches!(error, ArchiveError::Cancelled), "{error}");
        // A read after a seek gave no CRC-32 to compare.
        let error = check_read_unchanged(&mut file, &input, opened, None, &|| Ok(())).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.starts_with("changed after it was added")),
            "{error}"
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    // Another window pastes the files of a copy as hard links and the
    // window they came from removes its own when it closes, maybe while
    // the pasted file is saved.
    #[cfg(unix)]
    #[test]
    fn another_link_removed_while_the_file_is_read_leaves_it_unchanged() {
        let data: Vec<u8> = (0..300_000_u32).map(|value| value as u8).collect();
        let (directory, path) = input_file("unlinked", &data);
        let other = directory.join("other.bin");
        std::fs::hard_link(&path, &other).unwrap();
        let input = StagedInput::new_for_test(path.clone());
        let staged = input.stamp.change_time.unwrap();
        let mut unlinked = false;
        let mut copied = Vec::new();
        let crc32 = copy_verified(&input, &CancellationToken::new(), |chunk| {
            if !unlinked {
                unlinked = true;
                unlink_until_moved(&path, &other, staged);
            }
            copied.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
        assert!(unlinked);
        assert_eq!(copied, data);
        assert_eq!(crc32, crc32fast::hash(&data));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_rewrite_that_keeps_length_and_time_while_the_file_is_read_is_refused() {
        let data = vec![1_u8; 300_000];
        let (directory, path) = input_file("rewritten", &data);
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        let input = StagedInput::new_for_test(path.clone());
        let staged = input.stamp.change_time.unwrap();
        let mut rewritten = false;
        let result = copy_verified(&input, &CancellationToken::new(), |_| {
            if !rewritten {
                rewritten = true;
                let mut byte = 2_u8;
                loop {
                    let file = std::fs::OpenOptions::new().write(true).open(&path)?;
                    (&file).write_all(&vec![byte; data.len()])?;
                    file.set_modified(modified)?;
                    drop(file);
                    if change_time(&path) != staged {
                        break;
                    }
                    byte = byte.wrapping_add(1).max(2);
                }
            }
            Ok(())
        });
        assert!(rewritten);
        let error = result.unwrap_err();
        assert!(
            matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.starts_with("changed after it was added")),
            "{error}"
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
