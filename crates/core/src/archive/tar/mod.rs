//! TAR archives (#79): USTAR, POSIX.1-2001 PAX and GNU tar, raw or inside
//! one of the compressed streams of #80.
//!
//! ArcForge reads and writes TAR itself; [`docs/decisions/tar-provider.md`]
//! records why. A raw `.tar` is listed by reading its headers and seeking
//! past each member's data. A compressed TAR (`.tar.gz`, `.tgz`, `.tar.xz`
//! and the others) is listed in one forward pass of the stream decoder of
//! #80, keeping only the member index; nothing decoded is written to disk.
//! Reading members later decodes from the start of the stream up to the last
//! member wanted, in one pass for members asked for in archive order.
//!
//! The three variants are separate format identities. Raw and compressed
//! TAR share them, so commands and entry identities do not depend on the
//! compression; the compression is a fact of the document.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use same_file::Handle;
use sha2::{Digest, Sha256};

use super::registry::{ArchiveContents, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{ReadMeter, ReadSource, SourceFile, split};
use super::stream::{
    DecodeBudget, Points, StreamFailure, StreamFormat, XzWindows, read_facts_with_xz_windows,
};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, EXTRACT_SELECTED};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy,
    FormatCapabilities, MetadataAction, MetadataField, MetadataOperation, MetadataPolicy,
    MetadataRule, MetadataRuleGroup, MetadataScope, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderDescriptor,
};
use crate::{BuildVariant, EditionFeature};

mod entries;
mod header;
mod index;
pub(in crate::archive) use index::{SPACE_CHECK, nameless_file, spill_file};
pub(in crate::archive) mod input;
mod parse;
pub(in crate::archive) use parse::Piece;
pub(in crate::archive) mod part;
mod pax;
mod recompress;
mod rewrite;
mod session;
mod sparse;
pub(in crate::archive) mod streaming;
#[cfg(test)]
mod tests;
pub(in crate::archive) mod volumes;
mod write;

pub use write::{
    GNU_CREATE_POLICY, PAX_CREATE_POLICY, TarWriteOptions, USTAR_CREATE_POLICY, check_tar_creation,
    create_tar, create_tar_report,
};
pub(super) use write::{
    create_guarded, create_parts, new_tar_destination, ustar_problem, ustar_time,
};

use input::{FileInput, PipeInput, ReadBudget, TarInput};
use parse::{Damage, End, Listing, WalkBudget};
use session::{Outer, Stamp, TarSession};

/// The provider ID in descriptors and support records.
pub const TAR_PROVIDER: &str = "tar-rs";

/// Many healthy archives lack the end marker, so this is no damage.
pub(in crate::archive) const NO_END_MARKER: &str = "The archive has no end marker. Every complete member was read. If the archive was cut off, or is one volume of a set, other files are missing.";

/// What a list and an extraction say of an archive that may be a part of one.
/// A compressed stream has an end of its own, and is no volume.
fn cautions(listing: &parse::Listing, label: Option<&str>, compressed: bool) -> Vec<String> {
    let mut cautions = Vec::new();
    if !compressed && listing.damage.is_none() && listing.end == End::Missing {
        cautions.push(NO_END_MARKER.to_owned());
    }
    if let Some(label) = label.filter(|label| volumes::is_later_label(label)) {
        cautions.push(format!(
            "The label “{label}” can mean that this is a later volume of a set. Then the files of the volumes before it are missing."
        ));
    }
    cautions
}

/// A TAR header layout family. The IDs are the support record IDs in
/// `docs/formats.md`.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TarVariant {
    /// POSIX.1-1988 USTAR, and Seventh Edition archives without a magic.
    Ustar,
    /// POSIX.1-2001 PAX interchange: USTAR headers with extended records.
    /// New archives have it unless something else is asked for.
    #[default]
    Pax,
    /// GNU tar's format: long-name records, base-256 numbers, sparse maps.
    Gnu,
}

