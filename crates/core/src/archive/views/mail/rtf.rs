//! PR_RTF_COMPRESSED in a message attribute (MS-OXRTFCP sections 2.1 and 2.2).
//! Verify the stream before advertising a body. Keep its span, not the
//! uncompressed RTF, and run the same decoder again on export.
use super::super::index::{Index, Piece, Span, bad};
use crate::archive::ArchiveError;
use crate::archive::derived::Output;
use crate::archive::lzfu::{Damage, Decoder, HEADER, Stream};
use crate::archive::source::ReadSource;

/// How much of the source is read at once.
const PART: u64 = 4096;

#[derive(Debug)]
pub(in crate::archive::views) struct RichText {
    pub source: Span,
    stream: Stream,
}

impl From<Damage> for ArchiveError {
    fn from(damage: Damage) -> Self {
        bad(damage.0)
    }
}

pub(super) fn inspect(ix: &mut Index<'_>, value: Span) -> Result<Piece, ArchiveError> {
    let header = ix.read(value.part(0, value.len.min(HEADER as u64))?)?;
    let stream = Stream::parse(&header, value.len)?;
    let source = value.part(HEADER as u64, value.len - HEADER as u64)?;
    if !stream.packed {
        return Ok(Piece::Source(source));
    }
    let body = RichText { source, stream };
    if stream.size > ix.remaining_decode() {
        return Err(ArchiveError::LimitExceeded("decoded RTF bytes".into()));
    }
    ix.track_memory()?;
    ix.with_scratch(RichText::WORKSPACE, |ix| {
        let mut decoder = Decoder::new(stream);
        let mut at = source.at;
        while at < source.end() {
            let len = (source.end() - at).min(PART);
            let mut result = Ok(());
            let before = decoder.count();
            ix.visit_payload(Span { at, len }, |input| {
                result = decoder.feed(input, |_| Ok::<_, ArchiveError>(()));
            })?;
            ix.decoded_metadata(decoder.count() - before)?;
            result?;
            at += len;
        }
        Ok(decoder.finish()?)
    })?;
    Ok(Piece::RichText(body))
}

impl RichText {
    pub const WORKSPACE: u64 = size_of::<Decoder>() as u64;

    /// The size of the RTF.
    pub fn decoded(&self) -> u64 {
        self.stream.size
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        input: &mut [u8],
        read: &mut u64,
        discarded: u64,
        output: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let mut decoder = Decoder::new(self.stream);
        let mut at = self.source.at;
        while at < self.source.end() {
            output.check()?;
            let len = (self.source.end() - at).min(input.len() as u64) as usize;
            let n = source.read_at(at, &mut input[..len])?;
            if n == 0 {
                return Err(bad("short RTF read"));
            }
            *read += source.stored_bytes(at, n as u64);
            decoder.feed(&input[..n], |bytes| output.send(bytes, discarded))?;
            at += n as u64;
        }
        Ok(decoder.finish()?)
    }
}
