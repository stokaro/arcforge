//! Checked materialization for a seekable preview of a sequential entry.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use super::preview_range::RangeReader;
use super::source::{
    HostFile, ReadSource, SourceCursor, SourceLayer, Spool, SpoolWriter, TraversalBudget,
    TraversalLimits,
};
use super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryAccess, EntryId,
    EntryKind, EntryPreviewRange, OpenPhase, OpenProgress, OpenProgressSink, PreviewRangeIntegrity,
    StreamLimits, begin_stream,
};

#[cfg(target_os = "macos")]
const PRIVATE_PDF_NAME: &str = "Preview.pdf";

impl super::ArchiveEntry {
    pub(super) fn spool_file(&self) -> bool {
        self.kind == EntryKind::File && !self.encrypted
    }
}

/// Keep the identity of a private copy independent of the lifetime of the
/// full listing. A mounted archive can release its editable metadata.
pub(super) struct CopyOrigin<'a> {
    pub snapshot: &'a str,
    pub revision: &'a str,
    pub provider: &'a str,
    pub format: &'a str,
    pub entry: EntryId,
    pub name: &'a str,
}

impl<'a> CopyOrigin<'a> {
    pub(super) fn new(snapshot: &'a ArchiveSnapshot, member: &'a super::ArchiveEntry) -> Self {
        Self {
            snapshot: &snapshot.id,
            revision: &snapshot.metadata_revision,
            provider: &snapshot.capabilities().provider,
            format: &snapshot.capabilities().format.id,
            entry: member.id,
            name: &member.name.display,
        }
    }
}

impl ArchiveSnapshot {
    /// The common policy for a preview and a folder cache. Provider access
    /// is checked separately for the selected member on each request.
    pub(super) fn permits_spooling(&self) -> bool {
        // Keep the existing RAR preview path. Materialization uses the
        // checked entry stream of the other archive providers.
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        if self.capabilities().format.id == super::rar::RAR_FORMAT {
            return false;
        }
        !self.inside_encrypted_layer()
            && !(self.capabilities().format.encrypted_headers && self.names_encrypted())
            && !self.is_lent()
            && self
                .capabilities()
                .supports(super::ArchiveCapability::Preview)
            && self
                .capabilities()
                .supports(super::ArchiveCapability::Extract)
    }

    /// Whether a selected file can be prepared into private scratch space.
    /// The answer uses retained metadata only.
    pub fn supports_spooled_preview(&self, entry: EntryId) -> bool {
        self.entry(entry).is_some_and(|member| member.spool_file())
            && self.permits_spooling()
            && self
                .session
                .check_entry(EntryAccess::Preview, entry)
                .is_ok()
            && self
                .session
                .check_entry(EntryAccess::Extract, entry)
                .is_ok()
    }

    /// The existing macOS system viewer policy permits ordinary ZIP files
    /// that ArcForge can verify and copy to a private folder.
    #[cfg(target_os = "macos")]
    pub fn supports_quick_look_pdf(&self, entry: EntryId) -> bool {
        matches!(self.capabilities().format.id.as_str(), "zip" | "zip64")
            && !super::temporary::in_recovery_root(self.path())
            && !self.names_encrypted()
            && self.supports_spooled_preview(entry)
    }
}

