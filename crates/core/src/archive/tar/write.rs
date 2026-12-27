//! Writing TAR headers in each variant, and creating a new TAR, raw or
//! compressed, from a confirmed disk-input plan.
//!
//! A new archive goes into the same private stage beside the destination as
//! a new ZIP, stream or RAR. Each file is read once through the ZIP writer's
//! [`InputFolders`]. A file that changes is stored as it is when the writer
//! comes to it, and the report names it (#1154).
//! The stage is then read back with ArcForge's own reader, through the
//! stream decoder when it is compressed: every member must have the planned
//! name, kind and size, and every file the CRC-32 of the bytes read from
//! disk. The document path then opens the stage as a document. The CLI
//! report can publish the verified stage without building another index.
//!
//! A symbolic link is stored as a link (`2`) with its target, read again
//! without following it right before its header is written; it must still
//! be the link that was planned. A target longer than the 100-byte field
//! goes into a PAX `linkpath` record or a GNU long-link (`K`) record; USTAR
//! has neither and refuses it.
//!
//! The output depends only on the inputs and options: owners are written
//! as 0 without names, and nothing else from the machine is stored.

use std::io::{self, BufWriter, Seek as _, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use crc32fast::Hasher;
use same_file::Handle;
use serde::Serialize;

use super::super::inputs::{
    archive_path,
    live::{Live, MOST_ATTEMPTS, require_some},
    record::{LinkNotes, Record},
    scan_new_disk,
};
use super::super::{CreateFormat, InputLimits, InputSkip, ItemNote, LeftOut, PlannedInput};

use super::super::inputs::tape::Tape;

use super::super::clock::local_zone;
use super::super::creation::parts::{
    PartsTarget, PublishedParts, check_room, joined, publish, write_through,
};
use super::super::creation::{CreationGuard, time_note};
use super::super::destination::DestinationParent;
pub(super) use super::super::free_space::SpaceChecked;
use super::super::metadata_policy::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};
use super::super::provider::{InputFolders, SourceStamp, StagingZip, check_zip_destination};
use super::super::registry::{ArchiveProvider, ProviderSource, hold_published, snapshot_id};
use super::super::source::{ReadMeter, ReadSource, SourceFile};
use super::super::stream::{
    CompressWriter, KeptHeader, StreamFormat, StreamWriteOptions, check_write_options,
};
use super::super::write_budget::WriteBudget;
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken,
    CreatePhase, CreateProgress, CreateReport, CreatedArchive, FilenamePolicy, InputAction,
    NewArchiveInputs, StagedInput, StreamLimits,
};
use super::header::{BLOCK_BYTES, Block, put_base256, put_octal, seal};
use super::input::{FileInput, PipeInput, ReadBudget, TarInput};
use super::parse::{self, MemberKind, WalkBudget, Walker};
use super::pax::{self, PaxRecord, Timestamp};
use super::{TarProvider, TarVariant};

/// Raw TAR output is padded to whole records of this size, as tar's default
/// blocking factor of 20 writes it.
pub(super) const RECORD_BYTES: u64 = 10_240;

/// The variant and compression of a new TAR.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct TarWriteOptions {
    pub variant: TarVariant,
    /// The stream around the TAR, or `None` for a raw `.tar`.
    pub compression: Option<StreamWriteOptions>,
}

impl Default for TarWriteOptions {
    fn default() -> Self {
        Self {
            variant: TarVariant::Pax,
            compression: Some(StreamWriteOptions {
                format: StreamFormat::Gzip,
                level: 6,
            }),
        }
    }
}

impl TarWriteOptions {
    /// The suffix of a new file, without the leading dot.
    pub const fn extension(&self) -> &'static str {
        match self.compression {
            None => "tar",
            Some(options) => match options.format {
                StreamFormat::Gzip => "tar.gz",
                StreamFormat::Zlib => "tar.zz",
                StreamFormat::Bzip2 => "tar.bz2",
                StreamFormat::Xz => "tar.xz",
                StreamFormat::LzmaAlone => "tar.lzma",
                StreamFormat::Zstd => "tar.zst",
                StreamFormat::Brotli => "tar.br",
                StreamFormat::Lzip => "tar.lz",
                StreamFormat::Lz4 => "tar.lz4",
                StreamFormat::Lzop => "tar.lzo",
                StreamFormat::Compress => "tar.Z",
                StreamFormat::Szdd => "tar.sz",
                StreamFormat::DeflateRaw => "tar.deflate",
                StreamFormat::Lzma2Raw => "tar.lzma2",
            },
        }
    }

    /// "PAX · gzip 6".
    pub fn summary(&self) -> String {
        match self.compression {
            None => format!("{} · Not compressed", self.variant.name()),
            Some(options) => format!(
                "{} · {} {}",
                self.variant.name(),
                options.format.name(),
                options.level
            ),
        }
    }
}

/// The rules every variant shares, after the modification time.
macro_rules! create_rules {
    ($time:expr) => {
        &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Preserve,
                description: $time,
            },
            PERMISSIONS,
            OTHER_TIMES,
            OWNERS,
            EXTENDED_ATTRIBUTES,
            LINKS,
        ]
    };
}

const PERMISSIONS: MetadataRule = MetadataRule {
    field: MetadataField::Permissions,
    action: MetadataAction::Preserve,
    description: "Unix permission bits, at most 0777.",
};
const OTHER_TIMES: MetadataRule = MetadataRule {
    field: MetadataField::OtherTimes,
    action: MetadataAction::Drop,
    description: "Access and change times are not stored.",
};
const OWNERS: MetadataRule = MetadataRule {
    field: MetadataField::OwnershipAndAcls,
    action: MetadataAction::Drop,
    description: "Owners and groups are written as 0 without names, so the output does not depend on the machine; ACLs are not stored.",
};
const EXTENDED_ATTRIBUTES: MetadataRule = MetadataRule {
    field: MetadataField::ExtendedAttributesAndResourceForks,
    action: MetadataAction::Drop,
    description: "Not stored.",
};
const LINKS: MetadataRule = MetadataRule {
    field: MetadataField::LinksAndSpecialFiles,
    action: MetadataAction::Preserve,
    description: "Symbolic links are stored as links with their target, read without following them; a target that is absolute or leads out of the archive is stored with a warning. Hard-linked files are stored as files under each name. Devices and FIFOs are skipped in the review.",
};

