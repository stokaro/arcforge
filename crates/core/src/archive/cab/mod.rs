//! Microsoft Cabinet files and cabinet sets (#86).
//!
//! The container is ArcForge's own reader of MS-CAB: the header, folders,
//! files and data blocks, with every count and offset checked against the
//! cabinet's length, and the checksum of each data block compared when it
//! is read. Stored and MSZIP folders are decoded here (MSZIP with flate2's
//! inflate, which the ZIP provider uses too), LZX folders with `lzxd`, and
//! Quantum folders with ArcForge's own decoder, `arcforge-quantum`. A set
//! opens from any of its cabinets: the
//! ones before and after it are found through the names each cabinet
//! records, by the resolver of files beside an archive (#84). An MSI
//! package (#90) reads its cabinets through [`set::CabinetSet`] and
//! [`decode::FolderReader`], from streams of its own ([`bytes`]).
//! `docs/cab.md` records the sources, the choices and what the reference
//! tools do.

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource,
};
use super::self_extracting::{self, Format};
use super::source::{HostFile, Parts, ReadMeter, ReadSource, SidecarAccess, SourceSlice};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy,
    FormatCapabilities, FormatDetail, MetadataAction, MetadataField, MetadataOperation,
    MetadataPolicy, MetadataRule, MetadataRuleGroup, MetadataScope, OpenPhase, OpenProgress,
    OpenProgressSink, ProviderDescriptor,
};

pub(in crate::archive) mod bytes;
mod checksum;
pub(in crate::archive) mod decode;
pub(in crate::archive) mod format;
mod listing;
mod policy;
mod session;
mod write;
pub use policy::CAB_CREATE_POLICY;
pub(super) use write::{check_creation, create_cabinet, create_parts, new_destination};
pub(in crate::archive) mod set;
#[cfg(test)]
mod tests;

use bytes::{host_cabinet, part_cabinet};
use format::Cabinet;
pub(super) use format::length_behind_program;
use session::CabSession;
use set::{CabinetSet, SetOpening};

/// The provider's ID in descriptors and support records.
pub const CAB_PROVIDER: &str = "cab-rs";

/// The codecs ArcForge decodes, by their support record IDs.
pub(super) const READ_CODECS: [&str; 4] = ["stored", "mszip", "lzx", "quantum"];

const SHARED: MetadataRuleGroup = MetadataRuleGroup {
    scope: MetadataScope::ExtractionOutputs,
    rules: &[
        MetadataRule {
            field: MetadataField::OtherTimes,
            action: MetadataAction::Unsupported,
            description: "A cabinet records one time for each file.",
        },
        MetadataRule {
            field: MetadataField::ExtraFields,
            action: MetadataAction::Unsupported,
            description: "The read-only, hidden, system and run-after-extraction attributes are shown in Info and not applied.",
        },
        MetadataRule {
            field: MetadataField::LinksAndSpecialFiles,
            action: MetadataAction::Unsupported,
            description: "A cabinet holds only files; folders come from the files' paths.",
        },
    ],
};

const EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extraction uses filesystem times and default output permissions. The time of each file, an MS-DOS local time, is restored only when selected.",
    &[EXTRACT_DEFAULT, SHARED],
);