impl TarVariant {
    pub const ALL: [Self; 3] = [Self::Ustar, Self::Pax, Self::Gnu];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Ustar => "tar-ustar",
            Self::Pax => "tar-pax",
            Self::Gnu => "tar-gnu",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ustar => "TAR (USTAR)",
            Self::Pax => "TAR (PAX)",
            Self::Gnu => "TAR (GNU)",
        }
    }

    /// The short name in menus.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ustar => "USTAR",
            Self::Pax => "PAX",
            Self::Gnu => "GNU",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|variant| variant.id() == id)
    }
}

/// The stem and suffix of a TAR's file name, keeping a compressed TAR's two
/// suffixes together: `notes.tar.gz` is `notes` and `tar.gz`, `notes.tgz`
/// is `notes` and `tgz`. A name without a suffix gets `tar`.
pub fn split_name(name: &str) -> (&str, &str) {
    // ASCII lowercasing keeps every byte where it was.
    let lower = name.to_ascii_lowercase();
    if let Some(at) = lower.rfind(".tar.")
        && at > 0
        && at + 5 < lower.len()
        && !lower[at + 5..].contains('.')
    {
        return (&name[..at], &name[at + 1..]);
    }
    match name.rsplit_once('.') {
        Some((stem, suffix)) if !stem.is_empty() && !suffix.is_empty() => (stem, suffix),
        _ => (name, "tar"),
    }
}

/// The codecs a new TAR can have around it: none, or one of the compressed
/// streams this build writes.
pub(super) fn write_codecs() -> Vec<String> {
    let mut codecs = vec!["stored".to_owned()];
    for format in StreamFormat::ALL
        .into_iter()
        .filter(|format| format.writes())
    {
        let codec = format.codec().to_owned();
        if !codecs.contains(&codec) {
            codecs.push(codec);
        }
    }
    codecs
}

/// The codecs a TAR document can have around it: none, or one of the
/// compressed streams this build reads.
pub(super) fn read_codecs() -> Vec<String> {
    let mut codecs = vec!["stored".to_owned()];
    for format in StreamFormat::automatic() {
        let codec = format.codec().to_owned();
        if !codecs.contains(&codec) {
            codecs.push(codec);
        }
    }
    codecs
}

const TAR_EXTRACT_SHARED: MetadataRuleGroup = MetadataRuleGroup {
    scope: MetadataScope::ExtractionOutputs,
    rules: &[
        MetadataRule {
            field: MetadataField::OtherTimes,
            action: MetadataAction::Unsupported,
            description: "PAX access and change times are shown, not applied.",
        },
        MetadataRule {
            field: MetadataField::OwnershipAndAcls,
            action: MetadataAction::Unsupported,
            description: "Owners, groups and ACLs are shown, not applied: outputs belong to the user who extracts them.",
        },
        EXTENDED_ATTRIBUTES,
        LINKS_AND_SPECIAL_FILES,
    ],
};

pub(super) const LINKS_AND_SPECIAL_FILES: MetadataRule = MetadataRule {
    field: MetadataField::LinksAndSpecialFiles,
    action: MetadataAction::Transform,
    description: "Create a symbolic link whose target stays inside the destination, after the files. Refuse an absolute or escaping target and write nothing in its place. Link a hard link to its file from the same extraction, or write it as a copy. Devices and FIFOs are never created: extraction skips each one and reports it.",
};

/// Whether a TAR starts with these bytes.
pub(in crate::archive) fn starts(bytes: &[u8]) -> bool {
    // A search asks this at every byte, so the text of the checksum is first.
    bytes
        .get(148..154)
        .is_some_and(|sum| sum.iter().any(|byte| matches!(byte, b'0'..=b'7')))
        && header::looks_like_header(bytes)
}

