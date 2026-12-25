//! ASAR archives of Electron apps (#1039): a list of files in JSON, and their
//! data as it is. The crate `arcforge-asar` reads and writes the format. Here
//! is what ArcForge does with it. `docs/asar.md` records the choices and the
//! limits.

use std::ops::ControlFlow;
use std::sync::Arc;

use arcforge_asar::{Error, Limit, Progress};

use super::registry::{ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{
    Beside, HostFile, ReadMeter, ReadSource, SidecarAccess, SourceSlice, SourceWindow, name_of,
};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, EXTRACT_SHARED};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, EntryId,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};

use rewrite::{REWRITE_POLICY, UPDATE_POLICY};

mod read;
mod rewrite;
#[cfg(test)]
mod tests;

pub(crate) const PROVIDER: &str = "asar-rs";
pub(crate) const FORMAT: &str = "asar";
const NAME: &str = "ASAR";
const STORED: &str = "stored";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. The list records which files are programs, and that permission is restored only when selected. It has no times.",
    &[EXTRACT_DEFAULT, EXTRACT_SHARED],
);

/// What an error of the format's crate is here. Its texts are for users, but
/// they do not name ArcForge.
fn failed(error: Error) -> ArchiveError {
    let text = error.to_string();
    match error {
        // It can hold an error of the reader or of an input.
        Error::Io(error) => error.into(),
        Error::Invalid(_) => ArchiveError::InvalidArchive(text),
        Error::Limit(limit) => ArchiveError::LimitExceeded(match limit {
            Limit::ListBytes => "ASAR list bytes".into(),
            Limit::Entries => "ASAR entry count".into(),
            Limit::Memory => "memory for the ASAR list".into(),
            Limit::DataBytes => "ASAR data bytes".into(),
            _ => text,
        }),
        Error::Canceled => ArchiveError::Cancelled,
        Error::Changed => ArchiveError::SourceChanged,
        Error::NoEntry(index) => ArchiveError::EntryNotFound(index as EntryId),
        Error::Unreadable(problem) => ArchiveError::Unsupported(format!(
            "ArcForge could not read the archive after this change: {problem}"
        )),
        Error::Verification(what) => ArchiveError::InvalidArchive(format!(
            "the staged ASAR archive failed verification ({what})"
        )),
        _ => ArchiveError::Unsupported(text),
    }
}

/// A callback that only ends the work when the user cancels it.
fn until_canceled(cancel: &CancellationToken) -> impl FnMut(Progress) -> ControlFlow<()> + '_ {
    |_| {
        if cancel.is_cancelled() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// Why the list of an archive cannot have the names of `path`.
pub(super) fn name_problem(path: &str) -> Option<String> {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.split('/')
        .find_map(|name| arcforge_asar::check_name(name).err())
        .map(|problem| problem.to_string())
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
        arcforge_asar::Header::recognizes(prefix)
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
