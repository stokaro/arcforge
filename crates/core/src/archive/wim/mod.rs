//! Windows imaging files: WIM, split WIM and ESD (#87).
//!
//! The reader is ArcForge's own, with the codecs adapted from burnout-wim
//! 3.4.1. A file holds images; each image is a tree of files that name their
//! data by its SHA-1, so images share the data they have in common. Every
//! table is checked against the file's length as it is read, and every read of
//! data compares its SHA-1. `docs/wim.md` says what is read, written and left
//! out, and `docs/decisions/wim-provider.md` why.

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use super::cab::bytes::{host_cabinet, part_cabinet};
use super::registry::{
    ArchiveContents, ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource,
};
use super::source::{
    HostFile, Parts, ReadMeter, ReadSource, SidecarAccess, SourceSlice, SourceWindow,
};
use super::write_budget::WriteBudget;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy,
    FormatCapabilities, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderDescriptor,
};

mod blobs;
mod codec;
mod create;
mod header;
mod listing;
mod metadata;
mod options;
mod policy;
mod resource;
mod rewrite;
mod session;
mod set;
#[cfg(test)]
mod tests;
mod tree;
mod write;
mod write_policy;
mod xml;

use codec::Codec;
use listing::{Listing, ReadImage};
use resource::Decoding;
use session::{Budget, WimSession};
use set::{Opening, WimSet};
use xml::ImageXml;

pub(super) use create::{check_creation, create_image, new_destination};
// NTFS has the same attributes, links and chunks.
pub(super) use listing::{attribute_names, link_target};
pub(super) use metadata::{JUNCTION_TAG, SYMLINK_TAG};
pub use options::{WimCompression, WimWriteOptions};
pub use write_policy::{WIM_CREATE_POLICY, WIM_REWRITE_POLICY, WIM_UPDATE_POLICY};

/// The provider's ID in descriptors and support records.
pub const WIM_PROVIDER: &str = "wim-rs";

/// The codecs ArcForge decodes, by their support record IDs.
const READ_CODECS: [&str; 4] = ["stored", "xpress", "lzx", "lzms"];

/// The codecs ArcForge writes. A WIM is created or edited with the one its
/// header names, and an LZMS one only read.
const WRITE_CODECS: [&str; 3] = ["stored", "xpress", "lzx"];

/// The most an image's XML takes: Windows' own is a few kilobytes an image.
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;

/// Decode one chunk of a file that Windows compressed on an NTFS volume, with
/// LZX or else XPRESS. `output` has the size of the decoded chunk.
pub(super) fn decode_system_chunk(
    lzx: bool,
    input: &[u8],
    output: &mut [u8],
) -> Result<(), String> {
    let codec = if lzx { Codec::Lzx } else { Codec::Xpress };
    codec::ChunkDecoder::default().decode(codec, 1 << 15, input, output, &mut || true)
}