/// AppleDouble members (`._name` beside `name`) carry macOS metadata.
/// The extraction's choice decides what happens to them: macOS applies
/// them by default, and every system can keep them as `._` files or leave
/// them out, the default elsewhere.
#[cfg(target_os = "macos")]
pub(super) const EXTENDED_ATTRIBUTES: MetadataRule = MetadataRule {
    field: MetadataField::ExtendedAttributesAndResourceForks,
    action: MetadataAction::Transform,
    description: "AppleDouble members (._name beside name, and ._. for the archive's folder) follow the macOS metadata choice. Apply to Files, the default, sets each as the extended attributes, Finder info and resource fork of the file or folder the extraction writes and writes no ._ file; the quarantine attribute, ACLs and attributes the system manages are not applied, and an item that existed before keeps its own. Keep as ._ Files writes each as an ordinary file with its bytes, and Leave Out writes nothing. Extended attributes in PAX records stay in the archive.",
};
#[cfg(not(target_os = "macos"))]
pub(super) const EXTENDED_ATTRIBUTES: MetadataRule = MetadataRule {
    field: MetadataField::ExtendedAttributesAndResourceForks,
    action: MetadataAction::Unsupported,
    description: "Extended attributes stay in the archive. AppleDouble members (._name beside name, and ._. for the archive's folder) hold macOS metadata this system does not store: Leave Out, the default, lists them and writes nothing, and Keep as ._ Files writes each as an ordinary file with its bytes.",
};

#[cfg(target_os = "macos")]
const EXTRACT_SUMMARY: &str = "Files and folders get the times and permissions of the archive, less the umask. AppleDouble members are applied as macOS metadata, kept as ._ files or left out, as chosen. Owners, ACLs, other extended attributes and devices stay in the archive.";
#[cfg(not(target_os = "macos"))]
const EXTRACT_SUMMARY: &str = "Files and folders get the times and permissions of the archive, less the umask. Owners, ACLs, extended attributes and devices stay in the archive, and AppleDouble members are left out or kept as ._ files, as chosen.";

#[cfg(target_os = "macos")]
const EXTRACT_WITH_METADATA_SUMMARY: &str = "Modification times and the exact permission bits can be restored. AppleDouble members are applied as macOS metadata, kept as ._ files or left out, as chosen. Setuid, setgid and sticky bits, owners, ACLs, other extended attributes and devices are never applied.";
#[cfg(not(target_os = "macos"))]
const EXTRACT_WITH_METADATA_SUMMARY: &str = "Modification times and the exact permission bits can be restored. Setuid, setgid and sticky bits, owners, ACLs, extended attributes and devices are never applied, and AppleDouble members are left out or kept as ._ files, as chosen.";

pub(super) const TAR_EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    EXTRACT_SUMMARY,
    &[EXTRACT_DEFAULT, TAR_EXTRACT_SHARED],
);

pub(super) const TAR_EXTRACT_WITH_METADATA_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::ExtractWithMetadata,
    EXTRACT_WITH_METADATA_SUMMARY,
    &[EXTRACT_SELECTED, TAR_EXTRACT_SHARED],
);

/// The warning of an extraction of every member before damage at
/// `offset`, the same whether the TAR was opened first or extracted as it
/// was read.
pub(in crate::archive) fn damage_warning(offset: u64, reason: &str, doubt: bool) -> String {
    let but = if doubt {
        ", but their contents can be wrong"
    } else {
        ""
    };
    format!(
        "The archive is damaged at byte {offset}: {reason}. The entries before it were extracted{but}."
    )
}

/// The metadata policy of an extraction from a TAR, as an opened TAR's
/// capabilities give it, `preserve` choosing the one that restores times
/// and permissions.
pub(in crate::archive) fn extraction_metadata_policy(preserve: bool) -> MetadataPolicy {
    if preserve {
        TAR_EXTRACT_WITH_METADATA_POLICY
    } else {
        TAR_EXTRACT_POLICY
    }
}

