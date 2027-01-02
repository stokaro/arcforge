//! All offsets used by a reader come from a subrange of its enclosing file.
//! Validate the complete table before iterating it, then read one record at
//! a time. Never allocate a raw section or assume that a virtual size is a
//! count of physical bytes.
use std::collections::BTreeMap;
use std::fs::File;
use std::sync::Arc;
use std::time::Instant;

use super::super::derived::entry;
use super::super::registry::{ArchiveContents, OpenedArchive};
use super::super::source::{HostFile, ImageOrigin, ReadMeter, ReadSource};
use super::super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryId,
    EntryKind, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::names::Names;
use super::session::{Renamed, Session};
use sha2::{Digest, Sha256};

pub(super) fn bad(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid file layout: {reason}"))
}

pub(super) fn le16(b: &[u8], i: usize) -> u64 {
    u16::from_le_bytes([b[i], b[i + 1]]).into()
}
pub(super) fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("fixed 64-bit field"))
}

pub(super) fn le32(b: &[u8], i: usize) -> u64 {
    u32::from_le_bytes(b[i..i + 4].try_into().expect("fixed 32-bit field")).into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub at: u64,
    pub len: u64,
}
impl Span {
    pub fn whole(len: u64) -> Self {
        Self { at: 0, len }
    }
    pub fn end(self) -> u64 {
        self.at + self.len
    }
    pub fn part(self, start: u64, len: u64) -> Result<Self, ArchiveError> {
        if start > self.len || len > self.len - start {
            return Err(bad("range outside its container"));
        }
        Ok(Self {
            at: self.at + start,
            len,
        })
    }
    pub fn table(self, start: u64, count: u64, width: u64) -> Result<Self, ArchiveError> {
        self.part(
            start,
            count
                .checked_mul(width)
                .ok_or_else(|| bad("table length overflow"))?,
        )
    }
}

pub(super) fn guid(b: &[u8]) -> String {
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        le32(b, 0),
        le16(b, 4),
        le16(b, 6),
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// One map per level. A resource belongs inside its section, but two
/// independent section payloads may never overlap.
#[derive(Default)]
pub(super) struct Ranges(BTreeMap<u64, u64>);
impl Ranges {
    pub fn add(&mut self, span: Span) -> Result<(), ArchiveError> {
        if span.len == 0 {
            return Ok(());
        }
        if self
            .0
            .range(..span.end())
            .next_back()
            .is_some_and(|(_, end)| *end > span.at)
        {
            return Err(bad("overlapping or repeated ranges"));
        }
        self.0.insert(span.at, span.end());
        Ok(())
    }
}

#[derive(Debug)]
pub(super) enum Piece {
    /// An intact directory record whose payload cannot be represented.
    /// Always the only piece. Even a declared size of zero is not readable.
    NotRead {
        reason: String,
        size: Option<u64>,
        /// The file is damaged there, rather than of a kind that is not
        /// supported.
        damaged: bool,
    },
    Source(Span),
    Disk(Arc<super::disk::Mapping>),
    Udif(Arc<super::disk::Udif>),
    Packed(super::disk::Block),
    /// The data of a file that NTFS or Windows compressed on its volume.
    Ntfs(Box<super::disk::NtfsPacked>),
    /// The data of a file on a Btrfs volume, whose checksums are checked as it
    /// is read. Always the only piece.
    Btrfs(Arc<super::disk::BtrfsData>),
    /// Text-encoded bytes of the source, decoded as they are read: a MIME
    /// part in base64 or quoted-printable.
    Transfer(super::mail::Transfer),
    /// One fork of a BinHex file, decoded from its text as it is read.
    BinHex(super::mac::BinHexFork),
    /// One fork of a file in a StuffIt archive.
    StuffIt(super::mac::StuffItFork),
    /// LZFu message body stored in a TNEF MAPI property.
    RichText(super::mail::RichText),
    /// Logical bytes without backing storage, including unwritten file tails.
    Zero(u64),
    Ready(Vec<u8>),
    /// A slice of an already checked, budgeted buffer shared by parent
    /// sections and their children. Never charge or copy it twice.
    Shared(Arc<Vec<u8>>, std::ops::Range<usize>),
}
#[derive(Debug)]
pub(super) struct Item {
    pub parts: Vec<Piece>,
    pub details: Vec<FormatDetail>,
    pub size: u64,
    pub input: u64,
    pub discarded: u64,
    pub workspace: u64,
}

/// What [`Index::aside`] found.
pub(super) struct Aside {
    pub items: Vec<(ArchiveEntry, Item)>,
    pub damage: Option<String>,
}

/// Preserve the original name bytes alongside this single, portable
/// component. A name from an object is never a directory hierarchy.
pub(super) fn component(raw: &[u8]) -> String {
    // Leave room for a section number, a type prefix and an extension.
    // The full bytes remain in raw_name_hex.
    let mut name = String::new();
    for &byte in raw {
        if name.len() >= 144 {
            name.push_str(&format!("~{:x}", Sha256::digest(raw)));
            break;
        }
        if byte.is_ascii_alphanumeric() || b"._-+@$".contains(&byte) {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("%{byte:02X}"));
        }
    }
    if name.is_empty() {
        name.push_str("unnamed");
    }
    if name.ends_with('.') {
        name.pop();
        name.push_str("%2E");
    }
    if super::super::extraction::reserved_device_name(&name)
        || super::super::extraction::reserved_stage_name(name.as_ref())
    {
        name.insert(0, '~');
    }
    name
}

