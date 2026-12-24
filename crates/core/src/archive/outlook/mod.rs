//! The files that Outlook keeps mail in (#1040, #1041). They are only read: nothing
//! in them is run, and no link in them is opened. `docs/outlook.md` records
//! the choices and the limits.

use std::sync::Arc;

use super::members::{MemberSession, entries};
use super::provider::BudgetReader;
use super::registry::{ArchiveContents, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{HostFile, ReadMeter, ReadSource, SourceSlice, SourceWindow};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenPhase, OpenProgress,
    OpenProgressSink, ProviderDescriptor,
};
use database::{Cache, Database, HEADER, Header, Layout};
use store::Walk;

mod charset;
mod database;
mod eml;
mod eml_header;
mod encoding;
mod messages;
mod properties;
mod rtf;
mod session;
mod store;
#[cfg(test)]
pub(in crate::archive) mod tests;
mod text;

pub(crate) const PROVIDER: &str = "outlook-rs";
pub(crate) const PST: &str = "pst";
pub(crate) const PST_ANSI: &str = "pst-ansi";
pub(crate) const OST: &str = "ost";
pub(crate) const OST_2013: &str = "ost-2013";

const NAME: &str = "Outlook store";
const STORED: &str = "stored";
const ZLIB: &str = "zlib";
const LZFU: &str = "LZFu";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Export parts and attachments with filesystem defaults. Do not copy the message date.",
    &[EXTRACT_DEFAULT],
);

fn invalid_limit(what: &str) -> ArchiveError {
    ArchiveError::LimitExceeded(what.into())
}

/// A time of [MS-DTYP] 2.3.3 as seconds since 1970. 0 and the largest value
/// mean that there is none.
fn seconds(ticks: u64) -> Option<i64> {
    let ticks = i64::try_from(ticks).ok().filter(|&ticks| ticks > 0)?;
    // The largest time that programs write for "never" is in the year 4501.
    let seconds = ticks / 10_000_000 - 11_644_473_600;
    (seconds < 79_870_662_000).then_some(seconds)
}

fn format_of_header(header: &Header) -> &'static str {
    match (header.layout, header.offline) {
        (Layout::Large, _) => OST_2013,
        (_, true) => OST,
        (Layout::Ansi, false) => PST_ANSI,
        (Layout::Unicode, false) => PST,
    }
}

/// The format of a file that starts with `prefix`, also when it is one that
/// opens only with the reason why it is not read.
fn format_of(prefix: &[u8]) -> Option<&'static str> {
    let known = prefix.starts_with(database::SIGNATURE)
        && matches!(prefix.get(8..10), Some(b"SM" | b"SO" | b"AB"));
    known.then(|| match (prefix.get(8..10), prefix.get(10..12)) {
        (_, Some(&[36, 0])) => OST_2013,
        (Some(b"SO"), _) => OST,
        (_, Some(&[14 | 15, 0])) => PST_ANSI,
        _ => PST,
    })
}

pub(crate) struct OutlookProvider;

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
            // Only for a store with 8-bit text that has no encoding.
            ArchiveCapability::ReinterpretNames,
            ArchiveCapability::Extract,
            // A message as a mail file.
            ArchiveCapability::TransformedExport,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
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

impl ArchiveProvider for OutlookProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                variant(PST, "Outlook PST", "pst", &[STORED, LZFU]),
                variant(PST_ANSI, "Outlook PST (ANSI)", "pst", &[STORED, LZFU]),
                variant(OST, "Outlook OST", "ost", &[STORED, LZFU]),
                variant(OST_2013, "Outlook OST (2013)", "ost", &[STORED, ZLIB, LZFU]),
            ],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        format_of(prefix).is_some()
    }

    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        format_of(prefix).map(Into::into)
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
        let ProviderSource { path, file, meter } = source;
        let host = Arc::new(HostFile::from_open(path, file, None, true)?);
        self.open_lent(host, &meter, policy, limits, cancel, password, progress)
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
        progress.report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
        let mut reader =
            BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
        let length = source.len();
        let mut start = vec![0; length.min(HEADER as u64) as usize];
        reader.read_at(0, &mut start)?;
        let header = Header::parse(&start)?;
        let mut cache = Cache::default();
        let db = Database {
            header: &header,
            cache: &mut cache,
            reader: &mut reader,
        };
        let store = Walk::new(db, limits, progress).run()?;
        let opened_read = reader.bytes_read();
        let mut warnings = store.warnings.clone();
        if store.password {
            warnings.insert(0, session::PASSWORD.into());
        }
        let disabled = if store.unsure {
            Vec::new()
        } else {
            vec![ArchiveCapability::ReinterpretNames]
        };
        let store = Arc::new(store);
        let entries = entries(&store, policy, cancel, progress)?;
        source.check_unchanged()?;
        let uncompressed_size = entries
            .iter()
            .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
        Ok(OpenedArchive {
            format: format_of_header(&header).into(),
            metadata_revision: store.revision(length),
            contents: ArchiveContents {
                entries,
                compressed_size: length,
                uncompressed_size,
                comment_hex: String::new(),
                warnings,
            },
            disabled,
            session: Arc::new(MemberSession {
                source,
                format: store,
                opened_read,
            }),
        })
    }
}