/// A create policy for disk inputs.
macro_rules! create_policy {
    ($summary:expr, $rules:expr $(,)?) => {
        MetadataPolicy::new(
            MetadataOperation::Create,
            $summary,
            &[MetadataRuleGroup {
                scope: MetadataScope::DiskInputs,
                rules: $rules,
            }],
        )
    };
}

/// What a new USTAR keeps, and what it cannot hold.
pub const USTAR_CREATE_POLICY: MetadataPolicy = create_policy!(
    "USTAR holds names up to 255 bytes split at a folder (100 without one), link targets up to 100 bytes, files under 8 GiB and modification times in whole seconds from 1970 to 2242; anything else is a problem of the plan. Each entry keeps its modification time and Unix permissions. Owners are written as 0; other times, ACLs and extended attributes are not stored.",
    create_rules!(
        "Stored in whole seconds from 1970 to 2242; a time outside them is refused, or gets the nearest one if problems are skipped."
    ),
);

/// What a new PAX archive keeps.
pub const PAX_CREATE_POLICY: MetadataPolicy = create_policy!(
    "PAX holds any name, link target and size. A member gets an extended header only for what USTAR cannot hold, and the first member always gets one, so the archive reads back as PAX. Each entry keeps its modification time in whole seconds, and to the nanosecond where it has an extended header, and its Unix permissions. Owners are written as 0; other times, ACLs and extended attributes are not stored.",
    create_rules!(
        "Stored in whole seconds, as GNU tar and bsdtar store it; to the nanosecond in a member's extended header, which the first member, a time outside 1970 to 2242, and a name, link target or size USTAR cannot hold get."
    ),
);

/// What a new GNU archive keeps.
pub const GNU_CREATE_POLICY: MetadataPolicy = create_policy!(
    "GNU holds any name, link target and size, through long-name and long-link records and base-256 numbers. Each entry keeps its modification time in whole seconds and its Unix permissions. Owners are written as 0; other times, ACLs and extended attributes are not stored.",
    create_rules!("Stored in whole seconds, any time through base-256 numbers."),
);

impl TarVariant {
    /// What a new archive in this variant keeps and can hold.
    pub const fn create_policy(self) -> MetadataPolicy {
        match self {
            Self::Ustar => USTAR_CREATE_POLICY,
            Self::Pax => PAX_CREATE_POLICY,
            Self::Gnu => GNU_CREATE_POLICY,
        }
    }
}

/// What a new member is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SpecKind {
    File,
    Directory,
    /// A symbolic link to [`MemberSpec::link`].
    Link,
    /// Another name of the earlier member [`MemberSpec::link`].
    HardLink,
}

/// One member to write: its fields, before they are fitted to a variant.
#[derive(Clone, Copy, Debug)]
pub(super) struct MemberSpec<'a> {
    /// The name, with a trailing `/` for a folder.
    pub name: &'a [u8],
    pub kind: SpecKind,
    /// A link's target; empty for a file or folder.
    pub link: &'a [u8],
    pub size: u64,
    pub mode: u32,
    pub mtime: Timestamp,
    /// Write a PAX extended header even where USTAR holds the member, with
    /// its exact time: the first member of a new PAX archive has one, so
    /// the archive reads back as PAX.
    pub extended: bool,
}

/// The largest value an octal field of `length` bytes holds.
const fn octal_max(length: usize) -> u64 {
    (1 << (3 * (length - 1))) - 1
}

/// Split a name into a USTAR prefix and name, or `None` when it does not
/// fit 155 and 100 bytes.
pub(super) fn ustar_split(name: &[u8]) -> Option<(&[u8], &[u8])> {
    split_at_folder(name, 155)
}

/// `name` split at a `/` into a prefix of at most `prefix` bytes and a
/// name of at most 100: USTAR's 155-byte prefix, or star's 131.
pub(super) fn split_at_folder(name: &[u8], prefix: usize) -> Option<(&[u8], &[u8])> {
    if name.len() <= 100 {
        return Some((&[], name));
    }
    // The leftmost `/` whose rest fits the name field keeps the most in it.
    name.iter()
        .enumerate()
        .filter(|&(at, &byte)| byte == b'/' && at <= prefix && name.len() - at - 1 <= 100)
        .map(|(at, _)| (&name[..at], &name[at + 1..]))
        .find(|(_, rest)| !rest.is_empty())
}

/// The longest prefix of `bytes` that fits `length` bytes, cut on a UTF-8
/// boundary where the bytes are UTF-8.
pub(super) fn truncated(bytes: &[u8], length: usize) -> &[u8] {
    if bytes.len() <= length {
        return bytes;
    }
    let mut end = length;
    if let Ok(text) = std::str::from_utf8(bytes) {
        while !text.is_char_boundary(end) {
            end -= 1;
        }
    }
    &bytes[..end]
}

/// A header block with the common fields set.
fn base_block(variant: TarVariant, typeflag: u8, mode: u32) -> Block {
    let mut block = [0_u8; BLOCK_BYTES];
    put_octal(&mut block[100..108], u64::from(mode & 0o7777));
    put_octal(&mut block[108..116], 0);
    put_octal(&mut block[116..124], 0);
    block[156] = typeflag;
    if variant == TarVariant::Gnu {
        block[257..263].copy_from_slice(b"ustar ");
        block[263..265].copy_from_slice(b" \0");
    } else {
        block[257..263].copy_from_slice(b"ustar\0");
        block[263..265].copy_from_slice(b"00");
        put_octal(&mut block[329..337], 0);
        put_octal(&mut block[337..345], 0);
    }
    block
}

fn finish_block(block: &mut Block) {
    block[148..156].fill(b' ');
    seal(block);
}

/// Bytes of a record that holds `data`, padded to a block.
fn padded_data(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(data);
    let pad = (BLOCK_BYTES - data.len() % BLOCK_BYTES) % BLOCK_BYTES;
    out.extend(std::iter::repeat_n(0, pad));
}

/// A PAX extended header (`x`) with `records`, named after the member.
pub(super) fn pax_header(out: &mut Vec<u8>, member_name: &[u8], mtime: i64, records: &[PaxRecord]) {
    let data = pax::encode(records);
    out.extend_from_slice(&pax_block(member_name, mtime, data.len() as u64));
    padded_data(out, &data);
}