fn variant() -> FormatCapabilities {
    let codecs: Vec<String> = READ_CODECS.iter().map(|&codec| codec.to_owned()).collect();
    FormatCapabilities {
        id: "cab".into(),
        label: "CAB".into(),
        extension: "cab".into(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Create,
            ArchiveCapability::Hash,
            ArchiveCapability::ReinterpretNames,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: vec!["stored".into()],
        write_encryption: Vec::new(),
        encrypted_content: false,
        encrypted_headers: false,
        multi_disk: true,
        solid_streams: true,
        metadata_policies: vec![EXTRACT_POLICY, RESTORE_TIMES, CAB_CREATE_POLICY],
        write: true,
    }
}

pub(super) const FORMAT: &str = "cab";

pub(super) struct CabProvider;

impl CabProvider {
    pub(super) fn describe() -> ProviderDescriptor {
        ProviderDescriptor {
            id: CAB_PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![variant()],
        }
    }
}

impl ArchiveProvider for CabProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        format::is_cabinet(prefix)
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
        // A cabinet has no encryption.
        _password: Option<&super::ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        open(
            Place::File(source),
            None,
            policy,
            limits,
            (cancel, &OpenProgressSink::default()),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        open(
            Place::File(source),
            None,
            policy,
            limits,
            (cancel, progress),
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
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        match placement {
            ArchivePlacement::Whole => {
                let place = Place::File(source);
                open(place, sidecars, policy, limits, (cancel, progress)).map(Some)
            }
            ArchivePlacement::AfterProgram { start } => {
                let ProviderSource { path, file, meter } = source;
                let handle = file.try_clone()?;
                let host = HostFile::from_open(path.clone(), file, None, true)?;
                let host: Arc<dyn ReadSource> = Arc::new(host);
                let format = Format::Cab;
                let found = self_extracting::archive(
                    Arc::clone(&host),
                    format,
                    start,
                    &meter,
                    limits,
                    cancel,
                )?;
                let Some((behind, start)) = found else {
                    return Ok(None);
                };
                // The rest of the program can be behind it.
                let mut header = [0; format::HEADER];
                let room = behind.len();
                host_cabinet(behind, meter.counter(), "").read_exact_at(0, &mut header)?;
                let length =
                    length_behind_program(&header, room).ok_or(ArchiveError::SourceChanged)?;
                let cabinet = Arc::new(SourceSlice::new(host, start, length)?);
                let place = Place::Behind {
                    path,
                    file: handle,
                    meter,
                    cabinet,
                    start,
                };
                open(place, None, policy, limits, (cancel, progress)).map(Some)
            }
        }
    }

    fn reads_sets(&self) -> bool {
        true
    }

    /// The volumes of one cabinet that was cut. Cabinets that name each
    /// other are found by [`Self::open_with_sidecars`].
    fn open_set(
        &self,
        mut selected: ProviderSource,
        set: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        selected.meter = meter.clone();
        opened(read_cabinet_of(
            Place::File(selected),
            Some(set),
            None,
            policy,
            limits,
            (cancel, progress),
        )?)
    }
}

/// What the open has used of the metadata limit and the entry count.
struct Charges<'a> {
    limits: &'a ArchiveLimits,
    metadata: std::cell::Cell<u64>,
    files: std::cell::Cell<u64>,
}

impl Charges<'_> {
    /// Count the records `cabinet` holds in memory.
    fn charge(&self, cabinet: &Cabinet) -> Result<(), ArchiveError> {
        let records = cabinet
            .files
            .iter()
            .map(|file| 48 + file.name.len() as u64)
            .chain(
                cabinet
                    .folders
                    .iter()
                    .map(|folder| 48 + 16 * folder.pieces.len() as u64),
            )
            .fold(
                cabinet.header.reserve.len() as u64 + 512,
                u64::saturating_add,
            );
        let metadata = self.metadata.get().saturating_add(records);
        if metadata > self.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded("cabinet metadata bytes".into()));
        }
        self.metadata.set(metadata);
        let files = self.files.get() + cabinet.files.len() as u64;
        if files > self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("entry count".into()));
        }
        self.files.set(files);
        Ok(())
    }
}

/// Where the bytes of the cabinet are.
enum Place {
    File(ProviderSource),
    /// Behind the program in the file at `path`, or in it.
    Behind {
        path: PathBuf,
        file: File,
        meter: ReadMeter,
        cabinet: Arc<dyn ReadSource>,
        start: u64,
    },
}

fn open(
    source: Place,
    sidecars: Option<&SidecarAccess>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    control: (&CancellationToken, &OpenProgressSink),
) -> Result<OpenedArchive, ArchiveError> {
    opened(read_cabinet(source, sidecars, policy, limits, control)?)
}

fn opened(
    (contents, metadata_revision, session): (ArchiveContents, String, CabSession),
) -> Result<OpenedArchive, ArchiveError> {
    Ok(OpenedArchive {
        format: "cab".into(),
        metadata_revision,
        contents,
        disabled: Vec::new(),
        session: Arc::new(session),
    })
}

fn read_cabinet(
    place: Place,
    sidecars: Option<&SidecarAccess>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    control: (&CancellationToken, &OpenProgressSink),
) -> Result<(ArchiveContents, String, CabSession), ArchiveError> {
    read_cabinet_of(place, None, sidecars, policy, limits, control)
}

