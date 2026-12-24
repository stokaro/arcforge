//! ARJ archives (#994): the files of methods 0 to 4, each decoded on its
//! own. Names have no recorded encoding, so the user can choose one. A
//! garbled file is refused by name, and so is an archive in volumes.
//! `docs/arj.md` records the choices and the limits.

use std::sync::Arc;

use super::registry::{ArchiveProvider, OpenedArchive, ProviderSource, SignatureRank};
use super::source::{HostFile, ReadMeter, ReadSource, SourceSlice, SourceWindow};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};

mod decode;
mod format;
mod listing;
#[cfg(test)]
pub(in crate::archive) mod tests;

pub(crate) const PROVIDER: &str = "arj-rs";
pub(crate) const FORMAT: &str = "arj";
/// Methods 0 to 4 by their support record IDs, in order.
pub(super) const METHODS: [&str; 5] = ["stored", "arj1", "arj2", "arj3", "arj4"];

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. A time from a DOS or Windows program has no time zone, so it is shown and not restored. Times and safe permissions from a Unix program are restored only when selected.",
    &[EXTRACT_DEFAULT],
);

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid ARJ archive: {message}"))
}

pub(crate) struct ArjProvider;

impl ArchiveProvider for ArjProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
                id: FORMAT.into(),
                label: "ARJ".into(),
                extension: "arj".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                    ArchiveCapability::Test,
                    ArchiveCapability::Hash,
                    ArchiveCapability::ReinterpretNames,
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
        format::start(prefix) != format::Start::No
    }

    /// The comment of an archive can be longer than what detection reads.
    /// Its main header is then not checked yet, and gives way to a format
    /// that is.
    fn signature_rank(&self, prefix: &[u8]) -> SignatureRank {
        match format::start(prefix) {
            format::Start::Longer => SignatureRank::Weak,
            _ => SignatureRank::Usual,
        }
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
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let meter = source.meter.clone();
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        self.open_lent(
            Arc::new(host),
            &meter,
            policy,
            limits,
            cancel,
            password,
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
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        let slice = SourceSlice::new(Arc::new(host), window.start(), window.len())?;
        self.open_lent(
            Arc::new(slice),
            meter,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn open_lent(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        // A garbled file is refused with a password as without one.
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        listing::open(source, meter, policy, limits, cancel, progress)
    }
}