/// The header block of a PAX extended header of `size` bytes for the member
/// named `member_name`.
pub(super) fn pax_block(member_name: &[u8], mtime: i64, size: u64) -> Block {
    let base = member_name
        .split(|&byte| byte == b'/')
        .rfind(|part| !part.is_empty())
        .unwrap_or(b"x");
    let mut name = b"PaxHeaders/".to_vec();
    name.extend_from_slice(truncated(base, 100 - name.len()));
    let mut block = base_block(TarVariant::Pax, b'x', 0o644);
    block[..name.len()].copy_from_slice(&name);
    if !put_octal(&mut block[124..136], size) {
        put_base256(&mut block[124..136], size as i64);
    }
    put_octal(
        &mut block[136..148],
        mtime.clamp(0, octal_max(12) as i64) as u64,
    );
    finish_block(&mut block);
    block
}

/// A GNU long-name (`L`) or long-link (`K`) record.
pub(super) fn gnu_long(out: &mut Vec<u8>, typeflag: u8, value: &[u8]) {
    let mut data = value.to_vec();
    data.push(0);
    let mut block = base_block(TarVariant::Gnu, typeflag, 0);
    block[..13].copy_from_slice(b"././@LongLink");
    put_octal(&mut block[124..136], data.len() as u64);
    put_octal(&mut block[136..148], 0);
    finish_block(&mut block);
    out.extend_from_slice(&block);
    padded_data(out, &data);
}

/// Write a number in an octal field, or base-256 where GNU allows it.
fn number(block: &mut Block, range: (usize, usize), value: i64, gnu: bool) -> bool {
    let field = &mut block[range.0..range.0 + range.1];
    if value >= 0 && put_octal(field, value as u64) {
        return true;
    }
    gnu && put_base256(field, value)
}

/// What of a member has no room in the header of USTAR.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UstarMisfit {
    Name,
    LinkTarget,
    Size,
}

impl UstarMisfit {
    /// What is wrong, for a sentence that starts with the name of the item.
    const fn of_item(self) -> &'static str {
        match self {
            Self::Name => {
                "is longer than USTAR allows (100 bytes, or 255 split at a folder); choose PAX or GNU"
            }
            Self::LinkTarget => {
                "is a link with a target longer than USTAR's 100 bytes; choose PAX or GNU"
            }
            Self::Size => "is 8 GiB or larger, more than USTAR holds; choose PAX or GNU",
        }
    }
}

fn ustar_misfit(spec: &MemberSpec<'_>) -> Option<UstarMisfit> {
    if ustar_split(spec.name).is_none() {
        Some(UstarMisfit::Name)
    } else if spec.link.len() > 100 {
        Some(UstarMisfit::LinkTarget)
    } else if spec.kind == SpecKind::File && spec.size > octal_max(12) {
        Some(UstarMisfit::Size)
    } else {
        None
    }
}

/// Every header record of a member in `variant`, or why the variant cannot
/// hold it.
pub(super) fn member_headers(
    variant: TarVariant,
    spec: &MemberSpec<'_>,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let flag = match spec.kind {
        SpecKind::File => b'0',
        SpecKind::Directory => b'5',
        SpecKind::Link => b'2',
        SpecKind::HardLink => b'1',
    };
    let mut block = base_block(variant, flag, spec.mode);
    let size = match spec.kind {
        SpecKind::File => spec.size,
        SpecKind::Directory | SpecKind::Link | SpecKind::HardLink => 0,
    };
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let link = spec.link;
    match variant {
        TarVariant::Ustar => {
            if let Some(misfit) = ustar_misfit(spec) {
                return Err(format!("{} {}", text(spec.name), misfit.of_item()));
            }
            let (prefix, name) = ustar_split(spec.name).unwrap_or_default();
            block[..name.len()].copy_from_slice(name);
            block[345..345 + prefix.len()].copy_from_slice(prefix);
            block[157..157 + link.len()].copy_from_slice(link);
            number(&mut block, (124, 12), size as i64, false);
            if !number(&mut block, (136, 12), spec.mtime.seconds, false) {
                return Err(format!(
                    "the modification time of {} is outside USTAR's 1970 to 2242; choose PAX or GNU",
                    text(spec.name)
                ));
            }
        }
        TarVariant::Pax => {
            let mut records = Vec::new();
            let split = ustar_split(spec.name).filter(|_| spec.name.is_ascii());
            let (prefix, name) = split.unwrap_or((&[], truncated(spec.name, 100)));
            if split.is_none() {
                if std::str::from_utf8(spec.name).is_err() {
                    records.push(PaxRecord::new("hdrcharset", "BINARY"));
                }
                records.push(PaxRecord::new("path", spec.name));
            }
            block[..name.len()].copy_from_slice(name);
            block[345..345 + prefix.len()].copy_from_slice(prefix);
            // A target that the field does not hold exactly, in ASCII as
            // the name, goes into a record of its own.
            if link.len() > 100 || !link.is_ascii() {
                records.push(PaxRecord::new("linkpath", link));
            }
            let field = truncated(link, 100);
            block[157..157 + field.len()].copy_from_slice(field);
            if !number(&mut block, (124, 12), size as i64, false) || size > i64::MAX as u64 {
                put_octal(&mut block[124..136], 0);
                records.push(PaxRecord::new("size", size.to_string()));
            }
            let time_fits = number(&mut block, (136, 12), spec.mtime.seconds, false);
            if !time_fits {
                put_octal(&mut block[136..148], 0);
            }
            // The header holds whole seconds. The exact time goes into an
            // extended header that the member has anyway, as bsdtar does;
            // a fraction alone is not worth one.
            if !time_fits || spec.extended || !records.is_empty() && spec.mtime.nanos != 0 {
                records.push(PaxRecord::new("mtime", spec.mtime.format()));
            }
            if !records.is_empty() {
                pax_header(&mut out, spec.name, spec.mtime.seconds, &records);
            }
        }
        TarVariant::Gnu => {
            // GNU tar writes the long link before the long name.
            if link.len() > 100 {
                gnu_long(&mut out, b'K', link);
            }
            block[157..157 + truncated(link, 100).len()].copy_from_slice(truncated(link, 100));
            if spec.name.len() > 100 {
                gnu_long(&mut out, b'L', spec.name);
            }
            let name = truncated(spec.name, 100);
            block[..name.len()].copy_from_slice(name);
            if !number(&mut block, (124, 12), size as i64, true) || size > i64::MAX as u64 {
                return Err(format!("{} is too large for a TAR header", text(spec.name)));
            }
            if !number(&mut block, (136, 12), spec.mtime.seconds, true) {
                return Err(format!(
                    "the modification time of {} does not fit a GNU header",
                    text(spec.name)
                ));
            }
        }
    }
    finish_block(&mut block);
    out.extend_from_slice(&block);
    Ok(out)
}