/// [`read_cabinet`], with its bytes from `whole` where it is in parts, whose
/// first one is the file of `place`.
fn read_cabinet_of(
    place: Place,
    whole: Option<Arc<dyn ReadSource>>,
    sidecars: Option<&SidecarAccess>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    (cancel, progress): (&CancellationToken, &OpenProgressSink),
) -> Result<(ArchiveContents, String, CabSession), ArchiveError> {
    let (ProviderSource { path, file, meter }, behind) = match place {
        Place::File(source) => (source, None),
        Place::Behind {
            path,
            file,
            meter,
            cabinet,
            start,
        } => (ProviderSource { path, file, meter }, Some((cabinet, start))),
    };
    let start = behind.as_ref().map_or(0, |(_, start)| *start);
    let before = meter.total();
    let read = meter.counter();
    let marked: File = file.try_clone()?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let charges = Charges {
        limits,
        metadata: std::cell::Cell::new(0),
        files: std::cell::Cell::new(0),
    };
    let cancelled = || cancel.check();
    let (selected, parts) = match (sidecars, behind) {
        (_, Some((cabinet, _))) => (host_cabinet(cabinet, Arc::clone(&read), &name), None),
        (Some(access), None) => {
            let parts = Parts::new(
                Arc::clone(&access.resolver),
                Arc::clone(&read),
                &access.budget,
            );
            let selected = parts.push_selected(&path, file)?;
            (part_cabinet(selected, &name), Some((parts, access)))
        }
        (None, None) => {
            let host = match whole {
                Some(whole) => whole,
                None => Arc::new(HostFile::from_open(path.clone(), file, None, true)?),
            };
            (host_cabinet(host, Arc::clone(&read), &name), None)
        }
    };
    let selected = Cabinet::read(selected, &cancelled)?;
    charges.charge(&selected)?;
    progress.report(OpenProgress::bytes(
        OpenPhase::Reading,
        meter.total() - before,
        None,
    ));
    let mut warnings = Vec::new();
    let linked = selected.header.previous.is_some() || selected.header.next.is_some();
    let cabinets = match (&parts, linked) {
        (Some((parts, access)), true) => set::walk(
            selected,
            &SetOpening {
                parts,
                access,
                cancel,
                charge: &|cabinet: &Cabinet| charges.charge(cabinet),
            },
        )?,
        (None, true) => {
            warnings.push(
                "The cabinet is one of a set and is read alone, as it is inside another file: files that start or go on in the other cabinets cannot be read."
                    .to_owned(),
            );
            vec![selected]
        }
        (_, false) => vec![selected],
    };
    let set = CabinetSet::join(cabinets, &cancelled)?;
    cancel.check()?;
    let entries = listing::entries(&set, policy, (cancel, progress))?;
    let mut damage = Vec::new();
    let mut unlisted = Vec::new();
    for cabinet in &set.cabinets {
        let name = cabinet.name();
        for problem in &cabinet.damage {
            damage.push(format!("“{name}”: {problem}."));
        }
        if let Some((at, length)) = cabinet.after {
            unlisted.push(format!(
                "“{name}” has {length} bytes after the cabinet ends at {at}, which are no part of it"
            ));
        }
    }
    warnings.extend(damage.iter().cloned());
    warnings.extend(unlisted.iter().map(|text| format!("{text}.")));
    let mut facts = facts(&set);
    facts.extend(self_extracting::details(start));
    let checks = checks(&set);
    let revision = revision(&set, &entries);
    let uncompressed_size = entries
        .iter()
        .map(|entry| entry.size)
        .fold(0_u64, u64::saturating_add);
    let compressed_size = set.cabinets.iter().map(|cabinet| cabinet.file.len()).sum();
    let opened_read = meter.total() - before;
    progress.finish(OpenProgress {
        entries: entries.len() as u64,
        ..OpenProgress::bytes(OpenPhase::Reading, opened_read, Some(opened_read))
    });
    Ok((
        ArchiveContents {
            entries,
            compressed_size,
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        revision,
        CabSession {
            path,
            file: Mutex::new(marked),
            set,
            parts: parts.map(|(parts, _)| parts),
            opened_read,
            facts,
            checks,
            damage: (!damage.is_empty()).then(|| damage.join(" ")),
            unlisted: (!unlisted.is_empty()).then(|| unlisted.join("; ")),
        },
    ))
}

/// Include the checksums even when another container selects the files.
pub(super) fn hash_volumes(set: &CabinetSet, revision: &mut sha2::Sha256) {
    use sha2::Digest;
    for cabinet in &set.cabinets {
        revision.update(cabinet.file.len().to_le_bytes());
        revision.update(cabinet.header.length.to_le_bytes());
        revision.update(cabinet.header.set_id.to_le_bytes());
        revision.update(cabinet.header.index.to_le_bytes());
        for folder in &cabinet.folders {
            revision.update(folder.data_at.to_le_bytes());
            revision.update(folder.method.bits().to_le_bytes());
            for piece in &folder.pieces {
                revision.update(piece.checksum.to_le_bytes());
            }
        }
    }
}

/// A fingerprint of what the open read, to tell a changed set apart.
fn revision(set: &CabinetSet, entries: &[super::ArchiveEntry]) -> String {
    use sha2::{Digest, Sha256};
    let mut revision = Sha256::new();
    revision.update(b"cab");
    hash_volumes(set, &mut revision);
    for entry in entries {
        revision.update(entry.local_header_offset.to_le_bytes());
        revision.update(entry.size.to_le_bytes());
        revision.update(entry.raw_name_hex.as_bytes());
    }
    revision
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What Info shows for the cabinet or set.
fn facts(set: &CabinetSet) -> Vec<FormatDetail> {
    let first = &set.cabinets[0];
    let mut facts = Vec::new();
    if set.cabinets.len() > 1 {
        facts.push(FormatDetail::list(
            "Cabinets",
            set.cabinets
                .iter()
                .map(|cabinet| cabinet.name().to_owned())
                .collect(),
        ));
    }
    facts.push(FormatDetail::new(
        "Format version",
        format!("{}.{}", first.header.version[1], first.header.version[0]),
    ));
    facts.push(FormatDetail::new("Set ID", first.header.set_id.to_string()));
    if set.cabinets.len() == 1 && (first.header.previous.is_some() || first.header.next.is_some()) {
        facts.push(FormatDetail::new(
            "Place in set",
            format!("cabinet {}", u32::from(first.header.index) + 1),
        ));
        if let Some(previous) = &first.header.previous {
            facts.push(FormatDetail::new("Previous cabinet", previous.name()));
        }
        if let Some(next) = &first.header.next {
            facts.push(FormatDetail::new("Next cabinet", next.name()));
        }
    }
    facts.push(FormatDetail::list(
        "Folders",
        set.folders
            .iter()
            .enumerate()
            .map(|(index, folder)| format!("{}: {}", index + 1, folder.method.label()))
            .collect(),
    ));
    let reserves: Vec<String> = set
        .cabinets
        .iter()
        .filter(|cabinet| {
            !cabinet.header.reserve.is_empty()
                || cabinet.header.folder_reserve > 0
                || cabinet.header.data_reserve > 0
        })
        .map(|cabinet| {
            format!(
                "“{}”: {} bytes in the header, {} in each folder, {} in each data block",
                cabinet.name(),
                cabinet.header.reserve.len(),
                cabinet.header.folder_reserve,
                cabinet.header.data_reserve
            )
        })
        .collect();
    if !reserves.is_empty() {
        facts.push(FormatDetail::list("Reserved space", reserves));
    }
    let signatures: Vec<String> = set
        .cabinets
        .iter()
        .filter_map(|cabinet| {
            cabinet.signature.map(|signature| {
                format!(
                    "“{}”: present, not checked ({} bytes after the cabinet)",
                    cabinet.name(),
                    signature.length
                )
            })
        })
        .collect();
    facts.push(if signatures.is_empty() {
        FormatDetail::new("Authenticode signature", "None".into())
    } else {
        FormatDetail::list("Authenticode signature", signatures)
    });
    facts
}

/// What the open compared, and what reading a file compares.
fn checks(set: &CabinetSet) -> Vec<String> {
    let (blocks, checked) = set.block_counts();
    let mut checks = vec![
        "The headers have no checksum; their counts, offsets and sizes are checked against the cabinet's length.".to_owned(),
        match (blocks, checked) {
            (0, _) => "The cabinet has no data blocks.".to_owned(),
            (blocks, 0) => format!(
                "None of the {blocks} data blocks records a checksum, so the data is read without a check."
            ),
            (blocks, checked) if blocks == checked => format!(
                "Each of the {blocks} data blocks records a checksum, which is compared when the block is read."
            ),
            (blocks, checked) => format!(
                "{checked} of the {blocks} data blocks record a checksum, which is compared when the block is read; a file in the others is reported unverified."
            ),
        },
        "A block checksum covers the data as stored: a cabinet records no checksum of a file's decoded data.".to_owned(),
    ];
    if set
        .cabinets
        .iter()
        .any(|cabinet| cabinet.signature.is_some())
    {
        checks.push(
            "The Authenticode signature is present and not checked: neither opening nor testing says who signed the cabinet."
                .to_owned(),
        );
    }
    if set
        .folders
        .iter()
        .any(|folder| folder.method.unsupported().is_some())
    {
        checks.push(
            "Files in a folder whose method ArcForge does not decode are not read.".to_owned(),
        );
    }
    checks
}
