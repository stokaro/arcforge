//! Whether the log of a volume was closed. Its first two pages are restart
//! pages, which say who uses the log. Windows closes it when the volume is
//! unmounted. The dirty flag alone does not tell: it is not set on a volume
//! that is in use, or that was taken away while it was.
use super::record::{DATA, File, Stream, restore};
use super::{ArchiveError, Index, Master, Shape, le16, le32, le64};

const RECORD: u64 = 2;
const PAGE: u64 = 4096;
/// No program uses the log.
const NOBODY: u64 = 0xffff;
const CLEAN: u64 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Log {
    Closed,
    Open,
    Unreadable,
}

pub(super) fn state(
    ix: &mut Index<'_>,
    shape: &Shape,
    master: &mut Master,
) -> Result<Log, ArchiveError> {
    match newest(ix, shape, master) {
        Err(ArchiveError::InvalidArchive(_)) => Ok(Log::Unreadable),
        result => result,
    }
}

/// What the newer of the two restart pages says.
fn newest(ix: &mut Index<'_>, shape: &Shape, master: &mut Master) -> Result<Log, ArchiveError> {
    let file = File::read(ix, shape, master, RECORD)?;
    let Some(Stream::Mapped(log)) = file.stream(ix, shape, DATA, "")? else {
        return Ok(Log::Unreadable);
    };
    let first = log.read(ix, shape, 0, PAGE)?;
    // mkntfs and ntfs-3g leave a log without pages, for Windows to make.
    if first.iter().all(|byte| *byte == 0xff) {
        return Ok(Log::Closed);
    }
    // A page that was written only in part can still say where the other is.
    let size = le32(&first, 16);
    let size = if (512..=65536).contains(&size) && size.is_power_of_two() {
        size
    } else {
        PAGE
    };
    let mut found: Option<(u64, Log)> = None;
    for at in [0, size] {
        let page = match log.read(ix, shape, at, size) {
            Ok(page) => restart(shape, page),
            Err(ArchiveError::InvalidArchive(_)) => None,
            Err(error) => return Err(error),
        };
        if let Some((number, state)) = page
            && found.is_none_or(|(newest, _)| number > newest)
        {
            found = Some((number, state));
        }
    }
    Ok(found.map_or(Log::Unreadable, |(_, state)| state))
}

/// The number of a restart page, which grows, and its state.
fn restart(shape: &Shape, mut page: Vec<u8>) -> Option<(u64, Log)> {
    let kind = if page.starts_with(b"CHKD") {
        b"CHKD" // As chkdsk leaves it.
    } else {
        b"RSTR"
    };
    restore(shape, &mut page, kind, 30).ok()?;
    let area = page.get(le16(&page, 24) as usize..)?;
    if area.len() < 24 {
        return None;
    }
    // Windows 8 and later write version 2 while the volume is in use, and
    // version 1 when they close the log.
    let version = le16(&page, 28);
    let closed = version < 2 && (le16(area, 14) & CLEAN != 0 || le16(area, 12) == NOBODY);
    let state = if closed { Log::Closed } else { Log::Open };
    Some((le64(area, 0), state))
}
