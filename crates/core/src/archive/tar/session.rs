//! An opened TAR document: previews, extraction and testing.
//!
//! Every read starts from a fresh handle on the source, checked to be the
//! file that was opened. A raw TAR seeks to each member. A compressed TAR
//! is decoded on a thread from the last point before the member that the
//! listing remembered, or from its start; members asked for in archive
//! order are read in one pass, and a member before the current position
//! starts the decode again.

mod positioned;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use crc32fast::Hasher;
use same_file::Handle;

use super::super::registry::{ArchiveSession, EntryAccess, SparseSink, WrittenArchive};
use super::super::source::{ReadSource, SourceFile};
use super::super::stream::{
    DecodeBudget, Decoded, Point, Points, StreamFacts, StreamFormat, declared_memory,
};
use super::super::{
    AppleDoubleContent, ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveLimits,
    ArchiveStream, CancellationToken, DownloadMark, EntryId, EntryStream, FilenamePolicy,
    FormatDetail, OpenPhase, OpenProgress, OpenProgressSink, ProviderMetadataProperties,
    Publication, ReviewRewrite, RewriteMetadataPreview, SkipReason, StreamLimits, StreamProgress,
    StreamTotals, StreamedEntry, WorkProgressSink,
};
use super::TarVariant;
use super::entries::{is_v7, member_details};
use super::input::{FileInput, PipeInput, ReadBudget, TarInput};
use super::parse::{self, End, ListedAppleDouble, Listing, Member, MemberKind, Piece};

/// The file as it was opened, to notice a change before reading it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Stamp {
    pub length: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub(super) fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    pub(super) fn of_set(set: &Arc<dyn ReadSource>) -> Self {
        Self {
            length: set.len(),
            modified: set.joined_modified(),
        }
    }
}

/// The compressed stream around a TAR.
#[derive(Clone, Debug)]
pub(super) struct Outer {
    pub format: StreamFormat,
    pub facts: StreamFacts,
    /// The listing's decode, when it ended without a failure.
    pub decoded: Option<Decoded>,
    /// Data after the stream, where the decoder says.
    pub trailing: Option<Option<u64>>,
    /// Where a decode of the stream can start besides its first byte.
    pub points: Arc<Points>,
}

impl Outer {
    /// A check the format records covers every decoded byte.
    pub(super) fn checked(&self) -> bool {
        self.decoded.is_some_and(|decoded| decoded.checked)
    }
}

#[derive(Debug)]
pub(super) struct TarSession {
    pub path: PathBuf,
    pub file: Mutex<File>,
    /// The files that hold the archive, read where they are. `file` is the
    /// one of them that was opened.
    pub set: Option<Arc<dyn ReadSource>>,
    pub identity: Handle,
    pub stamp: Stamp,
    pub outer: Option<Outer>,
    pub variant: TarVariant,
    pub listing: Listing,
    /// The member index of each entry, by entry ID.
    pub members: Vec<usize>,
    /// The member whose data each entry reads, by entry ID.
    pub data: Vec<usize>,
    /// The member each hard link without data names.
    pub targets: std::collections::HashMap<EntryId, usize>,
    /// Entries with nothing to create, and why.
    pub skips: std::collections::HashMap<EntryId, SkipReason>,
    /// What the listing found in each regular file named `._name`.
    pub apple_double: std::collections::HashMap<EntryId, ListedAppleDouble>,
    pub revision: String,
    /// Why a save cannot keep everything the archive holds.
    pub edit_blocker: Option<String>,
    /// Some name is neither UTF-8 nor declared UTF-8, so the archive's
    /// names are in a legacy encoding.
    pub legacy_names: bool,
    /// The uninterpreted keys of the PAX global headers.
    pub global_keys: parse::Shown<String>,
    /// The label that `tar --label` gave the archive or its first volume.
    pub label: Option<String>,
    /// Bytes of the file the open read: the headers of a raw TAR, and all
    /// of a compressed TAR's stream, as compressed bytes.
    pub opened_read: u64,
    /// The most memory a part of the compressed stream declares, once an
    /// extraction or a test has walked them ([`declared_memory`]):
    /// `Some(None)` when the walk could not follow the stream.
    pub outer_memory: Mutex<Option<Option<u64>>>,
}