fn variant() -> FormatCapabilities {
    let codecs: Vec<String> = READ_CODECS.iter().map(|&codec| codec.to_owned()).collect();
    FormatCapabilities {
        id: "wim".into(),
        label: "WIM".into(),
        extension: "wim".into(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Create,
            ArchiveCapability::Extract,
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::NewFolder,
            ArchiveCapability::Test,
            ArchiveCapability::AddFiles,
            ArchiveCapability::Hash,
            ArchiveCapability::SaveCopy,
            ArchiveCapability::ReplaceArchive,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: WRITE_CODECS.iter().map(|&codec| codec.to_owned()).collect(),
        write_encryption: Vec::new(),
        encrypted_content: false,
        encrypted_headers: false,
        multi_disk: true,
        solid_streams: true,
        metadata_policies: vec![
            WIM_CREATE_POLICY,
            policy::EXTRACT,
            policy::EXTRACT_WITH_METADATA,
            WIM_REWRITE_POLICY,
            WIM_UPDATE_POLICY,
        ],
        write: true,
    }
}

pub(super) struct WimProvider;

impl WimProvider {
    pub(super) fn describe() -> ProviderDescriptor {
        ProviderDescriptor {
            id: WIM_PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![variant()],
        }
    }
}

type Controls<'a> = (&'a CancellationToken, &'a OpenProgressSink);

impl ArchiveProvider for WimProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        header::recognizes(prefix)
    }

    fn meters_reads(&self) -> bool {
        true
    }

    /// A split image has its other parts beside it.
    fn needs_sidecars(&self, _format: &str) -> bool {
        true
    }

    fn reads_windows(&self) -> bool {
        true
    }

    fn reads_mapped(&self) -> bool {
        true
    }

    fn reads_sets(&self) -> bool {
        true
    }

    /// The volumes of one image that was cut. The parts of a split image
    /// are found by [`Self::open_with_sidecars`].
    fn open_set(
        &self,
        selected: ProviderSource,
        set: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let ProviderSource { path, file, .. } = selected;
        let bytes = host_cabinet(set, meter.counter(), &file_name(&path));
        read(
            Selected {
                bytes,
                path,
                file,
                whole: false,
            },
            None,
            meter,
            limits,
            (cancel, progress),
        )
    }

    fn open(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        // An encrypted ESD is refused: no password opens one.
        _password: Option<&super::ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        open(
            source,
            None,
            None,
            limits,
            (cancel, &OpenProgressSink::default()),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        open(source, None, None, limits, (cancel, progress))
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        match placement {
            ArchivePlacement::Whole => {
                open(source, None, sidecars, limits, (cancel, progress)).map(Some)
            }
            ArchivePlacement::AfterProgram { .. } => Ok(None),
        }
    }

    fn open_window(
        &self,
        mut source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        source.meter = meter.clone();
        open(source, Some(window), None, limits, (cancel, progress))
    }

    fn open_mapped(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        _: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let origin = source
            .image_origin()
            .ok_or_else(|| ArchiveError::Unsupported("the image's own file is not known".into()))?;
        let (path, file) = (origin.path.clone(), origin.file.try_clone()?);
        let name = file_name(&path);
        let bytes = host_cabinet(source, meter.counter(), &name);
        read(
            Selected {
                bytes,
                path,
                file,
                whole: false,
            },
            None,
            meter,
            limits,
            (cancel, progress),
        )
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What an open has used of the metadata limit and the entry count.
struct Charges<'a> {
    limits: &'a ArchiveLimits,
    metadata: Cell<u64>,
    entries: Cell<u64>,
}

impl<'a> Charges<'a> {
    fn new(limits: &'a ArchiveLimits) -> Self {
        Self {
            limits,
            metadata: Cell::new(0),
            entries: Cell::new(0),
        }
    }

    /// Count `bytes` of metadata held in memory.
    fn charge(&self, bytes: u64) -> Result<(), ArchiveError> {
        let total = self.metadata.get().saturating_add(bytes);
        if total > self.limits.max_metadata_bytes {
            return Err(ArchiveError::LimitExceeded("WIM metadata bytes".into()));
        }
        self.metadata.set(total);
        Ok(())
    }

    fn room(&self) -> u64 {
        self.limits.max_metadata_bytes - self.metadata.get()
    }

    /// Whether an image may have `entries` more.
    fn check_entries(&self, entries: u64) -> Result<(), ArchiveError> {
        if self.entries.get().saturating_add(entries) > self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("entry count".into()));
        }
        Ok(())
    }

    fn count_entries(&self, entries: u64) -> Result<(), ArchiveError> {
        self.check_entries(entries)?;
        self.entries.set(self.entries.get() + entries);
        Ok(())
    }
}

/// The file an open was given.
struct Selected {
    bytes: super::cab::bytes::CabinetFile,
    path: std::path::PathBuf,
    /// A handle on the file, for its download mark.
    file: std::fs::File,
    /// The WIM is that whole file, and not part of another.
    whole: bool,
}

fn open(
    source: ProviderSource,
    window: Option<SourceWindow>,
    sidecars: Option<&SidecarAccess>,
    limits: &ArchiveLimits,
    control: Controls<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let ProviderSource { path, file, meter } = source;
    let marked = file.try_clone()?;
    let name = file_name(&path);
    let mut resolver = None;
    let whole = window.is_none();
    let bytes = match sidecars {
        Some(access) => {
            let parts = Parts::new(
                Arc::clone(&access.resolver),
                meter.counter(),
                &access.budget,
            );
            let selected = parts.push_selected(&path, file)?;
            resolver = Some((parts, access));
            part_cabinet(selected, &name)
        }
        None => {
            let host: Arc<dyn ReadSource> =
                Arc::new(HostFile::from_open(path.clone(), file, None, true)?);
            let host = match window {
                Some(window) => Arc::new(SourceSlice::new(host, window.start(), window.len())?),
                None => host,
            };
            host_cabinet(host, meter.counter(), &name)
        }
    };
    let selected = Selected {
        bytes,
        path,
        file: marked,
        whole,
    };
    read(selected, resolver, &meter, limits, control)
}

