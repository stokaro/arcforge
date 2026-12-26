//! The holes of a sparse file (#1113): parts that are zeros and take no room on
//! the disk. They are made again where the volume can have them, and written as
//! zeros elsewhere.

use std::io::{self, Seek as _, SeekFrom, Write};

use cap_std::fs::File;

use super::super::ArchiveSnapshot;
use super::super::registry::SparseSink;
use super::EntryId;

/// Whether a part of a file that nothing was written to takes no room on the
/// volume of `folder`. A volume that is not known gets every zero.
#[cfg(target_os = "macos")]
pub(super) fn kept_in(folder: &impl std::os::fd::AsFd) -> bool {
    // HFS+ writes the zeros itself.
    rustix::fs::fstatfs(folder).is_ok_and(|volume| {
        volume
            .f_fstypename
            .map(|ch| ch as u8)
            .starts_with(b"apfs\0")
    })
}

#[cfg(target_os = "linux")]
pub(super) fn kept_in(folder: &impl std::os::fd::AsFd) -> bool {
    rustix::fs::fstatfs(folder).is_ok_and(|volume| super::names::keeps_holes(volume.f_type as u32))
}

#[cfg(target_os = "freebsd")]
pub(super) fn kept_in(folder: &impl std::os::fd::AsFd) -> bool {
    rustix::fs::fstatfs(folder).is_ok_and(|volume| super::network_flush::ufs_or_tmpfs(&volume))
}

/// Windows keeps holes only in a file that is marked as sparse, which this
/// does not do.
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "freebsd")))]
pub(super) fn kept_in<T>(_folder: &T) -> bool {
    false
}

/// The room that `size` bytes of entry `id` take on a volume that keeps holes
/// when `holes` says so.
pub(super) fn room(snapshot: &ArchiveSnapshot, id: EntryId, size: u64, holes: bool) -> u64 {
    holes
        .then(|| snapshot.session.room_without_holes(id))
        .flatten()
        .map_or(size, |room| room.min(size))
}

/// Writes a new file with the holes that it gets.
pub(super) struct HoleWriter<'a> {
    inner: &'a mut dyn Write,
    /// The same open file, whose position it shares.
    file: File,
    length: u64,
    /// The file ends with a hole so far, which no write has given its length.
    open: bool,
}

impl<'a> HoleWriter<'a> {
    /// `inner` writes to `file`, which is empty.
    pub(super) fn new(inner: &'a mut dyn Write, file: File) -> Self {
        Self {
            inner,
            file,
            length: 0,
            open: false,
        }
    }

    /// Give the file its length, when it ends with a hole.
    pub(super) fn finish(self) -> io::Result<()> {
        if self.open {
            self.file.set_len(self.length)?;
        }
        Ok(())
    }
}

impl Write for HoleWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.length += written as u64;
        self.open &= written == 0;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl SparseSink for HoleWriter<'_> {
    fn hole(&mut self, length: u64) -> io::Result<()> {
        self.length = self
            .length
            .checked_add(length)
            .ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
        self.file.seek(SeekFrom::Start(self.length))?;
        self.open = true;
        Ok(())
    }
}