impl TarSession {
    pub(super) fn member(&self, id: EntryId) -> Result<Cow<'_, Member>, ArchiveError> {
        let index = usize::try_from(id)
            .ok()
            .and_then(|id| self.members.get(id))
            .ok_or(ArchiveError::EntryNotFound(id))?;
        self.listing.members.get(*index)
    }

    /// The member whose data an entry reads: its own for a file, the file's
    /// for a hard link without data, and none for a folder, a link or a hard
    /// link whose file is not in the archive.
    fn content_member(&self, id: EntryId) -> Result<Option<Cow<'_, Member>>, ArchiveError> {
        let index = usize::try_from(id)
            .ok()
            .and_then(|id| self.data.get(id))
            .ok_or(ArchiveError::EntryNotFound(id))?;
        let member = self.listing.members.get(*index)?;
        Ok(match member.kind {
            MemberKind::File => Some(member),
            MemberKind::HardLink if member.stored_size > 0 => Some(member),
            _ => None,
        })
    }

    /// [`Self::check_unchanged`] for what [`Self::reopen`] returned.
    pub(super) fn check_read(&self, file: &SourceFile) -> Result<(), ArchiveError> {
        match file {
            SourceFile::One(file) => self.check_unchanged(file),
            SourceFile::Set { source, .. } => source.check_unchanged(),
        }
    }

    pub(super) fn check_unchanged(&self, file: &File) -> Result<(), ArchiveError> {
        if let Some(set) = &self.set {
            return set.check_unchanged();
        }
        if Stamp::of(file)? == self.stamp
            && Handle::from_file(file.try_clone()?).map_err(|_| ArchiveError::SourceChanged)?
                == self.identity
        {
            Ok(())
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }

    /// A new handle on the source, checked to be the file that was opened.
    /// The decoded TAR's size where its stream records it.
    /// The most memory decoding the compressed stream around the TAR takes
    /// under `limits`: from the walk over every member, lzip member, XZ
    /// block or Zstandard frame, done once, or, where the walk cannot
    /// follow the stream, the first one's from the facts. `None` for a raw
    /// TAR.
    fn outer_memory(
        &self,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        started: Instant,
        bytes_read: &mut u64,
    ) -> Result<Option<u64>, ArchiveError> {
        let Some(outer) = &self.outer else {
            return Ok(None);
        };
        let budget = DecodeBudget {
            max_output: u64::MAX,
            output_limit: "decoded TAR bytes",
            max_input: limits.max_read_bytes,
            input_limit: "entry input bytes",
            deadline: limits.deadline(started),
            time_limit: "extraction time",
            cancel,
            memory: limits.decoder_memory,
            recorded_size: outer.facts.size,
        };
        let mut cached = self
            .outer_memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let declared = match *cached {
            Some(declared) => declared,
            None => {
                let mut file = self.reopen()?;
                let declared = declared_memory(
                    outer.format,
                    &mut file,
                    &budget,
                    bytes_read,
                    super::super::stream::XzWindows::Bounded,
                );
                self.check_read(&file)?;
                let declared = declared?;
                *cached = Some(declared);
                declared
            }
        };
        Ok(declared
            .map(|declared| budget.memory_for(outer.format, declared))
            .or(outer.facts.decoder_memory))
    }

    pub(super) fn recorded_size(&self) -> Option<u64> {
        self.outer.as_ref().and_then(|outer| outer.facts.size)
    }

    pub(super) fn dictionary_window(&self) -> Option<u64> {
        let outer = self.outer.as_ref()?;
        if !matches!(outer.format, StreamFormat::Lzip | StreamFormat::Xz) {
            return None;
        }
        self.outer_memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flatten()
            .or(outer.facts.dictionary_window)
    }

    pub(super) fn reopen(&self) -> Result<SourceFile, ArchiveError> {
        if let Some(set) = &self.set {
            set.check_unchanged()?;
            return Ok(SourceFile::set(set));
        }
        let file = super::super::source::open_regular(&self.path)
            .map_err(|_| ArchiveError::SourceChanged)?;
        self.check_unchanged(&file)?;
        Ok(file.into())
    }

    fn reader(&self, budget: ReadBudget) -> Result<Reader, ArchiveError> {
        let file = self.reopen()?;
        Ok(match &self.outer {
            None => Reader::Raw(FileInput::new(file, self.stamp.length, budget)?),
            Some(outer) => Reader::Pipe {
                format: outer.format,
                pipe: None,
                budget: Box::new(budget),
                retired: 0,
                points: Some(Arc::clone(&outer.points)),
            },
        })
    }

    fn format_details(&self) -> Vec<FormatDetail> {
        let mut details = Vec::new();
        let mut push = |label, value: String| details.push(FormatDetail::new(label, value));
        let mut variant = self.variant.name().to_owned();
        if is_v7(&self.listing) {
            variant.push_str(" (V7 headers, before POSIX)");
        }
        push("TAR format", variant);
        if let Some(label) = &self.label {
            push("Volume label", label.clone());
        }
        match &self.outer {
            None => push("Compression", "None".into()),
            Some(outer) => {
                push("Compression", outer.format.label().to_owned());
                push("Check", outer.facts.check.unwrap_or("None").to_owned());
                if let Some(name) = &outer.facts.stored_name {
                    push("Stored name", name.clone());
                }
                if let Some(decoded) = outer.decoded {
                    push(
                        "Decoded size",
                        super::super::free_space::size_with_bytes(decoded.bytes),
                    );
                }
            }
        }
        let globals = self.listing.members.globals;
        if globals > 0 {
            push("PAX global headers", globals.to_string());
        }
        if !self.global_keys.is_empty() {
            push(
                "PAX global records",
                super::entries::shown(
                    self.global_keys.items.iter().cloned(),
                    self.global_keys.more,
                ),
            );
        }
        push(
            "End of archive",
            match (&self.listing.damage, self.listing.end) {
                (Some(damage), _) => {
                    format!("Damaged at byte {}: {}", damage.offset, damage.reason)
                }
                (None, End::Marker) => "Two zero blocks".into(),
                (None, End::SingleBlock) => "One zero block".into(),
                (None, End::Padding) => "A few bytes of padding".into(),
                (None, End::Missing) => "Missing".into(),
            },
        );
        if self.listing.trailing_data {
            push("Trailing data", "Yes".into());
        }
        details
    }
}