/// Padding after `size` bytes of data.
pub(super) fn data_padding(size: u64) -> usize {
    ((BLOCK_BYTES as u64 - size % BLOCK_BYTES as u64) % BLOCK_BYTES as u64) as usize
}

/// The end-of-archive marker and padding to a whole record, for an archive
/// of `written` bytes so far.
pub(super) fn end_marker(written: u64) -> Vec<u8> {
    let with_marker = written + 2 * BLOCK_BYTES as u64;
    let total = with_marker.div_ceil(RECORD_BYTES) * RECORD_BYTES;
    vec![0; (total - written) as usize]
}

/// Counts the bytes written through it.
pub(super) struct Counting<W: Write> {
    pub inner: W,
    pub written: u64,
}

impl<W: Write> Write for Counting<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.inner.write(bytes)?;
        self.written += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The TAR bytes of a new or rewritten archive, raw or compressed.
pub(super) enum Output<W: Write + Send + 'static> {
    Raw(Counting<W>),
    Compressed(Counting<CompressWriter<W>>),
}

impl<W: Write + Send + 'static> Output<W> {
    pub(super) fn new(
        sink: W,
        compression: Option<&StreamWriteOptions>,
        kept: Option<&KeptHeader>,
    ) -> Result<Self, ArchiveError> {
        Ok(match compression {
            None => Self::Raw(Counting {
                inner: sink,
                written: 0,
            }),
            Some(options) => Self::Compressed(Counting {
                inner: CompressWriter::new(options, sink, kept)?,
                written: 0,
            }),
        })
    }

    /// TAR bytes written so far, before compression.
    pub(super) fn written(&self) -> u64 {
        match self {
            Self::Raw(counting) => counting.written,
            Self::Compressed(counting) => counting.written,
        }
    }

    pub(super) fn writer(&mut self) -> &mut dyn Write {
        match self {
            Self::Raw(counting) => counting,
            Self::Compressed(counting) => counting,
        }
    }

    /// Write the end marker, end the stream and return the sink.
    pub(super) fn finish(mut self) -> Result<W, ArchiveError> {
        let marker = end_marker(self.written());
        self.writer().write_all(&marker)?;
        match self {
            Self::Raw(counting) => Ok(counting.inner),
            Self::Compressed(counting) => counting.inner.finish(),
        }
    }
}

/// One planned entry: its name in the archive and its disk input.
struct Planned<'a> {
    /// With a trailing `/` for a folder.
    name: String,
    input: &'a StagedInput,
}

fn modified(time: Option<SystemTime>) -> Timestamp {
    let Some(time) = time else {
        return Timestamp::whole(0);
    };
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => Timestamp {
            seconds: i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            nanos: after.subsec_nanos(),
        },
        Err(before) => {
            let before = before.duration();
            let seconds = i64::try_from(before.as_secs()).unwrap_or(i64::MAX);
            if before.subsec_nanos() == 0 {
                Timestamp::whole(-seconds)
            } else {
                Timestamp {
                    seconds: -seconds - 1,
                    nanos: 1_000_000_000 - before.subsec_nanos(),
                }
            }
        }
    }
}

fn spec<'a>(entry: &'a Planned<'_>, variant: TarVariant) -> MemberSpec<'a> {
    input_spec(&entry.name, entry.input, variant)
}

/// `input` under the bytes of its name, or as `name` when they are UTF-8.
fn input_spec<'a>(name: &'a str, input: &'a StagedInput, variant: TarVariant) -> MemberSpec<'a> {
    let mut mtime = modified(input.modified);
    if variant != TarVariant::Pax {
        mtime.nanos = 0;
    }
    if variant == TarVariant::Ustar {
        mtime.seconds = mtime.seconds.clamp(0, USTAR_LAST_SECOND);
    }
    MemberSpec {
        name: input.raw_path.as_deref().unwrap_or(name.as_bytes()),
        kind: if input.directory {
            SpecKind::Directory
        } else if input.link.is_some() {
            SpecKind::Link
        } else if input.hard_link.is_some() {
            SpecKind::HardLink
        } else {
            SpecKind::File
        },
        link: (input.link.as_deref().or(input.hard_link.as_deref()))
            .unwrap_or_default()
            .as_bytes(),
        size: input.size,
        mode: input.mode,
        mtime,
        extended: false,
    }
}

/// The last time a USTAR header holds, in the year 2242.
const USTAR_LAST_SECOND: i64 = octal_max(12) as i64;

/// The time as a USTAR header holds it, if it does.
pub(in crate::archive) fn ustar_time(time: SystemTime) -> Option<i64> {
    let seconds = modified(Some(time)).seconds;
    (0..=USTAR_LAST_SECOND)
        .contains(&seconds)
        .then_some(seconds)
}

/// Why USTAR cannot hold `item`, apart from its time.
pub(in crate::archive) fn ustar_problem(item: &PlannedInput) -> Option<String> {
    let spec = input_spec(&item.path, item.staged()?, TarVariant::Ustar);
    ustar_misfit(&spec).map(|misfit| misfit.of_item().to_owned())
}

/// Refuse a time that USTAR cannot hold, unless the user takes the nearest.
fn check_time(
    entry: &Planned<'_>,
    options: &TarWriteOptions,
    skip_problems: bool,
) -> Result<(), ArchiveError> {
    if skip_problems
        || options.variant != TarVariant::Ustar
        || entry
            .input
            .modified
            .is_none_or(|time| ustar_time(time).is_some())
    {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(format!(
        "the modification time of {} is outside USTAR's 1970 to 2242; choose PAX or GNU, or skip problems to store the nearest time",
        entry.name
    )))
}

fn check_compression(options: &TarWriteOptions) -> Result<(), ArchiveError> {
    if let Some(compression) = &options.compression {
        check_write_options(compression)?;
        crate::archive::backends::require_stream(compression.format)?;
    }
    Ok(())
}

fn unavailable(problem: &PlannedInput, reason: &impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: problem.source.as_ref().map_or_else(
            || problem.path.clone(),
            |path| path.to_string_lossy().into_owned(),
        ),
        reason: reason.to_string(),
    }
}

fn no_inputs() -> ArchiveError {
    ArchiveError::Unsupported(
        "none of the selected inputs can be added; review the input plan".into(),
    )
}

