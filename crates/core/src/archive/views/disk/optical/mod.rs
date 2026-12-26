//! ISO 9660 and UDF optical images, read in place. Recognition starts at
//! byte 32768 on every medium. A bridge disc records both trees; UDF wins
//! because it keeps full names, large files and permissions.
mod boot;
mod iso;
mod rock;
mod udf;

use super::super::index::{Index, Piece, Span, bad};
use crate::archive::{ArchiveError, EntryKind, EntryLink, FormatDetail};

pub(in crate::archive::views) const ISO: &str = "iso9660";
pub(in crate::archive::views) const UDF: &str = "udf";
/// The boot images of a disc, a view of its own.
pub(in crate::archive::views) const BOOT: &str = "el-torito";
pub(super) use boot::{has_boot, read_boot};

/// Volume structure descriptors are 2048 bytes apart on any medium.
const SECTOR: u64 = 2048;
pub(super) const FIRST: u64 = 16;
/// Up to six ISO 9660 descriptors can precede the UDF Beginning Extended
/// Area descriptor and its NSR descriptor on a bridge disc.
pub(super) const LAST: u64 = 23;

/// The ISO 9660 Primary Volume Descriptor at sector 16.
pub(super) fn primary(b: &[u8]) -> Option<&'static str> {
    (b.len() >= 7 && b[0] == 1 && &b[1..6] == b"CD001" && b[6] == 1).then_some(ISO)
}

/// A UDF NSR descriptor after the Beginning Extended Area descriptor.
pub(super) fn nsr(b: &[u8]) -> Option<&'static str> {
    (b.len() >= 7 && b[0] == 0 && matches!(&b[1..6], b"NSR02" | b"NSR03") && b[6] == 1)
        .then_some(UDF)
}

/// The same decision as the detection probes: an NSR descriptor in the
/// recognition sequence selects UDF, otherwise a Primary Volume Descriptor
/// selects ISO 9660.
pub(super) fn identify(
    ix: &mut Index<'_>,
    whole: Span,
) -> Result<Option<&'static str>, ArchiveError> {
    let start = FIRST * SECTOR;
    if whole.len < start + SECTOR {
        return Ok(None);
    }
    let n = (LAST + 1 - FIRST).min((whole.len - start) / SECTOR);
    let mut found = None;
    for i in 0..n {
        let b = ix.read(whole.part(start + i * SECTOR, 8)?)?;
        found = if i == 0 { primary(&b) } else { nsr(&b) }.or(found);
    }
    Ok(found)
}

/// UDF addresses sectors relative to this track's base. ISO can also
/// address the other data tracks of the same disc.
pub(super) fn read(ix: &mut Index<'_>, whole: Span, format: &str) -> Result<(), ArchiveError> {
    let base = ix.disc_sector().unwrap_or(0);
    if format == UDF {
        udf::read(ix, whole, base)
    } else {
        iso::read(ix, whole, base)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Symlink,
    Special,
}

/// What both readers know about one item before it joins the index.
struct Item {
    path: String,
    original: Vec<u8>,
    at: u64,
    kind: Kind,
    /// Unix mode with the type bits, when recorded.
    mode: Option<u32>,
    uid: Option<u32>,
    gid: Option<u32>,
    modified: Option<i64>,
    details: Vec<FormatDetail>,
}

impl Item {
    fn publish(self, ix: &mut Index<'_>, parts: Vec<Piece>) -> Result<(), ArchiveError> {
        if self.kind == Kind::Directory && !parts.is_empty() {
            return Err(bad("a directory cannot have file contents"));
        }
        let mut details = self.details;
        if let Some(mode) = self.mode {
            details.push(FormatDetail::new("Mode", format!("{:04o}", mode & 0o7777)));
        }
        if let Some(uid) = self.uid {
            details.push(FormatDetail::new("User ID", uid.to_string()));
        }
        if let Some(gid) = self.gid {
            details.push(FormatDetail::new("Group ID", gid.to_string()));
        }
        let id = ix.add(self.path, &self.original, self.at, parts, details)?;
        let row = ix.row_mut(id);
        row.kind = match self.kind {
            Kind::File => EntryKind::File,
            Kind::Directory => EntryKind::Directory,
            Kind::Symlink => EntryKind::Symlink,
            Kind::Special => EntryKind::Special,
        };
        row.is_directory = self.kind == Kind::Directory;
        row.unix_mode = self.mode;
        if self.kind == Kind::Symlink {
            // The target is the entry's data, as on other Unix images.
            row.link = Some(EntryLink::Symbolic {
                target: None,
                directory: None,
                junction: false,
            });
        }
        if let Some(seconds) = self.modified {
            row.modified_time.utc_seconds = Some(seconds);
            row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        }
        Ok(())
    }
}

/// Seconds since 1970 for a clock time `offset` minutes east of UTC.
fn moment(
    year: i64,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    offset: i64,
) -> Option<i64> {
    let year = i16::try_from(year).ok()?;
    let date =
        jiff::civil::Date::new(year, i8::try_from(month).ok()?, i8::try_from(day).ok()?).ok()?;
    let time = jiff::civil::Time::new(
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second.min(59)).ok()?,
        0,
    )
    .ok()?;
    let local = jiff::tz::TimeZone::UTC
        .to_timestamp(date.to_datetime(time))
        .ok()?
        .as_second();
    Some(local - offset * 60)
}

/// Sum extents and refuse an item whose recorded length disagrees.
fn total(parts: &[Piece]) -> u64 {
    parts
        .iter()
        .map(|p| match p {
            Piece::Source(span) => span.len,
            Piece::Zero(n) => *n,
            Piece::Ready(bytes) => bytes.len() as u64,
            Piece::Packed(block) => block.len(),
            _ => 0,
        })
        .sum()
}

/// A symbolic link target must stay small; it is held in memory.
const LINK_LIMIT: u64 = 4096;