/// The room that `member` takes where its holes take none: its stored data,
/// and what the ends of each piece can add in blocks of the disk.
pub(super) fn holes_room(member: &Member) -> Option<u64> {
    const DISK_BLOCK: u64 = 4096;
    let sparse = member.sparse.as_ref()?;
    Some(
        sparse
            .segments
            .saturating_add(1)
            .saturating_mul(2 * DISK_BLOCK)
            .saturating_add(member.stored_size),
    )
}

/// Where a session's reads come from.
enum Reader {
    Raw(FileInput),
    Pipe {
        format: StreamFormat,
        pipe: Option<PipeInput>,
        /// Boxed, as it is the larger part of a variant the raw reader
        /// does not need.
        budget: Box<ReadBudget>,
        /// Compressed bytes read by decodes that were restarted.
        retired: u64,
        /// Where a decode can start. None for work that needs the check of
        /// the whole stream.
        points: Option<Arc<Points>>,
    },
}

/// The least decoded data that is worth another start.
const WORTH_A_START: u64 = 16 * 1024 * 1024;

impl Reader {
    fn bytes_read(&self) -> u64 {
        match self {
            Self::Raw(input) => input.bytes_read(),
            Self::Pipe { pipe, retired, .. } => {
                retired + pipe.as_ref().map_or(0, PipeInput::bytes_read)
            }
        }
    }

    /// Position the input at `member`'s first header record, check that the
    /// records are the ones listed, and leave it at the content. A
    /// compressed TAR decodes the bytes before the content to pass them,
    /// from the last point it can start at; `passed` hears how many, after
    /// every skip step and once at the content, so a caller can report them
    /// and the work done for them. On the way it checks the header records
    /// of the members in `headers` it passes, the same way, and moves them
    /// to `headers.checked`. `through` is where the bytes the caller reads
    /// in order from the member's header on end: a raw TAR reads up to there
    /// in large reads, from the file, when the member comes up.
    fn seek_member(
        &mut self,
        session: &TarSession,
        member: &Member,
        through: u64,
        headers: &mut AheadHeaders,
        passed: &mut dyn FnMut(u64),
    ) -> Result<&mut dyn TarInput, ArchiveError> {
        if let Self::Pipe { points, .. } = self
            && points.is_some()
        {
            let result = self.pass_to_content(session, member, through, headers, passed);
            match (result, &mut *self) {
                // What a point gave is not what was listed. The start of the
                // stream has the answer, whatever is wrong with the point.
                (
                    Err(ArchiveError::SourceChanged | ArchiveError::InvalidArchive(_)),
                    Self::Pipe {
                        pipe: Some(pipe),
                        points,
                        ..
                    },
                ) if pipe.started() > 0 => *points = None,
                (result, _) => {
                    result?;
                    return Ok(self.input());
                }
            }
        }
        self.pass_to_content(session, member, through, headers, passed)?;
        Ok(self.input())
    }

    fn input(&mut self) -> &mut dyn TarInput {
        match self {
            Self::Raw(input) => input,
            Self::Pipe { pipe, .. } => pipe.as_mut().expect("started to pass a member"),
        }
    }

