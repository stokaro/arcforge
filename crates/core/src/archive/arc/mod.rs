//! Classic ARC archives (#1048): the files of methods 1 to 9, each decoded
//! on its own. Names have no recorded encoding, so the user can choose one.
//! The methods of PAK are named and not read. Nothing in ARC marks a file
//! with a password, so one that does not match its checksum can have one.
//! `docs/arc.md` records the choices and the limits.

use std::sync::Arc;

use super::provider::BudgetReader;
use super::registry::{ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource};
use super::self_extracting::{self, Format};
use super::source::{HostFile, ReadMeter, ReadSource, SidecarAccess, SourceSlice, SourceWindow};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES};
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
    "Extract files with filesystem defaults. Times are restored only when selected.",
    &[EXTRACT_DEFAULT],
);

fn invalid(message: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("invalid ARC archive: {message}"))
}

/// Where the archive ends whose first bytes are `bytes`, which are at `at`
/// after a program, or `None` when none starts there. If the program ends
/// there (`sure`), one file and the start of what follows are enough.
pub(super) fn archive_end(
    reader: &mut BudgetReader,
    at: u64,
    bytes: &[u8],
    sure: bool,
) -> Result<Option<u64>, ArchiveError> {
    let Some(first) = format::Header::first(bytes) else {
        return Ok(None);
    };
    let mut at = at.saturating_add(first.next());
    // No more than this many headers are followed.
    for _ in 0..1000 {
        let left = reader.len().saturating_sub(at);
        if left < 2 {
            return Ok(None);
        }
        let mut header = [0; 32];
        let header = &mut header[..left.min(32) as usize];
        reader.read_at(at, header)?;
        if !format::goes_on([header[0], header[1]]) {
            return Ok(None);
        }
        if header[1] == 0 {
            return Ok(Some(at + 2));
        }
        if sure {
            break;
        }
        let Some(member) = format::Header::first(header) else {
            return Ok(None);
        };
        at = at.saturating_add(member.next());
    }
    Ok(Some(at))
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
                metadata_policies: vec![POLICY, RESTORE_TIMES],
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

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        _sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let ArchivePlacement::AfterProgram { start } = placement else {
            return self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some);
        };
        cancel.check()?;
        let meter = source.meter.clone();
        let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
        let found = self_extracting::archive(host, Format::Arc, start, &meter, limits, cancel)?;
        found
            .map(|(archive, start)| {
                listing::open(
                    archive, start, &meter, policy, limits, cancel, password, progress,
                )
            })
            .transpose()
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
        listing::open(source, 0, meter, policy, limits, cancel, password, progress)
    }
}