/// Prepare a checked private copy of one entry for a seekable preview.
/// The first page is available only after the stream has completed its
/// source and payload checks. Each following page reads the private copy.
pub fn prepare_entry_preview_range(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<EntryPreviewRange, ArchiveError> {
    let name = "preview";
    #[cfg(target_os = "macos")]
    let name = if snapshot.supports_quick_look_pdf(entry)
        && snapshot.entry(entry).is_some_and(|member| {
            member
                .name
                .display
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
        }) {
        PRIVATE_PDF_NAME
    } else {
        name
    };
    let (spool, integrity) =
        prepare_preview_spool(snapshot, entry, name, limits, cancel, progress)?;
    Ok(spool_range(entry, spool, integrity).with_origin(snapshot.origin.clone()))
}

/// Holds the original bytes of a verified PDF and its private file lifetime.
/// The native consumer keeps this value for the entire item lifetime.
#[cfg(target_os = "macos")]
#[derive(Debug)]
pub struct VerifiedPdfFile(Arc<Spool>);

#[cfg(target_os = "macos")]
impl VerifiedPdfFile {
    pub fn path(&self) -> &std::path::Path {
        self.0.path()
    }
}

/// Prepare the original PDF with a complete CRC check. Reuse an existing
/// eligible copy only when its recorded entry and archive revision match.
#[cfg(target_os = "macos")]
pub fn prepare_verified_pdf_file(
    snapshot: &ArchiveSnapshot,
    range: &EntryPreviewRange,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<VerifiedPdfFile, ArchiveError> {
    let entry = range.entry_id();
    cancel.check()?;
    if !snapshot.supports_quick_look_pdf(entry) {
        return Err(ArchiveError::Unsupported(
            "this entry cannot be handed to the system PDF viewer".into(),
        ));
    }
    let prepared = range.verified_spool().filter(|spool| {
        spool.path().file_name().is_some_and(|name| name == PRIVATE_PDF_NAME)
            && matches!(
                spool.identity().layers.as_slice(),
                [.., SourceLayer::Entry { snapshot: id, metadata_revision, entry_id, .. }, SourceLayer::Spool { .. }]
                    if id == &snapshot.id && metadata_revision == &snapshot.metadata_revision && *entry_id == entry
            )
    });
    let spool = if let Some(spool) = prepared {
        Arc::clone(spool)
    } else {
        let (spool, integrity) =
            prepare_preview_spool(snapshot, entry, PRIVATE_PDF_NAME, limits, cancel, progress)?;
        if integrity != PreviewRangeIntegrity::Verified {
            return Err(ArchiveError::Unsupported(
                "the system PDF viewer needs a fully verified file".into(),
            ));
        }
        Arc::new(spool)
    };
    spool.check_unchanged()?;
    let mut signature = [0; 5];
    if spool.read_at(0, &mut signature)? != signature.len() || &signature != b"%PDF-" {
        return Err(ArchiveError::InvalidArchive(
            "the entry is not a PDF".into(),
        ));
    }
    spool.check_unchanged()?;
    cancel.check()?;
    Ok(VerifiedPdfFile(spool))
}

fn prepare_preview_spool(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    name: &str,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<(Spool, PreviewRangeIntegrity), ArchiveError> {
    copy_to_spool(snapshot, entry, name, limits, cancel, progress)
        .map_err(|error| snapshot.or_changed(error))
}

fn copy_to_spool(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    name: &str,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<(Spool, PreviewRangeIntegrity), ArchiveError> {
    cancel.check()?;
    snapshot.check_entry(EntryAccess::Preview, entry)?;
    snapshot.check_entry(EntryAccess::Extract, entry)?;
    if !snapshot.supports_spooled_preview(entry) {
        return Err(ArchiveError::Unsupported(
            "this entry cannot be prepared in a private preview file".into(),
        ));
    }
    let member = snapshot
        .entry(entry)
        .ok_or(ArchiveError::EntryNotFound(entry))?;
    let backing: Arc<dyn ReadSource> = match &snapshot.origin {
        Some(origin) => Arc::clone(&origin.source),
        None => Arc::new(HostFile::open_selected(snapshot.path())?),
    };
    backing.check_unchanged()?;

    let maximum = limits.max_entry_bytes.min(limits.max_total_bytes);
    let budget = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: limits.max_read_bytes,
            max_decoded_bytes: maximum,
            max_temp_bytes: maximum,
            time_limit: limits.operation_timeout,
            ..TraversalLimits::default()
        },
        cancel,
    );
    let stream_limits = StreamLimits {
        max_entries: limits.max_entries.min(1),
        ..budget.stream_limits(maximum, limits.decoder_memory)
    };
    let mut stream = begin_stream(snapshot, &stream_limits, cancel)?;
    stream.preflight_entries(&mut std::iter::once(entry))?;
    let size = member.recorded_size();
    let mut writer = SpoolWriter::create(&budget, name, size, maximum)?;
    let mut copying = |sample: super::StreamProgress| {
        progress.report(
            OpenProgress::bytes(OpenPhase::Copying, sample.entry_bytes_written, size)
                .decoded(sample.bytes_discarded, None),
        );
    };
    let checked = stream.copy_entry(entry, &mut writer, &mut copying)?;
    let totals = stream.finish()?;
    budget.charge_read(totals.bytes_read)?;
    backing.check_unchanged()?;
    #[cfg(target_os = "macos")]
    if name == PRIVATE_PDF_NAME {
        writer.make_read_only()?;
    }
    let (spool, integrity) =
        finish_copy(CopyOrigin::new(snapshot, member), backing, writer, checked)?;
    let bytes = spool.len();
    progress.finish(
        OpenProgress::bytes(OpenPhase::Copying, bytes, Some(bytes))
            .decoded(totals.bytes_discarded, None),
    );
    cancel.check()?;
    Ok((spool, integrity))
}

pub(super) fn finish_copy(
    origin: CopyOrigin<'_>,
    backing: Arc<dyn ReadSource>,
    writer: SpoolWriter,
    checked: super::StreamedEntry,
) -> Result<(Spool, PreviewRangeIntegrity), ArchiveError> {
    if checked.entry_id != origin.entry || checked.bytes_written != writer.written() {
        return Err(ArchiveError::InvalidArchive(
            "private copy disagrees with the entry stream".into(),
        ));
    }

    let identity = backing.identity().with(SourceLayer::Entry {
        snapshot: origin.snapshot.to_owned(),
        metadata_revision: origin.revision.to_owned(),
        entry_id: origin.entry,
        name: origin.name.to_owned(),
        provider: origin.provider.to_owned(),
        format: origin.format.to_owned(),
    });
    let spool = writer.finish(identity, Some(backing))?;
    let integrity = if checked.crc32_verified {
        PreviewRangeIntegrity::Verified
    } else {
        PreviewRangeIntegrity::CompleteUnverified
    };
    Ok((spool, integrity))
}

pub(super) fn spool_range(
    entry: EntryId,
    spool: Spool,
    integrity: PreviewRangeIntegrity,
) -> EntryPreviewRange {
    EntryPreviewRange::new(entry, spool.len(), SpoolRange(Arc::new(spool)))
        .with_integrity(integrity)
}

#[derive(Debug)]
struct SpoolRange(Arc<Spool>);

impl RangeReader for SpoolRange {
    fn prepared_spool(&self) -> Option<&Arc<Spool>> {
        Some(&self.0)
    }

    fn read_at(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let budget = TraversalBudget::new(
            TraversalLimits {
                max_read_bytes: limits.max_read_bytes,
                time_limit: limits.operation_timeout,
                ..TraversalLimits::default()
            },
            cancel,
        );
        budget.check()?;
        self.0.check_unchanged()?;
        if !bytes.is_empty() {
            if bytes.len() as u64 > limits.max_read_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "preview page read bytes".into(),
                ));
            }
            let source: Arc<dyn ReadSource> = self.0.clone();
            let mut reader = SourceCursor::new(source, &budget);
            reader.seek(SeekFrom::Start(offset))?;
            reader.read_exact(bytes)?;
            self.0.check_unchanged()?;
        }
        budget.check()
    }
}
