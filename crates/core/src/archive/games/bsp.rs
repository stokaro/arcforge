//! Maps of Quake and GoldSrc (BSP 29 and 30) and of the Source engine (VBSP).
//! A map is a fixed table of lumps, and each lump has one kind of data. Lump
//! 40 of a Source map is a ZIP.

use std::sync::Arc;

use super::table::{Codec, Member, Opening, Problem, Span, Table};
use super::{BSP, unsupported};
use crate::archive::members::fields::{Fields, Subject};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;
use crate::archive::{ArchiveError, FormatDetail};

const SUBJECT: Subject = Subject {
    name: "BSP",
    kind: "map",
};

/// The lumps of versions 29 and 30, and the size of a row of each. A lump
/// with 1 has rows of no fixed size.
const OLD: [(&str, u64); 15] = [
    ("entities", 1),
    ("planes", 20),
    ("textures", 1),
    ("vertices", 12),
    ("visibility", 1),
    ("nodes", 24),
    ("texinfo", 40),
    ("faces", 20),
    ("lighting", 1),
    ("clipnodes", 8),
    ("leafs", 28),
    ("marksurfaces", 2),
    ("edges", 4),
    ("surfedges", 4),
    ("models", 64),
];
const OLD_HEADER: usize = 4 + OLD.len() * 8;
/// The data starts right after the header, or after what a program put there.
const OLD_START: u64 = 512;

/// The lumps of a Source map. A number that means different things in
/// different versions of the engine has no name.
const SOURCE: [&str; 64] = [
    "entities",
    "planes",
    "texdata",
    "vertices",
    "visibility",
    "nodes",
    "texinfo",
    "faces",
    "lighting",
    "occlusion",
    "leafs",
    "faceids",
    "edges",
    "surfedges",
    "models",
    "worldlights",
    "leaffaces",
    "leafbrushes",
    "brushes",
    "brushsides",
    "areas",
    "areaportals",
    "",
    "",
    "",
    "",
    "dispinfo",
    "originalfaces",
    "physdisp",
    "physcollide",
    "vertnormals",
    "vertnormalindices",
    "disp-lightmap-alphas",
    "dispverts",
    "disp-lightmap-sample-positions",
    "gamelump",
    "leafwaterdata",
    "primitives",
    "primverts",
    "primindices",
    "pakfile",
    "clipportalverts",
    "cubemaps",
    "texdata-string-data",
    "texdata-string-table",
    "overlays",
    "leafmindisttowater",
    "face-macro-texture-info",
    "disptris",
    "",
    "wateroverlays",
    "",
    "",
    "lighting-hdr",
    "worldlights-hdr",
    "leaf-ambient-lighting-hdr",
    "leaf-ambient-lighting",
    "xzippakfile",
    "faces-hdr",
    "map-flags",
    "overlay-fades",
    "overlay-system-levels",
    "physlevel",
    "disp-multiblend",
];
/// The name and the version, the table, and the revision of the map.
const SOURCE_HEADER: u64 = 8 + SOURCE.len() as u64 * 16 + 4;

/// What a compressed lump starts with: a name, the size, the packed size, the
/// properties of LZMA and the window.
const LZMA_HEADER: usize = 17;

/// The most lumps that programs add behind a Quake map. Known maps have a few.
const ADDED: u32 = 1024;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    is_source(prefix) || old_lumps(prefix).is_some_and(|lumps| fits(&lumps))
}

/// The name of the format and a version of one byte, so that a text does not
/// count.
fn is_source(prefix: &[u8]) -> bool {
    matches!(prefix, [b'V', b'B', b'S', b'P', version, 0, 0, 0, ..] if *version > 0)
}

fn old_lumps(prefix: &[u8]) -> Option<[Span; 15]> {
    let header = prefix.get(..OLD_HEADER)?;
    if !matches!(header, [29 | 30, 0, 0, 0, ..]) {
        return None;
    }
    let mut lumps = [Span::default(); 15];
    for (lump, row) in lumps.iter_mut().zip(header[4..].as_chunks::<8>().0) {
        let word = |at: usize| u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
        *lump = Span::new(word(0).into(), word(4).into());
    }
    Some(lumps)
}

