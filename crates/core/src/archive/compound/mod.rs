//! Read-only compound storage. The directory is a hierarchy of storages
//! and named byte streams, independent of the program that wrote them.
mod directory;
mod installer;
mod layout;
mod session;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource,
};
use super::source::{HostFile, ReadSource, SidecarAccess};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    CancellationToken, EntryFacts, EntryId, EntryKind, FilenamePolicy, FormatCapabilities,
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope, ModifiedTime, NameProvenance, NameResolution, NameState,
    OpenPhase, OpenProgress, OpenProgressSink, ProviderDescriptor,
};
use directory::hex;
use installer::Payload;
use layout::{Opening, SIGNATURE};

pub(super) const PROVIDER: &str = "compound-rs";
const FORMAT: &str = "ole-cfb";
const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract stream bytes and storage folders with filesystem defaults. Compound file properties stay in the document.",
    &[
        EXTRACT_DEFAULT,
        MetadataRuleGroup {
            scope: MetadataScope::ExtractionOutputs,
            rules: &[
                MetadataRule {
                    field: MetadataField::OtherTimes,
                    action: MetadataAction::Drop,
                    description: "Show directory times as stored without applying them.",
                },
                MetadataRule {
                    field: MetadataField::ExtraFields,
                    action: MetadataAction::Drop,
                    description: "Class identifiers and state bits describe the object inside the document.",
                },
                MetadataRule {
                    field: MetadataField::LinksAndSpecialFiles,
                    action: MetadataAction::Unsupported,
                    description: "Only streams and storages are exported.",
                },
            ],
        },
    ],
);

pub(super) struct CompoundProvider;

impl CompoundProvider {
    pub(super) fn describe() -> ProviderDescriptor {
        let storage = FormatCapabilities {
            id: FORMAT.into(),
            label: "OLE compound storage".into(),
            extension: "cfb".into(),
            operations: vec![
                ArchiveCapability::List,
                ArchiveCapability::Info,
                ArchiveCapability::Preview,
                ArchiveCapability::Extract,
                ArchiveCapability::Test,
                ArchiveCapability::Hash,
            ],
            preview_compression: vec!["stored".into()],
            extraction_compression: vec!["stored".into()],
            write_compression: Vec::new(),
            write_encryption: Vec::new(),
            encrypted_content: false,
            encrypted_headers: false,
            multi_disk: false,
            solid_streams: false,
            metadata_policies: vec![POLICY],
            write: false,
        };
        let msi = FormatCapabilities {
            id: installer::FORMAT.into(),
            label: "Windows Installer database or merge module".into(),
            extension: "msi".into(),
            preview_compression: vec!["stored".into(), "mszip".into(), "lzx".into()],
            extraction_compression: vec!["stored".into(), "mszip".into(), "lzx".into()],
            solid_streams: true,
            ..storage.clone()
        };
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![storage, msi],
        }
    }
}

impl ArchiveProvider for CompoundProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(SIGNATURE)
    }
    fn meters_reads(&self) -> bool {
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
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        open_source(source, None, limits, cancel, progress)
    }
    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        match placement {
            ArchivePlacement::Whole => {
                open_source(source, sidecars, limits, cancel, progress).map(Some)
            }
            ArchivePlacement::AfterProgram { .. } => Ok(None),
        }
    }
}

