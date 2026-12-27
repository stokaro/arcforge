//! Whether the volume was unmounted cleanly. The log is a ring, and the last
//! thing in it is then the record of that.
use super::{ArchiveError, Index, Span, Volume, apart, be32};

const SECTOR: u64 = 512;
const MAGIC: u64 = 0xfeed_babe;

const NOT_CLEAN: &str = "Not unmounted cleanly. The log has changes that are not in place yet, and ArcForge does not replay it: files and folders that changed last can be missing, or have old names, sizes and contents, and a file can have the data of another file.";

/// What to say about the log, if anything.
pub(super) fn state(
    ix: &mut Index<'_>,
    v: &Volume,
    (start, blocks): (u64, u64),
) -> Result<Option<String>, ArchiveError> {
    if start == 0 {
        return Ok(Some("The log is on another device, so nothing says whether the volume was unmounted cleanly. If it was not, files and folders that changed last can be missing or wrong.".into()));
    }
    let area = v.region(start, blocks);
    let clean = area.and_then(|area| is_clean(ix, area));
    Ok(match apart(clean)? {
        Ok(true) => None,
        Ok(false) => Some(NOT_CLEAN.into()),
        Err(_) => Some("The log cannot be read, so nothing says whether the volume was unmounted cleanly. If it was not, files and folders that changed last can be missing or wrong.".into()),
    })
}

/// How often the ring was written when it was written here. Every sector says
/// it, behind the magic number of a record.
fn round(sector: &[u8]) -> u64 {
    match be32(sector, 0) {
        MAGIC => be32(sector, 4),
        round => round,
    }
}

fn is_clean(ix: &mut Index<'_>, area: Span) -> Result<bool, ArchiveError> {
    /// The longest record, with its headers.
    const LONGEST: u64 = (256 << 10) / SECTOR + 8;
    let count = area.len / SECTOR;
    let sector = |ix: &mut Index<'_>, number: u64| ix.read(area.part(number * SECTOR, SECTOR)?);
    let first = round(&sector(ix, 0)?);
    // The end of what was written last is where the number changes.
    let (mut low, mut high) = (0, count);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if round(&sector(ix, middle)?) == first {
            low = middle;
        } else {
            high = middle;
        }
    }
    // The record can be in front of the start of the ring.
    for back in 1..=LONGEST.min(count) {
        let at = (high + count - back) % count;
        let header = sector(ix, at)?;
        if be32(&header, 0) != MAGIC {
            continue;
        }
        // Records with more than 32 KiB have further headers.
        let headers = be32(&header, 320).div_ceil(32 << 10).max(1);
        let headers = if be32(&header, 8) & 2 != 0 {
            headers
        } else {
            1
        };
        let length = be32(&header, 12).div_ceil(SECTOR);
        let data = sector(ix, (at + headers) % count)?;
        const UNMOUNT: u8 = 0x20;
        return Ok(headers + length == back && be32(&header, 40) == 1 && data[9] & UNMOUNT != 0);
    }
    Ok(false)
}
