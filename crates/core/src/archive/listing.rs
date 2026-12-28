//! Shared, explicit metadata properties and lossless user-requested listings.
//!
//! Listing is metadata work: it never verifies payload CRCs or passwords.

use std::collections::BTreeSet;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, File, OpenOptions};
use same_file::Handle;
use serde::Serialize;
use sha2::{Digest, Sha256};

#[cfg(unix)]
use super::destination::NEW_FILE;
use super::destination::{DestinationParent, directory_identity};
use super::folder::{StageHome, remove_stage, remove_staged};
use super::provider::{names, place_new};
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, EntryAccess, EntryId, EntryKind, NameProvenance, NameState, WorkProgress,
    WorkProgressSink,
};

pub const LISTING_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PropertyTotals {
    pub records: u64,
    pub files: u64,
    /// Explicit directory records only; inferred folders have no stored bytes.
    pub directories: u64,
    pub links_or_special: u64,
    /// The sum of recorded sizes; see `unknown_sizes`.
    pub original_bytes: u64,
    /// Entry compressed sizes, not the size of the archive file on disk.
    pub compressed_entry_bytes: u64,
    /// Records whose size or packed size the format does not state. They
    /// add nothing to the byte totals, which are then lower bounds.
    pub unknown_sizes: u64,
    pub encrypted_entries: u64,
    pub provisional_names: u64,
    pub unresolved_names: u64,
}

