//! ISO 9660 and UDF optical images, read in place. Recognition starts at
//! byte 32768 on every medium. A disc can have several trees for the same
//! files. The one with the most complete names opens, and the others are a
//! choice.
mod boot;
mod iso;
mod rock;
mod sessions;
mod twins;
mod udf;

use super::super::index::{Index, Piece, Span, bad};
use super::filesystem::{Problem, apart};
use crate::archive::views::names::Shape;
use crate::archive::{ArchiveEntry, ArchiveError, EntryId, EntryKind, EntryLink, FormatDetail};
use twins::Twins;

pub(in crate::archive::views) const ISO: &str = "iso9660";
pub(in crate::archive::views) const UDF: &str = "udf";
/// The boot images of a disc, a view of its own.
pub(in crate::archive::views) const BOOT: &str = "el-torito";
/// The disc after each earlier session, a view of its own.
pub(in crate::archive::views) const SESSIONS: &str = "disc-sessions";
pub(super) use boot::{has_boot, read_boot};
pub(super) use sessions::{has_sessions, read_sessions};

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

/// Which file system of a disc opens by default. `format` is what the
/// signatures say: UDF before ISO 9660, and HFS before both.
///
/// Most programs show the ISO tree of a disc for Mac and PC. Rock Ridge names
/// are complete, while programs for Linux make the UDF names of the shorter
/// Joliet ones and leave out links.
pub(super) fn settle(
    ix: &mut Index<'_>,
    whole: Span,
    format: &'static str,
) -> Result<&'static str, ArchiveError> {
    let mac = super::hfs::is_hfs(format);
    if format != UDF && !mac {
        return Ok(format);
    }
    let base = ix.disc_sector().unwrap_or(0);
    let found = identify(ix, whole)?;
    let has_iso = found.is_some() && has_primary(ix, whole)?;
    // A stick that was an ISO image before can still have its descriptors.
    if !has_iso || mac && !kept(ix, |ix| iso::is_sound(ix, whole))?.unwrap_or(false) {
        return Ok(format);
    }
    // UDF of the first session does not have the files of the later ones.
    if found != Some(UDF) || has_sessions(ix, whole)? {
        return Ok(ISO);
    }
    let names = kept(ix, |ix| iso::has_rock_ridge(ix, whole))?;
    let udf = kept(ix, |ix| udf::is_sound(ix, whole, base))?;
    Ok(match (names, udf) {
        (Ok(true), _) => ISO,
        // Without a top folder UDF shows nothing.
        (Ok(false), Ok(false) | Err(_)) => ISO,
        _ => UDF,
    })
}