fn planned<'a>(
    inputs: &'a NewArchiveInputs,
    options: &TarWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<Vec<Planned<'a>>, ArchiveError> {
    cancel.check()?;
    check_compression(options)?;
    if !skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let InputAction::Skip { reason } = &problem.action
    {
        return Err(unavailable(problem, reason));
    }
    let planned: Vec<_> = inputs
        .staged()
        .map(|(name, input)| {
            let name = name.trim_end_matches('/');
            Planned {
                name: if input.directory {
                    format!("{name}/")
                } else {
                    name.to_owned()
                },
                input,
            }
        })
        .collect();
    if planned.is_empty() && inputs.preview().summary().skipped > 0 {
        return Err(no_inputs());
    }
    for entry in &planned {
        cancel.check()?;
        check_time(entry, options, skip_problems)?;
        member_headers(options.variant, &spec(entry, options.variant))
            .map_err(ArchiveError::Unsupported)?;
    }
    Ok(planned)
}

/// Check a confirmed plan and the TAR options before choosing an output:
/// every name, size and time must fit the variant.
pub fn check_tar_creation(
    inputs: &NewArchiveInputs,
    options: &TarWriteOptions,
    skip_problems: bool,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    planned(inputs, options, skip_problems, cancel).map(|_| ())
}

pub(in crate::archive) fn new_tar_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(
        destination,
        "choose a TAR filename under an existing parent",
    )?;
    check_zip_destination(&target)?;
    Ok(target)
}

/// What a written member must read back as.
#[derive(Serialize, serde::Deserialize)]
struct Expected {
    name: String,
    /// The bytes of the name, when they are not UTF-8.
    raw_name: Option<Vec<u8>>,
    pub kind: MemberKind,
    pub size: u64,
    /// CRC-32 of a file's content.
    pub crc32: Option<u32>,
    link: String,
}

/// Write the planned inputs as a new TAR at an unused `destination`, verify
/// the stage by reading it back, then publish it with an exclusive link.
/// There is no time limit unless `limits` sets one: progress reports each
/// phase, and cancellation stops the work and removes the stage. The time
/// and the archive bytes read back are held to `limits`; the caller checks
/// the entries.
pub fn create_tar(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &TarWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let target = new_tar_destination(destination)?;
    create_guarded(
        inputs,
        &target,
        options,
        skip_problems,
        limits,
        cancel,
        progress,
        &mut CreationGuard::default(),
    )
}

#[allow(clippy::too_many_arguments)] // TAR configuration and its publication check.
pub(in crate::archive) fn create_guarded(
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    options: &TarWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
    guard: &mut CreationGuard<'_>,
) -> Result<CreatedArchive, ArchiveError> {
    super::super::capabilities::require_creating()?;
    let budget = WriteBudget::new("TAR creation", limits);
    budget.run(cancel, |cancel| {
        let entries = planned(inputs, options, skip_problems, cancel)?;
        let plan = WritePlan::from_review(inputs, entries);
        let (report, snapshot) = write_tar(
            plan,
            target,
            options,
            &budget,
            cancel,
            progress,
            guard,
            open_created,
            |snapshot, file| hold_published(&mut snapshot.session, file),
        )?;
        Ok(CreatedArchive {
            report,
            metadata_policy: options.variant.create_policy(),
            snapshot,
        })
    })
}

/// Create an archive from disk paths for a caller that needs the report
/// and link warnings, without retaining a document to edit.
pub fn create_tar_report(
    sources: &[std::path::PathBuf],
    destination: &Path,
    options: &TarWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<(CreateReport, Vec<String>), ArchiveError> {
    super::super::capabilities::require_creating()?;
    let budget = WriteBudget::new("TAR creation", limits);
    budget.run(cancel, |cancel| {
        let live = Live::default();
        live.start(skip_problems);
        // Stop only if a file gets shorter while it is read. Everything else
        // is written as it is found.
        for attempt in 1.. {
            cancel.check()?;
            let mut notes = LinkNotes::default();
            let (plan, target) = WritePlan::from_disk(
                sources,
                destination,
                options,
                skip_problems,
                limits,
                cancel,
                &mut notes,
                &live,
            )?;
            let written = write_tar(
                plan,
                &target,
                options,
                &budget,
                cancel,
                progress,
                &mut CreationGuard::default(),
                |_, _| Ok(()),
                |(), _| Ok(()),
            );
            match written {
                Ok((mut report, ())) => {
                    report.happened(live.take(), |source| archive_path(sources, source));
                    return Ok((report, notes.warnings()));
                }
                Err(error) if attempt == MOST_ATTEMPTS || !live.start_again() => return Err(error),
                Err(_) => {}
            }
        }
        unreachable!("the last attempt returns")
    })
}

enum Items<'a> {
    Document(Vec<Planned<'a>>),
    Report(Box<Tape<Record>>, &'a mut LinkNotes, &'a Live),
}

impl Items<'_> {
    fn visit(
        self,
        cancel: &CancellationToken,
        mut consume: impl FnMut(Planned<'_>) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        match self {
            Self::Document(rows) => {
                for entry in rows {
                    consume(entry)?;
                }
            }
            Self::Report(rows, notes, live) => {
                let zone = local_zone();
                for record in rows.rows()? {
                    let (name, mut input) = record?.into_input(&zone)?;
                    input.live = Some(live.clone());
                    notes.written(&name, cancel)?;
                    consume(Planned {
                        name,
                        input: &input,
                    })?;
                }
                notes.finish(cancel)?;
            }
        }
        Ok(())
    }
}

struct WritePlan<'a> {
    entries: Items<'a>,
    count: usize,
    bytes: u64,
    skipped: usize,
    /// What a scan without a review found. The review of a plan has it.
    left_out: Vec<LeftOut>,
    notes: Vec<ItemNote>,
}

