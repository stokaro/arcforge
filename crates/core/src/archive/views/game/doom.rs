//! WAD files of Doom and the games on its engine. A list of lumps in one row,
//! with names of up to eight bytes. The lumps of a map follow its marker and
//! have the same names in each map, so a map is a folder here.
use super::super::super::{ArchiveError, FormatDetail};
use super::super::index::{Index, Piece, Span, component, le32};

const ROW: u64 = 16;
/// Compilers of nodes for ports of the engine add lumps of their own.
const MAP: [&[u8]; 17] = [
    b"THINGS",
    b"LINEDEFS",
    b"SIDEDEFS",
    b"VERTEXES",
    b"SEGS",
    b"SSECTORS",
    b"NODES",
    b"SECTORS",
    b"REJECT",
    b"BLOCKMAP",
    b"BEHAVIOR",
    b"SCRIPTS",
    b"LEAFS",
    b"LIGHTS",
    b"MACROS",
    b"ZNODES",
    b"DIALOGUE",
];

/// A program can start with the same letters, so the numbers have to fit.
pub(super) fn recognizes(head: &[u8]) -> bool {
    head.len() >= 12
        && matches!(&head[..4], b"IWAD" | b"PWAD")
        && le32(head, 4) <= 1 << 20
        && (12..1 << 31).contains(&le32(head, 8))
}

fn name(row: &[u8]) -> &[u8] {
    row[8..16]
        .split(|byte| *byte == 0)
        .next()
        .unwrap_or_default()
}

/// What the lumps after a marker belong to.
enum Place {
    Top,
    /// The map with this name, up to a lump that no map has.
    Map(String),
    /// The same for the text form of maps, which has an end.
    Text(String),
}

pub(super) fn read(index: &mut Index<'_>, file: Span, head: &[u8]) -> Result<(), ArchiveError> {
    let (count, start) = (le32(head, 4), le32(head, 8));
    index.fact(
        "Container",
        if head.starts_with(b"IWAD") {
            "Doom WAD of a game (IWAD)"
        } else {
            "Doom WAD of an addition (PWAD)"
        },
    );
    let there = count.min(file.len.saturating_sub(start) / ROW);
    if there < count {
        index.damaged(format!(
            "The file ends before {} of the {count} lumps in its list.",
            count - there
        ));
        if there == 0 {
            return Err(super::bad("the file ends before the list of its lumps"));
        }
    }
    index.check_count(there)?;
    let table = file.table(start, there, ROW)?;
    index.with_list(table.len, |index| {
        let rows = index.read(table)?;
        let rows = rows.as_chunks::<16>().0;
        let mut place = Place::Top;
        for (number, row) in rows.iter().enumerate() {
            index.check()?;
            let raw = name(row);
            place = match place {
                Place::Map(_) if !MAP.contains(&raw) => Place::Top,
                other => other,
            };
            let next = rows.get(number + 1).map(|next| name(next));
            let folder = match &place {
                Place::Top => None,
                Place::Map(map) | Place::Text(map) => Some(map.clone()),
            };
            let ends = matches!(&place, Place::Text(_)) && raw == b"ENDMAP";
            let shown = component(raw);
            let path = match &folder {
                Some(map) => format!("{map}/{shown}.lmp"),
                None => format!("{shown}.lmp"),
            };
            if folder.is_none() {
                match next {
                    Some(b"THINGS") => place = Place::Map(shown),
                    Some(b"TEXTMAP") => place = Place::Text(shown),
                    _ => {}
                }
            } else if ends {
                place = Place::Top;
            }
            let (at, size) = (le32(row, 0), le32(row, 4));
            // A marker has no data and any place.
            let span = if size == 0 {
                Some(file.part(0, 0)?)
            } else {
                file.part(at, size).ok()
            };
            let details = vec![FormatDetail::new("Lump", (number + 1).to_string())];
            let (at, piece) = match span {
                Some(span) => (span.at, Piece::Source(span)),
                None => {
                    index.damaged(format!("The file ends before the data of “{path}”."));
                    let piece = Piece::NotRead {
                        reason: "The file ends before the end of this lump.".into(),
                        size: Some(size),
                        damaged: true,
                    };
                    (0, piece)
                }
            };
            index.add(path, raw, at, vec![piece], details)?;
        }
        Ok(())
    })
}
