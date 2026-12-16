//! Read-only compound storage. The directory is a hierarchy of storages
//! and named byte streams, independent of the program that wrote them.
mod directory;
mod layout;
mod session;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use super::registry::{ArchiveContents, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{HostFile, ReadSource};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    CancellationToken, EntryFacts, EntryId, EntryKind, FilenamePolicy, FormatCapabilities,
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope, ModifiedTime, NameProvenance, NameResolution, NameState,
    OpenPhase, OpenProgress, OpenProgressSink, ProviderDescriptor,
};
use directory::{Member, hex};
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
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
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
            }],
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
        let started = Instant::now();
        cancel.check()?;
        let marked = source.file.try_clone()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        let document = Opening {
            source: Arc::new(host),
            meter: source.meter,
            limits,
            cancel,
            progress,
            started,
            read: 0,
            hash: Default::default(),
        }
        .parse()?;
        let mut entries: Vec<ArchiveEntry> = Vec::new();
        let mut seen = BTreeMap::new();
        let mut total = 0u64;
        for (i, member) in document.members.iter().enumerate() {
            cancel.check()?;
            if started.elapsed() >= limits.operation_timeout {
                return Err(ArchiveError::LimitExceeded(
                    "compound directory listing time".into(),
                ));
            }
            let mut item = entry(i as EntryId, member);
            let (first, warned) = seen.entry(&member.path).or_insert((i, false));
            if *first != i {
                let warning = |other| {
                    format!("This path also occurs at entry {other}. Choose the entry by ID.")
                };
                if !*warned {
                    entries[*first].warnings.push(warning(i));
                    *warned = true;
                }
                item.warnings.push(warning(*first));
            }
            total = total
                .checked_add(item.size)
                .ok_or_else(|| layout::bad("total size overflow"))?;
            entries.push(item);
        }
        progress.finish(OpenProgress::entries(
            OpenPhase::Listing,
            entries.len() as u64,
            Some(entries.len() as u64),
        ));
        document.source.check_unchanged()?;
        cancel.check()?;
        Ok(OpenedArchive {
            format: FORMAT.into(),
            metadata_revision: document.revision.clone(),
            disabled: Vec::new(),
            contents: ArchiveContents {
                entries,
                compressed_size: document.source.len(),
                uncompressed_size: total,
                comment_hex: String::new(),
                warnings: Vec::new(),
            },
            session: Arc::new(session::CompoundSession { document, marked }),
        })
    }
}

fn entry(id: EntryId, member: &Member) -> ArchiveEntry {
    let slot = &member.slot;
    let size = member.stream.len;
    let raw = hex(&slot.raw);
    let name = NameResolution {
        display: member.path.clone(),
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
        kind: if slot.storage {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        unix_mode: None,
        posix_permissions: None,
        is_directory: slot.storage,
        encrypted: false,
        local_header_offset: slot.at,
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
