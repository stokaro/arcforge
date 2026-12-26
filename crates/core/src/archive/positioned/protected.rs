//! An opt-in mount can serve a protected file after the provider checks
//! the whole stream. Never give its callers a direct range or a disk spool.
use super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId, PositionedReads,
};
use crate::archive::{EntryKind, StreamLimits};
use std::io::{self, Write};
use std::sync::Mutex;
use zeroize::Zeroizing;

// At most one FUSE read window per mount, including while changing files.
// Larger files can still be read. A miss requires a new complete check.
const WINDOW: usize = 16 * 1024 * 1024;

/// A single explicitly authorized view. The provider owns the password.
/// Private file contents never enter the ordinary decoded cache.
pub struct ProtectedFolderReads {
    source: PositionedReads,
    window: Mutex<Option<Window>>,
}

impl ArchiveSnapshot {
    /// Verify the source a desktop will pass to its folder helper, without
    /// granting read access to any member, even when names are unlocked.
    pub fn folder_source_check(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<impl Fn() -> Result<(), ArchiveError> + use<>, ArchiveError> {
        if !self.supports_positioned_reads() || self.is_lent() || self.inside_encrypted_layer() {
            return Err(ArchiveError::Unsupported("archive folder".into()));
        }
        let source = self.checked_positioned_reads(limits, cancel)?;
        Ok(move || source.check_source())
    }

    /// Check the source for an explicit protected-folder request, including
    /// archives whose name table is itself protected. Keep the underlying
    /// positioned handles private, even for an unencrypted file in that list.
    pub fn protected_folder_reads(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<ProtectedFolderReads, ArchiveError> {
        if !self.supports_positioned_reads() || self.is_lent() || self.inside_encrypted_layer() {
            return Err(ArchiveError::Unsupported("protected archive folder".into()));
        }
        let source = self.checked_positioned_reads(limits, cancel)?;
        let reads = ProtectedFolderReads {
            source,
            window: Mutex::new(None),
        };
        reads.check_password(self, cancel)?;
        Ok(reads)
    }
}

impl ProtectedFolderReads {
    pub fn check_source(&self) -> Result<(), ArchiveError> {
        self.source.check_source()
    }

    /// Check a real payload before publishing the mount. Some formats read
    /// the directory with no password, or use a different key for the names.
    fn check_password(
        &self,
        snapshot: &ArchiveSnapshot,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.source.policy_for(snapshot.session.as_ref())?;
        cancel.check()?;
        let Some(_password) = snapshot.password_for_reopen() else {
            return Err(ArchiveError::PasswordRequired { entry_id: None });
        };
        let mut sample = None;
        for entry in &snapshot.entries {
            cancel.check()?;
            if entry.encrypted
                && entry.kind == EntryKind::File
                && entry.link.is_none()
                && let Some(size) = entry.recorded_size()
                && sample.is_none_or(|(_, smallest)| size < smallest)
            {
                match self.source.session.protected_folder_tail(entry.id) {
                    Ok(_) => sample = Some((entry.id, size)),
                    Err(ArchiveError::Unsupported(_)) => continue,
                    Err(error) => return Err(error),
                }
            }
        }
        if let Some((id, size)) = sample {
            self.copy_checked(id, size, &mut io::sink(), cancel)?;
        } else if !snapshot.names_encrypted() {
            return Err(ArchiveError::Unsupported(
                "no readable protected files to mount".into(),
            ));
        }
        self.check_source()
    }

    fn copy_checked(
        &self,
        id: EntryId,
        size: u64,
        sink: &mut dyn Write,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.check_source()?;
        if id >= self.source.entry_count {
            return Err(ArchiveError::EntryNotFound(id));
        }
        let limits = StreamLimits {
            max_entry_bytes: StreamLimits::default().max_entry_bytes,
            ..StreamLimits::for_folders()
        };
        if size > limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "protected folder member".into(),
            ));
        }
        let tail = self.source.session.protected_folder_tail(id)?;
        let mut stream =
            self.source
                .session
                .begin_positioned_stream(&self.source, &limits, cancel)?;
        stream.preflight_entries(&mut std::iter::once(id).chain(tail))?;
        let checked = stream.copy_entry(id, sink, &mut |_| {})?;
        if let Some(last) = tail {
            // Keep the same decoder and budget. The provider checks the
            // entire block before the private window can be returned.
            stream.verify_entry(last, &mut io::sink(), &mut |_| {})?;
            if stream.block_is_damaged() {
                return Err(ArchiveError::InvalidArchive(
                    "the block of a protected folder member is damaged".into(),
                ));
            }
        }
        stream.finish()?;
        if checked.entry_id != id || checked.bytes_written != size {
            return Err(ArchiveError::InvalidArchive(
                "protected folder member size changed".into(),
            ));
        }
        cancel.check()?;
        self.check_source()
    }

    /// Only release data after successful finalization. A cache hit still
    /// has to refer to the unchanged archive and the same complete entry.
    pub fn read_at(
        &self,
        id: EntryId,
        size: u64,
        offset: u64,
        len: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        if len > WINDOW || offset > size || len as u64 > size - offset {
            return Err(ArchiveError::LimitExceeded(
                "protected folder read range".into(),
            ));
        }
        let mut slot = self
            .window
            .lock()
            .map_err(|_| ArchiveError::Io("folder reader stopped".into()))?;
        cancel.check()?;
        self.check_source()?;
        if let Some(current) = slot.as_ref()
            && let Some(bytes) = current.bytes(id, size, offset, len)
        {
            return Ok(bytes.to_vec());
        }
        *slot = None;
        let mut window = Window {
            id,
            size,
            offset,
            seen: 0,
            bytes: Zeroizing::new(vec![0; (size - offset).min(WINDOW as u64) as usize]),
        };
        self.copy_checked(id, size, &mut window, cancel)?;
        if window.seen != size {
            return Err(ArchiveError::InvalidArchive(
                "incomplete protected folder member".into(),
            ));
        }
        let out = window.bytes[..len].to_vec();
        *slot = Some(window);
        Ok(out)
    }
}

struct Window {
    id: EntryId,
    size: u64,
    offset: u64,
    seen: u64,
    bytes: Zeroizing<Vec<u8>>,
}

impl Window {
    fn bytes(&self, id: EntryId, size: u64, offset: u64, len: usize) -> Option<&[u8]> {
        if self.id != id || self.size != size {
            return None;
        }
        let start = usize::try_from(offset.checked_sub(self.offset)?).ok()?;
        self.bytes.get(start..start.checked_add(len)?)
    }
}

impl Write for Window {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() as u64 > self.size - self.seen {
            return Err(io::Error::other("excess protected folder member data"));
        }
        let start = self.seen.max(self.offset);
        let end = (self.seen + data.len() as u64).min(self.offset + self.bytes.len() as u64);
        if start < end {
            let from = (start - self.seen) as usize;
            let to = (start - self.offset) as usize;
            let count = (end - start) as usize;
            self.bytes[to..to + count].copy_from_slice(&data[from..from + count]);
        }
        self.seen += data.len() as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