impl<'a> WritePlan<'a> {
    fn from_review(inputs: &NewArchiveInputs, entries: Vec<Planned<'a>>) -> Self {
        let summary = inputs.preview().summary();
        Self {
            count: entries.len(),
            entries: Items::Document(entries),
            bytes: summary.bytes,
            skipped: summary.skipped,
            left_out: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)] // The creation's call, and what it notes.
    fn from_disk(
        sources: &[std::path::PathBuf],
        destination: &Path,
        options: &TarWriteOptions,
        skip_problems: bool,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        notes: &'a mut LinkNotes,
        live: &'a Live,
    ) -> Result<(Self, DestinationParent), ArchiveError> {
        let mut rows = Box::new(Tape::for_sources(sources));
        let mut problem = None;
        let mut unsupported = None;
        let (mut count, mut skipped) = (0, 0);
        let (mut left_out, mut changed) = (Vec::new(), Vec::new());
        let format = CreateFormat::Tar(*options);
        let mut bytes = 0_u64;
        let spill = rows.can_spill();
        let mut accept = |mut item: PlannedInput| {
            cancel.check()?;
            if options.variant == TarVariant::Ustar
                && let Some(reason) = ustar_problem(&item)
            {
                item.leave_out(InputAction::Skip {
                    reason: InputSkip::NotStorable { reason },
                });
            }
            if item.source.as_ref().is_some_and(|it| live.gives_up(it)) {
                item.leave_out(InputAction::Skip {
                    reason: InputSkip::Changing,
                });
                skipped += 1;
                left_out.extend(item.left_out());
                return Ok(());
            }
            if let InputAction::Skip { reason } = &item.action {
                if !skip_problems && reason.is_problem() && problem.is_none() {
                    problem = Some(unavailable(&item, reason));
                }
                skipped += 1;
                left_out.extend(item.left_out());
                return Ok(());
            }
            let input = item
                .staged()
                .ok_or_else(|| ArchiveError::Io("missing TAR disk input".into()))?;
            count += 1;
            bytes = bytes
                .checked_add(input.size)
                .filter(|&n| n <= limits.max_total_bytes)
                .ok_or_else(|| {
                    ArchiveError::LimitExceeded("total size of the files to add".into())
                })?;
            let entry = Planned {
                name: item.path.clone(),
                input,
            };
            if problem.is_some() || unsupported.is_some() {
                return Ok(());
            }
            let checked = check_time(&entry, options, skip_problems).and_then(|()| {
                member_headers(options.variant, &spec(&entry, options.variant))
                    .map_err(ArchiveError::Unsupported)
            });
            if let Err(error) = checked {
                unsupported = Some(error);
                return Ok(());
            }
            changed.extend(time_note(&format, input).map(|note| ItemNote {
                path: item.path.clone(),
                note,
            }));
            notes.consider(&item, spill, cancel)?;
            let record = Record::from_disk(item)?;
            let heap = record.heap();
            rows.push(record, heap)
        };
        scan_new_disk(
            sources,
            &InputLimits::from(limits),
            cancel,
            spill,
            &mut accept,
        )?;
        // A reviewed creation checks the destination and inputs before it
        // reports a name or timestamp that the requested format cannot store.
        let target = new_tar_destination(destination)?;
        check_compression(options)?;
        if let Some(error) = problem.or(unsupported) {
            return Err(error);
        }
        if count == 0 && skipped != 0 {
            return Err(no_inputs());
        }
        Ok((
            Self {
                entries: Items::Report(rows, notes, live),
                count,
                bytes,
                skipped,
                left_out,
                notes: changed,
            },
            target,
        ))
    }
}

#[allow(clippy::too_many_arguments)] // The same staged write serves documents and reports.
fn write_tar<T>(
    plan: WritePlan<'_>,
    target: &DestinationParent,
    options: &TarWriteOptions,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
    guard: &mut CreationGuard<'_>,
    finish: impl FnOnce(ProviderSource, &CancellationToken) -> Result<T, ArchiveError>,
    hold: fn(&mut T, std::fs::File) -> Result<(), ArchiveError>,
) -> Result<(CreateReport, T), ArchiveError> {
    let WritePlan {
        entries,
        count,
        bytes: bytes_total,
        skipped,
        left_out,
        notes,
    } = plan;
    let report_only = matches!(entries, Items::Report(..));
    let staging = StagingZip::new(target)?;
    let file = staging.create_file()?;
    guard.set_mark(&staging, &file)?;
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: count as u64,
        bytes_done: 0,
        bytes_total,
    };
    progress(sample);
    let (writer, expected, counts) = write_members(
        entries,
        BufWriter::with_capacity(128 * 1024, SpaceChecked::new(file.into_std())),
        options,
        cancel,
        &mut sample,
        progress,
    )?;
    let file = writer
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    crate::durable::sync_all(&file)?;
    #[cfg(test)]
    run_before_verify(&file);
    let bytes_written = file.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let written_identity = Handle::from_file(file.try_clone()?)?;
    let identity = Handle::from_file(staging.open_file()?)?;
    if identity != written_identity {
        return Err(ArchiveError::DestinationChanged);
    }
    drop(written_identity);
    drop(file);

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let mut staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let stamp = SourceStamp::of(&staged)?;
    verify_stage(
        Staged::File(&mut staged),
        bytes_written,
        options.compression.map(|options| options.format),
        report_only.then_some(target.path.as_path()),
        expected,
        budget.meter(),
        cancel,
        &mut |done, bytes| {
            sample.entries_done = done;
            sample.bytes_done = bytes;
            progress(sample);
        },
    )?;
    // Open the verified stage under its new name before publishing, so
    // nothing after publication can fail or be cancelled.
    staged.rewind()?;
    let mut result = finish(
        ProviderSource {
            meter: budget.meter().clone(),
            ..ProviderSource::new(target.path.clone(), staged)
        },
        cancel,
    )?;

    sample.phase = CreatePhase::Publishing;
    sample.entries_done = count as u64;
    progress(sample);
    guard.check(budget.reads())?;
    staging.verify_file(&identity, &stamp)?;
    cancel.check()?;
    budget.check()?;
    staging.publish(&identity)?;
    let post_commit_warnings = staging.finish(identity, &mut |file| hold(&mut result, file));
    Ok((
        CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: options.variant.id().into(),
            files: counts.files,
            links: counts.links,
            folders: counts.folders,
            skipped,
            left_out,
            notes,
            bytes_written,
            volumes: Vec::new(),
            recovery_volumes: Vec::new(),
            self_extracting: None,
            post_commit_warnings,
        },
        result,
    ))
}