fn variant(variant: TarVariant) -> FormatCapabilities {
    let codecs = read_codecs();
    FormatCapabilities {
        id: variant.id().into(),
        label: variant.label().into(),
        extension: "tar".into(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
            ArchiveCapability::Create,
            ArchiveCapability::ReinterpretNames,
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::SaveCopy,
            ArchiveCapability::ReplaceArchive,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: write_codecs(),
        encrypted_content: false,
        // The volumes of `tar --multi-volume` are read as one archive.
        multi_disk: true,
        write_encryption: Vec::new(),
        encrypted_headers: false,
        solid_streams: true,
        metadata_policies: vec![
            variant.create_policy(),
            rewrite::TAR_REWRITE_POLICY,
            TAR_EXTRACT_POLICY,
            TAR_EXTRACT_WITH_METADATA_POLICY,
        ],
        write: true,
    }
}

pub(super) struct TarProvider;

impl TarProvider {
    pub(super) fn descriptor_static() -> ProviderDescriptor {
        ProviderDescriptor {
            id: TAR_PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: TarVariant::ALL.into_iter().map(variant).collect(),
        }
    }
}

impl ArchiveProvider for TarProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::descriptor_static()
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        header::looks_like_header(prefix)
    }

    fn recognizes_name(&self, name: &str, prefix: &[u8]) -> bool {
        header::looks_empty(name, prefix)
    }

    fn recognizes_payload(&self, name: &str, decoded: &[u8]) -> bool {
        header::looks_like_header(decoded) || header::looks_empty(name, decoded)
    }

    fn meters_reads(&self) -> bool {
        true
    }

    /// The variant the first header shows, for detection reports. The
    /// open decides from every member: one GNU or PAX member later on
    /// makes the archive GNU or PAX.
    fn recognized_format(&self, name: &str, prefix: &[u8]) -> Option<String> {
        let empty = || header::looks_empty(name, prefix).then_some(TarVariant::Ustar);
        header::first_variant(prefix)
            .or_else(empty)
            .map(|variant| variant.id().to_owned())
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        // TAR has no encryption of its own.
        _password: Option<&super::ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let progress = OpenProgressSink::default();
        open(source, None, policy, limits, cancel, &progress)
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
        open(source, None, policy, limits, cancel, progress)
    }

    fn reads_sets(&self) -> bool {
        true
    }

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
        open(selected, Some(set), policy, limits, cancel, progress)
    }
}

/// The bytes read to recognize the layout and to fingerprint the source.
const HEAD_BYTES: u64 = 512;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Use the same recognition and stream facts for document opens and the
/// read-back of a new TAR. The latter does not need a browser index.
fn container(
    file: &mut (impl Read + Seek),
    path: &std::path::Path,
    meter: &ReadMeter,
) -> Result<(Vec<u8>, Option<StreamFormat>), ArchiveError> {
    let mut head = Vec::new();
    (&mut *file).take(HEAD_BYTES).read_to_end(&mut head)?;
    meter.add(head.len() as u64);
    file.rewind()?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let raw = header::looks_like_header(&head)
        || (name.to_ascii_lowercase().ends_with(".tar") && header::looks_empty(&name, &head));
    if raw && !BuildVariant::CURRENT.has(EditionFeature::EveryFormat) {
        return Err(super::registry::unrecognized());
    }
    let outer_format = if raw {
        None
    } else {
        Some(
            StreamFormat::detect(&name, &head)
                .ok_or_else(|| ArchiveError::InvalidArchive("not a TAR archive".into()))?,
        )
    };
    Ok((head, outer_format))
}

fn outer_facts(
    file: &mut (impl Read + Seek),
    format: StreamFormat,
    meter: &ReadMeter,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    report: &mut dyn FnMut(parse::Listed),
) -> Result<(super::stream::StreamFacts, u64), ArchiveError> {
    let mut counted = Counted {
        file,
        count: 0,
        meter,
    };
    let header_budget = DecodeBudget {
        max_output: 0,
        output_limit: "stream header output bytes",
        max_input: limits.max_read_bytes,
        input_limit: "stream header input bytes",
        deadline: Instant::now().checked_add(limits.operation_timeout),
        time_limit: "stream header time",
        cancel,
        memory: limits.decoder_memory,
        recorded_size: None,
    };
    // A gzip header has no set length: a long one reports as it is
    // read, before any member is found.
    let facts = read_facts_with_xz_windows(
        format,
        &mut counted,
        &header_budget,
        &mut |bytes| {
            report(parse::Listed {
                source: bytes,
                tar: 0,
                members: 0,
            });
        },
        Some(XzWindows::Bounded),
    )?;
    let facts_read = counted.count;
    file.rewind()?;
    Ok((facts, facts_read))
}

