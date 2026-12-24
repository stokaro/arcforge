//! Bounded member reads. Independent decoders and a shared per-operation
//! physical read budget keep previews, Test and extraction consistent.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Take, Write};
use std::sync::Arc;

use delharc::crc::Crc16;
use delharc::decode::{Decoder as _, DecoderAny};
use delharc::{CompressionMethod, LhaError};

use super::lhark::Lhark;
use super::{Codec, Item, Member, Session, invalid};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveSession, EntryAccess};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveStream, CancellationToken, DownloadMark, EntryId,
    EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    ProviderMetadataProperties, SkipReason, StreamLimits, StreamProgress, StreamTotals,
    StreamedEntry,
};

const CHUNK: usize = 64 * 1024;

/// How often a PMarc 1 decoder may ask for more after its data has ended.
/// Each time it gets eight zero bytes. PMarc leaves out the last bits of its
/// files, and the ones at hand need one such answer. Without a limit a header
/// that promises far more than its data has would go on for as long as it says.
const PM1_ZERO_READS: u32 = 4;

/// The packed data of one member.
struct Input<'a> {
    packed: BufReader<Take<&'a mut BudgetReader>>,
    /// How many more reads may find the end of the data.
    ends: Option<u32>,
}

impl Input<'_> {
    fn budget(&self) -> &BudgetReader {
        self.packed.get_ref().get_ref()
    }
}

impl Read for Input<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.packed.read(buf)?;
        if count == 0
            && !buf.is_empty()
            && let Some(ends) = &mut self.ends
        {
            *ends = ends
                .checked_sub(1)
                .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        }
        Ok(count)
    }
}

enum Decoder<'a> {
    Known(DecoderAny<Input<'a>>),
    Lhark(Lhark<Input<'a>>),
}

impl<'a> Decoder<'a> {
    fn input(&self) -> &Input<'a> {
        match self {
            Self::Known(decoder) => decoder.get_ref(),
            Self::Lhark(decoder) => decoder.get_ref(),
        }
    }

    /// Fill `out`. The declared size of the member decides how much is asked
    /// for, so data that ends early is an error.
    fn read(&mut self, out: &mut [u8]) -> Result<(), ArchiveError> {
        match self {
            Self::Known(decoder) => decoder.fill_buffer(out),
            Self::Lhark(decoder) => decoder.fill_buffer(out),
        }
        .map_err(|error| match error {
            LhaError::Io(error)
                if error.kind() == io::ErrorKind::UnexpectedEof && error.get_ref().is_none() =>
            {
                cut_off()
            }
            LhaError::Io(error) => match ArchiveError::from(error) {
                // What delharc says when it finds the end itself.
                ArchiveError::InvalidArchive(_) => cut_off(),
                other => other,
            },
            other => invalid(other),
        })
    }
}

fn cut_off() -> ArchiveError {
    invalid("the packed data of a file ends before the file does")
}

/// Decode the first `count` bytes of a member as `codec`, and return their
/// CRC-16.
fn decode_as(
    reader: &mut BudgetReader,
    member: &Member,
    codec: Codec,
    count: u64,
    mut consume: impl FnMut(&BudgetReader, &[u8]) -> Result<(), ArchiveError>,
) -> Result<u16, ArchiveError> {
    reader.seek(SeekFrom::Start(member.start))?;
    // Place the boundary below buffering, so prefetches cannot read a
    // second member or charge its bytes to the first.
    let input = Input {
        packed: BufReader::new(reader.by_ref().take(member.packed)),
        ends: (codec == Codec::Known(CompressionMethod::Pm1)).then_some(PM1_ZERO_READS),
    };
    let mut decoder = match codec {
        Codec::Known(method) => Decoder::Known(DecoderAny::new_from_compression(method, input)),
        _ => Decoder::Lhark(Lhark::new(input)),
    };
    let mut crc = Crc16::default();
    let mut chunk = vec![0; count.min(CHUNK as u64) as usize];
    let mut left = count;
    while left > 0 {
        decoder.input().budget().check()?;
        let count = left.min(CHUNK as u64);
        let part = &mut chunk[..count as usize];
        decoder.read(part)?;
        crc.digest(part);
        let budget = decoder.input().budget();
        budget.check()?;
        consume(budget, part)?;
        left -= count;
    }
    Ok(crc.sum16())
}

