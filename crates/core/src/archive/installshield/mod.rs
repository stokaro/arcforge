//! What InstallShield packs: the `.Z` archive of InstallShield 3 (#1018).
//! `docs/installshield.md` records the choices and the limits.

use std::sync::Arc;

use super::registry::{ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{HostFile, ReadMeter, ReadSource, SourceSlice, SourceWindow};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};

mod dcl;
#[cfg(test)]
pub(in crate::archive) mod tests;
mod z;

pub(crate) const PROVIDER: &str = "installshield-rs";
/// The `.Z` archive of InstallShield 3.
pub(crate) const Z: &str = "installshield-z";

/// The support record IDs of the compression methods.
const STORED: &str = "stored";
const IMPLODE: &str = "pkware-dcl";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. The times have no time zone, so they are shown and not restored, and so are the DOS attributes.",
    &[EXTRACT_DEFAULT],
);

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid InstallShield archive: {message}"))
}

/// The attribute bits of DOS, in words.
fn attributes(bits: u32) -> String {
    [
        (0x01, "read-only"),
        (0x02, "hidden"),
        (0x04, "system"),
        (0x20, "archive"),
    ]
    .iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|&(_, name)| name)
    .collect::<Vec<_>>()
    .join(", ")
}

fn variant(id: &str, label: &str, extension: &str, codecs: &[&str]) -> FormatCapabilities {
    let codecs: Vec<String> = codecs.iter().map(|&codec| codec.into()).collect();
    FormatCapabilities {
        id: id.into(),
        label: label.into(),
        extension: extension.into(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
            ArchiveCapability::ReinterpretNames,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: Vec::new(),
        write_encryption: Vec::new(),
        encrypted_content: false,
        encrypted_headers: false,
        multi_disk: false,
        solid_streams: false,
        metadata_policies: vec![POLICY],
        write: false,
    }
}

pub(crate) struct InstallShieldProvider;

impl ArchiveProvider for InstallShieldProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![variant(Z, "InstallShield 3", "z", &[STORED, IMPLODE])],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        z::recognizes(prefix)
    }

    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        Some(Z.into())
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
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        z::open(source, meter, policy, limits, cancel, progress)
    }
}
