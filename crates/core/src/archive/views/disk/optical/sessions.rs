//! The sessions of a disc that was written several times. An image of the
//! whole disc has them one after the other. Each one has the list of all files
//! of its time, which names the data in the earlier ones, and all places count
//! from the start of the disc.
use super::super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::{FIRST, SECTOR};
use crate::archive::{ArchiveError, FormatDetail};

/// A CD has room for 99 tracks, and each session has one at least.
const MOST: usize = 99;

pub(super) struct Sessions {
    /// The sector where each one starts.
    pub starts: Vec<u64>,
    /// Where another volume starts whose list of files is not there.
    pub lost: Option<u64>,
}

impl Sessions {
    pub fn find(ix: &mut Index<'_>, whole: Span) -> Result<Self, ArchiveError> {
        let mut found = Self {
            starts: vec![0],
            lost: None,
        };
        // A track of a disc image has the place of its session already.
        if ix.disc_sector().is_some() {
            return Ok(found);
        }
        while found.starts.len() < MOST {
            let last = found.last();
            let Some(volume) = primary(ix, whole, last)? else {
                break;
            };
            let size = (le32(&volume, 80) * le16(&volume, 128)).div_ceil(SECTOR);
            let mut next = search(ix, whole, last + size.max(FIRST + 1))?;
            // The size of a later one can count from the start of the disc.
            if next.is_none() && last != 0 && size > last + FIRST {
                next = search(ix, whole, size)?;
            }
            let Some(next) = next else {
                break;
            };
            if !has_files(ix, whole, next)? {
                found.lost = Some(next);
                break;
            }
            found.starts.push(next);
        }
        Ok(found)
    }

    pub fn last(&self) -> u64 {
        self.starts.last().copied().unwrap_or(0)
    }

    pub fn are_several(&self) -> bool {
        self.starts.len() > 1
    }
}

/// The primary descriptor of the session that starts at a sector.
fn primary(ix: &mut Index<'_>, whole: Span, start: u64) -> Result<Option<Vec<u8>>, ArchiveError> {
    let Ok(place) = whole.part((start + FIRST) * SECTOR, SECTOR) else {
        return Ok(None);
    };
    let volume = ix.read(place)?;
    Ok(super::primary(&volume).map(|_| volume))
}

/// The sector where another session starts, from the sector `end` on.
fn search(ix: &mut Index<'_>, whole: Span, end: u64) -> Result<Option<u64>, ArchiveError> {
    // Between two sessions of a CD are 11,400 sectors.
    const SEARCHED: u64 = 16_384;
    let last = (whole.len / SECTOR).min(end.saturating_add(SEARCHED));
    for sector in end..last {
        let mark = ix.read(whole.part(sector * SECTOR, 7)?)?;
        if super::primary(&mark).is_some() {
            return Ok(sector.checked_sub(FIRST));
        }
    }
    Ok(None)
}

/// Whether the top folder is in the image at its place on the disc. Its first
/// record names that place. An image that was put behind another one counts
/// from its own start.
fn has_files(ix: &mut Index<'_>, whole: Span, start: u64) -> Result<bool, ArchiveError> {
    let Some(volume) = primary(ix, whole, start)? else {
        return Ok(false);
    };
    let (extent, at) = (le32(&volume, 158), le32(&volume, 158) * le16(&volume, 128));
    let Ok(place) = whole.part(at, 34) else {
        return Ok(false);
    };
    let first = ix.read(place)?;
    Ok(
        at / SECTOR >= start
            && first[0] >= 34
            && le32(&first, 2) == extent
            && first[32..] == [1, 0],
    )
}

pub(in super::super) fn has_sessions(
    ix: &mut Index<'_>,
    whole: Span,
) -> Result<bool, ArchiveError> {
    Ok(Sessions::find(ix, whole)?.are_several())
}

/// List the disc as it was after each session before the last one: the image
/// up to the start of the next one. The last one is the disc itself.
pub(in super::super) fn read_sessions(ix: &mut Index<'_>, whole: Span) -> Result<(), ArchiveError> {
    let found = Sessions::find(ix, whole)?;
    if !found.are_several() {
        return Err(bad("the disc has one session"));
    }
    ix.fact("Sessions", found.starts.len().to_string());
    for (n, pair) in found.starts.windows(2).enumerate() {
        ix.add(
            format!("Session {}.iso", n + 1),
            b"",
            whole.at + pair[0] * SECTOR,
            vec![Piece::Source(whole.part(0, pair[1] * SECTOR)?)],
            vec![FormatDetail::new("Starts at sector", pair[0].to_string())],
        )?;
    }
    Ok(())
}
