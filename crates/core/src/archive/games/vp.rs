//! FreeSpace VP version 2: a table of folders and files. A row without data
//! opens a folder, and the row `..` closes it.

use std::collections::HashSet;
use std::sync::Arc;

use super::table::{Codec, Member, Opening, Problem, Span, Table};
use super::{VP, unsupported};
use crate::archive::members::fields::{Fields, Subject};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;
use crate::archive::{ArchiveError, FormatDetail};

const SUBJECT: Subject = Subject {
    name: "VP",
    kind: "archive",
};
const HEADER: u64 = 16;
const ROW: u64 = 44;
/// The games have a few levels of folders.
const DEPTH: usize = 64;
/// What a file starts with that newer programs compressed. Only this mark is
/// known here, and it is used to say why such a file is not read.
const COMPRESSED: &[u8; 4] = b"LZ41";

/// The name of the format and a version of one byte, so that a text does not
/// count.
pub(super) fn recognizes(prefix: &[u8]) -> bool {
    matches!(prefix, [b'V', b'P', b'V', b'P', version, 0, 0, 0, ..] if *version > 0)
}

/// The folders that are open, as one path that ends in a slash, and where
/// each name in it starts.
#[derive(Default)]
struct Folders {
    path: Vec<u8>,
    starts: Vec<usize>,
}

/// Read the rows. What was read before damage is still of use.
fn rows(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &mut Table,
    (at, count): (u64, u64),
) -> Result<(), ArchiveError> {
    let mut fields = Fields::new(reader, at, at + count * ROW, SUBJECT)?;
    let mut folders = Folders::default();
    let mut listed = HashSet::new();
    for index in 0..count {
        if index.is_multiple_of(1024) {
            opening.cancel.check()?;
            opening.report(index, count);
        }
        let (at, size) = (fields.u32()?, fields.u32()?);
        let name: [u8; 32] = fields.array()?;
        let seconds = fields.u32()?;
        let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
        let damage = |reason: &str| Some(format!("row {} of its list {reason}", index + 1));
        if name == b".." {
            let Some(start) = folders.starts.pop() else {
                table.damage = damage("closes a folder that is not open");
                return Ok(());
            };
            folders.path.truncate(start);
            continue;
        }
        let mut path = folders.path.clone();
        path.extend_from_slice(name);
        let seconds = (seconds > 0).then_some(seconds.into());
        if size > 0 {
            table.members.push(Member {
                size: size.into(),
                body: Span::new(at.into(), size.into()),
                seconds,
                ..Member::file(path)
            });
            continue;
        }
        if name.is_empty() {
            table.damage = damage("has no name and no size");
            return Ok(());
        }
        if folders.starts.len() == DEPTH {
            table.damage = damage("opens too many folders in each other");
            return Ok(());
        }
        folders.starts.push(folders.path.len());
        path.push(b'/');
        folders.path.clone_from(&path);
        // A folder can be opened again for more files.
        if listed.insert(path.clone()) {
            table.members.push(Member {
                directory: true,
                seconds,
                ..Member::file(path)
            });
        }
    }
    Ok(())
}

/// Find the files whose data is not in the archive or is compressed.
fn check_data(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &mut Table,
) -> Result<(), ArchiveError> {
    let length = reader.len();
    let outside: Arc<str> = "its data is not all in the archive".into();
    let compressed: Arc<str> =
        "it is compressed for FreeSpace Open, and ArcForge does not read that form".into();
    let total = table.members.len() as u64;
    let mut cut = 0_u64;
    for (index, member) in table.members.iter_mut().enumerate() {
        if index.is_multiple_of(256) {
            opening.cancel.check()?;
            opening.report(index as u64, total);
        }
        if member.directory {
            continue;
        }
        if member.body.at < HEADER || member.body.end().is_none_or(|end| end > length) {
            member.problem = Some(Problem::Damaged(Arc::clone(&outside)));
            member.body = Span::default();
            cut += 1;
        } else if member.size >= COMPRESSED.len() as u64 {
            let mut start = [0; COMPRESSED.len()];
            reader.read_at(member.body.at, &mut start)?;
            if &start == COMPRESSED {
                member.problem = Some(Problem::Unread(Arc::clone(&compressed)));
                member.codec = Codec::Unread("lz41");
            }
        }
    }
    if cut > 0 && table.damage.is_none() {
        table.damage = Some(match cut {
            1 => "the data of 1 file is not all in the archive".into(),
            _ => format!("the data of {cut} files is not all in the archive"),
        });
    }
    Ok(())
}

pub(super) fn open(opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let length = reader.len();
    let mut fields = Fields::new(&mut reader, 4, length, SUBJECT)?;
    let (version, at, count) = (fields.u32()?, fields.u32()?, fields.u32()?);
    if version != 2 {
        return Err(unsupported(format_args!(
            "This is version {version} of VP, and ArcForge reads version 2."
        )));
    }
    let (at, count) = (u64::from(at), u64::from(count));
    if at < HEADER || at + count * ROW > length {
        return Err(SUBJECT.invalid("the list of files is not all in the archive"));
    }
    opening.allow(count, count * ROW)?;
    let mut table = Table::new(VP, SUBJECT);
    table
        .details
        .push(FormatDetail::new("Version", version.to_string()));
    rows(&opening, &mut reader, &mut table, (at, count))?;
    if table.members.is_empty() && table.damage.is_some() {
        return Err(SUBJECT.invalid(table.damage.unwrap_or_default()));
    }
    check_data(&opening, &mut reader, &mut table)?;
    table.checks.push(
        "The format has no checksum. Reading a file compares only its size with the one in the list."
            .into(),
    );
    opening.finish(table)
}
