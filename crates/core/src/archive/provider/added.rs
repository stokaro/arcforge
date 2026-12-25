//! Write files staged from disk as entries of a ZIP copy.
//!
//! Adding a file does not copy it. The save opens it again without following
//! a link, and writes it only while it is the file that was staged, with the
//! same length, modification time and permissions before and after reading.
//! A mismatch stops the save before it publishes. The filesystem change
//! stamp must stay the same while the file is read whenever it is available.
//! Windows denies competing write handles during the stream.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata, OpenOptions};
use crc32fast::Hasher;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use sha2::{Digest, Sha256};

use super::super::folder;
use super::super::inputs::{
    DiskLink, InputStamp, directory_stamp, folder_stamp_in, link_text, read_disk_link,
};
use super::super::zip_metadata::EntryTime;
use super::super::{
    ArchiveEntry, ArchiveError, ArchivePassword, CancellationToken, EntryKind, StagedInput,
};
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
    let attributes = super::rewrite::external_attributes(permissions, entry.is_directory);
    times_and_mode_match(entry, record, time, attributes >> 16)
}

/// [`metadata_matches`] for a new symbolic link entry.
pub(super) fn link_metadata_matches(
    entry: &ArchiveEntry,
    record: &ProviderRecord,
    time: EntryTime,
    permissions: u32,
) -> bool {
    let attributes = super::rewrite::link_external_attributes(permissions);
    entry.kind == EntryKind::Symlink && times_and_mode_match(entry, record, time, attributes >> 16)
}