/// The first `count` bytes of a member, or none when they do not decode as
/// `codec`.
pub(super) fn first_bytes(
    reader: &mut BudgetReader,
    member: &Member,
    codec: Codec,
    count: usize,
) -> Result<Vec<u8>, ArchiveError> {
    let mut first = Vec::with_capacity(count);
    let decoded = decode_as(reader, member, codec, count as u64, |_, part| {
        first.extend_from_slice(part);
        Ok(())
    });
    match decoded {
        Err(ArchiveError::InvalidArchive(_)) => Ok(Vec::new()),
        decoded => decoded.map(|_| first),
    }
}

/// Find the method of a member.
///
/// LHARK wrote its own method under the name of LHA's `-lh7-`, and only the
/// data tells them apart. The other method usually fails in the tables at the
/// start. When both decode the start, the CRC-16 of the whole file decides.
/// `pass` is told how many bytes were decoded for this.
fn settle(
    reader: &mut BudgetReader,
    member: &Member,
    pass: &mut impl FnMut(&BudgetReader, u64) -> Result<(), ArchiveError>,
) -> Result<Codec, ArchiveError> {
    let first = member.codec;
    let Some(second) = first.namesake() else {
        return Ok(first);
    };
    if let Some(&codec) = member.settled.get() {
        return Ok(codec);
    }
    let start = member.size.min(CHUNK as u64);
    let mut fits = |codec, count| {
        let decoded = decode_as(reader, member, codec, count, |budget, part| {
            pass(budget, part.len() as u64)
        });
        match decoded {
            Err(ArchiveError::InvalidArchive(_)) => Ok(false),
            decoded => decoded.map(|crc| count < member.size || crc == member.crc),
        }
    };
    let is_first = fits(first, start)?
        && (start == member.size || !fits(second, start)? || fits(first, member.size)?);
    let codec = if is_first || !fits(second, start)? {
        first
    } else {
        second
    };
    Ok(*member.settled.get_or_init(|| codec))
}

/// Decode a whole member and check its size and CRC-16. `consume` gets the
/// data before that check, so what it does with it has to wait for the
/// result, and how many bytes were decoded besides.
fn decode(
    reader: &mut BudgetReader,
    member: &Member,
    mut consume: impl FnMut(&BudgetReader, &[u8], u64) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    reader.check()?;
    if let Some(problem) = member.problem {
        return Err(invalid(problem));
    }
    if member.codec == Codec::Nothing {
        return Ok(());
    }
    if let Some(reason) = member.unread() {
        return Err(ArchiveError::Unsupported(reason));
    }
    let codec = settle(reader, member, &mut |budget, count| {
        consume(budget, &[], count)
    })?;
    let crc = decode_as(reader, member, codec, member.size, |budget, part| {
        consume(budget, part, 0)
    })?;
    if crc != member.crc {
        return Err(invalid("a file does not match its CRC-16"));
    }
    reader.check()
}

/// Read one entry. The member behind it is decoded to its end even when the
/// entry is a part of it, because the CRC-16 covers all of it. `consume` gets
/// the entry's bytes, and how many others were decoded with them.
fn read_item(
    reader: &mut BudgetReader,
    member: &Member,
    item: &Item,
    mut consume: impl FnMut(&BudgetReader, &[u8], u64) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let mut head = item.head.as_slice();
    let end = item.at + item.size;
    let mut at = 0;
    decode(reader, member, |budget, part, others| {
        if part.is_empty() {
            return consume(budget, &[], others);
        }
        if !head.is_empty() {
            consume(budget, std::mem::take(&mut head), 0)?;
        }
        let start = at;
        at += part.len() as u64;
        // Both ends lie in this part, whose length is a usize.
        let from = item.at.clamp(start, at) - start;
        let to = end.clamp(start, at) - start;
        let others = part.len() as u64 - (to - from);
        consume(budget, &part[from as usize..to as usize], others)
    })
}