fn open_source(
    source: ProviderSource,
    sidecars: Option<&SidecarAccess>,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    let started = Instant::now();
    cancel.check()?;
    let marked = source.file.try_clone()?;
    let host = HostFile::from_open(source.path, source.file, None, true)?;
    let mut document = Opening {
        source: Arc::new(host),
        meter: source.meter.clone(),
        limits,
        cancel,
        progress,
        started,
        read: 0,
        hash: Default::default(),
    }
    .parse()?;
    let projection = if document.root_class == installer::DATABASE {
        Some(installer::project(
            &mut document,
            source.meter,
            sidecars,
            limits,
            cancel,
            started,
        )?)
    } else {
        None
    };
    let mut entries = Vec::new();
    for member in &document.members {
        cancel.check()?;
        let path = if projection.is_some() {
            installer::raw_path(member)
        } else {
            member.path.clone()
        };
        entries.push(entry(
            entries.len() as EntryId,
            path,
            hex(&member.slot.raw),
            member.stream.len,
            member.slot.storage,
            member.slot.at,
        ));
    }
    if let Some(index) = &projection {
        for item in &index.items {
            cancel.check()?;
            let mut shown = entry(
                entries.len() as EntryId,
                item.path.clone(),
                String::new(),
                item.size,
                matches!(item.payload, Payload::Directory),
                0,
            );
            match &item.payload {
                Payload::Unavailable(e) => {
                    shown.warnings.push(e.to_string());
                    shown.container.codec = None;
                    shown.container.packed_size = None;
                }
                Payload::Cabinet { set, index, .. } => {
                    let folder = set.files[*index].folder;
                    shown.container.codec = set.folders[folder].method.codec().map(str::to_owned);
                    shown.container.packed_size = None;
                    shown.compressed_size = 0;
                }
                Payload::Table(_) => {
                    shown.container.codec = None;
                    shown.container.packed_size = None;
                }
                Payload::Directory | Payload::Loose(_) => {}
            }
            entries.push(shown);
        }
    }
    let mut seen = BTreeMap::new();
    let mut total = 0u64;
    for i in 0..entries.len() {
        cancel.check()?;
        if started.elapsed() >= limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded(
                "compound directory listing time".into(),
            ));
        }
        let (first, warned) = seen
            .entry(entries[i].name.display.clone())
            .or_insert((i, false));
        if *first != i {
            let warning =
                |other| format!("This path also occurs at entry {other}. Choose the entry by ID.");
            if !*warned {
                entries[*first].warnings.push(warning(i));
                *warned = true;
            }
            entries[i].warnings.push(warning(*first));
        }
        total = total
            .checked_add(entries[i].size)
            .ok_or_else(|| layout::bad("total size overflow"))?;
    }
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        entries.len() as u64,
        Some(entries.len() as u64),
    ));
    document.source.check_unchanged()?;
    cancel.check()?;
    Ok(OpenedArchive {
        format: if projection.is_some() {
            installer::FORMAT
        } else {
            FORMAT
        }
        .into(),
        metadata_revision: document.revision.clone(),
        disabled: Vec::new(),
        contents: ArchiveContents {
            entries,
            compressed_size: document.source.len(),
            uncompressed_size: total,
            comment_hex: String::new(),
            warnings: projection
                .as_ref()
                .map(|index| index.warnings.clone())
                .unwrap_or_default(),
        },
        session: Arc::new(session::CompoundSession {
            document,
            marked,
            projection,
        }),
    })
}
fn entry(
    id: EntryId,
    path: String,
    raw: String,
    size: u64,
    storage: bool,
    at: u64,
) -> ArchiveEntry {
    let name = NameResolution {
        display: path,
        encoding: None,
        provenance: NameProvenance::SourceName,
        state: NameState::Resolved,
        diagnostics: Vec::new(),
        candidates: Vec::new(),
        selected_candidate: None,
    };
    ArchiveEntry {
        id,
        raw_name_hex: raw.clone(),
        raw_local_name_hex: raw,
        raw_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        raw_local_extra_hex: String::new(),
        flags: 0,
        local_flags: 0,
        compressed_size: size,
        size,
        compression_method: 0,
        crc32: 0,
        kind: if storage {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        unix_mode: None,
        posix_permissions: None,
        is_directory: storage,
        encrypted: false,
        local_header_offset: at,
        modified: None,
        modified_time: ModifiedTime::default(),
        warnings: Vec::new(),
        container: EntryFacts {
            size: Some(size),
            packed_size: Some(size),
            checksums: Vec::new(),
            codec: Some("stored".into()),
        },
        link: None,
        name,
    }
}