/// Open the TAR in the file of `source`, or in `set`, whose first file that
/// is.
pub(super) fn open(
    source: ProviderSource,
    set: Option<Arc<dyn ReadSource>>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    let ProviderSource {
        path,
        file: pinned,
        meter,
    } = source;
    let identity = Handle::from_file(pinned.try_clone()?)?;
    let (mut file, stamp) = match &set {
        Some(set) => (SourceFile::set(set), Stamp::of_set(set)),
        None => (pinned.try_clone()?.into(), Stamp::of(&pinned)?),
    };
    let name = split::joined_name(&path);
    let (head, outer_format) = container(&mut file, &name, &meter)?;
    let walk = WalkBudget {
        max_metadata: limits.max_metadata_bytes,
        max_members: limits.max_entries,
    };
    // The headers are read in one pass: how far into the file it has come
    // (compressed bytes for a compressed TAR), the members found, and for a
    // compressed TAR, apart from the file's bytes, the TAR bytes decoded
    // from them, which have no total: the stream does not record its
    // decoded size before its end.
    let compressed = outer_format.is_some();
    let reading = |at: parse::Listed| {
        OpenProgress {
            entries: at.members,
            ..OpenProgress::bytes(OpenPhase::Reading, at.source, Some(stamp.length))
        }
        .decoded(if compressed { at.tar } else { 0 }, None)
    };
    let mut report = |at| progress.report(reading(at));
    // `read` is what the listing read from the file, `reached` how far into
    // the file it came, for progress: further than `read` for a raw TAR,
    // whose member data is passed with seeks. `facts_read` is what reading
    // a compressed stream's facts took besides. `tar_bytes` is how far into
    // the TAR the listing came.
    let (listing, outer, read, facts_read, (reached, tar_bytes)) = match outer_format {
        None => {
            let mut input = FileInput::new(
                file.try_clone()?,
                stamp.length,
                ReadBudget {
                    max_read: limits.max_read_bytes,
                    read_limit: "TAR header input bytes".into(),
                    deadline: Instant::now().checked_add(limits.operation_timeout),
                    time_limit: "TAR listing time".into(),
                    cancel: cancel.clone(),
                    memory: limits.decoder_memory,
                    recorded_size: None,
                },
            )?
            .metered(&meter);
            input.read_headers_ahead();
            let mut listing = parse::list(&mut input, walk, false, &mut report)?;
            let after = input.position_in_file();
            let rest = stamp.length.saturating_sub(after);
            if rest > 0 && listing.damage.is_none() {
                let entries = listing.members.len() as u64;
                listing.trailing_data |=
                    !zeros_to_end(&mut input, (after, rest), entries, &mut report)?;
            }
            let reached = input.position_in_file();
            (listing, None, input.bytes_read(), 0, (reached, reached))
        }
        Some(format) => {
            let (facts, facts_read) =
                outer_facts(&mut file, format, &meter, limits, cancel, &mut report)?;
            let format = facts.format;
            // Listing a compressed TAR decodes all of it, and remembers
            // where a later read of one member can start.
            let points = Arc::<Points>::default();
            let mut input = PipeInput::spawn_part(
                file.try_clone()?,
                format,
                &ReadBudget {
                    max_read: limits.max_read_bytes,
                    read_limit: "compressed TAR input bytes".into(),
                    deadline: Instant::now().checked_add(limits.operation_timeout),
                    time_limit: "TAR listing time".into(),
                    cancel: cancel.clone(),
                    memory: limits.decoder_memory,
                    recorded_size: facts.size,
                },
                facts.dictionary_window,
                (None, Some(Arc::clone(&points))),
                Some(&meter),
            )?;
            let mut listing = parse::list(&mut input, walk, true, &mut report)?;
            let result = input.finish()?;
            listing.doubt = matches!(&result, Err(failure) if failure.leaves_doubt());
            #[cfg(test)]
            if tests::late::SPOIL.take() {
                points.spoil();
            }
            let tar_bytes = input.position();
            let (decoded, trailing) = match result {
                Ok(decoded) => (Some(decoded), decoded.trailing.map(Some)),
                // The members read before damage in the stream are listed,
                // as tar lists them; nothing before the first one says the
                // file holds a TAR.
                Err(
                    failure @ (StreamFailure::Truncated
                    | StreamFailure::CheckMismatch { .. }
                    | StreamFailure::Damaged { .. }),
                ) if !listing.members.is_empty() => {
                    if listing.damage.is_none() {
                        listing.damage = Some(Damage {
                            offset: listing.end_offset,
                            reason: failure.to_string(),
                        });
                    }
                    (None, None)
                }
                Err(failure) => return Err(failure.into()),
            };
            let read = input.bytes_read();
            file.rewind()?;
            (
                listing,
                Some(Outer {
                    format,
                    facts,
                    decoded,
                    trailing,
                    points,
                }),
                read,
                facts_read,
                (read, tar_bytes),
            )
        }
    };
    cancel.check()?;
    progress.finish(reading(parse::Listed {
        source: reached,
        tar: tar_bytes,
        members: listing.members.len() as u64,
    }));
    finish_open(
        path,
        (pinned, set),
        identity,
        stamp,
        (head, facts_read + read),
        listing,
        outer,
        policy,
        (cancel, progress),
    )
}

