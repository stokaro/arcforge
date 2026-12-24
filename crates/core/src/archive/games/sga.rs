//! Relic SGA version 2, of Homeworld 2 and Dawn of War: a table of drives,
//! folders, files and names, and a record of each file before its data.

use std::sync::Arc;

use super::table::{Codec, MAX_NAME, Member, Opening, Problem, Rest, Span, Table, digest};
use super::{SGA, unsupported};
use crate::archive::members::fields::{Fields, Subject, Sum};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;
use crate::archive::{ArchiveError, FormatDetail};

const SUBJECT: Subject = Subject {
    name: "SGA",
    kind: "archive",
};
const SIGNATURE: &[u8; 8] = b"_ARCHIVE";
/// Up to the table.
const HEADER: u64 = 180;
/// The programs of the games hash these texts before the data.
const WHOLE_SALT: &[u8] = b"E01519D6-2DB7-4640-AF54-0A23319C56C3";
const TABLE_SALT: &[u8] = b"DFC9AF62-FC1B-4180-BC27-11CCE87D3EFF";

const DRIVE: usize = 138;
const FOLDER: usize = 12;
const FILE: usize = 20;
/// The record before the data of a file ends with the time and the CRC-32. It
/// starts with the name in 256 bytes, and some writers put four more after it.
const RECORDS: [usize; 2] = [264, 268];
const NAME: usize = 256;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn half(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

/// The table with its four sections.
struct Toc {
    bytes: Vec<u8>,
}

impl Toc {
    /// The rows of section `index`, each `N` bytes long.
    fn rows<const N: usize>(&self, index: usize) -> Result<&[[u8; N]], ArchiveError> {
        let row = self.bytes.get(index * 6..index * 6 + 6);
        row.and_then(|row| {
            let at = usize::try_from(word(row, 0)).ok()?;
            let rows = self.bytes.get(at..at.checked_add(half(row, 4) * N)?)?;
            Some(rows.as_chunks().0)
        })
        .ok_or_else(|| SUBJECT.invalid("a part of its table is not all in the table"))
    }

    /// The text at `at` of the names, which are the last section.
    fn name(&self, at: u32) -> Result<&[u8], ArchiveError> {
        let start = word(&self.bytes, 18) as usize;
        let text = usize::try_from(at)
            .ok()
            .and_then(|at| self.bytes.get(start.checked_add(at)?..));
        text.and_then(|text| {
            let end = text.iter().take(MAX_NAME + 1).position(|&byte| byte == 0)?;
            Some(&text[..end])
        })
        .ok_or_else(|| SUBJECT.invalid("a name in its table has no end"))
    }
}

/// The alias of a drive, which starts its row.
fn alias(row: &[u8]) -> &[u8] {
    row[..64]
        .split(|&byte| byte == 0)
        .next()
        .unwrap_or_default()
}

/// The rows `first..last` of `count`, when they follow one another as the
/// parts of a tree do: no row belongs to two owners.
fn range(
    row: &[u8],
    at: usize,
    count: usize,
    taken: &mut [bool],
) -> Option<std::ops::Range<usize>> {
    let (first, last) = (half(row, at), half(row, at + 2));
    if first > last || last > count {
        return None;
    }
    for slot in &mut taken[first..last] {
        if std::mem::replace(slot, true) {
            return None;
        }
    }
    Some(first..last)
}

/// Compares the MD5 of the table and the data.
#[derive(Debug)]
struct Whole(Span);

impl Rest for Whole {
    fn verify(
        &self,
        _table: &Table,
        reader: &mut BudgetReader,
        read: &mut dyn FnMut(u64),
    ) -> Result<Option<String>, ArchiveError> {
        let mut recorded = [0; 16];
        reader.read_at(12, &mut recorded)?;
        let mut total = 0;
        let sum = digest(reader, WHOLE_SALT, self.0, &mut |count| {
            total += count;
            read(total);
        })?;
        Ok((sum != recorded).then(|| "the MD5 of its table and data does not match".into()))
    }
}

/// Add the folders and files of the table in its order.
fn list(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &mut Table,
    toc: &Toc,
    data: u64,
) -> Result<(), ArchiveError> {
    let drives = toc.rows::<DRIVE>(0)?;
    let folders = toc.rows::<FOLDER>(1)?;
    let files = toc.rows::<FILE>(2)?;
    let total = files.len();
    opening.allow((folders.len() + total) as u64, 0)?;
    // Most archives have one drive, whose name says nothing.
    let mut drive_of: Vec<&[u8]> = vec![b""; folders.len()];
    if drives.len() > 1 {
        let mut taken = vec![false; folders.len()];
        for row in drives {
            let Some(folders) = range(row, 128, folders.len(), &mut taken) else {
                table.damage = Some("two of its drives have the same folder".into());
                break;
            };
            drive_of[folders].fill(alias(row));
        }
    }
    let mut taken = vec![false; total];
    let mut done = 0;
    for (row, drive) in folders.iter().zip(drive_of) {
        let mut path = Vec::new();
        for part in [drive, toc.name(word(row, 0))?] {
            if !part.is_empty() {
                path.extend_from_slice(part);
                path.push(b'/');
            }
        }
        if !path.is_empty() {
            table.members.push(Member {
                directory: true,
                ..Member::file(path.clone())
            });
        }
        let Some(rows) = range(row, 8, total, &mut taken) else {
            table.damage = Some("a folder in its table has files of another one".into());
            break;
        };
        for row in &files[rows] {
            if done % 256 == 0 {
                opening.cancel.check()?;
                opening.report(done as u64, total as u64);
            }
            done += 1;
            let member = file(reader, toc, row, &path, data)?;
            table.members.push(member);
        }
    }
    if table.damage.is_none() && done < total {
        table.damage = Some(match total - done {
            1 => "1 file in its table is in no folder".into(),
            count => format!("{count} files in its table are in no folder"),
        });
    }
    Ok(())
}

fn file(
    reader: &mut BudgetReader,
    toc: &Toc,
    row: &[u8],
    folder: &[u8],
    data: u64,
) -> Result<Member, ArchiveError> {
    let name = toc.name(word(row, 0))?;
    let [kind, at, packed, size] = [4, 8, 12, 16].map(|at| word(row, at));
    let body = Span::new(data + u64::from(at), packed.into());
    let mut member = Member {
        size: size.into(),
        body,
        ..Member::file([folder, name].concat())
    };
    if body.end().is_none_or(|end| end > reader.len()) {
        member.body = Span::default();
        member.problem = Some(Problem::Damaged(Arc::from(
            "its data is not all in the archive",
        )));
        return Ok(member);
    }
    match kind {
        0 if packed != size => {
            member.problem = Some(Problem::Damaged(Arc::from(
                "it is not compressed, and the table has two sizes for it",
            )));
        }
        0 => {}
        // The games unpack one kind at once and the other in pieces.
        0x10 | 0x20 => member.codec = Codec::Zlib,
        _ => {
            member.codec = Codec::Unread("unknown");
            member.problem = Some(Problem::Unread(Arc::from(format!(
                "it has the storage type {kind}, which ArcForge does not know"
            ))));
        }
    }
    let mut before = [0; RECORDS[1]];
    let length = before.len().min(at as usize);
    let before = &mut before[..length];
    reader.read_at(body.at - length as u64, before)?;
    // An archive can also have no records, so the name has to be there.
    let recorded = RECORDS.iter().any(|record| {
        let start = length.checked_sub(*record);
        start.is_some_and(|start| {
            let recorded = before[start..start + NAME].split(|&byte| byte == 0).next();
            recorded.is_some_and(|recorded| recorded.eq_ignore_ascii_case(name))
        })
    });
    if recorded {
        let seconds = word(before, length - 8);
        member.seconds = (seconds > 0).then_some(seconds.into());
        member.sum = Sum::Crc32(word(before, length - 4));
    }
    Ok(member)
}

pub(super) fn open(opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let length = reader.len();
    let mut fields = Fields::new(&mut reader, SIGNATURE.len() as u64, length, SUBJECT)?;
    let version = (fields.u16()?, fields.u16()?);
    if version != (2, 0) {
        return Err(unsupported(format_args!(
            "This is version {}.{} of SGA, and ArcForge reads version 2.0.",
            version.0, version.1
        )));
    }
    fields.skip(16)?;
    let title: [u8; 128] = fields.array()?;
    let table_sum: [u8; 16] = fields.array()?;
    let (toc_length, data) = (u64::from(fields.u32()?), u64::from(fields.u32()?));
    let span = Span::new(fields.at(), toc_length);
    debug_assert_eq!(span.at, HEADER);
    if span.at + span.length > length || data < span.at + span.length {
        return Err(SUBJECT.invalid("its table is not all in the archive"));
    }
    opening.allow(0, toc_length)?;
    let toc = Toc {
        bytes: fields.bytes(toc_length, usize::MAX)?,
    };
    drop(fields);
    let mut table = Table::new(SGA, SUBJECT);
    table
        .details
        .push(FormatDetail::new("Version", "2.0".into()));
    let units = title
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit));
    let title: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    if !title.is_empty() {
        let title = String::from_utf16_lossy(&title);
        table.details.push(FormatDetail::new("Title", title));
    }
    list(&opening, &mut reader, &mut table, &toc, data)?;
    if digest(&mut reader, TABLE_SALT, span, &mut |_| {})? != table_sum {
        table
            .damage
            .get_or_insert_with(|| "the MD5 of its table does not match".into());
    }
    let files = || table.members.iter().filter(|member| !member.directory);
    let without = files().filter(|member| member.sum == Sum::None).count();
    let first = match without {
        0 => "The CRC-32 of each file is compared when it is read.".to_owned(),
        1 => {
            "1 file has no CRC-32. The CRC-32 of the others is compared when they are read.".into()
        }
        _ => format!(
            "{without} files have no CRC-32. The CRC-32 of the others is compared when they are read."
        ),
    };
    table.checks = vec![
        first,
        "Opening compares the MD5 of the table, and a test of the whole archive compares the MD5 of the table and the data, too.".into(),
    ];
    table.rest = Some(Box::new(Whole(Span::new(span.at, length - span.at))));
    opening.finish(table)
}