impl Session {
    fn item(&self, id: EntryId) -> Result<(&Item, &Member), ArchiveError> {
        let item = usize::try_from(id)
            .ok()
            .and_then(|i| self.items.get(i))
            .ok_or(ArchiveError::EntryNotFound(id))?;
        Ok((item, &self.members[item.member]))
    }
}

impl ArchiveSession for Session {
    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = if entry.is_none() {
            self.details.clone()
        } else {
            Vec::new()
        };
        let mut comment = None;
        if let Some((item, m)) = entry.and_then(|id| self.item(id).ok()) {
            comment = item.comment.clone();
            details.push(FormatDetail::new("Header level", m.level.to_string()));
            if let Some(mode) = m.mode {
                details.push(FormatDetail::new("Mode", format!("{mode:06o}")));
            }
            if let Some((uid, gid)) = m.owner {
                details.push(FormatDetail::new("User ID", uid.to_string()));
                details.push(FormatDetail::new("Group ID", gid.to_string()));
            }
            details.extend(item.details.iter().cloned());
            if let Some(reason) = m.unread() {
                details.push(FormatDetail::new("Not read", reason));
            }
        }
        ProviderMetadataProperties {
            comment_encoding: comment.as_ref().map(|comment| comment.encoding),
            decoded_comment: comment.map(|comment| comment.text),
            format_details: details,
            ..Default::default()
        }
    }

    fn checks(&self) -> Vec<String> {
        super::CHECKS.map(str::to_owned).to_vec()
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn extraction_damage(&self) -> Option<String> {
        self.damage
            .as_ref()
            .map(|damage| format!("The archive is damaged: {damage}."))
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.source.check_unchanged()
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        let (_, m) = self.item(id)?;
        if let Some(reason) = m.unread() {
            return Err(ArchiveError::Unsupported(reason));
        }
        if access == EntryAccess::Preview && m.codec == Codec::Nothing {
            return Err(ArchiveError::Unsupported(
                "Select a regular LHA file to preview.".into(),
            ));
        }
        Ok(())
    }

    fn extraction_skip(&self, id: EntryId) -> Option<SkipReason> {
        (self.item(id).ok()?.1.codec == Codec::NotRead).then_some(SkipReason::NotRead)
    }

    fn copy_workspace(&self, id: EntryId) -> Result<u64, ArchiveError> {
        Ok(self.item(id)?.1.codec.window() + CHUNK as u64 + 8192)
    }

    fn decoded_before(&self, id: EntryId) -> u64 {
        self.item(id).map_or(0, |(item, _)| item.at)
    }

    /// A fork takes the decoding of the whole Mac file.
    fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        self.item(id).is_ok_and(|(item, m)| {
            item.size == m.size || m.size.saturating_sub(item.size) <= limits.max_preview_bytes
        })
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

    fn preview_with_progress(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.check_entry(EntryAccess::Preview, entry)?;
        let (item, m) = self.item(entry)?;
        if item.len() > limits.max_preview_bytes || m.packed > limits.max_preview_compressed_bytes {
            return Err(ArchiveError::LimitExceeded("LHA preview bytes".into()));
        }
        self.verify_metadata(limits, cancel)?;
        limits.decoder_memory.check(m.codec.window())?;
        let mut reader = BudgetReader::over_source(Arc::clone(&self.source), None, limits, cancel);
        let mut bytes = Vec::new();
        read_item(&mut reader, m, item, |_, part, _| {
            bytes
                .try_reserve(part.len())
                .map_err(|_| ArchiveError::LimitExceeded("LHA preview memory".into()))?;
            bytes.extend_from_slice(part);
            progress.report(OpenProgress::bytes(
                OpenPhase::Copying,
                bytes.len() as u64,
                Some(item.len()),
            ));
            Ok(())
        })?;
        self.source.check_unchanged()?;
        Ok(bytes)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        self.source.check_unchanged()?;
        let reads = ArchiveLimits {
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            ..ArchiveLimits::default()
        };
        Ok(Box::new(Entries {
            session: self,
            reader: BudgetReader::over_source(Arc::clone(&self.source), None, &reads, cancel),
            limits: limits.clone(),
            totals: StreamTotals::default(),
            failed: false,
            entry_error: false,
        }))
    }
}

