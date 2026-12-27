//! The sessions of a disc that was written several times. An image of the
//! whole disc has them one after the other. Each one has the list of all files
//! of its time, which names the data in the earlier ones, and all places count
//! from the start of the disc.
use super::super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::super::filesystem::apart;
use super::{FIRST, SECTOR};
use crate::archive::{ArchiveError, FormatDetail};

/// A CD has room for 99 tracks, and each session has one at least.
const MOST: usize = 99;

pub(super) struct Sessions {
    /// The sector where each one starts, counted from the start of the image.
    pub starts: Vec<u64>,
    /// Where another session starts whose list of files is not there.
    pub lost: Option<u64>,
    /// Where another volume starts that counts from its own start.
    pub other: Option<u64>,
}

impl Sessions {
    pub fn find(ix: &mut Index<'_>, whole: Span) -> Result<Self, ArchiveError> {
        let mut found = Self {
            starts: vec![0],
            lost: None,
            other: None,
        };
        // A track of a disc image starts there on the disc.
        let base = track_start(ix, whole)?.unwrap_or(0);
        while found.starts.len() < MOST {
            let last = found.last();
            let Some(volume) = primary(ix, whole, last)? else {
                break;
            };
            let size = (le32(&volume, 80) * le16(&volume, 128)).div_ceil(SECTOR);
            let mut next = search(ix, whole, last + size.max(FIRST + 1))?;
            // The size of a later one can count from the start of the disc.
            let end = size.saturating_sub(base);
            if next.is_none() && last != 0 && end > last + FIRST {
                next = search(ix, whole, end)?;
            }
            let Some(next) = next else {
                break;
            };
            match place(ix, whole, base, next)? {
                Place::Session => found.starts.push(next),
                Place::Lost => {
                    found.lost = Some(next);
                    break;
                }
                Place::Other => {
                    found.other = Some(next);
                    break;
                }
            }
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

/// Read a part of the image. A sector between two sessions of a raw disc can
/// have no data, which is no error here.
fn look(ix: &mut Index<'_>, place: Span) -> Result<Option<Vec<u8>>, ArchiveError> {
    Ok(apart(ix.read(place))?.ok())
}

/// The primary descriptor of the session that starts at a sector.
fn primary(ix: &mut Index<'_>, whole: Span, start: u64) -> Result<Option<Vec<u8>>, ArchiveError> {
    let Ok(place) = whole.part((start + FIRST) * SECTOR, SECTOR) else {
        return Ok(None);
    };
    let volume = look(ix, place)?;
    Ok(volume.filter(|volume| super::primary(volume).is_some()))
}

/// The sector where another session starts, from the sector `end` on.
fn search(ix: &mut Index<'_>, whole: Span, end: u64) -> Result<Option<u64>, ArchiveError> {
    // Between two sessions of a CD are 11,400 sectors.
    const SEARCHED: u64 = 16_384;
    let last = (whole.len / SECTOR).min(end.saturating_add(SEARCHED));
    for sector in end..last {
        let mark = look(ix, whole.part(sector * SECTOR, 7)?)?;
        if mark.is_some_and(|mark| super::primary(&mark).is_some()) {
            return Ok(sector.checked_sub(FIRST));
        }
    }
    Ok(None)
}

/// What a volume behind the first one is.
enum Place {
    Session,
    /// A session whose top folder is not in the image.
    Lost,
    /// An image that was put behind another one, as in a partition, counts
    /// from its own start.
    Other,
}

/// Whether the record at `at` is the first one of a folder at the sector `extent`,
/// which it names.
fn is_folder(ix: &mut Index<'_>, whole: Span, at: u64, extent: u64) -> Result<bool, ArchiveError> {
    let Ok(place) = whole.part(at, 34) else {
        return Ok(false);
    };
    let first = look(ix, place)?;
    Ok(first
        .is_some_and(|first| first[0] >= 34 && le32(&first, 2) == extent && first[32..] == [1, 0]))
}

/// The sector of the disc where the track in `whole` starts, for the places in
/// its ISO 9660 volume. `None` when these count from the start of the track: it
/// is no track, or its image was not made for this place of a disc.
pub(super) fn track_start(ix: &mut Index<'_>, whole: Span) -> Result<Option<u64>, ArchiveError> {
    let base = ix.disc_sector();
    if let Some(sectors) = base.filter(|base| *base != 0)
        && let Some(volume) = primary(ix, whole, 0)?
    {
        let extent = le32(&volume, 158);
        let at = extent * le16(&volume, 128);
        let on_disc = at.checked_sub(sectors * SECTOR);
        let on_disc = match on_disc {
            Some(at) => is_folder(ix, whole, at, extent)?,
            None => false,
        };
        if !on_disc && is_folder(ix, whole, at, extent)? {
            return Ok(None);
        }
    }
    Ok(base)
}

/// Look for the top folder of the volume at `start`. Its first record names the
/// same place on the disc.
fn place(ix: &mut Index<'_>, whole: Span, base: u64, start: u64) -> Result<Place, ArchiveError> {
    let Some(volume) = primary(ix, whole, start)? else {
        return Ok(Place::Other);
    };
    let extent = le32(&volume, 158);
    let Some(at) = (extent * le16(&volume, 128))
        .checked_sub(base * SECTOR)
        .filter(|at| at / SECTOR >= start)
    else {
        return Ok(Place::Other);
    };
    Ok(if is_folder(ix, whole, at, extent)? {
        Place::Session
    } else {
        Place::Lost
    })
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