    fn pass_to_content(
        &mut self,
        session: &TarSession,
        member: &Member,
        through: u64,
        headers: &mut AheadHeaders,
        passed: &mut dyn FnMut(u64),
    ) -> Result<(), ArchiveError> {
        let decoded_from = match self {
            Self::Raw(input) => {
                input.seek_to(member.header_offset)?;
                input.read_through(through);
                None
            }
            Self::Pipe { pipe, points, .. } => {
                // The headers on the way need the data from there on.
                let at = pipe.as_ref().map(PipeInput::position);
                let behind = at.filter(|&at| at <= member.header_offset);
                let first = (headers.ahead)
                    .range(behind.unwrap_or(0)..member.header_offset)
                    .next()
                    .map_or(member.header_offset, |(&offset, _)| offset);
                let point = points.as_ref().and_then(|points| points.before(first));
                let start = point.as_ref().map_or(0, |point| point.output);
                let whole =
                    points.is_some() || (pipe.as_ref()).is_none_or(|pipe| pipe.started() == 0);
                if !whole || behind.is_none_or(|at| start >= at.saturating_add(WORTH_A_START)) {
                    self.start(session, point)?;
                }
                let Self::Pipe {
                    pipe: Some(pipe), ..
                } = self
                else {
                    unreachable!("started above")
                };
                let from = pipe.position();
                let on_the_way: Vec<_> = headers
                    .ahead
                    .range(from..member.header_offset)
                    .map(|(&offset, &header)| (offset, header))
                    .collect();
                for (offset, (records, crc)) in on_the_way {
                    skip_to(pipe, offset, from, passed)?;
                    check_header(pipe, records, crc)?;
                    headers.ahead.remove(&offset);
                    headers.checked.insert(offset);
                }
                skip_to(pipe, member.header_offset, from, passed)?;
                Some(from)
            }
        };
        let input = self.input();
        check_header(
            input,
            member.data_offset - member.header_offset,
            member.header_crc,
        )?;
        let map = member.content_offset() - member.data_offset;
        if input.skip(map)? != map {
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(from) = decoded_from {
            passed(input.position() - from);
        }
        Ok(())
    }

    /// Start a decode of the compressed stream, in place of the current one.
    fn start(&mut self, session: &TarSession, from: Option<Point>) -> Result<(), ArchiveError> {
        let Self::Pipe {
            format,
            pipe,
            budget,
            retired,
            ..
        } = self
        else {
            return Ok(());
        };
        if let Some(old) = pipe.take() {
            *retired += old.bytes_read();
        }
        let mut next = budget.clone();
        next.max_read = next.max_read.saturating_sub(*retired);
        *pipe = Some(PipeInput::spawn_part(
            session.reopen()?,
            *format,
            &next,
            session.dictionary_window(),
            (from, None),
            None,
        )?);
        Ok(())
    }

    /// Read what comes next with the check of the whole stream: a decode from
    /// its first byte that `finish` can see to the end.
    fn read_whole(&mut self) {
        if let Self::Pipe { points, .. } = self {
            *points = None;
        }
    }
}

/// Skip a compressed TAR to `to`, telling `passed` how far it is from `from`
/// after every step.
fn skip_to(
    pipe: &mut PipeInput,
    to: u64,
    from: u64,
    passed: &mut dyn FnMut(u64),
) -> Result<(), ArchiveError> {
    while pipe.position() < to {
        let step = (to - pipe.position()).min(pipe.skip_step());
        if pipe.skip(step)? != step {
            return Err(ArchiveError::SourceChanged);
        }
        passed(pipe.position() - from);
    }
    Ok(())
}

/// Read `records` bytes of header records and check them against the CRC
/// the listing took of them.
fn check_header(input: &mut dyn TarInput, records: u64, listed: u32) -> Result<(), ArchiveError> {
    let mut left = records;
    let mut crc = Hasher::new();
    let mut buffer = [0_u8; 4096];
    while left > 0 {
        let step = left.min(buffer.len() as u64) as usize;
        if input.read_full(&mut buffer[..step])? != step {
            return Err(ArchiveError::SourceChanged);
        }
        crc.update(&buffer[..step]);
        left -= step as u64;
    }
    if crc.finalize() != listed {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(())
}

/// The members without data a caller said it will ask for, such as folders
/// and links. Asking for a member before the position of a compressed TAR
/// decodes it again from its start, and tar on macOS lists the folders of a
/// folder well before their contents, so their header records are checked
/// as the stream passes them, and a later request needs no new decode.
#[derive(Default)]
struct AheadHeaders {
    /// By header offset: the length of the header records and their CRC.
    ahead: BTreeMap<u64, (u64, u32)>,
    /// The header offsets of those whose records were checked.
    checked: HashSet<u64>,
}

impl ArchiveSession for TarSession {
    fn hold_file(&mut self, file: File) -> Result<(), ArchiveError> {
        self.identity = Handle::from_file(file.try_clone()?)?;
        self.file = Mutex::new(file);
        Ok(())
    }

    /// A save writes the whole TAR again, and a compressed one compresses
    /// all of it again.
    fn direct_mode_blocker(&self) -> Option<String> {
        self.outer.as_ref().map(|outer| {
            format!(
                "The archive is a TAR compressed with {}, so each save would compress all of it again.",
                outer.format.name()
            )
        })
    }

    fn matches_host_file(&self, file: &super::super::source::HostFile) -> bool {
        file.matches_handle(&self.identity)
    }

    fn has_format_header_comment(&self) -> bool {
        self.listing.has_pax_comments
            || self
                .outer
                .as_ref()
                .and_then(|outer| outer.facts.stored_comment.as_ref())
                .is_some_and(|comment| !comment.is_empty())
    }

    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        progress: &super::super::OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        let outer = self.outer.as_ref().map(|outer| outer.format);
        Ok(super::entries::build(
            &self.listing,
            policy,
            0,
            outer,
            (cancel, progress),
            &mut |_| {},
        )?
        .entries)
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        super::super::capabilities::require_editing()?;
        super::rewrite::check_rename(self, entry, name)
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    /// A raw TAR seeks to the member and reads only it. A compressed TAR
    /// decodes everything from the last point before the member: like the
    /// files before a solid RAR file, that must fit the preview output limit,
    /// and the compressed bytes from there to the member's end, estimated
    /// from the stream's ratio, its read limit.
    fn preview_within(&self, entry: EntryId, limits: &ArchiveLimits) -> bool {
        let Some(outer) = &self.outer else {
            return true;
        };
        let Ok(Some(member)) = self.content_member(entry) else {
            return true;
        };
        let start = outer.points.start_before(member.header_offset);
        let end = member.data_offset.saturating_add(member.stored_size);
        let decoded = self.listing.end_offset.max(end).max(1);
        let compressed =
            (u128::from(end - start) * u128::from(self.stamp.length)).div_ceil(u128::from(decoded));
        // The outer stream's window, within what the preview's decoder
        // may take.
        let memory = outer
            .facts
            .decoder_memory
            .is_none_or(|needed| limits.decoder_memory.limit_for(needed).is_none());
        member.data_offset - start <= limits.max_preview_bytes
            && compressed <= u128::from(limits.max_read_bytes)
            && memory
    }

    fn extraction_skip(&self, entry: EntryId) -> Option<SkipReason> {
        self.skips.get(&entry).copied()
    }

    /// The listing read every `._` member that starts with the AppleDouble
    /// header, so any other answer is no.
    fn apple_double_checked(&self, entry: EntryId) -> Option<AppleDoubleContent> {
        Some(match self.apple_double.get(&entry) {
            Some(ListedAppleDouble::Metadata(summary)) => AppleDoubleContent::Metadata {
                summary: summary.clone(),
            },
            Some(ListedAppleDouble::NoHeader) => AppleDoubleContent::NotAppleDouble,
            Some(ListedAppleDouble::TooLarge) => AppleDoubleContent::TooLarge,
            Some(ListedAppleDouble::NotMetadata(reason)) => AppleDoubleContent::NotMetadata {
                reason: reason.clone(),
            },
            // The listing did not read its data: a link, or a member stored
            // in a form whose data the listing passes without reading.
            None => AppleDoubleContent::NotMetadata {
                reason: "it is not stored as a plain file".into(),
            },
        })
    }

    /// `tar -r` and `tar -u` append members; extracting writes each over
    /// the earlier ones with its name.
    fn later_entries_replace(&self) -> bool {
        true
    }

    fn damage(&self) -> Option<String> {
        self.listing.damage.as_ref().map(|damage| {
            format!(
                "the archive is damaged at byte {}: {}",
                damage.offset, damage.reason
            )
        })
    }

    fn extraction_damage(&self) -> Option<String> {
        self.listing
            .damage
            .as_ref()
            .map(|damage| super::damage_warning(damage.offset, &damage.reason, self.listing.doubt))
    }

    fn contents_in_doubt(&self) -> bool {
        self.listing.doubt
    }

    fn cautions(&self) -> Vec<String> {
        super::cautions(&self.listing, self.label.as_deref(), self.outer.is_some())
    }

    fn unlisted_part(&self) -> Option<String> {
        self.damage()
            .or_else(|| {
                (self.listing.end == End::Missing)
                    .then(|| "the archive has no end marker, so its end may be cut off".to_owned())
            })
            .or_else(|| {
                let trailing = self.listing.trailing_data
                    || self
                        .outer
                        .as_ref()
                        .is_some_and(|outer| outer.trailing.is_some());
                trailing
                    .then(|| "the file also holds data that is not part of the archive".to_owned())
            })
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        matches!(
            capability,
            ArchiveCapability::Delete
                | ArchiveCapability::Rename
                | ArchiveCapability::SaveCopy
                | ArchiveCapability::ReplaceArchive
        )
        .then_some(self.edit_blocker.as_ref())
        .flatten()
        .map(|reason| format!("this TAR archive cannot be edited: {reason}"))
    }

    /// The ZIP write profile does not cover this save.
    fn save_limits(&self, _profile: &StreamLimits) -> StreamLimits {
        StreamLimits::user_started()
    }

    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        _limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        super::super::capabilities::require_editing()?;
        super::rewrite::preview(self, policy, edits, destination, publication, cancel)
    }

    fn save_copy_reviewed(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
        progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        super::super::capabilities::require_editing()?;
        super::rewrite::save(
            self,
            policy,
            edits,
            destination,
            publication,
            limits,
            cancel,
            review,
            progress,
        )
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details: match entry {
                None => self.format_details(),
                Some(id) => self
                    .member(id)
                    .map(|member| member_details(&member))
                    .unwrap_or_default(),
            },
        }
    }

    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_unchanged(&file)
    }

    fn share_folder_decode(&self, first: EntryId, second: EntryId, limits: &StreamLimits) -> bool {
        let Some(decoded) = self.outer.as_ref().and_then(|outer| outer.decoded) else {
            return false;
        };
        if decoded.bytes > limits.max_total_bytes || self.stamp.length > limits.max_read_bytes {
            return false;
        }
        let (Ok(a), Ok(b)) = (self.member(first), self.member(second)) else {
            return false;
        };
        a.sparse.is_none() && b.sparse.is_none() && a.end_offset() == b.header_offset
    }

    fn room_without_holes(&self, entry: EntryId) -> Option<u64> {
        if !self.listing.members.any_sparse {
            return None;
        }
        holes_room(&*self.member(entry).ok()?)
    }

    fn decoded_before(&self, entry: EntryId) -> u64 {
        // An uncompressed TAR seeks to the member, a compressed one to the
        // last point before it.
        let Some(outer) = &self.outer else {
            return 0;
        };
        self.member(entry).map_or(0, |member| {
            member.content_offset() - outer.points.start_before(member.header_offset)
        })
    }

    fn supports_positioned_reads(&self) -> bool {
        true
    }

    fn start_positioned(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.reopen().map(drop)
    }

    fn open_positioned(
        self: std::sync::Arc<Self>,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<super::super::EntryPreviewRange>, ArchiveError> {
        positioned::open(self, entry, limits, cancel)
    }

    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.member(id).map(|_| ())
    }

    fn preview(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_progress(entry, policy, limits, cancel, &OpenProgressSink::default())
    }

    /// The bytes read, as Copying of the member's size; for a compressed
    /// TAR, apart from them, the bytes decoded to reach the member, of the
    /// member's offset in the TAR.
    fn preview_with_progress(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        let Some(member) = self.content_member(entry)? else {
            return Err(ArchiveError::Unsupported(
                "only files have a preview".into(),
            ));
        };
        if member.size > limits.max_preview_bytes {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {} bytes; whole-entry preview limit is {} bytes",
                member.size, limits.max_preview_bytes
            )));
        }
        // A member deep in a compressed TAR is reached by decoding what
        // comes before it, within the read budget and time of a preview.
        let mut reader = self.reader(ReadBudget {
            max_read: limits.max_read_bytes,
            read_limit: "preview input bytes".into(),
            deadline: Instant::now().checked_add(limits.operation_timeout),
            time_limit: "preview time".into(),
            cancel: cancel.clone(),
            memory: limits.decoder_memory,
            recorded_size: self.recorded_size(),
        })?;
        // A preview decodes from the last point before the member. Another
        // member can hold the entry's data.
        let to_reach = (self.outer.as_ref())
            .map(|outer| member.content_offset() - outer.points.start_before(member.header_offset));
        let copying = |read: usize, decoded: u64| {
            OpenProgress::bytes(OpenPhase::Copying, read as u64, Some(member.size))
                .decoded(decoded, to_reach)
        };
        let mut decoded = 0;
        let input = reader.seek_member(
            self,
            &member,
            member.end_offset(),
            &mut AheadHeaders::default(),
            &mut |passed| {
                decoded = passed;
                progress.report(copying(0, passed));
            },
        )?;
        let mut bytes = Vec::with_capacity(member.size as usize);
        parse::copy_content(input, &member, &self.listing.maps, &mut |chunk| {
            bytes.extend_from_slice(chunk);
            progress.report(copying(bytes.len(), decoded));
            Ok(())
        })?;
        cancel.check()?;
        Ok(bytes)
    }

    /// A TAR records no checksum of a member's data, and a preview of a
    /// compressed TAR stops before the stream's own check.
    fn preview_checks_data(&self) -> bool {
        false
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        let started = Instant::now();
        let reader = self.reader(ReadBudget {
            max_read: limits.max_read_bytes,
            read_limit: "entry input bytes".into(),
            deadline: limits.deadline(started),
            time_limit: "extraction time".into(),
            cancel: cancel.clone(),
            memory: limits.decoder_memory,
            recorded_size: self.recorded_size(),
        })?;
        Ok(Box::new(TarEntries {
            session: self,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failure: None,
            reader,
            claimed: false,
            after_open: false,
            damage: None,
            entry_error: false,
            headers: AheadHeaders::default(),
        }))
    }
}