/// Counts the bytes a read of the stream's facts takes from the file.
struct Counted<'a, F> {
    file: &'a mut F,
    count: u64,
    meter: &'a ReadMeter,
}

impl<F: Read> Read for Counted<'_, F> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.file.read(buffer)?;
        self.count += count as u64;
        self.meter.add(count as u64);
        Ok(count)
    }
}

impl<F: Seek> Seek for Counted<'_, F> {
    fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
        self.file.seek(position)
    }
}

/// The piece of the tail after a raw TAR's end marker read at a time.
const TRAILING_PIECE: u64 = 1024 * 1024;

/// Whether the `rest` bytes of `input` from `after`, the tail after the end
/// marker, are all zeros. Record padding is zeros: a few KiB from tar, more
/// from a tape or a disk image padded to its block. Anything else is
/// reported, never read as members, and turns editing off, as a save would
/// lose it. The tail is read in pieces to its end, or to its first byte
/// that is not zero (#543), under the open's read budget: a script's read
/// limit or a background budget the tail passes stops the open there, as
/// any other read past it does, rather than calling zeros data. Each read
/// checks for Cancel, and progress goes on with the `entries` listed.
fn zeros_to_end(
    input: &mut FileInput,
    (after, rest): (u64, u64),
    entries: u64,
    report: parse::ListProgress<'_>,
) -> Result<bool, ArchiveError> {
    let mut piece = vec![0; rest.min(TRAILING_PIECE) as usize];
    let mut offset = after;
    let mut reported = after;
    let end = after + rest;
    while offset < end {
        let length = (end - offset).min(TRAILING_PIECE) as usize;
        input.read_exact_at(offset, &mut piece[..length])?;
        if piece[..length].iter().any(|&byte| byte != 0) {
            return Ok(false);
        }
        offset += length as u64;
        if offset - reported >= TRAILING_REPORT_EVERY {
            report(parse::Listed {
                source: offset,
                tar: offset,
                members: entries,
            });
            reported = offset;
        }
    }
    Ok(true)
}

/// How often the check of a long tail reports progress, in bytes.
const TRAILING_REPORT_EVERY: u64 = 4 * TRAILING_PIECE;

