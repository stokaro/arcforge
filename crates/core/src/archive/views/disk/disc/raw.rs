//! Raw sectors of a CD without a file that describes them: a BIN file without
//! its CUE sheet, or the IMG file of CloneCD. The first sector shows that it
//! is one, and the sectors themselves show where the next kind starts.
use super::super::super::index::{Index, Span, bad};
use super::{FRAME, LEAD_IN, Layout, MAX_TRACK, SUBCHANNEL, Track, sector};
use crate::archive::ArchiveError;

/// Sync, address, mode and the subheader that says the form.
const HEAD: u64 = 24;

/// What the start of a sector says of it.
#[derive(Clone, Copy, PartialEq)]
struct Kind {
    /// The address, when the sector has data and not sound.
    address: Option<u32>,
    mode: u8,
    form2: bool,
}

impl Kind {
    fn of(head: &[u8]) -> Self {
        let mode = head[15];
        let address = sector::is_synced(head)
            .then(|| sector::address(head))
            .flatten()
            .filter(|_| matches!(mode, 1 | 2));
        Self {
            address,
            mode: if address.is_some() { mode } else { 0 },
            form2: address.is_some() && mode == 2 && sector::is_form2(&head[16..]),
        }
    }

    /// Whether this sector, `count` sectors behind `first`, is in one track
    /// with it.
    fn follows(self, first: Self, count: u64) -> bool {
        let expected = first.address.map(|address| u64::from(address) + count);
        self.mode == first.mode && self.address.map(u64::from) == expected
    }
}

pub(in crate::archive::views) fn recognizes(head: &[u8]) -> bool {
    head.len() >= HEAD as usize && Kind::of(head).address.is_some()
}

pub(in crate::archive::views) fn read(
    ix: &mut Index<'_>,
    whole: Span,
    head: &[u8],
) -> Result<(), ArchiveError> {
    let first = Kind::of(head);
    // The second sector shows whether bytes of the subchannels are between.
    let mut subchannel = false;
    for (pitch, found) in [(FRAME, false), (FRAME + SUBCHANNEL, true)] {
        if whole.len >= pitch + HEAD {
            let next = Kind::of(&ix.read(whole.part(pitch, HEAD)?)?);
            if next.address.is_some() && next.address == first.address.map(|at| at + 1) {
                subchannel = found;
                break;
            }
        }
    }
    let pitch = super::pitch(Layout::Mode1, subchannel);
    let count = whole.len / pitch;
    if count == 0 {
        return Err(bad("the image ends in its first sector"));
    }
    if !whole.len.is_multiple_of(pitch) {
        ix.damaged("The image ends within a sector. It can be cut off.".into());
    }
    let mut tracks: Vec<Track> = Vec::new();
    let mut at = 0;
    while at < count {
        let kind = Kind::of(&ix.read(whole.part(at * pitch, HEAD)?)?);
        let left = count - at;
        let sectors = if kind.address.is_none() || tracks.len() as u32 + 1 == MAX_TRACK {
            left
        } else {
            let area = whole.part(at * pitch, left * pitch)?;
            let sectors = same(ix, area, pitch, kind)?;
            if kind.form2 || kind.mode != 2 {
                sectors
            } else {
                before_film(ix, area, pitch, sectors)?
            }
        };
        let start = tracks.last().map_or(0, |last| last.lba + last.sectors);
        let lead_in = u32::try_from(LEAD_IN).unwrap_or_default();
        tracks.push(Track {
            number: tracks.len() as u32 + 1,
            layout: match kind.mode {
                0 => Layout::Audio,
                1 => Layout::Mode1,
                _ => Layout::Mode2,
            },
            subchannel,
            lba: kind
                .address
                .map_or(start, |address| address.saturating_sub(lead_in).into()),
            at: at * pitch,
            sectors,
            tail: 0,
            pregap: 0,
            gap: Vec::new(),
            file: None,
            after: Vec::new(),
        });
        at += sectors;
    }
    if tracks.iter().any(|track| track.layout.is_audio()) {
        ix.warnings.push("Nothing in this file says where the tracks with sound start, so all of the sound is one track. The CUE sheet of the disc has the places.".into());
    }
    super::publish(ix, whole, tracks, super::SECTORS)
}

/// How many of the `count` sectors from the start of `area` on are before the
/// film of a video disc, which has a track of its own in Form 2. Games change
/// between both forms within one track.
fn before_film(
    ix: &mut Index<'_>,
    area: Span,
    pitch: u64,
    count: u64,
) -> Result<u64, ArchiveError> {
    const SAMPLES: u64 = 64;
    let form2 = |ix: &mut Index<'_>, at: u64| {
        let head = ix.read(area.part(at * pitch, HEAD)?)?;
        Ok::<_, ArchiveError>(Kind::of(&head).form2)
    };
    if !form2(ix, count - 1)? {
        return Ok(count);
    }
    let (mut before, mut film) = (0, count - 1);
    while film - before > 1 {
        let middle = before + (film - before) / 2;
        if form2(ix, middle)? {
            film = middle;
        } else {
            before = middle;
        }
    }
    let rest = count - film;
    for n in 0..SAMPLES.min(rest) {
        if !form2(ix, film + n)? || !form2(ix, film + rest * n / SAMPLES.min(rest))? {
            return Ok(count);
        }
    }
    Ok(film)
}

/// How many sectors from the start of `area` on belong to one track. The place
/// where that ends is found by halves, because a disc has 300,000 of them.
fn same(ix: &mut Index<'_>, area: Span, pitch: u64, first: Kind) -> Result<u64, ArchiveError> {
    let (mut known, mut end) = (0, area.len / pitch);
    while end - known > 1 {
        let middle = known + (end - known) / 2;
        let kind = Kind::of(&ix.read(area.part(middle * pitch, HEAD)?)?);
        if kind.follows(first, middle) {
            known = middle;
        } else {
            end = middle;
        }
    }
    Ok(known + 1)
}