/// Write the members of `entries` and the end of the archive into `sink`.
/// Returns it with what each member must read back as.
fn write_members<W: Write + Send + 'static>(
    entries: Items<'_>,
    sink: W,
    options: &TarWriteOptions,
    cancel: &CancellationToken,
    sample: &mut CreateProgress,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<(W, Tape<Expected>, Counts), ArchiveError> {
    let mut output = Output::new(sink, options.compression.as_ref(), None)?;
    let mut expected = if matches!(&entries, Items::Report(tape, ..) if tape.can_spill()) {
        Tape::new()
    } else {
        Tape::in_memory(sample.entries_total as usize)
    };
    let mut input_folders = InputFolders::default();
    let mut counts = Counts::default();
    let mut first_input = None;
    entries.visit(cancel, |entry| {
        cancel.check()?;
        first_input.get_or_insert_with(|| entry.input.source.clone());
        let first = counts.members() == 0;
        let raw_name = entry.input.raw_path.as_deref().map(<[u8]>::to_vec);
        let headers = |name: &str, input: &StagedInput| {
            let spec = MemberSpec {
                extended: first,
                ..input_spec(name, input, options.variant)
            };
            member_headers(options.variant, &spec).map_err(ArchiveError::Unsupported)
        };
        // An input is opened first: its headers say what is read. An input of
        // a new archive can be gone by now.
        let row = if entry.input.directory {
            let Some(input) = input_folders.enter_directory(entry.input)? else {
                return Ok(());
            };
            output.writer().write_all(&headers(&entry.name, &input)?)?;
            counts.folders += 1;
            Expected {
                name: entry.name,
                raw_name,
                kind: MemberKind::Directory,
                size: 0,
                crc32: None,
                link: String::new(),
            }
        } else if entry.input.link.is_some() {
            let Some(input) = input_folders.read_link(entry.input)? else {
                return Ok(());
            };
            output.writer().write_all(&headers(&entry.name, &input)?)?;
            counts.links += 1;
            Expected {
                name: entry.name,
                raw_name,
                kind: MemberKind::Symlink,
                size: 0,
                crc32: None,
                link: input.link.clone().unwrap_or_default(),
            }
        } else if let Some(target) = &entry.input.hard_link {
            // Its data is that of the member it names.
            output
                .writer()
                .write_all(&headers(&entry.name, entry.input)?)?;
            counts.files += 1;
            Expected {
                name: entry.name,
                raw_name,
                kind: MemberKind::HardLink,
                size: 0,
                crc32: None,
                link: target.clone(),
            }
        } else {
            let Some(file) = input_folders.open_file(entry.input)? else {
                return Ok(());
            };
            let size = file.input.size;
            output
                .writer()
                .write_all(&headers(&entry.name, &file.input)?)?;
            let writer = output.writer();
            let crc32 = file.copy(cancel, |chunk| {
                writer.write_all(chunk)?;
                sample.bytes_done += chunk.len() as u64;
                progress(*sample);
                Ok(())
            })?;
            output
                .writer()
                .write_all(&[0; BLOCK_BYTES][..data_padding(size)])?;
            counts.files += 1;
            Expected {
                name: entry.name,
                raw_name,
                kind: MemberKind::File,
                size,
                crc32: Some(crc32),
                link: String::new(),
            }
        };
        let raw = row.raw_name.as_ref().map_or(0, Vec::capacity);
        let heap = row.name.capacity() + raw + row.link.capacity();
        expected.push(row, heap)?;
        sample.entries_done += 1;
        progress(*sample);
        Ok(())
    })?;
    input_folders.finish()?;
    let planned = usize::from(first_input.is_some());
    require_some(counts.members(), planned, first_input.as_deref())?;
    Ok((output.finish()?, expected, counts))
}

/// The members that were written.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    files: usize,
    folders: usize,
    links: usize,
}

impl Counts {
    fn members(self) -> usize {
        self.files + self.folders + self.links
    }
}