/// Open a file this process has just written at `path`, to compare it with
/// what it was written from.
fn open_written(
    path: &std::path::Path,
    file: std::fs::File,
    budget: &WriteBudget,
    cancel: &CancellationToken,
) -> Result<(ArchiveContents, String, WimSession), ArchiveError> {
    let host = HostFile::from_open(path.to_owned(), file.try_clone()?, None, false)?;
    let meter = budget.meter();
    let selected = Selected {
        bytes: host_cabinet(Arc::new(host), meter.counter(), &file_name(path)),
        path: path.to_owned(),
        file,
        whole: true,
    };
    let limits = ArchiveLimits {
        decoder_memory: budget.memory(),
        ..ArchiveLimits::user_started()
    };
    read_session(
        selected,
        None,
        meter,
        &limits,
        (cancel, &OpenProgressSink::default()),
    )
}

fn read(
    selected: Selected,
    parts: Option<(Arc<Parts>, &SidecarAccess)>,
    meter: &ReadMeter,
    limits: &ArchiveLimits,
    controls: Controls<'_>,
) -> Result<OpenedArchive, ArchiveError> {
    let (contents, revision, session) = read_session(selected, parts, meter, limits, controls)?;
    let disabled = if session.edit_blocker().is_some() {
        rewrite::EDITING.to_vec()
    } else {
        Vec::new()
    };
    Ok(OpenedArchive {
        format: "wim".into(),
        metadata_revision: revision,
        contents,
        disabled,
        session: Arc::new(session),
    })
}

fn read_session(
    selected: Selected,
    parts: Option<(Arc<Parts>, &SidecarAccess)>,
    meter: &ReadMeter,
    limits: &ArchiveLimits,
    (cancel, progress): Controls<'_>,
) -> Result<(ArchiveContents, String, WimSession), ArchiveError> {
    let before = meter.total();
    let charges = Charges::new(limits);
    let mut decoding = Decoding::new(
        Budget {
            max_read: limits.max_read_bytes,
            read_limit: "archive input bytes",
            deadline: None,
            time_limit: "open time",
            cancel: cancel.clone(),
        }
        .control(),
    );
    let set = set::open(
        selected.bytes,
        &selected.path,
        &Opening {
            parts: parts.as_ref().map(|(parts, access)| (parts, *access)),
            cancel,
            charges: &charges,
        },
        &mut decoding,
    )?;
    progress.report(OpenProgress::bytes(
        OpenPhase::Reading,
        meter.total() - before,
        None,
    ));
    let mut damage = set.damage.clone();
    let mut warnings = Vec::new();
    if set.is_partial() {
        warnings.push(format!(
            "The image is split into {} parts and is read alone, as it is inside another file: files whose data is in the other parts cannot be read.",
            set.total
        ));
    }
    if set.first().header.has(header::FLAG_WRITE_IN_PROGRESS) {
        warnings.push(
            "The program that wrote the file did not close it, so it can be incomplete.".into(),
        );
    }
    let xml = read_xml(&set, &charges, &mut decoding)?;
    let xml = match xml {
        Ok(xml) => xml,
        Err(problem) => {
            damage.push(format!(
                "The XML that names the images cannot be read: {problem}."
            ));
            ImageXml::default()
        }
    };
    if xml.encrypted {
        return Err(ArchiveError::Unsupported(format!(
            "“{}” is an encrypted ESD file, as Windows Update delivers them. Its key is not in the file, so ArcForge cannot read it.",
            set.first().file.name()
        )));
    }
    let images = read_images(&set, &xml, &charges, &mut decoding, (cancel, progress))?;
    for (number, _, _, metadata) in &images {
        if let Err(problem) = metadata {
            damage.push(format!("Image {number} cannot be read: {problem}."));
        }
    }
    let (listing, entries) = Listing::new(images, &set, &mut decoding, (cancel, progress))?;
    let mut missing = 0;
    if !set.is_partial() {
        set.check_bases(listing.data())?;
        missing = without_data(&listing, &set, entries.len());
        warnings.extend(without_base(missing));
    }
    warnings.extend(damage.iter().cloned());
    let revision = revision(&set);
    let uncompressed_size = entries
        .iter()
        .map(|entry| entry.size)
        .fold(0_u64, u64::saturating_add);
    let compressed_size = set.parts.iter().map(|part| part.file.len()).sum();
    let opened_read = meter.total() - before;
    progress.finish(OpenProgress {
        entries: entries.len() as u64,
        ..OpenProgress::bytes(OpenPhase::Reading, opened_read, Some(opened_read))
    });
    let session = WimSession {
        path: selected.path,
        file: Mutex::new(selected.file),
        facts: facts(&set, &listing, &xml),
        checks: checks(&set),
        kinds: entries.iter().map(|entry| entry.kind).collect(),
        listing,
        parts: parts.map(|(parts, _)| parts),
        missing,
        opened_read,
        whole_file: selected.whole,
        xml,
        revision: revision.clone(),
        damage: (!damage.is_empty()).then(|| damage.join(" ")),
        set,
    };
    let contents = ArchiveContents {
        entries,
        compressed_size,
        uncompressed_size,
        comment_hex: String::new(),
        warnings,
    };
    Ok((contents, revision, session))
}