pub(super) struct Index<'a> {
    /// Physical input when the parser switches to a payload address space.
    input: Option<Arc<dyn ReadSource>>,
    payload_map_bytes: u64,
    source: Arc<dyn ReadSource>,
    mark_path: std::path::PathBuf,
    meter: ReadMeter,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    progress: &'a OpenProgressSink,
    started: Instant,
    metadata_read: u64,
    retained: u64,
    decoded: u64,
    /// The need up to which the free memory does not have to be measured.
    measured: u64,
    /// Whether the traversal counts the buffers of [`Self::with_scratch`].
    books_scratch: bool,
    hash: Sha256,
    entries: Vec<ArchiveEntry>,
    items: Vec<Item>,
    total: u64,
    pub info: Vec<FormatDetail>,
    pub warnings: Vec<String>,
    /// Warnings that the files of an extraction need as well.
    notes: Vec<String>,
    /// The first damage of the file itself, as a sentence that names no entry
    /// or an entry that is listed all the same: see [`Self::damaged`].
    pub damage: Option<String>,
    /// Whether the damage can have changed what a listed entry holds, with
    /// nothing that says so when the entry is read.
    pub doubt: bool,
    /// How to read names whose encoding the file does not say.
    pub policy: FilenamePolicy,
    names: Names,
    /// Bytes that were read ahead, and where they are: see
    /// [`Self::read_in_order`].
    ahead: Option<(u64, Vec<u8>)>,
    /// What the password opened: see [`Self::decrypt`].
    unlocked: Option<super::disk::Unlocked>,
}

/// What [`Index::read_in_order`] reads at a time.
const AHEAD: u64 = 256 * 1024;

impl<'a> Index<'a> {
    pub fn new(
        source: Arc<HostFile>,
        meter: ReadMeter,
        limits: &'a ArchiveLimits,
        cancel: &'a CancellationToken,
        progress: &'a OpenProgressSink,
    ) -> Self {
        let path = source.path().to_owned();
        Self::from_source(source, path, meter, limits, cancel, progress)
    }
    pub fn from_source(
        source: Arc<dyn ReadSource>,
        mark_path: std::path::PathBuf,
        meter: ReadMeter,
        limits: &'a ArchiveLimits,
        cancel: &'a CancellationToken,
        progress: &'a OpenProgressSink,
    ) -> Self {
        Self {
            meter,
            limits,
            cancel,
            progress,
            started: Instant::now(),
            metadata_read: 0,
            retained: 0,
            decoded: 0,
            measured: 0,
            books_scratch: false,
            hash: Sha256::new().chain_update(source.len().to_le_bytes()),
            mark_path,
            input: None,
            payload_map_bytes: 0,
            source,
            entries: Vec::new(),
            items: Vec::new(),
            total: 0,
            info: Vec::new(),
            warnings: Vec::new(),
            notes: Vec::new(),
            damage: None,
            doubt: false,
            policy: FilenamePolicy::default(),
            names: Names::default(),
            ahead: None,
            unlocked: None,
        }
    }