/// Whether the table is one of a map. The format starts with a small number,
/// so the whole table must agree: there are entities, the data starts after
/// the header, no two lumps share a byte, and each has whole rows.
fn fits(lumps: &[Span; 15]) -> bool {
    let mut used: Vec<Span> = lumps
        .iter()
        .copied()
        .filter(|lump| lump.length > 0)
        .collect();
    used.sort_unstable_by_key(|lump| lump.at);
    let starts = used
        .first()
        .is_some_and(|lump| (OLD_HEADER as u64..OLD_START).contains(&lump.at));
    let apart = used
        .windows(2)
        .all(|pair| pair[0].at + pair[0].length <= pair[1].at);
    let rows = lumps
        .iter()
        .zip(OLD)
        .skip(2)
        .all(|(lump, (_, row))| lump.length % row == 0);
    let planes = OLD[1].1;
    let (first, second) = (lumps[0].length, lumps[1].length);
    let entities = first > 0 && (second % planes == 0 || second > 0 && first % planes == 0);
    starts && apart && rows && entities
}

fn member(name: Vec<u8>, at: Span) -> Member {
    Member {
        size: at.length,
        body: at,
        ..Member::file(name)
    }
}

/// The name of lump `index`. Entities are text, and the other data is raw.
fn file_name(index: usize, name: &str) -> Vec<u8> {
    let extension = match name {
        "entities" => "txt",
        "pakfile" => "zip",
        _ => "lmp",
    };
    match name {
        "" => format!("{index:02}.{extension}"),
        _ => format!("{index:02}-{name}.{extension}"),
    }
    .into_bytes()
}

/// Mark a lump that is not all in the file.
fn check_place(member: &mut Member, header: u64, length: u64) -> bool {
    let inside = member.body.at >= header && member.body.end().is_some_and(|end| end <= length);
    if !inside {
        member.problem = Some(Problem::Damaged(Arc::from(
            "the lump is not all in the file",
        )));
        member.body = Span::default();
    }
    inside
}

/// The lumps that newer map compilers add behind the others, each with a name
/// of its own: `BSPX`, their number, and rows of a name, an offset and a size.
fn added(
    reader: &mut BudgetReader,
    table: &mut Table,
    at: u64,
    length: u64,
) -> Result<(), ArchiveError> {
    let mut mark = [0; 8];
    if length.saturating_sub(at) < mark.len() as u64 {
        return Ok(());
    }
    reader.read_at(at, &mut mark)?;
    let Some(count) = mark.strip_prefix(b"BSPX") else {
        return Ok(());
    };
    let count = u32::from_le_bytes([count[0], count[1], count[2], count[3]]);
    if count > ADDED {
        table.damage = Some(format!(
            "it says that {count} lumps were added behind the others"
        ));
        return Ok(());
    }
    let mut fields = Fields::new(reader, at + mark.len() as u64, length, SUBJECT)?;
    for _ in 0..count {
        let row: [u8; 32] = match fields.array() {
            Ok(row) => row,
            Err(ArchiveError::InvalidArchive(_)) => {
                table.damage = Some("the list of the added lumps is cut short".into());
                break;
            }
            Err(error) => return Err(error),
        };
        let (name, place) = row.split_at(24);
        let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
        let word = |at: usize| {
            u32::from_le_bytes([place[at], place[at + 1], place[at + 2], place[at + 3]])
        };
        let mut member = member(
            [b"bspx/", name, b".lmp"].concat(),
            Span::new(word(0).into(), word(4).into()),
        );
        if member.size > 0 {
            check_place(&mut member, OLD_HEADER as u64, length);
        }
        table.members.push(member);
    }
    Ok(())
}

fn old(
    reader: &mut BudgetReader,
    table: &mut Table,
    version: u8,
    mut lumps: [Span; 15],
    length: u64,
) -> Result<(), ArchiveError> {
    let mut names = OLD.map(|(name, _)| name);
    // One GoldSrc game has the first two lumps the other way round. The
    // entities are a text that starts with a brace.
    let mut starts = [0; 2];
    for (start, lump) in starts.iter_mut().zip(&lumps) {
        if lump.length > 0 && lump.at < length {
            reader.read_at(lump.at, std::slice::from_mut(start))?;
        }
    }
    if starts[0] != b'{' && starts[1] == b'{' {
        names.swap(0, 1);
    }
    let game = if version == 29 { "Quake" } else { "GoldSrc" };
    table
        .details
        .push(FormatDetail::new("Version", format!("{version} ({game})")));
    let mut end = OLD_HEADER as u64;
    for (index, (lump, name)) in lumps.iter_mut().zip(names).enumerate() {
        end = end.max(lump.at + lump.length);
        if lump.length > 0 {
            let mut member = member(file_name(index, name), *lump);
            check_place(&mut member, OLD_HEADER as u64, length);
            table.members.push(member);
        }
    }
    if end > length {
        table.damage = Some(format!(
            "it is cut short: it has {length} bytes and its lumps end at byte {end}"
        ));
        return Ok(());
    }
    added(reader, table, end.next_multiple_of(4), length)
}