/// How many files have their data neither in the WIM nor in one that was chosen.
fn without_data(listing: &Listing, set: &WimSet, entries: usize) -> u64 {
    (0..entries as super::EntryId)
        .filter_map(|id| listing.dentry(listing.node(id).ok()?)?.data())
        .filter(|hash| set.find(hash).is_none())
        .count() as u64
}

fn without_base(missing: u64) -> Option<String> {
    let files = match missing {
        0 => return None,
        1 => "1 file".into(),
        count => format!("{count} files"),
    };
    Some(format!(
        "The data of {files} is not in this file. A WIM that was made against another one has only what is new, and does not name the one that has the rest."
    ))
}

/// The XML of part 1, or what is wrong with it. A limit or a cancellation
/// ends the open.
fn read_xml(
    set: &WimSet,
    charges: &Charges<'_>,
    decoding: &mut Decoding<'_>,
) -> Result<Result<ImageXml, String>, ArchiveError> {
    let resource = set.first().header.xml;
    if resource.is_empty() {
        return Ok(Ok(ImageXml::default()));
    }
    if resource.original > MAX_XML_BYTES {
        return Ok(Err(format!("it has {} bytes", resource.original)));
    }
    charges.charge(resource.original)?;
    match set.table(decoding, 0, resource, MAX_XML_BYTES) {
        Ok(bytes) => Ok(ImageXml::parse(&bytes)),
        Err(ArchiveError::InvalidArchive(problem) | ArchiveError::Unsupported(problem)) => {
            Ok(Err(problem))
        }
        Err(error) => Err(error),
    }
}

/// The metadata of every image. One that cannot be read is told apart from
/// the others, unless it is the only one.
fn read_images(
    set: &WimSet,
    xml: &ImageXml,
    charges: &Charges<'_>,
    decoding: &mut Decoding<'_>,
    (cancel, progress): Controls<'_>,
) -> Result<Vec<ReadImage>, ArchiveError> {
    let mut images = Vec::with_capacity(set.images.len());
    for index in 0..set.images.len() {
        cancel.check()?;
        let number = index as u32 + 1;
        let (name, modified) = xml.image(number).map_or((String::new(), None), |image| {
            let name = [&image.name, &image.display_name]
                .into_iter()
                .find(|name| !name.is_empty())
                .cloned()
                .unwrap_or_default();
            (name, image.modified.or(image.created))
        });
        let metadata = match read_image(set, index, charges, decoding, (cancel, progress)) {
            Ok(metadata) => Ok(metadata),
            Err(ArchiveError::InvalidArchive(problem) | ArchiveError::Unsupported(problem))
                if set.images.len() > 1 =>
            {
                Err(problem)
            }
            Err(error) => return Err(error),
        };
        images.push((number, name, modified, metadata));
    }
    Ok(images)
}

fn read_image(
    set: &WimSet,
    index: usize,
    charges: &Charges<'_>,
    decoding: &mut Decoding<'_>,
    (cancel, progress): Controls<'_>,
) -> Result<metadata::Metadata, ArchiveError> {
    let size = set.images[index].1.resource.original;
    if size > charges.room() {
        return Err(ArchiveError::LimitExceeded("WIM metadata bytes".into()));
    }
    // Decoded, and twice more as the entries made of it: each entry is read
    // once, takes up to about one and a half times its bytes, and the list of
    // entries grows by doubling.
    charges
        .limits
        .decoder_memory
        .check(size.saturating_mul(3))?;
    let bytes = set.image_metadata(decoding, index, charges.room())?;
    charges.charge(size)?;
    let listed = charges.entries.get();
    let metadata = metadata::parse(&bytes, &|| cancel.check(), &mut |entries| {
        charges.check_entries(entries as u64)?;
        progress.report(OpenProgress::entries(
            OpenPhase::Listing,
            listed + entries as u64,
            None,
        ));
        Ok(())
    })?;
    charges.count_entries(metadata.entries.len() as u64)?;
    Ok(metadata)
}

