//! LHA (LZH) over the same pinned source used by the rest of the archive
//! readers. A member can be checked in isolation, including inside another
//! archive. The built-in reader never invokes a process or stages a TAR.

use std::sync::Arc;

use super::registry::{ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{HostFile, ReadMeter, ReadSource, SourceSlice, SourceWindow};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, OpenProgressSink, ProviderDescriptor,
};
use super::{FormatCapabilities, MetadataOperation, MetadataPolicy};

mod listing;
mod stream;
#[cfg(test)]
mod tests;

pub(crate) const PROVIDER: &str = "lha-rs";

pub(crate) const FORMAT: &str = "lha";
/// The methods supported by both readers: stored, the LZHUFF windows of 8, 32 and
/// 64 KiB, and the directory marker, which has no data.
pub(crate) const METHODS: [&str; 4] = ["lh0", "lh5", "lh6", "lh7"];

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. Restore times and safe permissions only when selected. Owners and groups are never applied.",
    &[EXTRACT_DEFAULT],
);

/// Whether `prefix` starts with an LHA member header, as libarchive's own
/// check reads one: the method between dashes at offset 2, the header
/// level at offset 20, and the attribute byte that levels 1 to 3 fix at
/// 0x20. Levels 0 and 1 also carry a checksum of the header, which must
/// match when the prefix holds the header.
pub(crate) fn recognizes(prefix: &[u8]) -> bool {
    if prefix.len() < 22 || prefix[0] == 0 {
        return false;
    }
    let method = &prefix[2..7];
    if method[0] != b'-' || method[1] != b'l' || method[4] != b'-' {
        return false;
    }
    let level = prefix[20];
    let known = match (method[2], method[3]) {
        (b'h', b'0'..=b'7' | b'd') => level == 0 || (level <= 3 && prefix[19] == 0x20),
        (b'z', b's' | b'4' | b'5') => level == 0,
        _ => false,
    };
    if !known {
        return false;
    }
    if level <= 1 {
        let size = usize::from(prefix[0]);
        if let Some(header) = prefix.get(2..2 + size) {
            let sum = header.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
            return sum == prefix[1];
        }
    }
    true
}

pub(crate) struct LhaProvider;

impl ArchiveProvider for LhaProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
                id: FORMAT.into(),
                label: "LHA archive".into(),
                extension: "lzh".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                    ArchiveCapability::Test,
                    ArchiveCapability::Hash,
                ],
                preview_compression: METHODS.map(String::from).to_vec(),
                extraction_compression: METHODS.map(String::from).to_vec(),
                write_compression: Vec::new(),
                write_encryption: Vec::new(),
                encrypted_content: false,
                encrypted_headers: false,
                multi_disk: false,
                solid_streams: false,
                metadata_policies: vec![POLICY],
                write: false,
            }],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        recognizes(prefix)
    }

    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        Some(FORMAT.into())
    }

    fn reads_windows(&self) -> bool {
        true
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn reads_lent(&self) -> bool {
        true
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        listing::open(
            Arc::new(host),
            &source.meter,
            policy,
            limits,
            cancel,
            progress,
        )
    }

    fn open_window(
        &self,
        source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        let slice = SourceSlice::new(Arc::new(host), window.start(), window.len())?;
        listing::open(Arc::new(slice), meter, policy, limits, cancel, progress)
    }

    fn open_lent(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        listing::open(source, meter, policy, limits, cancel, progress)
    }
}

#[derive(Debug)]
struct Session {
    source: Arc<dyn ReadSource>,
    members: Vec<Member>,
    opened_read: u64,
    details: Vec<super::FormatDetail>,
}

#[derive(Debug)]
struct Member {
    start: u64,
    compression: [u8; 5],
    packed: u64,
    size: u64,
    crc: u16,
    level: u8,
    mode: Option<u32>,
    owner: Option<(u16, u16)>,
}

impl Member {
    fn decoder_window(&self) -> u64 {
        match &self.compression {
            b"-lh5-" => 8 * 1024,
            // LH6 uses 32 KiB distances, but delharc 0.8.0 implements
            // both methods with Lh7Decoder and its 64 KiB ring.
            b"-lh6-" | b"-lh7-" => 64 * 1024,
            _ => 0,
        }
    }
}

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid LHA archive: {message}"))
}