struct TarEntries<'a> {
    session: &'a TarSession,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
    reader: Reader,
    /// An entry was reported verified on the strength of the compressed
    /// stream's check, which `finish` must then see to the end.
    claimed: bool,
    /// See [`EntryStream::count_the_open`].
    after_open: bool,
    /// Where the compressed stream stopped decoding, and why: members after
    /// it fail at once instead of decoding the stream again.
    damage: Option<(u64, ArchiveError)>,
    /// The last failure was in an entry's own data.
    entry_error: bool,
    headers: AheadHeaders,
}

/// Counts what a sink accepted, for the totals of a failed entry.
struct Counting<'s> {
    sink: Sink<'s>,
    written: u64,
    limit: u64,
    limit_name: &'static str,
}

impl TarEntries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        Ok(())
    }

    fn size_fits(&self, size: u64) -> Result<(), ArchiveError> {
        if size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "per-entry streamed output bytes".into(),
            ));
        }
        if self
            .totals
            .bytes_written
            .checked_add(size)
            .is_none_or(|total| total > self.limits.max_total_bytes)
        {
            return Err(ArchiveError::LimitExceeded(
                "cumulative streamed output bytes".into(),
            ));
        }
        Ok(())
    }

    fn read(
        &mut self,
        entry: EntryId,
        sink: Sink<'_>,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<u64, ArchiveError> {
        self.check()?;
        self.entry_error = false;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
        }
        let session = self.session;
        // Only files carry data an output gets; a folder or link is read for
        // its header records.
        let (member, content) = match session.content_member(entry)? {
            Some(member) => (member, true),
            None => (session.member(entry)?, false),
        };
        if content {
            self.size_fits(member.size)?;
        }
        if let Some((at, error)) = &self.damage
            && member.end_offset() > *at
        {
            self.entry_error = true;
            return Err(error.clone());
        }
        if !content && self.headers.checked.contains(&member.header_offset) {
            self.totals.entries += 1;
            return Ok(0);
        }
        let before = self.totals.bytes_written;
        let entry_size = if content { member.size } else { 0 };
        let whole_holes = matches!(sink, Sink::Sparse(_));
        let mut counting = Counting {
            sink,
            written: 0,
            limit: self.limits.max_entry_bytes,
            limit_name: "per-entry streamed output bytes",
        };
        // A compressed TAR decodes what comes before the member to pass it,
        // like the members before an entry in a solid archive.
        let discarded_before = self.totals.bytes_discarded;
        let mut discarded = 0;
        // The member's own bytes are read in order from here, its header
        // and data in one read where they fit.
        let through = if content {
            member.end_offset()
        } else {
            member.data_offset
        };
        let result = (|| {
            let input = self.reader.seek_member(
                session,
                &member,
                through,
                &mut self.headers,
                &mut |passed| {
                    discarded = passed;
                    progress(StreamProgress {
                        entry_id: entry,
                        bytes_discarded: discarded_before + passed,
                        entry_bytes_written: 0,
                        total_bytes_written: before,
                        entry_size,
                    });
                },
            )?;
            if !content {
                return Ok(0);
            }
            let discarded = discarded_before + discarded;
            let mut take = |piece: Piece<'_>| {
                counting.take(piece)?;
                progress(StreamProgress {
                    entry_id: entry,
                    bytes_discarded: discarded,
                    entry_bytes_written: counting.written,
                    total_bytes_written: before + counting.written,
                    entry_size: member.size,
                });
                Ok(())
            };
            let maps = &session.listing.maps;
            if whole_holes {
                parse::copy_pieces(input, &member, maps, &mut take)
            } else {
                parse::copy_content(input, &member, maps, &mut |bytes| take(Piece::Data(bytes)))
            }
        })();
        self.totals.bytes_discarded = discarded_before + discarded;
        self.totals.bytes_written += counting.written;
        self.totals.bytes_read = self.reader.bytes_read();
        match result {
            Ok(written) => {
                self.totals.entries += 1;
                Ok(written)
            }
            Err(error) => {
                // Damaged compressed data fails the members from there on;
                // the members before it can still be read.
                if let (
                    Reader::Pipe {
                        pipe: Some(pipe), ..
                    },
                    ArchiveError::InvalidArchive(_),
                ) = (&self.reader, &error)
                {
                    self.damage = Some((pipe.position(), error.clone()));
                    self.entry_error = true;
                }
                Err(error)
            }
        }
    }

    /// Note the header records of a member without data that a compressed
    /// TAR passes before the caller asks for it; see [`AheadHeaders`].
    fn expect_header(&mut self, id: EntryId, member: &Member) -> Result<(), ArchiveError> {
        if matches!(self.reader, Reader::Pipe { .. })
            && self.session.content_member(id)?.is_none()
            && !self.headers.checked.contains(&member.header_offset)
        {
            self.headers.ahead.insert(
                member.header_offset,
                (member.data_offset - member.header_offset, member.header_crc),
            );
        }
        Ok(())
    }

    fn copy_to(
        &mut self,
        entry: EntryId,
        sink: Sink<'_>,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = self.read(entry, sink, progress).map(|bytes| StreamedEntry {
            entry_id: entry,
            bytes_written: bytes,
            // An extraction stops after the last member it needs, before
            // the compressed stream's check; raw TAR records no data check.
            crc32_verified: false,
        });
        self.poison(result)
    }

    fn poison<T>(&mut self, result: Result<T, ArchiveError>) -> Result<T, ArchiveError> {
        if let Err(error) = &result
            && !self.entry_error
        {
            self.failure = Some(error.clone());
        }
        result
    }

    /// Whether a member's data is covered by the compressed stream's check.
    fn covered(&self) -> bool {
        self.session.outer.as_ref().is_some_and(Outer::checked)
    }

    /// The result of an entry that the open decoded and checked.
    fn opened(&mut self, entry: EntryId) -> Result<StreamedEntry, ArchiveError> {
        self.check()?;
        self.entry_error = false;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
        }
        let size = (self.session.content_member(entry)?).map_or(0, |member| member.size);
        self.size_fits(size)?;
        self.totals.entries += 1;
        self.totals.bytes_written += size;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: size,
            crc32_verified: true,
        })
    }
}