#[allow(clippy::too_many_arguments)]
fn finish_open(
    path: PathBuf,
    (file, set): (File, Option<Arc<dyn ReadSource>>),
    identity: Handle,
    stamp: Stamp,
    (head, read): (Vec<u8>, u64),
    listing: Listing,
    outer: Option<Outer>,
    policy: &FilenamePolicy,
    (cancel, progress): (&CancellationToken, &OpenProgressSink),
) -> Result<OpenedArchive, ArchiveError> {
    let variant = entries::variant_of(&listing);
    let mut revision = Sha256::new();
    revision.update(variant.id());
    if let Some(outer) = &outer {
        revision.update(outer.format.id());
    }
    revision.update(stamp.length.to_le_bytes());
    if let Some(modified) = stamp
        .modified
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
    {
        revision.update(modified.as_nanos().to_le_bytes());
    }
    revision.update(&head);
    // The keys of the global headers, shown once for the archive.
    let mut global_keys = parse::Shown::<String>::default();
    let mut label = None;
    // The revision and the global keys are taken in the listing's own pass:
    // a pass of their own read a spilled index back with nothing to report.
    let built = entries::build(
        &listing,
        policy,
        0,
        outer.as_ref().map(|outer| outer.format),
        (cancel, progress),
        &mut |member| {
            revision.update(member.header_offset.to_le_bytes());
            revision.update(member.header_crc.to_le_bytes());
            let named = match member.role {
                parse::Role::Label => &member.name,
                parse::Role::Global => &member.link,
                _ => &Vec::new(),
            };
            if !named.is_empty() {
                label.get_or_insert_with(|| String::from_utf8_lossy(named).into_owned());
            }
            if member.role == parse::Role::Global {
                for key in &member.other_keys.items {
                    global_keys.add(key);
                }
                global_keys.more += member.other_keys.more;
            }
        },
    )?;
    if listing.members.is_empty() && listing.trailing_data {
        return Err(super::registry::unrecognized());
    }
    let mut warnings = Vec::new();
    let legacy_names = built.legacy_names;
    match (&listing.damage, listing.end) {
        (Some(damage), _) => warnings.push(format!(
            "The archive is damaged: {}. The {} members before byte {} were read.",
            damage.reason,
            listing.members.len(),
            damage.offset
        )),
        (None, End::Marker) => {}
        (None, End::SingleBlock) => warnings.push(
            "The archive ends with one zero block instead of two. Every member before it was read."
                .into(),
        ),
        (None, End::Padding) => warnings.push(
            "The archive ends with a few bytes of padding instead of an end marker. Every member \
             before them was read."
                .into(),
        ),
        (None, End::Missing) if outer.is_some() => {
            warnings.push("The archive has no end marker. Every complete member was read.".into())
        }
        // One of the cautions.
        (None, End::Missing) => {}
    }
    warnings.extend(cautions(&listing, label.as_deref(), outer.is_some()));
    if listing.trailing_data {
        warnings.push("Data that is not part of the archive follows its end marker.".into());
    }
    if let Some(outer) = &outer
        && outer.trailing.is_some()
    {
        warnings.push(format!(
            "Data that is not part of the {} follows it.",
            outer.format.label()
        ));
    }
    let uncompressed_size = built
        .entries
        .iter()
        .map(|entry| entry.size)
        .fold(0_u64, u64::saturating_add);
    let revision = hex(&revision.finalize());
    let outer_memory = outer
        .as_ref()
        .and_then(|outer| outer.facts.dictionary_window)
        .map(Some);
    let mut session = TarSession {
        path,
        file: Mutex::new(file),
        set,
        identity,
        stamp,
        outer,
        variant,
        listing,
        members: built.members,
        data: built.data,
        targets: built.targets,
        skips: built.skips,
        apple_double: built.apple_double,
        revision: revision.clone(),
        edit_blocker: None,
        legacy_names,
        global_keys,
        label,
        // The bytes that recognized the layout, then those the stream's
        // facts and the listing read.
        opened_read: head.len() as u64 + read,
        outer_memory: Mutex::new(outer_memory),
    };
    session.edit_blocker = rewrite::editing_blocker(&session);
    let mut disabled = Vec::new();
    if let Some(reason) = &session.edit_blocker {
        warnings.push(format!("Editing is turned off: {reason}."));
        disabled.push(ArchiveCapability::SaveCopy);
    }
    Ok(OpenedArchive {
        format: variant.id().into(),
        metadata_revision: revision,
        contents: ArchiveContents {
            entries: built.entries,
            compressed_size: stamp.length,
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        disabled,
        session: Arc::new(session),
    })
}