    /// Warn about something that is no damage and that also matters to those
    /// who only see the extracted files, such as a volume that was in use. An
    /// extraction and a test repeat it.
    pub fn note(&mut self, sentence: String) {
        self.notes.push(sentence.clone());
        self.warnings.push(sentence);
    }

    /// Say that the file is damaged, so that the list lacks something. A test
    /// and an extraction of all of it then do not pass as whole.
    pub fn damaged(&mut self, sentence: String) {
        self.damage.get_or_insert_with(|| sentence.clone());
        self.warnings.push(sentence);
    }

    /// Read payloads ahead from now on, for a source of many small records
    /// that are read in their order. Each would be a read of its own.
    pub(super) fn read_in_order(&mut self) -> Result<(), ArchiveError> {
        self.retain(AHEAD)?;
        self.ahead = Some((0, Vec::new()));
        Ok(())
    }

    /// `span`, if it was read ahead.
    fn read_before(&self, span: Span) -> Option<&[u8]> {
        let (at, bytes) = self.ahead.as_ref()?;
        let start = usize::try_from(span.at.checked_sub(*at)?).ok()?;
        bytes.get(start..)?.get(..usize::try_from(span.len).ok()?)
    }

    /// Keep the reads, deadlines and revision already accumulated while
    /// checking a disk's headers. The following offsets refer to the
    /// verified payload mapping, including blocks split across files.
    pub(super) fn use_disk_mapping(
        &mut self,
        map: super::disk::Mapping,
        origin: Arc<ImageOrigin>,
    ) -> Span {
        let map = Arc::new(map);
        self.use_payload(
            map.source(Arc::clone(&self.source), self.source.identity(), origin),
            map.retained(),
        );
        Span::whole(self.source.len())
    }

    /// Read from another file of the set, under the same limits.
    pub(super) fn read_other(
        &mut self,
        source: &Arc<dyn ReadSource>,
        span: Span,
    ) -> Result<Vec<u8>, ArchiveError> {
        let own = std::mem::replace(&mut self.source, Arc::clone(source));
        let bytes = self.read(span);
        self.source = own;
        bytes
    }

    /// Go on with the whole set, whose first file is the one read so far.
    pub(super) fn replace_source(&mut self, source: Arc<dyn ReadSource>) {
        self.hash.update(source.len().to_le_bytes());
        self.source = source;
    }

    /// Report how far the key of the password is derived.
    pub(super) fn deriving(&self, done: u64, total: u64) {
        let progress = OpenProgress::steps(OpenPhase::Password, done, Some(total));
        self.progress.report(progress);
    }

    /// Go on with the bytes that an encrypted image protects.
    pub(super) fn decrypt(&mut self, unlocked: super::disk::Unlocked) -> Span {
        let source = unlocked.volume.source(Arc::clone(&self.source));
        self.use_payload(source, size_of_val(&*unlocked.volume) as u64);
        self.unlocked = Some(unlocked);
        Span::whole(self.source.len())
    }

    pub(super) fn disc_input(&self) -> Arc<dyn ReadSource> {
        Arc::clone(&self.source)
    }

    pub(super) fn use_payload(&mut self, source: Arc<dyn ReadSource>, retained: u64) {
        self.payload_map_bytes = self.payload_map_bytes.saturating_add(retained);
        self.input.get_or_insert_with(|| Arc::clone(&self.source));
        self.source = source;
    }

    /// Restrict every read and export to a checked part of the file.
    pub fn within(
        mut self,
        window: super::super::source::SourceWindow,
    ) -> Result<Self, ArchiveError> {
        self.source = Arc::new(super::super::source::SourceSlice::new(
            self.source,
            window.start(),
            window.len(),
        )?);
        self.hash.update(window.start().to_le_bytes());
        self.hash.update(window.len().to_le_bytes());
        Ok(self)
    }
    pub(super) fn logical_sector(&self) -> Option<u64> {
        self.source.logical_sector()
    }

    /// The disc sector where the source starts, for a track of a CD image.
    pub(super) fn disc_sector(&self) -> Option<u64> {
        self.source.disc_sector()
    }

