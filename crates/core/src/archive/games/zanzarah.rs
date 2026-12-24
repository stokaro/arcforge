//! Zanzarah PAK: a zero, the number of files, and rows of a path, a place and
//! a size. Nothing names the format, so the whole list has to fit.

use std::sync::Arc;

use super::table::{Index, MAX_NAME, Member, Opening, Problem, Span, Table};
use super::{ZANZARAH, unsupported};
use crate::archive::ArchiveError;
use crate::archive::members::fields::{Fields, Subject};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;

const SUBJECT: Subject = Subject {
    name: "Zanzarah PAK",
    kind: "archive",
};
/// The length of a path, a path of one byte, a place and a size.
const SHORTEST_ROW: u64 = 13;
/// The blocks of data start with this number.
const FIRST: [u8; 4] = [1, 1, 0, 0];
/// The blocks of some archives end with this number.
const LAST: [u8; 4] = [2, 2, 0, 0];
const MARK: u64 = 4;
/// The paths start in a folder beside the archive.
const PARENT: [&[u8]; 2] = [b"..\\", b"../"];

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn is_text(path: &[u8]) -> bool {
    path.iter().all(|&byte| byte >= 0x20 && byte != 0x7f)
}

/// Whether the first bytes can be a list. Nearly every other file that starts
/// with a zero stops here, before more of it is read.
pub(super) fn may_start(prefix: &[u8]) -> bool {
    if prefix.len() < 12 || word(prefix, 0) != 0 || word(prefix, 4) == 0 {
        return false;
    }
    let length = word(prefix, 8) as usize;
    let path = &prefix[12..];
    (1..=MAX_NAME).contains(&length) && is_text(&path[..path.len().min(length)])
}

struct Row {
    path: Vec<u8>,
    body: Span,
}

/// Read the list. `None` when a part of it does not fit.
fn rows(index: &Index<'_>, reader: &mut BudgetReader) -> Result<Option<Vec<Row>>, ArchiveError> {
    let length = reader.len();
    let mut count = [0; 4];
    reader.read_at(4, &mut count)?;
    let count = u64::from(u32::from_le_bytes(count));
    if 8 + count.saturating_mul(SHORTEST_ROW) > length {
        return Ok(None);
    }
    index.allow(count, count * SHORTEST_ROW)?;
    let mut fields = Fields::new(reader, 8, length, SUBJECT)?;
    let mut rows = Vec::new();
    for done in 0..count {
        if done.is_multiple_of(1024) {
            index.cancel.check()?;
        }
        let row = (|| {
            let length = fields.u32()?;
            let path = fields.bytes(length.into(), MAX_NAME)?;
            let body = Span::new(fields.u32()?.into(), fields.u32()?.into());
            Ok(Row { path, body })
        })();
        match row {
            Ok(row) if !row.path.is_empty() && is_text(&row.path) => rows.push(row),
            Ok(_) | Err(ArchiveError::InvalidArchive(_)) => return Ok(None),
            Err(error) => return Err(error),
        }
        index.allow(done, fields.at())?;
    }
    // The places count from the end of the list.
    let start = fields.at();
    for row in &mut rows {
        row.body.at += start;
        if row.body.length < MARK || row.body.at + row.body.length > length {
            return Ok(None);
        }
    }
    Ok(Some(rows))
}

pub(super) fn fits(
    index: &Index<'_>,
    reader: &mut BudgetReader,
    prefix: &[u8],
) -> Result<bool, ArchiveError> {
    if !may_start(prefix) {
        return Ok(false);
    }
    let Some(rows) = rows(index, reader)? else {
        return Ok(false);
    };
    let mut mark = [0; 4];
    reader.read_at(rows[0].body.at, &mut mark)?;
    Ok(mark == FIRST)
}

pub(super) fn open(opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let Some(rows) = rows(&opening.index(), &mut reader)? else {
        return Err(unsupported("This is not a Zanzarah PAK archive."));
    };
    let mut table = Table::new(ZANZARAH, SUBJECT);
    let total = rows.len() as u64;
    let mut last = true;
    let unmarked: Arc<str> = "its data does not start as the data of this format does".into();
    for (done, row) in rows.into_iter().enumerate() {
        if done.is_multiple_of(256) {
            opening.cancel.check()?;
            opening.report(done as u64, total);
        }
        let end = row.body.at + row.body.length;
        let mut mark = [0; 4];
        reader.read_at(row.body.at, &mut mark)?;
        let problem = (mark != FIRST).then(|| Problem::Damaged(Arc::clone(&unmarked)));
        if last {
            reader.read_at(end - MARK, &mut mark)?;
            last = row.body.length >= 2 * MARK && mark == LAST;
        }
        // Remove exactly one: a second one would lead out of the folder.
        let path = PARENT
            .iter()
            .find_map(|parent| row.path.strip_prefix(*parent));
        let path = path.unwrap_or(&row.path).to_vec();
        table.members.push(Member {
            size: row.body.length - MARK,
            body: Span::new(row.body.at + MARK, row.body.length - MARK),
            problem,
            ..Member::file(path)
        });
    }
    // Only when all blocks have the number at the end, it is no part of a
    // file that happens to end so.
    if last {
        for member in &mut table.members {
            member.size -= MARK;
            member.body.length -= MARK;
        }
    }
    table.checks.push(super::SIZE_ONLY.into());
    opening.finish(table)
}