struct Entries<'a> {
    session: &'a Session,
    reader: BudgetReader,
    limits: StreamLimits,
    totals: StreamTotals,
    failed: bool,
    /// The failure is in one entry's own data, so the caller can go on with
    /// the others.
    entry_error: bool,
}

impl Entries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if self.failed {
            return Err(invalid("the stream has already failed"));
        }
        self.reader.check()?;
        self.session.source.check_unchanged()
    }

    // Even an error before the first byte (for example a changed source)
    // invalidates the batch. Only a completed operation may clear the flag.
    fn start_operation(&mut self) -> Result<(), ArchiveError> {
        let checked = self.check();
        self.failed = true;
        self.entry_error = false;
        checked
    }

    fn allow(
        &self,
        (item, m): (&Item, &Member),
        count: u64,
        total: u64,
    ) -> Result<u64, ArchiveError> {
        self.reader.check()?;
        self.limits.decoder_memory.check(m.codec.window())?;
        // The decoder has to write all of the member, whatever the entry
        // takes of it.
        if count >= self.limits.max_entries || m.size.max(item.len()) > self.limits.max_entry_bytes
        {
            return Err(ArchiveError::LimitExceeded(
                "LHA stream entries or member size".into(),
            ));
        }
        total
            .checked_add(item.len())
            .filter(|sum| *sum <= self.limits.max_total_bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("LHA streamed bytes".into()))
    }
}

impl EntryStream for Entries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        self.start_operation()?;
        let mut total = self.totals.bytes_written;
        for (n, id) in (self.totals.entries..).zip(entries) {
            total = self.allow(self.session.item(id)?, n, total)?;
        }
        self.failed = false;
        Ok(())
    }

    fn copy_entry(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.start_operation()?;
        let (item, m) = self.session.item(id)?;
        let start = self.totals.bytes_written;
        self.allow((item, m), self.totals.entries, start)?;
        let read = read_item(&mut self.reader, m, item, |budget, mut part, others| {
            if others > 0 {
                self.totals.bytes_discarded += others;
                progress(StreamProgress {
                    entry_id: id,
                    bytes_discarded: self.totals.bytes_discarded,
                    entry_bytes_written: self.totals.bytes_written - start,
                    total_bytes_written: self.totals.bytes_written,
                    entry_size: item.len(),
                });
            }
            while !part.is_empty() {
                budget.check()?;
                let n = match sink.write(part) {
                    Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                    Ok(n) => n,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error.into()),
                };
                part = &part[n..];
                self.totals.bytes_written += n as u64;
                progress(StreamProgress {
                    entry_id: id,
                    bytes_discarded: self.totals.bytes_discarded,
                    entry_bytes_written: self.totals.bytes_written - start,
                    total_bytes_written: self.totals.bytes_written,
                    entry_size: item.len(),
                });
            }
            Ok(())
        });
        self.entry_error = matches!(
            read,
            Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))
        );
        read?;
        self.session.source.check_unchanged()?;
        self.totals.entries += 1;
        self.failed = false;
        Ok(StreamedEntry {
            entry_id: id,
            bytes_written: item.len(),
            crc32_verified: true,
        })
    }

    fn resume_after_entry_error(&mut self) -> bool {
        if !std::mem::take(&mut self.entry_error) {
            return false;
        }
        self.failed = false;
        true
    }

    fn totals(&self) -> StreamTotals {
        StreamTotals {
            bytes_read: self.reader.bytes_read(),
            ..self.totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        if let Some(origin) = self.session.source.image_origin() {
            return origin.mark();
        }
        if let Some(file) = self.session.source.host_window().transpose()? {
            return Ok(DownloadMark::read(&file.file, &file.path)?);
        }
        Ok(None)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        Ok(self.totals())
    }
}