impl PropertyTotals {
    fn add(&mut self, entry: &ArchiveEntry) -> Result<(), ArchiveError> {
        let overflow = || ArchiveError::LimitExceeded("listing property totals".into());
        self.records += 1;
        self.files += u64::from(entry.kind == EntryKind::File);
        self.directories += u64::from(entry.kind == EntryKind::Directory);
        self.links_or_special += u64::from(matches!(
            entry.kind,
            EntryKind::Symlink | EntryKind::Special
        ));
        let size = entry.recorded_size();
        let packed = entry.recorded_packed_size();
        self.unknown_sizes += u64::from(size.is_none() || packed.is_none());
        self.original_bytes = self
            .original_bytes
            .checked_add(size.unwrap_or(0))
            .ok_or_else(overflow)?;
        self.compressed_entry_bytes = self
            .compressed_entry_bytes
            .checked_add(packed.unwrap_or(0))
            .ok_or_else(overflow)?;
        self.encrypted_entries += u64::from(entry.encrypted);
        self.provisional_names += u64::from(entry.name.state == NameState::Provisional);
        self.unresolved_names += u64::from(matches!(
            entry.name.state,
            NameState::Invalid | NameState::Conflict
        ));
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CommentProperty {
    pub byte_length: usize,
    /// None means the encoding is unknown or the declared UTF-8 is invalid.
    pub text: Option<String>,
    pub encoding: Option<&'static str>,
}

/// Optional details supplied by the format adapter; absence remains unknown.
#[derive(Clone, Debug, Default)]
pub struct ProviderMetadataProperties {
    pub header_encrypted: Option<bool>,
    pub volume_count: Option<u32>,
    pub decoded_comment: Option<String>,
    pub comment_encoding: Option<&'static str>,
    /// Facts only this format has, in the order Info shows them.
    pub format_details: Vec<FormatDetail>,
}

/// One labeled fact a provider reads from its format's headers, such as a
/// gzip header's stored name or an XZ stream's check. The value is raw text
/// from the file where the label says so; display escapes it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FormatDetail {
    pub label: &'static str,
    pub value: String,
    /// The parts of a value that lists several things, such as a set's
    /// files, for a view that shows one to a line; `value` joins them with
    /// "; " for one line of text. Empty for any other value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

impl FormatDetail {
    /// A value that is one thing.
    pub fn new(label: &'static str, value: String) -> Self {
        Self {
            label,
            value,
            items: Vec::new(),
        }
    }

    /// A value that lists `items`.
    pub fn list(label: &'static str, items: Vec<String>) -> Self {
        Self {
            label,
            value: items.join("; "),
            items,
        }
    }
}

fn comment_property(hex: &str, details: &ProviderMetadataProperties) -> CommentProperty {
    CommentProperty {
        byte_length: hex.len() / 2,
        text: details.decoded_comment.clone(),
        encoding: details.comment_encoding,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EntryProperties {
    pub id: EntryId,
    pub path: String,
    pub name_state: NameState,
    pub name_provenance: super::NameProvenance,
    pub kind: EntryKind,
    /// `None` when the format does not record it.
    pub size: Option<u64>,
    pub compressed_size: Option<u64>,
    pub modified: Option<String>,
    pub compression_method: u16,
    pub unix_mode: Option<u32>,
    pub content_encrypted: bool,
    pub encryption_method: Option<&'static str>,
    pub payload_read_supported: bool,
    pub payload_limitation: Option<String>,
    pub stored_crc32: Option<u32>,
    pub crc32_verified: bool,
    pub cryptographic_hash: Option<String>,
    pub comment: CommentProperty,
    /// Facts only this format records for an entry, such as a RAR entry's
    /// dictionary or link target.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub format_details: Vec<FormatDetail>,
    /// When the entry is named like an AppleDouble file (`._name`): the
    /// item it describes and what its bytes hold, as far as they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apple_double: Option<super::AppleDoubleMember>,
    /// The members named like AppleDouble files that describe this entry:
    /// one, or more when the association is ambiguous.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub apple_double_members: Vec<EntryId>,
}

pub fn entry_properties(snapshot: &ArchiveSnapshot, entry: &ArchiveEntry) -> EntryProperties {
    let limitation = snapshot
        .check_entry(EntryAccess::Extract, entry.id)
        .or_else(|extract_error| {
            snapshot
                .check_entry(EntryAccess::Preview, entry.id)
                .map_err(|_| extract_error)
        })
        .err()
        .map(|error| error.to_string());
    let details = snapshot
        .session
        .metadata_properties_by(Some(entry.id), &snapshot.policy);
    EntryProperties {
        id: entry.id,
        path: entry.name.display.clone(),
        name_state: entry.name.state,
        name_provenance: entry.name.provenance,
        kind: entry.kind,
        size: entry.recorded_size(),
        compressed_size: entry.recorded_packed_size(),
        modified: entry.modified.clone(),
        compression_method: entry.compression_method,
        unix_mode: entry.unix_mode,
        content_encrypted: entry.encrypted,
        encryption_method: None,
        payload_read_supported: limitation.is_none(),
        payload_limitation: limitation,
        stored_crc32: entry.recorded_crc32(),
        crc32_verified: false,
        cryptographic_hash: None,
        comment: comment_property(&entry.raw_comment_hex, &details),
        format_details: details.format_details,
        apple_double: snapshot.apple_double_member(entry.id),
        apple_double_members: snapshot.apple_double_describing(entry.id).to_vec(),
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ArchiveProperties {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub archive: PropertyTotals,
    pub selection: PropertyTotals,
    pub provider: String,
    pub provider_version: String,
    pub format: String,
    pub capabilities: Vec<ArchiveCapability>,
    /// Masked header metadata is not interpreted as verified encryption support.
    pub header_encrypted: Option<bool>,
    pub volume_count: Option<u32>,
    pub metadata_available: bool,
    pub save_copy_supported: bool,
    /// General provider writing support; not a promise of in-place updates.
    pub provider_write_supported: bool,
    pub payload_integrity: &'static str,
    pub comment: CommentProperty,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub format_details: Vec<FormatDetail>,
}

/// Project the current document (excluding staged deletions) and an exact record
/// selection. It is pure metadata work and never reads from the filesystem.
pub fn archive_properties(
    snapshot: &ArchiveSnapshot,
    excluded: &BTreeSet<EntryId>,
    selected: &BTreeSet<EntryId>,
    cancel: &CancellationToken,
) -> Result<ArchiveProperties, ArchiveError> {
    let mut archive = PropertyTotals::default();
    let mut selection = PropertyTotals::default();
    let mut remaining = selected.clone();
    let mut excluded_missing = excluded.clone();
    let mut utf8_by_bytes = 0_u64;
    for entry in &snapshot.entries {
        cancel.check()?;
        if excluded_missing.remove(&entry.id) {
            continue;
        }
        utf8_by_bytes += u64::from(entry.name.provenance == NameProvenance::UndeclaredUtf8);
        archive.add(entry)?;
        if remaining.remove(&entry.id) {
            selection.add(entry)?;
        }
    }
    if let Some(id) = remaining.first().or(excluded_missing.first()) {
        return Err(ArchiveError::EntryNotFound(*id));
    }
    let capabilities = snapshot.capabilities();
    let mut details = snapshot
        .session
        .metadata_properties_by(None, &snapshot.policy);
    if utf8_by_bytes > 0 {
        let names = if utf8_by_bytes == 1 { "name" } else { "names" };
        details.format_details.push(FormatDetail::new(
            "Filename encoding",
            format!("UTF-8, found by the bytes of {utf8_by_bytes} {names} without a mark"),
        ));
    }
    Ok(ArchiveProperties {
        snapshot_id: snapshot.id.clone(),
        metadata_revision: snapshot.metadata_revision.clone(),
        archive,
        selection,
        provider: capabilities.provider.clone(),
        provider_version: capabilities.provider_version.clone(),
        format: capabilities.format.id.clone(),
        capabilities: capabilities.format.operations.clone(),
        header_encrypted: details.header_encrypted,
        volume_count: snapshot.volumes.or(details.volume_count),
        metadata_available: true,
        save_copy_supported: capabilities.supports(ArchiveCapability::SaveCopy),
        provider_write_supported: capabilities.format.write,
        payload_integrity: "not_verified",
        comment: comment_property(&snapshot.comment_hex, &details),
        format_details: details.format_details,
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListingFormat {
    #[default]
    Csv,
    Text,
}

impl ListingFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Text => "txt",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListingScope {
    #[default]
    Archive,
    CurrentView,
    Selection,
}

impl ListingScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::CurrentView => "current_view",
            Self::Selection => "selection",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ListingRequest {
    pub scope: ListingScope,
    /// Exact output order. Distinct records with the same name remain distinct.
    pub entry_ids: Vec<EntryId>,
    pub excluded_entries: BTreeSet<EntryId>,
    pub filter: String,
    pub folder: Option<String>,
    pub staged_changes: bool,
}

impl ListingRequest {
    pub fn all(snapshot: &ArchiveSnapshot) -> Self {
        Self {
            scope: ListingScope::Archive,
            entry_ids: snapshot.entries.iter().map(|entry| entry.id).collect(),
            excluded_entries: BTreeSet::new(),
            filter: String::new(),
            folder: None,
            staged_changes: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ListingLimits {
    pub max_entries: usize,
    pub max_output_bytes: u64,
    /// Bytes the export may read to recheck the entry headers.
    pub max_read_bytes: u64,
    pub operation_timeout: Duration,
}

impl ListingLimits {
    /// Limits for an export the user started, watches and can cancel, from
    /// the desktop's Export Listing and `afc export listing`: no
    /// entry, output size or time limit. The listing streams to its file,
    /// so memory grows only with the opened listing.
    pub fn user_started() -> Self {
        Self {
            max_entries: usize::MAX,
            max_output_bytes: u64::MAX,
            max_read_bytes: u64::MAX,
            operation_timeout: Duration::MAX,
        }
    }
}

/// The short budget the export had before it became user-started work. No
/// caller uses it for work the user starts; explicit limits remain for
/// scripts and tests.
impl Default for ListingLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_output_bytes: 128 * 1024 * 1024,
            max_read_bytes: ArchiveLimits::default().max_read_bytes,
            operation_timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ListingReport {
    pub schema_version: u32,
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub view_revision: String,
    pub scope: ListingScope,
    pub format: ListingFormat,
    pub records: usize,
    pub bytes_written: u64,
}

const COLUMNS: &[&str] = &[
    "row_type",
    "schema_version",
    "snapshot_id",
    "metadata_revision",
    "view_revision",
    "scope",
    "filter",
    "folder",
    "staged_changes",
    "entry_id",
    "path",
    "name_state",
    "name_provenance",
    "kind",
    "size",
    "compressed_size",
    "modified",
    "compression_method",
    "content_encrypted",
    "payload_read_supported",
    "stored_crc32",
    "crc32_verified",
    "cryptographic_hash",
    "comment",
    "comment_encoding",
    "comment_bytes",
];

/// Stream a listing to a caller-owned sink. On failure that sink may contain a
/// partial listing; use `export_listing` for atomic no-clobber file publication.
pub fn write_listing(
    snapshot: &ArchiveSnapshot,
    request: &ListingRequest,
    format: ListingFormat,
    limits: &ListingLimits,
    cancel: &CancellationToken,
    sink: &mut dyn Write,
) -> Result<ListingReport, ArchiveError> {
    write_listing_with_progress(
        snapshot,
        request,
        format,
        limits,
        cancel,
        &WorkProgressSink::default(),
        sink,
    )
}

fn write_listing_with_progress(
    snapshot: &ArchiveSnapshot,
    request: &ListingRequest,
    format: ListingFormat,
    limits: &ListingLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
    sink: &mut dyn Write,
) -> Result<ListingReport, ArchiveError> {
    snapshot.require(ArchiveCapability::Info)?;
    let mut writer = ListingWriter {
        sink,
        format,
        limits,
        cancel,
        started: Instant::now(),
        written: 0,
    };
    writer.check()?;
    if snapshot.entries.len() > limits.max_entries || request.entry_ids.len() > limits.max_entries {
        return Err(ArchiveError::LimitExceeded("listing entry count".into()));
    }
    if request.filter.len() > 64 * 1024
        || request
            .folder
            .as_ref()
            .is_some_and(|folder| folder.len() > 64 * 1024)
    {
        return Err(ArchiveError::LimitExceeded(
            "listing filter or folder text".into(),
        ));
    }
    let ids: BTreeSet<_> = request.entry_ids.iter().copied().collect();
    if ids.len() != request.entry_ids.len() {
        return Err(ArchiveError::Unsupported(
            "a listing cannot repeat an entry ID".into(),
        ));
    }
    if request.scope == ListingScope::Archive
        && (request.entry_ids
            != snapshot
                .entries
                .iter()
                .filter(|entry| !request.excluded_entries.contains(&entry.id))
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
            || !request.filter.is_empty()
            || request.folder.is_some())
    {
        return Err(ArchiveError::Unsupported(
            "archive scope requires every retained record in archive order without a filter".into(),
        ));
    }
    archive_properties(snapshot, &request.excluded_entries, &ids, cancel)?;
    let entries: std::collections::BTreeMap<_, _> = snapshot
        .entries
        .iter()
        .map(|entry| (entry.id, entry))
        .collect();
    verify_metadata(snapshot, limits, cancel, progress, writer.started)?;
    let mut hash = Sha256::new();
    for value in [
        &snapshot.metadata_revision,
        request.scope.as_str(),
        &request.filter,
        request.folder.as_deref().unwrap_or(""),
    ] {
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    hash.update([u8::from(request.staged_changes)]);
    for id in &request.entry_ids {
        writer.check()?;
        let entry = entries[id];
        hash.update(id.to_le_bytes());
        hash.update((entry.name.display.len() as u64).to_le_bytes());
        hash.update(entry.name.display.as_bytes());
        hash.update(format!("{:?}:{:?}", entry.name.state, entry.name.provenance).as_bytes());
    }
    let view_revision = format!("{:x}", hash.finalize());
    writer.row(COLUMNS)?;
    let mut manifest = vec![String::new(); COLUMNS.len()];
    for (index, value) in [
        "listing",
        "1",
        &snapshot.id,
        &snapshot.metadata_revision,
        &view_revision,
        request.scope.as_str(),
        &request.filter,
        request.folder.as_deref().unwrap_or(""),
        if request.staged_changes {
            "true"
        } else {
            "false"
        },
    ]
    .into_iter()
    .enumerate()
    {
        manifest[index] = value.into();
    }
    writer.row(&manifest.iter().map(String::as_str).collect::<Vec<_>>())?;
    for (index, id) in request.entry_ids.iter().enumerate() {
        writer.check()?;
        progress.entry(index, request.entry_ids.len());
        let entry = entries[id];
        let props = entry_properties(snapshot, entry);
        let mut row = vec![String::new(); COLUMNS.len()];
        row[0] = "entry".into();
        row[9] = id.to_string();
        row[10] = entry.name.display.clone();
        row[11] = format!("{:?}", entry.name.state);
        row[12] = format!("{:?}", entry.name.provenance);
        row[13] = format!("{:?}", entry.kind);
        row[14] = entry
            .recorded_size()
            .map(|size| size.to_string())
            .unwrap_or_default();
        row[15] = entry
            .recorded_packed_size()
            .map(|size| size.to_string())
            .unwrap_or_default();
        row[16] = entry.modified.clone().unwrap_or_default();
        row[17] = entry.compression_method.to_string();
        row[18] = entry.encrypted.to_string();
        row[19] = props.payload_read_supported.to_string();
        row[20] = entry
            .recorded_crc32()
            .map(|crc| format!("{crc:08x}"))
            .unwrap_or_default();
        row[21] = "false".into();
        row[23] = props.comment.text.unwrap_or_default();
        row[24] = props.comment.encoding.unwrap_or("unknown").into();
        row[25] = props.comment.byte_length.to_string();
        writer.row(&row.iter().map(String::as_str).collect::<Vec<_>>())?;
    }
    writer.check()?;
    verify_metadata(snapshot, limits, cancel, progress, writer.started)?;
    Ok(ListingReport {
        schema_version: LISTING_SCHEMA_VERSION,
        snapshot_id: snapshot.id.clone(),
        metadata_revision: snapshot.metadata_revision.clone(),
        view_revision,
        scope: request.scope,
        format,
        records: request.entry_ids.len(),
        bytes_written: writer.written,
    })
}

struct ListingWriter<'a> {
    sink: &'a mut dyn Write,
    format: ListingFormat,
    limits: &'a ListingLimits,
    cancel: &'a CancellationToken,
    started: Instant,
    written: u64,
}

impl ListingWriter<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() > self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("listing timeout".into()));
        }
        Ok(())
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        for chunk in bytes.chunks(16 * 1024) {
            self.check()?;
            if chunk.len() as u64 > self.limits.max_output_bytes.saturating_sub(self.written) {
                return Err(ArchiveError::LimitExceeded("listing output bytes".into()));
            }
            self.sink.write_all(chunk)?;
            self.written += chunk.len() as u64;
        }
        Ok(())
    }

    fn row(&mut self, fields: &[&str]) -> Result<(), ArchiveError> {
        for (index, value) in fields.iter().enumerate() {
            if index != 0 {
                self.bytes(if self.format == ListingFormat::Csv {
                    b","
                } else {
                    b"\t"
                })?;
            }
            match self.format {
                ListingFormat::Csv => {
                    self.bytes(b"\"")?;
                    for (index, part) in value.split('"').enumerate() {
                        if index != 0 {
                            self.bytes(b"\"\"")?;
                        }
                        self.bytes(part.as_bytes())?;
                    }
                    self.bytes(b"\"")?;
                }
                ListingFormat::Text => {
                    for character in value.chars() {
                        match character {
                            '\\' => self.bytes(b"\\\\")?,
                            '\n' => self.bytes(b"\\n")?,
                            '\r' => self.bytes(b"\\r")?,
                            '\t' => self.bytes(b"\\t")?,
                            ch if ch.is_control()
                                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
                            {
                                self.bytes(format!("\\u{{{:x}}}", ch as u32).as_bytes())?
                            }
                            ch => {
                                let mut bytes = [0; 4];
                                self.bytes(ch.encode_utf8(&mut bytes).as_bytes())?;
                            }
                        }
                    }
                }
            }
        }
        self.bytes(if self.format == ListingFormat::Csv {
            b"\r\n"
        } else {
            b"\n"
        })
    }
}

pub fn export_listing(
    snapshot: &ArchiveSnapshot,
    request: &ListingRequest,
    format: ListingFormat,
    destination: &Path,
    limits: &ListingLimits,
    cancel: &CancellationToken,
) -> Result<ListingReport, ArchiveError> {
    export_listing_with_progress(
        snapshot,
        request,
        format,
        destination,
        limits,
        cancel,
        &WorkProgressSink::default(),
    )
}

/// [`export_listing`], reporting how far it has come: the checks that the
/// source is unchanged, and the entries written. A failed or canceled
/// export leaves no file: the private stage is removed and nothing is
/// published.
pub fn export_listing_with_progress(
    snapshot: &ArchiveSnapshot,
    request: &ListingRequest,
    format: ListingFormat,
    destination: &Path,
    limits: &ListingLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<ListingReport, ArchiveError> {
    export_listing_inner(
        snapshot,
        request,
        format,
        destination,
        limits,
        cancel,
        progress,
        || {},
    )
}

#[allow(clippy::too_many_arguments)] // Tests add a hook for the publication boundary.
pub(super) fn export_listing_inner(
    snapshot: &ArchiveSnapshot,
    request: &ListingRequest,
    format: ListingFormat,
    destination: &Path,
    limits: &ListingLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
    before_publish: impl FnOnce(),
) -> Result<ListingReport, ArchiveError> {
    let started = Instant::now();
    verify_metadata(snapshot, limits, cancel, progress, started)?;
    let target = Arc::new(DestinationParent::open_file(
        destination,
        "choose a new listing filename under an existing parent",
    )?);
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => return Err(target.exists_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let (stage, file) = ListingStage::new(&target, cancel)?;
    // Held while the names are checked against it. FAT on macOS gives a file
    // another number once it has data, so its identity is read again then.
    let held = file.try_clone()?.into_std();
    let remaining = limits
        .operation_timeout
        .checked_sub(started.elapsed())
        .ok_or_else(|| ArchiveError::LimitExceeded("listing timeout".into()))?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    let report = write_listing_with_progress(
        snapshot,
        request,
        format,
        &ListingLimits {
            operation_timeout: remaining,
            ..limits.clone()
        },
        cancel,
        progress,
        &mut writer,
    )?;
    writer.flush()?;
    crate::durable::sync_all(writer.get_ref())?;
    drop(writer);
    before_publish();
    // Recheck after flush, immediately before the one-way publication boundary.
    verify_metadata(snapshot, limits, cancel, progress, started)?;
    stage.verify()?;
    if !names(&stage.directory, Path::new("listing"), &held) {
        return Err(ArchiveError::DestinationChanged);
    }
    cancel.check()?;
    if started.elapsed() > limits.operation_timeout {
        return Err(ArchiveError::LimitExceeded("listing timeout".into()));
    }
    place_new(&stage.directory, Path::new("listing"), &held, &target)?;
    Ok(report)
}

struct ListingStage {
    directory: Arc<Dir>,
    identity: Arc<Handle>,
    cleanup: ListingLocation,
}

struct ListingLocation {
    target: Arc<DestinationParent>,
    home: Arc<StageHome>,
    leaf: PathBuf,
    verified: bool,
    #[cfg(unix)]
    active_identity: Arc<Handle>,
}

impl ListingStage {
    fn new(
        target: &Arc<DestinationParent>,
        cancel: &CancellationToken,
    ) -> Result<(Self, File), ArchiveError> {
        let mut random = [0; 16];
        getrandom::fill(&mut random)
            .map_err(|error| ArchiveError::Io(format!("temporary listing name: {error}")))?;
        let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let leaf = PathBuf::from(format!(".arcforge-listing-{name}"));
        // Forced termination must not miss a stage between creating its
        // directory and opening the only file allowed inside it.
        #[cfg(unix)]
        let mut active = active_listing_stages();
        cancel.check()?;
        target.verify_parent()?;
        let home = Arc::new(StageHome::create(target, &leaf)?);
        let directory = Arc::new(home.folder(target).0.open_dir_nofollow(&leaf)?);
        let identity = Arc::new(directory_identity(&directory)?);
        #[cfg(unix)]
        active.push(ActiveListingStage {
            target: Arc::clone(target),
            home: Arc::clone(&home),
            directory: Arc::clone(&directory),
            identity: Arc::clone(&identity),
            leaf: leaf.clone(),
        });
        let stage = Self {
            directory,
            #[cfg(unix)]
            identity: Arc::clone(&identity),
            #[cfg(not(unix))]
            identity,
            cleanup: ListingLocation {
                target: Arc::clone(target),
                home,
                leaf,
                verified: false,
                #[cfg(unix)]
                active_identity: identity,
            },
        };
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            // The permissions of any new file, in a folder that is private.
            options.mode(NEW_FILE);
        }
        let file = stage.directory.open_with("listing", &options);
        #[cfg(unix)]
        drop(active);
        Ok((stage, file?))
    }
    fn verify(&self) -> Result<(), ArchiveError> {
        self.cleanup
            .home
            .verify(&self.cleanup.target, &self.cleanup.leaf, &self.identity)
    }
}

impl Drop for ListingStage {
    fn drop(&mut self) {
        let _ = remove_staged(&self.directory, Path::new("listing"));
        self.cleanup.verified = self.verify().is_ok();
    }
}

impl Drop for ListingLocation {
    fn drop(&mut self) {
        #[cfg(unix)]
        let mut active = active_listing_stages();
        if self.verified {
            remove_stage(self.home.folder(&self.target).0, &self.leaf);
        }
        #[cfg(unix)]
        active.retain(|stage| !Arc::ptr_eq(&stage.identity, &self.active_identity));
    }
}

#[cfg(unix)]
struct ActiveListingStage {
    target: Arc<DestinationParent>,
    home: Arc<StageHome>,
    directory: Arc<Dir>,
    identity: Arc<Handle>,
    leaf: PathBuf,
}

#[cfg(unix)]
static LISTING_STAGES: Mutex<Vec<ActiveListingStage>> = Mutex::new(Vec::new());

#[cfg(unix)]
fn active_listing_stages() -> MutexGuard<'static, Vec<ActiveListingStage>> {
    LISTING_STAGES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Delete interrupted listing stages by their original destination and directory
/// capabilities. Unix can unlink the staged file even if its writer is blocked.
/// Keep the returned guard until the process exits to prevent new listing stages.
#[cfg(unix)]
pub fn remove_active_listing_stages() -> ListingStagesRemoved {
    let mut active = active_listing_stages();
    for stage in active.drain(..) {
        let _ = remove_staged(&stage.directory, Path::new("listing"));
        if stage
            .home
            .verify(&stage.target, &stage.leaf, &stage.identity)
            .is_ok()
        {
            let _ = stage.home.folder(&stage.target).0.remove_dir(&stage.leaf);
        }
    }
    ListingStagesRemoved { _active: active }
}

/// Holds back new listing stages after forced command cleanup.
#[cfg(unix)]
#[must_use = "hold the guard until the process exits"]
pub struct ListingStagesRemoved {
    _active: MutexGuard<'static, Vec<ActiveListingStage>>,
}

/// Read the listing again to check that the source has not changed. This is
/// part of the export, so only the export's own limits bound it.
fn verify_metadata(
    snapshot: &ArchiveSnapshot,
    limits: &ListingLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
    started: Instant,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    let remaining = limits
        .operation_timeout
        .checked_sub(started.elapsed())
        .ok_or_else(|| ArchiveError::LimitExceeded("listing timeout".into()))?;
    progress.report(WorkProgress::verifying());
    snapshot.session.verify_metadata(
        &ArchiveLimits {
            max_entries: u64::try_from(limits.max_entries).unwrap_or(u64::MAX),
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: remaining,
            ..ArchiveLimits::user_started()
        },
        cancel,
    )
}
