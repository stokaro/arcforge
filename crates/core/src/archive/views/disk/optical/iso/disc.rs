//! ISO addresses count 2048-byte sectors from the beginning of the disc.
//! Keep Mode 2 Form 2 bytes in a separate range after those addresses so
//! ordinary file and directory records cannot reach MPEG data by accident.
use super::{Index, SECTOR, Span, bad};
use crate::archive::ArchiveError;
use crate::archive::source::{ImageOrigin, ReadSource, SourceIdentity};
use crate::archive::views::disk::disc::{FORM2_USER, MAX_TRACK};
use std::sync::Arc;

#[derive(Debug)]
struct Track {
    bytes: Span,
    source: Arc<dyn ReadSource>,
}

#[derive(Debug)]
pub(super) struct Disc {
    selected: Arc<dyn ReadSource>,
    tracks: Vec<Track>,
    pub iso: Span,
}

impl Disc {
    /// Switch only after the descriptors have been read from the selected
    /// track. Opening a track as bytes still exposes exactly that track.
    pub fn open(ix: &mut Index<'_>) -> Result<Option<Arc<Self>>, ArchiveError> {
        let selected = ix.disc_input();
        let sources = selected.disc_tracks();
        if sources.is_empty() {
            return Ok(None);
        }
        let invalid = || bad("invalid disc track geometry");
        if sources.len() > MAX_TRACK as usize {
            return Err(invalid());
        }
        let retained = (size_of::<Disc>()
            + sources.len() * (size_of::<Track>() + size_of::<Arc<dyn ReadSource>>()))
            as u64;
        ix.retain(retained)?;
        let mut tracks = Vec::with_capacity(sources.len());
        let mut end = 0;
        for source in sources {
            let first = source.disc_sector().ok_or_else(invalid)?;
            let unit = source.logical_sector().ok_or_else(invalid)?;
            if !matches!(unit, SECTOR | FORM2_USER)
                || first < end
                || source.is_empty()
                || !source.len().is_multiple_of(unit)
            {
                return Err(invalid());
            }
            end = first.checked_add(source.len() / unit).ok_or_else(invalid)?;
            let bytes = Span {
                at: first.checked_mul(unit).ok_or_else(invalid)?,
                len: source.len(),
            };
            tracks.push(Track { bytes, source });
        }
        let iso = Span::whole(end.checked_mul(SECTOR).ok_or_else(invalid)?);
        for track in &mut tracks {
            if track.source.logical_sector() == Some(FORM2_USER) {
                track.bytes.at = iso.len.checked_add(track.bytes.at).ok_or_else(invalid)?;
            }
            track
                .bytes
                .at
                .checked_add(track.bytes.len)
                .ok_or_else(invalid)?;
        }
        tracks.sort_unstable_by_key(|t| t.bytes.at);
        let view = Arc::new(Self {
            selected,
            tracks,
            iso,
        });
        ix.use_payload(view.clone(), retained);
        Ok(Some(view))
    }

    fn track(&self, at: u64) -> Option<&Track> {
        let i = self.tracks.partition_point(|t| t.bytes.end() <= at);
        self.tracks.get(i).filter(|t| t.bytes.at <= at)
    }

    // Validate the entire extent up front. A pregap or an audio sector
    // between two tracks is not a run of zeros.
    pub fn checked(&self, bytes: Span) -> Result<Span, ArchiveError> {
        let mut at = bytes.at;
        while at < bytes.end() {
            at = self
                .track(at)
                .ok_or_else(|| bad("ISO 9660 extent outside its data tracks"))?
                .bytes
                .end();
        }
        Ok(bytes)
    }

    pub fn form2(&self, first: u64, size: u64) -> Result<Span, ArchiveError> {
        if !size.is_multiple_of(SECTOR) {
            return Err(bad("partial XA Form 2 sector"));
        }
        let offset = first
            .checked_mul(FORM2_USER)
            .ok_or_else(|| bad("XA extent overflow"))?;
        let area = Span::whole(self.len()).part(self.iso.len, self.len() - self.iso.len)?;
        self.checked(area.table(offset, size / SECTOR, FORM2_USER)?)
    }
}

impl ReadSource for Disc {
    fn len(&self) -> u64 {
        self.tracks
            .last()
            .map_or(self.iso.len, |t| t.bytes.end().max(self.iso.len))
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        self.read_counted(offset, buf, &mut 0)
    }

    fn read_counted(
        &self,
        offset: u64,
        buf: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        if buf.is_empty() || offset >= self.len() {
            return Ok(0);
        }
        let t = self
            .track(offset)
            .ok_or_else(|| bad("missing disc sector"))?;
        let n = (t.bytes.end() - offset).min(buf.len() as u64) as usize;
        t.source
            .read_counted(offset - t.bytes.at, &mut buf[..n], charged)
    }

    fn stored_bytes(&self, mut offset: u64, len: u64) -> u64 {
        let end = offset.saturating_add(len);
        let mut total = 0u64;
        while offset < end {
            let Some(t) = self.track(offset) else {
                return u64::MAX;
            };
            let stop = t.bytes.end().min(end);
            total = total.saturating_add(t.source.stored_bytes(offset - t.bytes.at, stop - offset));
            offset = stop;
        }
        total
    }

    fn identity(&self) -> &SourceIdentity {
        self.selected.identity()
    }
    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        self.selected.image_origin()
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        // Every track uses the same physical set, including the descriptor.
        self.selected.check_unchanged()
    }
}
