//! ARJ archives (#994): the files of methods 0 to 4, each decoded on its
//! own. Names have no recorded encoding, so the user can choose one. A
//! garbled file is read with its password; one that GOST encrypts is refused
//! by name. An archive in volumes opens from any of them (#1050).
//! `docs/arj.md` records the choices and the limits.

use std::sync::Arc;

use super::registry::{
    ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource, SignatureRank,
};
use super::self_extracting::{self, Format};
use super::source::{
    Beside, HostFile, ReadMeter, ReadSource, Siblings, SidecarAccess, SourceSlice, SourceWindow,
    name_of,
};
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
#[cfg(test)]
pub(in crate::archive) use listing::NAMES;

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

/// Whether `bytes`, which are after a program, are the start of an archive.
pub(super) fn starts(bytes: &[u8]) -> bool {
    format::start(bytes) == format::Start::Checked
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
                encrypted_content: true,
                encrypted_headers: false,
                multi_disk: true,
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

    fn needs_sidecars(&self, _format: &str) -> bool {
        true
    }
    fn reads_siblings(&self) -> bool {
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
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let name = name_of(&*source);
        listing::open(
            (source, 0),
            &name,
            Beside::Alone,
            meter,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn open_with_siblings(
        &self,
        source: Arc<dyn ReadSource>,
        siblings: &Siblings<'_>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        listing::open(
            (source, 0),
            siblings.name(),
            Beside::Archive(siblings),
            meter,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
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
        let ProviderSource { path, file, meter } = source;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (source, beside) = match sidecars {
            Some(access) => Beside::selected(&path, file, access)?,
            None => {
                let host: Arc<dyn ReadSource> =
                    Arc::new(HostFile::from_open(path, file, None, true)?);
                (host, Beside::Alone)
            }
        };
        let found = match placement {
            ArchivePlacement::Whole => Some((source, 0)),
            ArchivePlacement::AfterProgram { start } => {
                self_extracting::archive(source, Format::Arj, start, &meter, limits, cancel)?
            }
        };
        found
            .map(|found| {
                listing::open(
                    found, &name, beside, &meter, policy, limits, cancel, password, progress,
                )
            })
            .transpose()
    }
}