/// Look at something without a change of what `ix` reads.
fn kept<T>(
    ix: &mut Index<'_>,
    look: impl FnOnce(&mut Index<'_>) -> Result<T, ArchiveError>,
) -> Result<Result<T, Problem>, ArchiveError> {
    let mut result = None;
    let done = ix.aside(|ix| {
        result = Some(look(ix));
        Ok(())
    });
    done?;
    result.map_or_else(|| Err(bad("missing result")), apart)
}

pub(super) fn has_primary(ix: &mut Index<'_>, whole: Span) -> Result<bool, ArchiveError> {
    let Ok(place) = whole.part(FIRST * SECTOR, 8) else {
        return Ok(false);
    };
    Ok(primary(&ix.read(place)?).is_some())
}

pub(super) fn has_udf(ix: &mut Index<'_>, whole: Span) -> Result<bool, ArchiveError> {
    Ok(identify(ix, whole)? == Some(UDF))
}

/// What Info says about the other file systems of a disc that is shown as
/// `format`.
pub(super) fn others(
    ix: &mut Index<'_>,
    whole: Span,
    format: &str,
) -> Result<Option<String>, ArchiveError> {
    let mut found = Vec::new();
    if format != ISO && has_primary(ix, whole)? {
        found.push("ISO 9660");
    }
    if format != UDF && has_udf(ix, whole)? {
        found.push("UDF");
    }
    if !super::hfs::is_hfs(format) {
        let head = ix.read(whole.part(0, 512)?)?;
        match super::hfs::find(ix, whole)? {
            Some(super::hfs::HFS) => found.push("HFS for the Mac"),
            Some(_) => found.push("HFS+ for the Mac"),
            None if super::apple::is_present(ix, whole, &head)? => {
                found.push("partitions for the Mac");
            }
            None => {}
        }
    }
    Ok((!found.is_empty()).then(|| {
        format!(
            "The disc also has {}. Open As shows it.",
            found.join(" and ")
        )
    }))
}

/// UDF addresses sectors relative to this track's base. ISO can also
/// address the other data tracks of the same disc.
pub(super) fn read(ix: &mut Index<'_>, whole: Span, format: &str) -> Result<(), ArchiveError> {
    let base = ix.disc_sector().unwrap_or(0);
    if format == UDF {
        udf::read(ix, whole, base)?;
    } else {
        read_iso(ix, whole, base)?;
    }
    let given = |row: &ArchiveEntry| row.posix_permissions;
    let mut modes = ix.rows_mut().iter().filter_map(given).peekable();
    if modes.peek().is_some() && modes.all(|mode| mode & 0o222 == 0) {
        let_the_owner_write(ix);
    }
    Ok(())
}

/// `mkisofs -r`, with which most discs of Linux systems are made, and the UDF of
/// genisoimage record a disc on which nobody can write to anything. That says how
/// the disc is used, and nothing about the files, so the owner of an extracted one
/// may write to it. A single write permission shows that the others are meant.
fn let_the_owner_write(ix: &mut Index<'_>) {
    for row in ix.rows_mut() {
        row.posix_permissions = row.posix_permissions.map(|mode| mode | 0o200);
    }
    ix.fact(
        "Permissions",
        "The disc gives nobody the permission to write. Extracted files get it for their owner.",
    );
}

/// List the ISO tree, with the data of UDF for files that it has only a part
/// of.
fn read_iso(ix: &mut Index<'_>, whole: Span, base: u64) -> Result<(), ArchiveError> {
    // UDF is from the first session.
    let mut twins = if has_sessions(ix, whole)? {
        Twins::default()
    } else {
        Twins::read(ix, whole, base)?
    };
    iso::read(ix, whole, &mut twins)?;
    let mut missing = twins.missing();
    if let Some(first) = missing.next() {
        let others = match missing.count() {
            0 => String::new(),
            1 => " and one more file".into(),
            more => format!(" and {more} more files"),
        };
        ix.note(format!(
            "The UDF file system of the disc has “{first}”{others}, which are not in this list. Open As UDF shows them."
        ));
    }
    Ok(())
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
    /// What makes the shown name of a name whose encoding the disc does not
    /// say. `None` when `original` is no such name.
    undeclared: Option<Shape>,
}

impl Item {
    /// Add the item to the list. `folder` is the entry of its folder.
    fn publish(
        self,
        ix: &mut Index<'_>,
        folder: Option<EntryId>,
        parts: Vec<Piece>,
    ) -> Result<EntryId, ArchiveError> {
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
        ix.place(id, folder)?;
        if let Some(shape) = self.undeclared {
            ix.undeclared(id, self.original, shape, false)?;
        }
        let row = ix.row_mut(id);
        row.kind = match self.kind {
            Kind::File => EntryKind::File,
            Kind::Directory => EntryKind::Directory,
            Kind::Symlink => EntryKind::Symlink,
            Kind::Special => EntryKind::Special,
        };
        row.is_directory = self.kind == Kind::Directory;
        row.unix_mode = self.mode;
        // A system without owners has no permissions either. UDF has a field for them
        // all the same, and -1 for both numbers of the owner.
        row.posix_permissions = self
            .mode
            .filter(|_| self.uid.is_some() || self.gid.is_some())
            .filter(|_| matches!(self.kind, Kind::File | Kind::Directory))
            .map(|mode| mode & 0o7777);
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
        Ok(id)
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

/// A symbolic link target must stay small; it is held in memory.
const LINK_LIMIT: u64 = 4096;