/// A fingerprint of what the open read, to tell a changed file apart. The
/// blob tables bind the hashes of the images' metadata and of all data.
fn revision(set: &WimSet) -> String {
    use sha2::{Digest, Sha256};
    let mut revision = Sha256::new();
    revision.update(b"wim");
    for part in &set.parts {
        revision.update(part.file.len().to_le_bytes());
        revision.update(part.header.raw);
        revision.update(part.table);
    }
    set::hex(&revision.finalize())
}

/// What Info shows for the file.
fn facts(set: &WimSet, listing: &Listing, xml: &ImageXml) -> Vec<FormatDetail> {
    let header = &set.first().header;
    let solid = set.solids.first();
    let mut facts = Vec::new();
    if !set.bases.is_empty() {
        let paths = set.bases.iter().map(|base| base.path().display());
        facts.push(FormatDetail::list(
            "Based on",
            paths.map(|path| path.to_string()).collect(),
        ));
    }
    if set.total > 1 {
        facts.push(FormatDetail::list(
            "Parts",
            set.parts
                .iter()
                .take(set.total.into())
                .map(|part| format!("{}: {}", part.header.part, part.file.name()))
                .collect(),
        ));
    }
    facts.push(FormatDetail::new(
        "Format version",
        format!("{}.{}", header.version >> 16, header.version >> 8 & 0xff),
    ));
    facts.push(FormatDetail::new(
        "Compression",
        match (solid, header.codec) {
            (Some(solid), _) => format!(
                "{}, solid, in chunks of {}",
                solid.codec.label(),
                chunk_text(solid.chunk)
            ),
            (None, Codec::Stored) => Codec::Stored.label().into(),
            (None, codec) => format!(
                "{}, in chunks of {}",
                codec.label(),
                chunk_text(header.chunk)
            ),
        },
    ));
    let mut images = Vec::new();
    for image in &listing.images {
        let mut text = format!("{}", image.number);
        if !image.name.is_empty() {
            text.push_str(&format!(": {}", image.name));
        }
        if let Some(described) = xml.image(image.number) {
            let extra: Vec<&str> = [&described.description, &described.edition]
                .into_iter()
                .map(String::as_str)
                .filter(|text| !text.is_empty() && *text != image.name)
                .collect();
            if !extra.is_empty() {
                text.push_str(&format!(" ({})", extra.join(", ")));
            }
        }
        if header.boot_index == image.number {
            text.push_str(", starts the computer");
        }
        images.push(text);
    }
    facts.push(FormatDetail::list("Images", images));
    facts.push(FormatDetail::new("Identifier", guid(&header.guid)));
    let flags = header.flag_names();
    if !flags.is_empty() {
        facts.push(FormatDetail::list("Marked as", flags));
    }
    facts.push(FormatDetail::new(
        "Integrity table",
        if header.integrity.is_empty() {
            "None".into()
        } else {
            "Present".into()
        },
    ));
    facts
}

fn chunk_text(bytes: u32) -> String {
    if bytes.is_multiple_of(1024 * 1024) {
        format!("{} MiB", bytes / (1024 * 1024))
    } else {
        format!("{} KiB", bytes / 1024)
    }
}

fn guid(bytes: &[u8; 16]) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{}-{}",
        header::u32_at(bytes, 0),
        header::u16_at(bytes, 4),
        header::u16_at(bytes, 6),
        set::hex(&bytes[8..10]),
        set::hex(&bytes[10..])
    )
}

/// What the open compared, and what reading a file compares.
fn checks(set: &WimSet) -> Vec<String> {
    let mut checks = vec![
        "The SHA-1 of each image's metadata is compared when the file opens.".to_owned(),
        "Reading a file compares the SHA-1 the image records for its data; a test compares the alternate data streams too.".to_owned(),
    ];
    if !set.first().header.integrity.is_empty() {
        checks.push(
            "The integrity table, which covers the file as stored, is not compared: the SHA-1 of the data is.".to_owned(),
        );
    }
    checks
}