fn times_and_mode_match(
    entry: &ArchiveEntry,
    record: &ProviderRecord,
    time: EntryTime,
    unix_mode: u32,
) -> bool {
    let mut dos_time = [0; 4];
    dos_time[..2].copy_from_slice(&time.dos_time.to_le_bytes());
    dos_time[2..].copy_from_slice(&time.dos_date.to_le_bytes());
    entry.modified_time.utc_seconds == time.utc_seconds().map(i64::from)
        && record.local.header[10..14] == dos_time
        && record.raw.header[12..16] == dos_time
        && entry.unix_mode == Some(unix_mode)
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
    if !check_unchanged(&file, input)?.unwritten_since(&opened) {
        return Err(changed(input));
    }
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
/// The folder that holds `path`, `.` for a bare name, and the name in it.
fn parent_and_name(path: &Path) -> Option<(&Path, &OsStr)> {
    let (parent, name) = (path.parent()?, path.file_name()?);
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    Some((parent, name))
}

fn open_error(input: &StagedInput, error: &io::Error) -> ArchiveError {
    match error.kind() {
        io::ErrorKind::NotFound => unavailable(input, "no longer exists".into()),
        _ => unreadable(input, error),
    }
}

fn open_input(input: &StagedInput) -> Result<(File, InputStamp), ArchiveError> {
    let Some((parent, leaf)) = parent_and_name(&input.source) else {
        return Err(unavailable(input, "is not a path to a file".into()));
    };
    let directory = folder::open(parent).map_err(|error| open_error(input, &error))?;
    open_input_in(&directory, leaf, input)
}

/// Open `input`, the file `leaf` in `directory`, without following a link,
/// and check that it is the file staged.
fn open_input_in(
    directory: &Dir,
    leaf: &OsStr,
    input: &StagedInput,
) -> Result<(File, InputStamp), ArchiveError> {
    let open_error = |error: io::Error| open_error(input, &error);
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
    #[cfg(all(test, unix))]
    super::super::network_times::test_server::asked(&input.source);
    let file = directory
        .open_with(leaf, &options)
        .map_err(open_error)?
        .into_std();
    let opened = check_unchanged(&file, input)?;
    Ok((file, opened))
}

/// Stream a planned disk file into a writer with the same validation as Save.
pub(in crate::archive) fn copy_verified(
    input: &StagedInput,
    cancel: &CancellationToken,
    sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<u32, ArchiveError> {
    let opened = open_input(input)?;
    copy_opened(opened, input, cancel, sink)
}

fn copy_opened(
    (mut file, opened): (File, InputStamp),
    input: &StagedInput,
    cancel: &CancellationToken,
    sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<u32, ArchiveError> {
    let crc32 = read_all(&mut file, input, &|| cancel.check(), sink)?;
    if !check_unchanged(&file, input)?.unwritten_since(&opened) {
        return Err(changed(input));
    }
    Ok(crc32)
}

/// The folders a writer reads a plan's inputs through, each opened once
/// (#876).
///
/// A plan lists a folder before what it holds. The writer enters a planned
/// folder ([`Self::enter_directory`]) through the folder that holds it,
/// without following a link, and requires the folder that was planned: the
/// same identity and permissions. The files, links and folders in it are
/// then opened through its handle, so a folder put in a planned one's place
/// after planning is never read, and a path is not looked up again for each
/// input. When the writer leaves a planned folder, the folder that holds it
/// must still hold it under its name: one moved or replaced while it was
/// read stops the write, whatever its files are. The folder of an input the
/// user named, and of any input not read in the plan's order, is opened by
/// its path, as the plan opened it. On Windows the opens through a folder
/// are relative to its handle as well (`NtCreateFile` with a root
/// directory), and a folder open there cannot be renamed or deleted.
#[derive(Default)]
pub(in crate::archive) struct InputFolders {
    /// The folders open, each but the first in the one before it, unless
    /// it was opened by its path.
    open: Vec<OpenFolder>,
}

struct OpenFolder {
    path: PathBuf,
    directory: Dir,
    /// The stamp of the planned folder this is, which is checked again
    /// when the writer leaves it. `None` for a folder opened by its path.
    planned: Option<InputStamp>,
}

impl InputFolders {
    /// Check that `input`, a planned folder, is still the folder that was
    /// planned, and open it for the inputs in it.
    pub(in crate::archive) fn enter_directory(
        &mut self,
        input: &StagedInput,
    ) -> Result<(), ArchiveError> {
        let replaced = || {
            unavailable(
                input,
                "is no longer the directory selected for review".into(),
            )
        };
        let directory = if parent_and_name(&input.source).is_some() {
            let (parent, name) = self.folder_of(input)?;
            parent.open_dir_nofollow(name).map_err(|error| {
                if error.kind() != io::ErrorKind::NotFound
                    && parent
                        .symlink_metadata(name)
                        .is_ok_and(|metadata| !metadata.is_dir())
                {
                    replaced()
                } else {
                    open_error(input, &error)
                }
            })?
        } else {
            // A folder named without a last name, such as `.` or `/`, is
            // opened by its path, as the plan opened it.
            self.leave_outside(&input.source)?;
            Dir::open_ambient_dir(&input.source, ambient_authority())
                .map_err(|error| open_error(input, &error))?
        };
        let (metadata, stamp) =
            directory_stamp(&directory).map_err(|error| unreadable(input, &error))?;
        if !metadata.is_dir() || !input.stamp.same_file(stamp) {
            return Err(replaced());
        }
        input.verify_permissions(&metadata)?;
        self.open.push(OpenFolder {
            path: input.source.clone(),
            directory,
            planned: Some(input.stamp),
        });
        Ok(())
    }

    /// Stream `input`, a planned file, as [`copy_verified`] does, opened
    /// through its folder.
    pub(in crate::archive) fn copy_verified(
        &mut self,
        input: &StagedInput,
        cancel: &CancellationToken,
        sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> Result<u32, ArchiveError> {
        let (directory, name) = self.folder_of(input)?;
        let opened = open_input_in(directory, name, input)?;
        copy_opened(opened, input, cancel, sink)
    }

    /// Read `input`, a planned link, again as [`verify_link_in`] does,
    /// through its folder.
    pub(in crate::archive) fn verify_link<'a>(
        &mut self,
        input: &'a StagedInput,
    ) -> Result<&'a str, ArchiveError> {
        let (directory, name) = self.folder_of(input)?;
        verify_link_in(directory, name, input)
    }

    /// Leave every folder, checking each planned one. The writer calls this
    /// after its last input, before it reads its archive back.
    pub(in crate::archive) fn finish(&mut self) -> Result<(), ArchiveError> {
        while !self.open.is_empty() {
            self.leave()?;
        }
        Ok(())
    }

    /// The open folder that holds `input`, and the name of `input` in it.
    /// The folders that do not hold it are left first.
    fn folder_of<'a>(&mut self, input: &'a StagedInput) -> Result<(&Dir, &'a OsStr), ArchiveError> {
        let Some((parent, name)) = parent_and_name(&input.source) else {
            return Err(unavailable(input, "is not a path to a file".into()));
        };
        self.leave_outside(parent)?;
        if self.open.last().is_none_or(|folder| folder.path != parent) {
            let directory = folder::open(parent).map_err(|error| open_error(input, &error))?;
            self.open.push(OpenFolder {
                path: parent.to_path_buf(),
                directory,
                planned: None,
            });
        }
        match self.open.last() {
            Some(folder) => Ok((&folder.directory, name)),
            None => Err(unavailable(input, "has no folder to be read from".into())),
        }
    }

    /// Leave the folders that do not hold `path`.
    fn leave_outside(&mut self, path: &Path) -> Result<(), ArchiveError> {
        while self
            .open
            .last()
            .is_some_and(|folder| !path.starts_with(&folder.path))
        {
            self.leave()?;
        }
        Ok(())
    }

    /// Close the innermost folder. A planned one must still be the folder
    /// of its name in the folder that holds it.
    fn leave(&mut self) -> Result<(), ArchiveError> {
        let Some(folder) = self.open.pop() else {
            return Ok(());
        };
        let Some(planned) = folder.planned else {
            return Ok(());
        };
        drop(folder.directory);
        let moved = || ArchiveError::InputUnavailable {
            path: folder.path.to_string_lossy().into_owned(),
            reason: "was moved or replaced while its contents were read".into(),
        };
        // A planned folder is opened in the folder below it, unless it was
        // opened by its path.
        let parent = self.open.last().filter(|parent| {
            parent_and_name(&folder.path).is_some_and(|(path, _)| path == parent.path)
        });
        let current = match (parent, folder.path.file_name()) {
            (Some(parent), Some(name)) => folder_stamp_in(&parent.directory, name, &folder.path),
            _ => InputStamp::read_path(&folder.path),
        };
        match current {
            Ok((metadata, stamp)) if metadata.is_dir() && planned.same_file(stamp) => Ok(()),
            _ => Err(moved()),
        }
    }
}

/// A planned disk file read in chunks with the checks of [`copy_verified`],
/// for a writer that pulls its input rather than being handed it.
pub(in crate::archive) struct VerifiedFile {
    file: File,
    opened: InputStamp,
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

    /// The file as it was opened, to compare with another opening of it
    /// ([`InputStamp::unwritten_since`]).
    pub(in crate::archive) fn stamp(&self) -> InputStamp {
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
                || !check_unchanged(&self.file, input)?.unwritten_since(&self.opened)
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

/// Read a staged symbolic link again, without following it, through its
/// folder, and check that it is still the link that was staged: the same
/// link with the same time, and the same target. Returns the target, which
/// is all a writer stores of a link.
fn verify_link_in<'a>(
    parent: &Dir,
    leaf: &OsStr,
    input: &'a StagedInput,
) -> Result<&'a str, ArchiveError> {
    let Some(target) = input.link.as_deref() else {
        return Err(unavailable(input, "is not a link".into()));
    };
    let open_error = |error: io::Error| open_error(input, &error);
    let metadata = parent.symlink_metadata(leaf).map_err(open_error)?;
    if !metadata.file_type().is_symlink() {
        return Err(unavailable(input, "is no longer a link".into()));
    }
    let DiskLink::Symbolic(found, stamp) =
        read_disk_link(parent, leaf, &metadata).map_err(open_error)?
    else {
        return Err(unavailable(input, "is no longer a symbolic link".into()));
    };
    if !input.stamp.same_file(stamp) {
        return Err(unavailable(
            input,
            "was replaced by another link after it was added".into(),
        ));
    }
    if input.stamp != stamp || link_text(&found).as_deref() != Ok(target) {
        return Err(changed(input));
    }
    Ok(target)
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
    let mut total = 0_u64;
    // One byte more than staged shows a file that grew.
    let allowance = input
        .size
        .checked_add(1)
        .ok_or_else(|| ArchiveError::LimitExceeded("staged file length".into()))?;
    // A small member needs room for its bytes and the growth check.
    let mut buffer = vec![0_u8; allowance.min(CHUNK as u64) as usize];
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
    use super::*;

    #[test]
    fn small_buffers_still_check_for_an_extra_byte_and_read_the_last_block() {
        let path =
            std::env::temp_dir().join(format!("arcforge-read-boundary-{}", std::process::id()));
        for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1] {
            let data = vec![3; size];
            std::fs::write(&path, &data).unwrap();
            let input = StagedInput::new_for_test(path.clone());
            let mut chunks = Vec::new();
            let crc = read_all(
                &mut File::open(&path).unwrap(),
                &input,
                &|| Ok(()),
                |bytes| {
                    assert!(!bytes.is_empty() && bytes.len() <= CHUNK);
                    chunks.extend_from_slice(bytes);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(chunks, data);
            assert_eq!(crc, crc32fast::hash(&data));

            let mut longer = data;
            longer.push(4);
            std::fs::write(&path, &longer).unwrap();
            let error = read_all(&mut File::open(&path).unwrap(), &input, &|| Ok(()), |_| {
                Ok(())
            })
            .unwrap_err();
            assert!(matches!(error, ArchiveError::InputUnavailable { .. }));
        }
        std::fs::remove_file(path).unwrap();
    }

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
