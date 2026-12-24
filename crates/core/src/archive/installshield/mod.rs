//! What InstallShield packs: its cabinets (#1016) and the `.Z` archive of
//! InstallShield 3 (#1018).
//! `docs/installshield.md` records the choices and the limits.

use std::collections::HashMap;
use std::sync::Arc;

use super::registry::{ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{
    HostFile, PartSource, Parts, ReadMeter, ReadSource, Siblings, SidecarAccess, SourceLayer,
    SourceSlice, SourceWindow, read_file_at,
};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};

mod cab;
mod dcl;
#[cfg(test)]
pub(in crate::archive) mod tests;
mod z;

pub(crate) const PROVIDER: &str = "installshield-rs";
/// The `ISc(` cabinets of version 5 and later, and of the ones before it.
pub(crate) const CAB: &str = "installshield-cab";
/// The `.Z` archive of InstallShield 3.
pub(crate) const Z: &str = "installshield-z";

/// The support record IDs of the compression methods.
const STORED: &str = "stored";
const IMPLODE: &str = "pkware-dcl";
const DEFLATE: &str = "deflate";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. The times have no time zone, so they are shown and not restored, and so are the DOS attributes.",
    &[EXTRACT_DEFAULT],
);

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid InstallShield archive: {message}"))
}

fn starts_as_cabinet(source: &dyn ReadSource) -> Result<bool, ArchiveError> {
    let mut prefix = [0; 4];
    let read = source.read_at(0, &mut prefix)?;
    Ok(cab::recognizes(&prefix[..read]))
}

/// The name of the innermost file that a source is.
fn name_of(source: &dyn ReadSource) -> String {
    let path = source
        .identity()
        .layers
        .iter()
        .rev()
        .find_map(|layer| match layer {
            SourceLayer::File { path, .. } => Some(path.as_str()),
            SourceLayer::Entry { name, .. } | SourceLayer::Host { name, .. } => Some(name),
            _ => None,
        })
        .unwrap_or_default();
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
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

use cab::set::Beside;

pub(crate) struct InstallShieldProvider;

impl ArchiveProvider for InstallShieldProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                FormatCapabilities {
                    multi_disk: true,
                    ..variant(CAB, "InstallShield Cabinet", "cab", &[STORED, DEFLATE])
                },
                variant(Z, "InstallShield 3", "z", &[STORED, IMPLODE]),
            ],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        cab::recognizes(prefix) || z::recognizes(prefix)
    }

    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        Some(if cab::recognizes(prefix) { CAB } else { Z }.into())
    }

    fn needs_sidecars(&self, format: &str) -> bool {
        format == CAB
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
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        if !starts_as_cabinet(&*source)? {
            return z::open(source, meter, policy, limits, cancel, progress);
        }
        let name = name_of(&*source);
        cab::open(
            source,
            &name,
            Beside::Alone,
            meter,
            policy,
            limits,
            cancel,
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
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cab::open(
            source,
            siblings.name(),
            Beside::Archive(siblings),
            meter,
            policy,
            limits,
            cancel,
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
        let ArchivePlacement::Whole = placement else {
            return Ok(None);
        };
        cancel.check()?;
        let mut prefix = [0; 4];
        let read = read_file_at(&source.file, 4, 0, &mut prefix)?;
        source.meter.add(read as u64);
        let Some(access) = sidecars.filter(|_| cab::recognizes(&prefix)) else {
            return self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some);
        };
        let ProviderSource { path, file, meter } = source;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The reader meters what it reads, so the parts count for themselves.
        let parts = Parts::new(Arc::clone(&access.resolver), Arc::default(), &access.budget);
        let selected = parts.push_selected(&path, file)?;
        cab::open(
            Arc::new(PartSource::new(Arc::clone(&parts), selected)),
            &name,
            Beside::Folder {
                access,
                parts,
                names: HashMap::new(),
            },
            &meter,
            policy,
            limits,
            cancel,
            progress,
        )
        .map(Some)
    }
}
