//! Read-only entries with a provider-supplied path. The provider keeps the source
//! name bytes separately and owns the mapping to physical or generated data.
use super::{
    ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId, EntryKind, ModifiedTime,
    NameProvenance, NameResolution, NameState, StreamProgress,
};
use std::io::{self, Write};
use std::time::Instant;

pub(super) fn entry(
    id: EntryId,
    path: String,
    raw: String,
    size: u64,
    storage: bool,
    at: u64,
) -> ArchiveEntry {
    let name = NameResolution {
        display: path,
        encoding: None,
        provenance: NameProvenance::SourceName,
        state: NameState::Resolved,
        diagnostics: Vec::new(),
        candidates: Vec::new(),
        selected_candidate: None,
    };
    ArchiveEntry {
        id,
        raw_name_hex: raw.clone(),
        raw_local_name_hex: raw,
        raw_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        raw_local_extra_hex: String::new(),
        flags: 0,
        local_flags: 0,
        compressed_size: size,
        size,
        compression_method: 0,
        crc32: 0,
        kind: if storage {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        unix_mode: None,
        posix_permissions: None,
        is_directory: storage,
        encrypted: false,
        local_header_offset: at,
        modified: None,
        modified_time: ModifiedTime::default(),
        warnings: Vec::new(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(size),
            checksums: Vec::new(),
            codec: Some("stored".into()),
        },
        link: None,
        name,
    }
}

pub(super) struct Output<'a> {
    pub entry: EntryId,
    pub size: u64,
    pub base: u64,
    pub written: &'a mut u64,
    pub sink: &'a mut dyn Write,
    pub progress: &'a mut dyn FnMut(StreamProgress),
    pub cancel: &'a CancellationToken,
    pub deadline: Option<Instant>,
}

impl Output<'_> {
    pub fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(ArchiveError::LimitExceeded("entry transfer time".into()));
        }
        Ok(())
    }
    pub fn send(&mut self, mut remaining: &[u8], discarded: u64) -> Result<(), ArchiveError> {
        while !remaining.is_empty() {
            self.check()?;
            match self.sink.write(remaining) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                Ok(count) if count <= remaining.len() => {
                    *self.written += count as u64;
                    remaining = &remaining[count..];
                }
                Ok(_) => return Err(io::Error::other("invalid byte count from output").into()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
        (self.progress)(StreamProgress {
            entry_id: self.entry,
            bytes_discarded: discarded,
            entry_bytes_written: *self.written,
            total_bytes_written: self.base + *self.written,
            entry_size: self.size,
        });
        Ok(())
    }
}