/// Write the planned inputs as a new TAR in the numbered parts of `place`.
/// The parts are read back where they are, as one file, and are not opened
/// again.
#[allow(clippy::too_many_arguments)] // TAR configuration, as for one file.
pub(in crate::archive) fn create_parts(
    inputs: &NewArchiveInputs,
    place: &PartsTarget,
    options: &TarWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreateReport, ArchiveError> {
    let budget = WriteBudget::new("TAR creation", limits);
    budget.run(cancel, |cancel| {
        let entries = planned(inputs, options, skip_problems, cancel)?;
        let plan = WritePlan::from_review(inputs, entries);
        if options.compression.is_none() {
            check_room(&place.target, plan.bytes)?;
        }
        let staging = StagingZip::new(&place.target)?;
        let mut sample = CreateProgress {
            phase: CreatePhase::Writing,
            entries_done: 0,
            entries_total: plan.count as u64,
            bytes_done: 0,
            bytes_total: plan.bytes,
        };
        progress(sample);
        let (parts, (expected, counts)) = write_through(&staging, place, cancel, |sink| {
            write_members(plan.entries, sink, options, cancel, &mut sample, progress)
                .map(|(sink, expected, counts)| (sink, (expected, counts)))
        })?;
        let bytes_written = PublishedParts::bytes(&parts);

        sample.phase = CreatePhase::Verifying;
        sample.entries_done = 0;
        sample.bytes_done = 0;
        progress(sample);
        let source = joined(&staging, &parts, &place.set, cancel)?;
        verify_stage(
            Staged::Parts(&source),
            bytes_written,
            options.compression.map(|options| options.format),
            None,
            expected,
            budget.meter(),
            cancel,
            &mut |done, bytes| {
                sample.entries_done = done;
                sample.bytes_done = bytes;
                progress(sample);
            },
        )?;
        source.check_unchanged()?;
        drop(source);

        sample.phase = CreatePhase::Publishing;
        sample.entries_done = plan.count as u64;
        progress(sample);
        budget.check()?;
        let published = publish(place, staging, &parts, cancel)?;
        Ok(CreateReport {
            destination: published.paths[0].to_string_lossy().into_owned(),
            format: options.variant.id().into(),
            files: counts.files,
            links: counts.links,
            folders: counts.folders,
            skipped: plan.skipped,
            left_out: plan.left_out,
            notes: plan.notes,
            bytes_written,
            volumes: published.paths,
            recovery_volumes: Vec::new(),
            self_extracting: None,
            post_commit_warnings: published.warnings,
        })
    })
}

#[cfg(test)]
type StageHook = Box<dyn FnOnce(&std::fs::File)>;

#[cfg(test)]
thread_local! {
    static BEFORE_VERIFY: std::cell::RefCell<Option<StageHook>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `hook` on this thread on the next stage a create or a save writes,
/// before it is measured and read back, so a test can damage it.
#[cfg(test)]
pub(super) fn before_next_verify(hook: impl FnOnce(&std::fs::File) + 'static) {
    BEFORE_VERIFY.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

#[cfg(test)]
pub(super) fn run_before_verify(stage: &std::fs::File) {
    if let Some(hook) = BEFORE_VERIFY.with(|slot| slot.borrow_mut().take()) {
        hook(stage);
    }
}

fn mismatch(what: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the written TAR archive {what}"))
}

/// Read a written stage back, through the stream decoder when it is
/// compressed, and compare every member with what was meant to be written:
/// the same names, kinds and sizes in the same order, every file's CRC-32,
/// an end marker, and a stream whose own check passes and which ends where
/// the file does.
#[allow(clippy::too_many_arguments)] // The exact stage, expected sequence and caller budget.
fn verify_stage(
    staged: Staged<'_>,
    bytes_written: u64,
    compression: Option<StreamFormat>,
    recognize: Option<&Path>,
    expected: Tape<Expected>,
    meter: &ReadMeter,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), ArchiveError> {
    // Opening a document reads its signature and stream facts as part of
    // building the listing. For a report collect those facts here, so the
    // same decoder can validate the payload and walk the entire TAR once.
    let mut facts = None;
    let mut staged = staged;
    if let (Some(path), Staged::File(staged)) = (recognize, &mut staged) {
        cancel.check()?;
        let (_, detected) = super::container(staged, path, meter)?;
        if detected != compression {
            return Err(mismatch("has a different stream format"));
        }
        if let Some(format) = detected {
            facts = Some(
                super::outer_facts(
                    staged,
                    format,
                    meter,
                    &ArchiveLimits::user_started(),
                    cancel,
                    &mut |_| {},
                )?
                .0,
            );
        }
    }
    let budget = ReadBudget {
        // The stage is complete: its length bounds the reads.
        max_read: bytes_written,
        read_limit: "TAR verification input bytes".into(),
        deadline: None,
        time_limit: "TAR verification time".into(),
        cancel: cancel.clone(),
        // The stage holds ArcForge's own stream, written with its own
        // dictionary and window: what the work may take is no bound here.
        memory: super::super::DecoderMemory::Available,
        recorded_size: facts.as_ref().and_then(|facts| facts.size),
    };
    // Each read also counts against the write's own read limit, if any.
    let mut source = match compression {
        None => {
            let mut input = match staged {
                Staged::File(file) => FileInput::new(file.try_clone()?, bytes_written, budget)?,
                Staged::Parts(source) => {
                    FileInput::new(SourceFile::set(source), bytes_written, budget)?
                }
            }
            .metered(meter);
            // Every byte is read in order: in large reads, not a header
            // block at a time.
            input.read_through(bytes_written);
            Source::Raw(input)
        }
        Some(format) => Source::Pipe(match staged {
            Staged::File(file) => PipeInput::spawn_metered(
                file.try_clone()?,
                format,
                &budget,
                facts.and_then(|facts| facts.dictionary_window),
                Some(meter),
            )?,
            Staged::Parts(source) => PipeInput::spawn_metered(
                SourceFile::set(source),
                format,
                &budget,
                facts.and_then(|facts| facts.dictionary_window),
                Some(meter),
            )?,
        }),
    };
    let input: &mut dyn TarInput = match &mut source {
        Source::Raw(raw) => raw,
        Source::Pipe(pipe) => pipe,
    };
    let mut walker = Walker::new(WalkBudget {
        max_metadata: u64::MAX,
        max_members: u64::MAX,
    });
    let mut bytes = 0_u64;
    for (index, want) in expected.rows()?.enumerate() {
        cancel.check()?;
        let want = want?;
        let member = walker
            .next(input)?
            .ok_or_else(|| mismatch(format!("ends before member {}", index + 1)))?;
        let name = want.raw_name.as_deref().unwrap_or(want.name.as_bytes());
        if member.name != name || member.kind != want.kind || member.size != want.size {
            return Err(mismatch(format!(
                "has {} where {} was written",
                String::from_utf8_lossy(&member.name),
                want.name
            )));
        }
        if member.link != want.link.as_bytes() {
            return Err(mismatch(format!(
                "has another link target for {}",
                want.name
            )));
        }
        let mut crc = Hasher::new();
        parse::copy_content(input, &member, &walker.maps, &mut |chunk| {
            crc.update(chunk);
            bytes += chunk.len() as u64;
            Ok(())
        })?;
        if want.crc32.is_some_and(|value| value != crc.finalize()) {
            return Err(mismatch(format!(
                "does not give back the bytes of {}",
                want.name
            )));
        }
        let left = member.end_offset() - input.position();
        if input.skip(left)? != left {
            return Err(mismatch("ends inside a member"));
        }
        progress(index as u64 + 1, bytes);
    }
    if walker.next(input)?.is_some() {
        return Err(mismatch("has more members than were written"));
    }
    if walker.end != Some(parse::End::Marker) {
        return Err(mismatch("has no end marker"));
    }
    walker.scan_trailing(input)?;
    if walker.trailing_data {
        return Err(mismatch("has data after its end marker"));
    }
    match &mut source {
        Source::Pipe(pipe) => {
            let decoded = pipe.finish()?.map_err(ArchiveError::from)?;
            if decoded.input_bytes != bytes_written {
                return Err(mismatch("has bytes its decoder did not read"));
            }
        }
        Source::Raw(raw) => {
            if raw.position_in_file() != bytes_written {
                return Err(mismatch("is longer than its records"));
            }
        }
    }
    Ok(())
}

/// A written stage: one file, or the parts read as one.
enum Staged<'a> {
    File(&'a mut std::fs::File),
    Parts(&'a Arc<dyn ReadSource>),
}

/// The input a verification reads.
enum Source {
    Raw(FileInput),
    Pipe(PipeInput),
}

/// Open the verified stage as the document the caller shows.
pub(super) fn open_created(
    source: ProviderSource,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let path = source.path.clone();
    let limits = ArchiveLimits::user_started();
    let policy = FilenamePolicy::default();
    let opened = TarProvider.open(source, &policy, &limits, cancel, None)?;
    let descriptor = TarProvider.descriptor();
    let format = descriptor
        .variants
        .iter()
        .find(|variant| variant.id == opened.format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported("no descriptor for the written TAR".into()))?;
    Ok(ArchiveSnapshot::from_parts(
        snapshot_id()?,
        path,
        opened.metadata_revision,
        opened.contents,
        policy,
        ArchiveCapabilities::new(&descriptor, format).with_disabled(&opened.disabled),
        Arc::clone(&opened.session),
    ))
}