    pub fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("object listing time".into()));
        }
        Ok(())
    }
    pub fn retain(&mut self, n: u64) -> Result<(), ArchiveError> {
        self.retained = self
            .retained
            .checked_add(n)
            .ok_or_else(|| bad("index size overflow"))?;
        self.limits
            .decoder_memory
            .check_growing(self.retained, &mut self.measured)
    }

    /// Give back what was retained for tables that are gone.
    pub fn release(&mut self, n: u64) {
        self.retained = self.retained.saturating_sub(n);
    }

    /// Count `n` bytes of a list while `f` makes it. [`Self::add`] counts what
    /// stays.
    pub fn with_list<T>(
        &mut self,
        n: u64,
        f: impl FnOnce(&mut Self) -> Result<T, ArchiveError>,
    ) -> Result<T, ArchiveError> {
        self.retain(n)?;
        let result = f(self);
        self.release(n);
        result
    }

    /// Count the buffers of a decoder in the traversal, too. What the list
    /// keeps is not one of them: it grows with the archive, and only the
    /// memory of the computer limits it.
    pub(super) fn book_scratch(&mut self) {
        self.books_scratch = true;
    }

    pub(super) fn remaining_decode(&self) -> u64 {
        let remaining = self
            .meter
            .traversal
            .as_ref()
            .map_or(u64::MAX, |b| b.remaining_decoded());
        self.remaining_metadata().min(remaining)
    }

    pub(super) fn decoded_metadata(&mut self, count: u64) -> Result<(), ArchiveError> {
        if let Some(b) = &self.meter.traversal {
            b.charge_decoded(count)?;
        }
        if count > self.remaining_metadata() {
            return Err(ArchiveError::LimitExceeded("decoded metadata bytes".into()));
        }
        self.decoded += count;
        Ok(())
    }
    /// Charge a transient buffer only while the caller owns it. Any
    /// entries retained by the operation stay in the cumulative count.
    pub fn with_scratch<T>(
        &mut self,
        n: u64,
        f: impl FnOnce(&mut Self) -> Result<T, ArchiveError>,
    ) -> Result<T, ArchiveError> {
        let _held = match &self.meter.traversal {
            Some(budget) if self.books_scratch => Some(budget.reserve_memory(n)?),
            _ => None,
        };
        self.retain(n)?;
        let result = f(self);
        self.retained -= n;
        result
    }
    pub(super) fn remaining_memory(&self) -> u64 {
        self.limits
            .decoder_memory
            .allowance()
            .saturating_sub(self.retained)
    }
    // The decoder sees only its share. A retry applies to the whole job.
    pub(super) fn decoder_error(&self, error: ArchiveError) -> ArchiveError {
        if let ArchiveError::MemoryNeeded { needed, .. } = error {
            let needed = needed.saturating_add(self.retained);
            ArchiveError::MemoryNeeded {
                needed,
                limit: self.limits.decoder_memory.refusal(needed),
            }
        } else {
            error
        }
    }
    pub(super) fn remaining_metadata(&self) -> u64 {
        self.limits
            .max_metadata_bytes
            .saturating_sub(self.metadata_read)
            .saturating_sub(self.decoded)
    }
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.limits.deadline(self.started)
    }
    pub(super) fn cancellation(&self) -> &CancellationToken {
        self.cancel
    }

    pub fn check_count(&self, count: u64) -> Result<(), ArchiveError> {
        self.check()?;
        if count
            > self
                .limits
                .max_entries
                .saturating_sub(self.entries.len() as u64)
        {
            return Err(ArchiveError::LimitExceeded("object entry count".into()));
        }
        Ok(())
    }
    pub fn read(&mut self, span: Span) -> Result<Vec<u8>, ArchiveError> {
        if span.len > self.remaining_metadata() {
            return Err(ArchiveError::LimitExceeded("object metadata bytes".into()));
        }
        self.limits
            .decoder_memory
            .check_growing(self.retained.saturating_add(span.len), &mut self.measured)?;
        let bytes = self.read_span(span)?;
        self.metadata_read += span.len;
        Ok(bytes)
    }

    // A whole-image checksum also reads the file payload. Charge the
    // input and live buffer without counting file bytes as metadata.
    pub(super) fn visit_payload(
        &mut self,
        span: Span,
        visit: impl FnOnce(&mut [u8]),
    ) -> Result<(), ArchiveError> {
        if self.ahead.is_some() && span.len < AHEAD && self.read_before(span).is_none() {
            let len = AHEAD.min(self.source.len().saturating_sub(span.at));
            if len >= span.len {
                let bytes = self.read_span(Span { at: span.at, len })?;
                self.ahead = Some((span.at, bytes));
            }
        }
        self.with_scratch(span.len, |ix| {
            visit(&mut ix.read_span(span)?);
            Ok(())
        })
    }

    /// Whether `span` holds zeros only.
    pub fn is_empty_space(&mut self, span: Span) -> Result<bool, ArchiveError> {
        const PART: u64 = 64 * 1024;
        let mut at = 0;
        while at < span.len {
            let length = (span.len - at).min(PART);
            let bytes = self.read_span(span.part(at, length)?)?;
            if bytes.iter().any(|&byte| byte != 0) {
                return Ok(false);
            }
            at += length;
        }
        Ok(true)
    }

    fn read_span(&mut self, span: Span) -> Result<Vec<u8>, ArchiveError> {
        self.check()?;
        if let Some(bytes) = self.read_before(span) {
            return Ok(bytes.to_vec());
        }
        Span::whole(self.source.len()).part(span.at, span.len)?;
        if self.source.stored_bytes(span.at, span.len)
            > self
                .limits
                .max_read_bytes
                .saturating_sub(self.meter.total())
        {
            return Err(ArchiveError::LimitExceeded("object input bytes".into()));
        }
        let limit = || ArchiveError::LimitExceeded("object record allocation".into());
        let len = usize::try_from(span.len).map_err(|_| limit())?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(len).map_err(|_| limit())?;
        bytes.resize(len, 0);
        let mut position = 0;
        while position < len {
            self.check()?;
            let end = (len - position).min(32768) + position;
            let mut charge = 0;
            let read = self.source.read_counted(
                span.at + position as u64,
                &mut bytes[position..end],
                &mut charge,
            );
            self.meter.add(charge);
            let n = read?;
            if n == 0 {
                return Err(bad("short object read"));
            }
            position += n;
        }
        self.hash.update(span.at.to_le_bytes());
        self.hash.update(span.len.to_le_bytes());
        self.hash.update(&bytes);
        self.progress.report(OpenProgress::bytes(
            OpenPhase::Reading,
            self.meter.total(),
            None,
        ));
        Ok(bytes)
    }
    pub fn fact(&mut self, name: &'static str, value: impl Into<String>) {
        self.info.push(FormatDetail::new(name, value.into()))
    }
    pub fn raw(
        &mut self,
        path: String,
        name: &[u8],
        span: Span,
        details: Vec<FormatDetail>,
    ) -> Result<EntryId, ArchiveError> {
        self.add(path, name, span.at, vec![Piece::Source(span)], details)
    }
    pub fn add(
        &mut self,
        path: String,
        name: &[u8],
        at: u64,
        parts: Vec<Piece>,
        mut details: Vec<FormatDetail>,
    ) -> Result<EntryId, ArchiveError> {
        self.check_count(1)?;
        let mut size = 0u64;
        let mut input = 0u64;
        let mut generated = 0u64;
        let mut discarded = 0u64;
        let mut workspace = 0u64;
        for piece in &parts {
            let n = match piece {
                Piece::NotRead { reason, size, .. } => {
                    if parts.len() != 1 {
                        return Err(bad("unreadable entry mixed with file data"));
                    }
                    // One copy in the piece, one in the row warning. The
                    // details below are included in the usual metadata cost.
                    self.retain(2 * reason.len() as u64 + size_of::<String>() as u64)?;
                    details.push(FormatDetail::new("Not read", reason.clone()));
                    size.unwrap_or(0)
                }
                Piece::Source(span) => {
                    Span::whole(self.source.len()).part(span.at, span.len)?;
                    input = input
                        .checked_add(self.source.stored_bytes(span.at, span.len))
                        .ok_or_else(|| bad("entry size overflow"))?;
                    span.len
                }
                Piece::Packed(block) => {
                    let span = block.source;
                    Span::whole(self.source.len()).part(span.at, span.len)?;
                    input = input
                        .checked_add(self.source.stored_bytes(span.at, span.len))
                        .ok_or_else(|| bad("compressed length overflow"))?;
                    discarded = discarded
                        .checked_add(block.extra())
                        .ok_or_else(|| bad("fragment size overflow"))?;
                    workspace = workspace.max(block.memory());
                    block.len()
                }
                Piece::Ntfs(packed) => {
                    input = input
                        .checked_add(packed.stored())
                        .ok_or_else(|| bad("compressed length overflow"))?;
                    workspace = workspace.max(packed.memory());
                    packed.len()
                }
                Piece::Btrfs(data) => {
                    input = input
                        .checked_add(data.stored())
                        .ok_or_else(|| bad("entry size overflow"))?;
                    workspace = workspace.max(data.memory());
                    data.len()
                }
                Piece::RichText(body) => {
                    let span = body.source;
                    Span::whole(self.source.len()).part(span.at, span.len)?;
                    input = input
                        .checked_add(self.source.stored_bytes(span.at, span.len))
                        .ok_or_else(|| bad("RTF input length overflow"))?;
                    workspace = workspace.max(super::mail::RichText::WORKSPACE);
                    body.decoded()
                }
                Piece::BinHex(fork) => {
                    let span = fork.source();
                    Span::whole(self.source.len()).part(span.at, span.len)?;
                    input = input
                        .checked_add(self.source.stored_bytes(span.at, span.len))
                        .ok_or_else(|| bad("encoded length overflow"))?;
                    discarded = discarded
                        .checked_add(fork.skipped())
                        .ok_or_else(|| bad("fork size overflow"))?;
                    workspace = workspace.max(super::mac::BinHexFork::WORKSPACE);
                    fork.len()
                }
                Piece::StuffIt(fork) => {
                    let span = fork.source();
                    Span::whole(self.source.len()).part(span.at, span.len)?;
                    input = input
                        .checked_add(self.source.stored_bytes(span.at, span.len))
                        .ok_or_else(|| bad("compressed length overflow"))?;
                    workspace = workspace.max(fork.workspace());
                    fork.len()
                }
                Piece::Transfer(transfer) => {
                    let span = transfer.source;
                    Span::whole(self.source.len()).part(span.at, span.len)?;
                    input = input
                        .checked_add(self.source.stored_bytes(span.at, span.len))
                        .ok_or_else(|| bad("encoded length overflow"))?;
                    transfer.decoded
                }
                Piece::Udif(image) => {
                    workspace = workspace.max(image.working_memory());
                    input = input
                        .checked_add(self.source.stored_bytes(0, image.stored))
                        .ok_or_else(|| bad("DMG input length overflow"))?;
                    image.len()
                }
                Piece::Disk(map) => {
                    workspace = workspace.max(map.workspace());
                    input = input
                        .checked_add(map.stored_bytes(self.source.as_ref(), 0, map.len))
                        .ok_or_else(|| bad("entry size overflow"))?;
                    map.len
                }
                Piece::Zero(length) => *length,
                Piece::Ready(bytes) => {
                    generated = generated.saturating_add(bytes.len() as u64);
                    bytes.len() as u64
                }
                Piece::Shared(bytes, range) => bytes
                    .get(range.clone())
                    .ok_or_else(|| bad("invalid shared entry span"))?
                    .len() as u64,
            };
            size = size
                .checked_add(n)
                .ok_or_else(|| bad("entry size overflow"))?;
        }
        let cost = size_of::<ArchiveEntry>()
            + size_of::<Item>()
            + path.len() * 2
            + name.len() * 4
            + parts.len() * size_of::<Piece>()
            + details
                .iter()
                .map(|d| size_of::<FormatDetail>() + d.value.len())
                .sum::<usize>();
        self.retain((cost as u64).saturating_add(generated))?;
        let id = self.entries.len() as EntryId;
        self.total = self
            .total
            .checked_add(size)
            .ok_or_else(|| bad("listing size overflow"))?;
        let raw = name.iter().map(|b| format!("{b:02x}")).collect();
        let mut row = entry(id, path, raw, size, false, at);
        if let [Piece::NotRead { reason, size, .. }] = parts.as_slice() {
            row.warnings.push(reason.clone());
            row.container.size = *size;
            row.container.codec = None;
            row.container.packed_size = None;
            row.compressed_size = 0;
        } else if let Some(block) = parts.iter().find_map(|piece| match piece {
            Piece::Packed(block) => Some(block),
            _ => None,
        }) {
            row.container.codec = Some(block.codec.name().into());
            row.container.packed_size = (discarded == 0).then_some(input);
            row.compressed_size = row.container.packed_size.unwrap_or_default();
        } else if let Some(encoding) = parts.iter().find_map(|piece| match piece {
            Piece::Transfer(transfer) => Some(transfer.encoding.name()),
            Piece::RichText(_) => Some("LZFu"),
            Piece::StuffIt(fork) => Some(fork.codec()),
            Piece::Ntfs(packed) => Some(packed.codec()),
            Piece::Btrfs(data) => data.codec(),
            _ => None,
        }) {
            row.container.codec = Some(encoding.into());
            row.container.packed_size = Some(input);
            row.compressed_size = input;
        } else if parts.iter().any(|piece| matches!(piece, Piece::BinHex(_))) {
            // The text holds both forks, and only reading it shows where one
            // ends.
            row.container.codec = Some(super::mac::BinHexFork::CODEC.into());
            row.container.packed_size = None;
            row.compressed_size = 0;
        } else if input != size {
            row.container.codec = None;
            row.container.packed_size = None;
            row.compressed_size = 0;
        }
        self.items.push(Item {
            parts,
            details,
            size,
            input,
            discarded,
            workspace,
        });
        self.entries.push(row);
        Ok(id)
    }

    /// Take out everything listed so far, with what was said about it.
    fn take(&mut self) -> Vec<(ArchiveEntry, Item)> {
        self.total = 0;
        self.names = Names::default();
        self.info.clear();
        self.warnings.clear();
        self.notes.clear();
        self.damage = None;
        self.doubt = false;
        self.entries.drain(..).zip(self.items.drain(..)).collect()
    }

    /// List something only to look at it, and take it out again.
    pub fn aside(
        &mut self,
        list: impl FnOnce(&mut Self) -> Result<(), ArchiveError>,
    ) -> Result<Aside, ArchiveError> {
        let (source, input) = (Arc::clone(&self.source), self.input.clone());
        let (map, retained) = (self.payload_map_bytes, self.retained);
        let result = list(self);
        let damage = self.damage.take();
        let items = self.take();
        (self.source, self.input, self.payload_map_bytes) = (source, input, map);
        self.retained = retained;
        result.map(|()| Aside { items, damage })
    }

    /// Take out everything listed so far. The result is the name and size of
    /// the entry whose data starts at each of the `places`, in one piece.
    pub fn take_files_at(&mut self, places: &[u64]) -> Vec<Option<(String, u64)>> {
        let mut found = vec![None; places.len()];
        for (row, item) in self.take() {
            // The size of a part that is cut off is known, too.
            let (at, len) = match item.parts.as_slice() {
                [Piece::Source(span)] => (span.at, span.len),
                [
                    Piece::NotRead {
                        size: Some(len), ..
                    },
                ] => (row.local_header_offset, *len),
                _ => continue,
            };
            if let Some(n) = places.iter().position(|place| *place == at) {
                found[n].get_or_insert((row.name.display, len));
            }
        }
        found
    }

    /// Say which folder an entry is in. A reader of names that need an
    /// encoding does so for each entry.
    pub fn place(&mut self, id: EntryId, folder: Option<EntryId>) -> Result<(), ArchiveError> {
        self.retain(Names::ENTRY)?;
        self.names.place(id, folder);
        Ok(())
    }

    /// The name of entry `id` is `raw` in an encoding that the file does not
    /// say. `shape` makes the shown name of the text, and `dos` says that DOS
    /// or Windows wrote it.
    pub fn undeclared(
        &mut self,
        id: EntryId,
        raw: Vec<u8>,
        shape: super::names::Shape,
        dos: bool,
    ) -> Result<(), ArchiveError> {
        self.retain(128 + raw.len() as u64)?;
        self.names.store(id, raw, shape, dos);
        Ok(())
    }

    /// The length of the bytes that are read.
    pub fn source_len(&self) -> u64 {
        self.source.len()
    }

    /// How many entries are listed so far.
    pub fn count(&self) -> u64 {
        self.entries.len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Say that an entry of this index is not read after all: a folder that
    /// holds more than the list can show, or a file that something found
    /// later contradicts. The first reason of an entry stays.
    pub(super) fn not_read(
        &mut self,
        id: EntryId,
        reason: String,
        damaged: bool,
    ) -> Result<(), ArchiveError> {
        self.retain(3 * reason.len() as u64)?;
        let item = &mut self.items[id as usize];
        if matches!(item.parts.as_slice(), [Piece::NotRead { .. }]) {
            return Ok(());
        }
        let row = &mut self.entries[id as usize];
        let size = (row.kind == EntryKind::File).then_some(item.size);
        item.parts = vec![Piece::NotRead {
            reason: reason.clone(),
            size,
            damaged,
        }];
        (item.input, item.discarded, item.workspace) = (0, 0, 0);
        item.details
            .push(FormatDetail::new("Not read", reason.clone()));
        row.warnings.push(reason);
        row.container.size = size;
        row.container.codec = None;
        row.container.packed_size = None;
        row.compressed_size = 0;
        Ok(())
    }

    pub fn rows_mut(&mut self) -> &mut [ArchiveEntry] {
        &mut self.entries
    }

    /// Only IDs returned by this index can refer to an entry being built.
    pub fn row_mut(&mut self, id: EntryId) -> &mut ArchiveEntry {
        &mut self.entries[id as usize]
    }

    pub fn finish(self, marked: File, format: &str) -> Result<OpenedArchive, ArchiveError> {
        let origin = Arc::new(ImageOrigin {
            path: self.mark_path.clone(),
            file: marked,
        });
        self.finish_from(origin, format)
    }
    pub fn finish_from(
        mut self,
        origin: Arc<ImageOrigin>,
        format: &str,
    ) -> Result<OpenedArchive, ArchiveError> {
        let renamed = if self.names.is_empty() {
            None
        } else {
            self.retain((self.entries.len() * size_of::<ArchiveEntry>()) as u64)?;
            let renamed = Renamed {
                names: std::mem::take(&mut self.names),
                entries: self.entries.clone(),
            };
            renamed.names.apply(&mut self.entries, &self.policy);
            Some(renamed)
        };
        let cancel = self.cancel;
        note_repeated(&mut self.entries, || cancel.check())?;
        self.check()?;
        let count = self.entries.len() as u64;
        self.progress.finish(OpenProgress::entries(
            OpenPhase::Listing,
            count,
            Some(count),
        ));
        self.source.check_unchanged()?;
        self.check()?;
        let input = self.input.unwrap_or_else(|| Arc::clone(&self.source));
        Ok(OpenedArchive {
            format: format.into(),
            metadata_revision: format!("{:x}", self.hash.finalize()),
            disabled: match &renamed {
                Some(_) => Vec::new(),
                None => vec![ArchiveCapability::ReinterpretNames],
            },
            contents: ArchiveContents {
                entries: self.entries,
                compressed_size: input.len(),
                uncompressed_size: self.total,
                comment_hex: String::new(),
                warnings: self.warnings,
            },
            session: Arc::new(Session {
                input,
                payload_map_bytes: self.payload_map_bytes,
                source: self.source,
                origin,
                format: format.into(),
                read: self.meter.total(),
                items: self.items,
                renamed,
                info: self.info,
                notes: self.notes,
                damage: self.damage,
                doubt: self.doubt,
                unlocked: self.unlocked,
            }),
        })
    }
}

/// Say which paths occur more than once.
pub(super) fn note_repeated(
    entries: &mut [ArchiveEntry],
    check: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let mut first = BTreeMap::new();
    for i in 0..entries.len() {
        if i % 1024 == 0 {
            check()?;
        }
        let other = *first.entry(entries[i].name.display.clone()).or_insert(i);
        if other != i {
            let warning =
                |id| format!("This path also occurs at entry {id}. Choose the entry by ID.");
            if entries[other].warnings.is_empty() {
                entries[other].warnings.push(warning(i));
            }
            entries[i].warnings.push(warning(other));
        }
    }
    Ok(())
}
