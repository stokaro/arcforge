//! Classic ARC archives (#1048): the files of methods 1 to 9, each decoded
//! on its own. Names have no recorded encoding, so the user can choose one.
//! The methods of PAK are named and not read. Nothing in ARC marks a file
//! with a password, so one that does not match its checksum can have one.
//! `docs/arc.md` records the choices and the limits.

use std::sync::Arc;

use super::registry::{ArchiveProvider, OpenedArchive, ProviderSource};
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

pub(crate) const PROVIDER: &str = "arc-rs";
pub(crate) const FORMAT: &str = "arc";
/// The methods by their support record IDs. The names are those that ARC
/// prints.
pub(super) const METHODS: [&str; 5] = ["stored", "packed", "squeezed", "crunched", "squashed"];

fn method_name(method: u8) -> Option<&'static str> {
    Some(match method {
        1 | 2 => METHODS[0],
        3 => METHODS[1],
        4 => METHODS[2],
        5..=8 => METHODS[3],
        9 => METHODS[4],
        _ => return None,
    })
}

/// The names that programs give to the format.
const EXTENSIONS: [&str; 3] = ["arc", "ark", "pak"];

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. ARC times have no time zone, so they are shown and not restored.",
    &[EXTRACT_DEFAULT],
);

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid ARC archive: {message}"))
}

pub(crate) struct ArcProvider;

impl ArchiveProvider for ArcProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
                id: FORMAT.into(),
                label: "ARC".into(),
                extension: "arc".into(),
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
                multi_disk: false,
                solid_streams: false,
                metadata_policies: vec![POLICY],
                write: false,
            }],
        }
    }

    /// One byte is no signature: [`Self::recognizes_index`] reads on.
    fn recognizes(&self, _prefix: &[u8]) -> bool {
        false
    }

    /// The first header, and the start of the next one where the first file
    /// ends. The archive may be damaged after that.
    fn recognizes_index(
        &self,
        _name: &str,
        prefix: &[u8],
        source: &Arc<dyn ReadSource>,
        meter: &ReadMeter,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        let Some(first) = format::Header::first(prefix) else {
            return Ok(None);
        };
        cancel.check()?;
        let next = first.next();
        let mut start = [0; 2];
        let count = source.read_at(next, &mut start)?;
        meter.add(count as u64);
        let whole = next == source.len() || (count == start.len() && format::goes_on(start));
        Ok(whole.then_some(FORMAT))
    }

    /// An archive that is damaged or cut off in its first file.
    fn recognizes_name(&self, name: &str, prefix: &[u8]) -> bool {
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        extension.is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        }) && format::Header::first(prefix).is_some()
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
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        listing::open(source, meter, policy, limits, cancel, password, progress)
    }
}
