//! ASAR archives of Electron apps (#1039): a list of files in JSON, and their
//! data as it is. `docs/asar.md` records the choices and the limits.

use std::fmt;
use std::sync::Arc;

use super::registry::{ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{
    Beside, HostFile, ReadMeter, ReadSource, SidecarAccess, SourceSlice, SourceWindow, name_of,
};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, EXTRACT_SHARED};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};

use rewrite::{REWRITE_POLICY, UPDATE_POLICY};

mod list;
mod read;
mod rewrite;
#[cfg(test)]
mod tests;
mod tree;

pub(crate) const PROVIDER: &str = "asar-rs";
pub(crate) const FORMAT: &str = "asar";
const NAME: &str = "ASAR";
const STORED: &str = "stored";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. The list records which files are programs, and that permission is restored only when selected. It has no times.",
    &[EXTRACT_DEFAULT, EXTRACT_SHARED],
);

fn invalid(problem: impl fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid ASAR archive: {problem}"))
}

/// Whether a file that starts with `prefix` is an ASAR archive.
pub(super) fn recognizes(prefix: &[u8]) -> bool {
    list::frame(prefix).is_some()
}

pub(crate) struct AsarProvider;

impl ArchiveProvider for AsarProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
                id: FORMAT.into(),
                label: NAME.into(),
                extension: "asar".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                    ArchiveCapability::Delete,
                    ArchiveCapability::Rename,
                    ArchiveCapability::NewFolder,
                    ArchiveCapability::Test,
                    ArchiveCapability::AddFiles,
                    ArchiveCapability::Hash,
                    ArchiveCapability::SaveCopy,
                    ArchiveCapability::ReplaceArchive,
                ],
                preview_compression: vec![STORED.into()],
                extraction_compression: vec![STORED.into()],
                write_compression: vec![STORED.into()],
                write_encryption: Vec::new(),
                encrypted_content: false,
                encrypted_headers: false,
                multi_disk: false,
                solid_streams: false,
                metadata_policies: vec![POLICY, REWRITE_POLICY, UPDATE_POLICY],
                write: true,
            }],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        recognizes(prefix)
    }

    fn needs_sidecars(&self, _format: &str) -> bool {
        true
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
        let ProviderSource { path, file, meter } = source;
        let host = Arc::new(HostFile::from_open(path, file, None, true)?);
        let name = name_of(&*host);
        read::open(read::Opening {
            source: Arc::clone(&host) as _,
            own: Some(host),
            name: &name,
            beside: Beside::Alone,
            meter: &meter,
            policy,
            limits,
            cancel,
            progress,
        })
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

    /// An archive inside another one, or lent by another program, is read
    /// without the files beside it.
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
        let name = name_of(&*source);
        read::open(read::Opening {
            source,
            own: None,
            name: &name,
            beside: Beside::Alone,
            meter,
            policy,
            limits,
            cancel,
            progress,
        })
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        cancel.check()?;
        if matches!(placement, ArchivePlacement::AfterProgram { .. }) {
            return Ok(None);
        }
        let Some(access) = sidecars else {
            return self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some);
        };
        let ProviderSource { path, file, meter } = source;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let host = Arc::new(HostFile::from_open(path, file, None, true)?);
        read::open(read::Opening {
            source: Arc::clone(&host) as _,
            own: Some(host),
            name: &name,
            beside: Beside::around(access),
            meter: &meter,
            policy,
            limits,
            cancel,
            progress,
        })
        .map(Some)
    }
}