/// The table has the size of a compressed lump in a field that is zero for the
/// others.
fn unpack(reader: &mut BudgetReader, member: &mut Member, size: u32) -> Result<(), ArchiveError> {
    let mut header = [0; LZMA_HEADER];
    if member.body.length >= LZMA_HEADER as u64 {
        reader.read_at(member.body.at, &mut header)?;
    }
    let word = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    if !header.starts_with(b"LZMA") {
        member.problem = Some(Problem::Unread(Arc::from(
            "the table has a mark for it that ArcForge does not know",
        )));
        return Ok(());
    }
    member.size = size.into();
    member.codec = Codec::Lzma {
        properties: header[12],
        // No match goes back farther than the start of the lump.
        window: word(13).min(size),
    };
    match member.body.part(LZMA_HEADER as u64, word(8).into()) {
        Some(data) if word(4) == size && header[12] < 9 * 5 * 5 => member.body = data,
        _ => {
            member.problem = Some(Problem::Damaged(Arc::from(
                "the header of its LZMA data does not fit the table",
            )));
        }
    }
    Ok(())
}

fn source(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &mut Table,
    length: u64,
) -> Result<(), ArchiveError> {
    opening.allow(SOURCE.len() as u64, SOURCE_HEADER)?;
    let mut fields = Fields::new(reader, 4, length, SUBJECT)?;
    let version = fields.u32()?;
    let mut rows = [[0; 4]; SOURCE.len()];
    for row in &mut rows {
        for word in row {
            *word = fields.u32()?;
        }
    }
    let revision = fields.u32()?;
    table
        .details
        .push(FormatDetail::new("Version", format!("{version} (Source)")));
    table
        .details
        .push(FormatDetail::new("Map revision", revision.to_string()));

    // Left 4 Dead 2 has the version of a lump before its place. Read as the
    // other maps, such a lump would start inside the header.
    let other_order = |&[version, at, size, _]: &[u32; 4]| {
        let place = Span::new(at.into(), size.into());
        version < 256
            && (size == 0 || place.at >= SOURCE_HEADER && place.at + place.length <= length)
    };
    if rows.iter().all(other_order) && rows.iter().any(|row| row[2] > 0) {
        return Err(unsupported(
            "This map has its table in the order of Left 4 Dead 2, which ArcForge does not read.",
        ));
    }

    let mut cut = false;
    for (index, ([at, size, version, mark], name)) in rows.into_iter().zip(SOURCE).enumerate() {
        if size == 0 {
            continue;
        }
        let mut member = member(file_name(index, name), Span::new(at.into(), size.into()));
        if version > 0 {
            member
                .details
                .push(FormatDetail::new("Lump version", version.to_string()));
        }
        if !check_place(&mut member, SOURCE_HEADER, length) {
            cut = true;
        } else if mark != 0 {
            unpack(reader, &mut member, mark)?;
        }
        table.members.push(member);
    }
    if cut {
        table.damage = Some("some of its lumps are not all in the file".into());
    }
    Ok(())
}

pub(super) fn open(opening: Opening<'_>, prefix: &[u8]) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let length = reader.len();
    let mut table = Table::new(BSP, SUBJECT);
    match old_lumps(prefix) {
        Some(lumps) => old(&mut reader, &mut table, prefix[0], lumps, length)?,
        None => source(&opening, &mut reader, &mut table, length)?,
    }
    if table
        .members
        .iter()
        .all(|member| matches!(member.problem, Some(Problem::Damaged(_))))
    {
        return Err(SUBJECT.invalid("none of its lumps is in the file"));
    }
    table.checks.push(
        "The format has no checksum. Reading a lump compares only its size with the one in the map."
            .into(),
    );
    opening.finish(table)
}