impl Counting<'_> {
    fn take(&mut self, piece: Piece<'_>) -> Result<(), ArchiveError> {
        let length = match piece {
            Piece::Data(bytes) => bytes.len() as u64,
            Piece::Hole(length) => length,
        };
        let total = self.written.saturating_add(length);
        if total > self.limit {
            return Err(ArchiveError::LimitExceeded(self.limit_name.into()));
        }
        match (piece, &mut self.sink) {
            (Piece::Data(bytes), Sink::Plain(sink)) => sink.write_all(bytes),
            (Piece::Data(bytes), Sink::Sparse(sink)) => sink.write_all(bytes),
            (Piece::Hole(length), Sink::Sparse(sink)) => sink.hole(length),
            (Piece::Hole(_), Sink::Plain(_)) => Ok(()),
        }
        .map_err(ArchiveError::from)?;
        self.written = total;
        Ok(())
    }
}

/// Where the content of a member goes.
enum Sink<'a> {
    Plain(&'a mut dyn Write),
    /// Holes stay holes.
    Sparse(&'a mut dyn SparseSink),
}

impl EntryStream for TarEntries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            let mut total = 0_u64;
            for id in entries {
                let member = self.session.member(id)?;
                if matches!(member.kind, MemberKind::File) {
                    total = total.saturating_add(member.size);
                }
                self.expect_header(id, &member)?;
                count += 1;
            }
            if count > self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("extraction entries".into()));
            }
            if total > self.limits.max_total_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "cumulative streamed output bytes".into(),
                ));
            }
            // The compressed stream's memory, every part of it, checked
            // before the caller creates anything, as the decoder checks
            // each part when it starts.
            if count > 0
                && let Reader::Pipe { retired, .. } = &mut self.reader
            {
                let mut remaining = self.limits.clone();
                remaining.max_read_bytes = remaining
                    .max_read_bytes
                    .saturating_sub(self.totals.bytes_read);
                let mut read = 0;
                let needed =
                    self.session
                        .outer_memory(&remaining, &self.cancel, self.started, &mut read);
                *retired += read;
                self.totals.bytes_read += read;
                if let Some(needed) = needed? {
                    self.limits.decoder_memory.check(needed)?;
                }
            }
            Ok(())
        })();
        self.entry_error = false;
        self.poison(result)
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.copy_to(entry, Sink::Plain(sink), progress)
    }

    fn copy_sparse_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn SparseSink,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.copy_to(entry, Sink::Sparse(sink), progress)
    }

    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let covered = self.covered();
        if covered && self.after_open && self.session.listing.damage.is_none() {
            let result = self.opened(entry);
            return self.poison(result);
        }
        self.reader.read_whole();
        let read = self.read(entry, Sink::Plain(sink), progress);
        let result = read.map(|bytes| StreamedEntry {
            entry_id: entry,
            bytes_written: bytes,
            // The compressed stream's check covers every byte; `finish`
            // decodes to its end before this claim can count.
            crc32_verified: covered,
        });
        if result.is_ok() && covered {
            self.claimed = true;
        }
        self.poison(result)
    }

    fn count_the_open(&mut self) {
        self.after_open = true;
    }

    fn resume_after_entry_error(&mut self) -> bool {
        self.entry_error && self.failure.is_none()
    }

    fn totals(&self) -> StreamTotals {
        self.totals
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        let file = self
            .session
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(DownloadMark::read(&file, &self.session.path)?)
    }

    fn finish(mut self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        if let Some((_, error)) = &self.damage {
            self.session.reopen()?;
            return Err(error.clone());
        }
        if let Reader::Pipe { pipe, .. } = &self.reader {
            // A claim needs the stream's check, at its end. A pass that read
            // every member is checked too, as that costs only the rest of
            // the stream after the last member.
            // The damage of a damaged stream is known and reported; the
            // members before it read as they are.
            let at_end = self.session.listing.damage.is_none()
                && pipe
                    .as_ref()
                    .is_some_and(|pipe| pipe.position() >= self.session.listing.end_offset);
            // A claim is for a decode from the first byte.
            let missing = pipe.as_ref().is_none_or(|pipe| pipe.started() > 0);
            if self.claimed && missing {
                self.reader.start(self.session, None)?;
            }
            if let Reader::Pipe {
                pipe: Some(pipe), ..
            } = &mut self.reader
                && (self.claimed || at_end)
            {
                match pipe.finish()? {
                    Ok(_) => {}
                    Err(failure) => return Err(failure.into()),
                }
            }
        }
        self.totals.bytes_read = self.reader.bytes_read();
        self.session.check_unchanged(
            &self
                .session
                .file
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )?;
        Ok(self.totals)
    }
}
