//! Valve VPK versions 1 and 2. `name_dir.vpk` has the list of the files. The
//! data is in `name_000.vpk` and so on, in the list, or after it.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use md5::{Digest, Md5};

use super::table::{Codec, MAX_NAME, Member, Opening, Problem, Rest, Span, Table};
use super::{VPK, unsupported};
use crate::archive::members::CHUNK;
use crate::archive::members::fields::{Fields, Subject, Sum};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::OpenedArchive;
use crate::archive::source::{Beside, SetSource, SidecarKind};
use crate::archive::{ArchiveError, FormatDetail};

const SUBJECT: Subject = Subject {
    name: "VPK",
    kind: "archive",
};
const SIGNATURE: &[u8; 4] = b"\x34\x12\xaa\x55";
/// The number that stands for the file with the list.
const HERE: u16 = 0x7fff;
/// The names that a warning gives before it only counts.
const NAMED: usize = 10;

/// A row of version 2: the file number, the kind of hash, an offset, a length
/// and the hash.
const ROW: usize = 28;
const ROW_MD5: u16 = 0;
/// The MD5 of the list, of the rows, and of the file up to the last one.
const SUMS: u64 = 48;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
}

/// What the list says of the place of a file.
struct Place {
    part: u16,
    offset: u32,
    length: u32,
}

/// The parts of version 2 after the data.
#[derive(Clone, Copy, Debug)]
struct Trailer {
    rows: Span,
    sums: Option<Span>,
    signature: Span,
}

struct List {
    members: Vec<Member>,
    places: Vec<Place>,
    /// Why the list ends early.
    damage: Option<String>,
}

/// Read the list: the extension, the folder and the name, each of them once
/// for all that follows it, and a space for one that is empty.
fn list(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    tree: Span,
) -> Result<List, ArchiveError> {
    let mut list = List {
        members: Vec::new(),
        places: Vec::new(),
        damage: None,
    };
    let end = tree.at + tree.length;
    let mut fields = Fields::new(reader, tree.at, end, SUBJECT)?;
    match read(opening, &mut fields, tree, &mut list) {
        Ok(()) if fields.at() < end => {
            list.damage = Some(format!(
                "the list of files ends at byte {} and not at byte {end}, so it can lack files",
                fields.at()
            ));
        }
        Ok(()) => {}
        // What was read before the damage is still of use.
        Err(ArchiveError::InvalidArchive(reason)) if !list.members.is_empty() => {
            let reason = reason
                .split_once(": ")
                .map_or(&*reason, |(_, reason)| reason);
            list.damage = Some(format!("the list of files ends early: {reason}"));
        }
        Err(error) => return Err(error),
    }
    Ok(list)
}

fn read(
    opening: &Opening<'_>,
    fields: &mut Fields<'_>,
    tree: Span,
    list: &mut List,
) -> Result<(), ArchiveError> {
    loop {
        let extension = fields.text(MAX_NAME)?;
        if extension.is_empty() {
            return Ok(());
        }
        loop {
            let folder = fields.text(MAX_NAME)?;
            if folder.is_empty() {
                break;
            }
            loop {
                let name = fields.text(MAX_NAME)?;
                if name.is_empty() {
                    break;
                }
                let count = list.members.len() as u64 + 1;
                if count.is_multiple_of(1024) {
                    opening.cancel.check()?;
                    opening.report(fields.at() - tree.at, tree.length);
                }
                opening.allow(count, 0)?;
                let crc32 = fields.u32()?;
                let head = u64::from(fields.u16()?);
                let part = fields.u16()?;
                let (offset, length) = (fields.u32()?, fields.u32()?);
                if fields.u16()? != 0xffff {
                    return Err(SUBJECT.invalid(format_args!(
                        "the record before byte {} has no end mark",
                        fields.at()
                    )));
                }
                let at = fields.at();
                fields.skip(head)?;
                list.places.push(Place {
                    part,
                    offset,
                    length,
                });
                list.members.push(Member {
                    name: path(&folder, &name, &extension),
                    directory: false,
                    size: head + u64::from(length),
                    head: Span::new(at, head),
                    body: Span::default(),
                    codec: Codec::Stored,
                    sum: Sum::Crc32(crc32),
                    seconds: None,
                    problem: None,
                });
            }
        }
    }
}

fn path(folder: &[u8], name: &[u8], extension: &[u8]) -> Vec<u8> {
    let mut path = Vec::with_capacity(folder.len() + name.len() + extension.len() + 2);
    if folder != b" " {
        path.extend_from_slice(folder);
        path.push(b'/');
    }
    if name != b" " {
        path.extend_from_slice(name);
    }
    if extension != b" " {
        path.push(b'.');
        path.extend_from_slice(extension);
    }
    path
}

/// How the numbered files are named: `pak01_000.vpk` beside `pak01_dir.vpk`.
/// A file without `_dir` in its name can have them, too.
fn part_name(selected: &str, number: u16) -> String {
    let (stem, extension) = selected.rsplit_once('.').unwrap_or((selected, "vpk"));
    let suffix = stem.len().checked_sub(4).and_then(|at| stem.get(at..));
    let stem = match suffix {
        Some(suffix) if suffix.eq_ignore_ascii_case("_dir") => &stem[..stem.len() - 4],
        _ => stem,
    };
    format!("{stem}_{number:03}.{extension}")
}

/// The numbered files that the list needs, by their numbers.
struct Parts {
    found: BTreeMap<u16, Span>,
    /// The name of each one that is not there, and why it is not read.
    missing: BTreeMap<u16, (String, Arc<str>)>,
}

fn parts(
    opening: &mut Opening<'_>,
    places: &[Place],
    table: &mut Table,
) -> Result<Parts, ArchiveError> {
    let mut numbers: Vec<u16> = places
        .iter()
        .filter(|place| place.part != HERE && place.length > 0)
        .map(|place| place.part)
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    let mut parts = Parts {
        found: BTreeMap::new(),
        missing: BTreeMap::new(),
    };
    if numbers.is_empty() {
        return Ok(parts);
    }
    // Look once at what is there. A list can name thousands of files.
    let present: HashSet<String> = opening
        .beside
        .names_here()?
        .into_iter()
        .map(str::to_ascii_lowercase)
        .collect();
    let mut set = SetSource::new(&opening.selected)?;
    set.push(Arc::clone(&opening.selected))?;
    table.files.push(opening.name.to_owned());
    let total = numbers.len() as u64;
    for (done, number) in numbers.into_iter().enumerate() {
        opening.cancel.check()?;
        opening.report(done as u64, total);
        let name = part_name(opening.name, number);
        let reason = if present.contains(&name.to_ascii_lowercase()) {
            let kind = SidecarKind::Volume {
                index: u64::from(number),
            };
            match opening.beside.open(kind, std::slice::from_ref(&name)) {
                Ok(source) => {
                    let length = source.len();
                    let at = set.push(source)?;
                    parts.found.insert(number, Span::new(at, length));
                    table.files.push(name);
                    continue;
                }
                Err(ArchiveError::MissingSidecar { .. }) => "is missing".to_owned(),
                Err(ArchiveError::SidecarDenied { reason, .. }) => {
                    format!("was not opened: {reason}")
                }
                Err(error) => return Err(error),
            }
        } else {
            "is missing".to_owned()
        };
        let reason = format!("its data is in “{name}”, which {reason}").into();
        parts.missing.insert(number, (name, reason));
    }
    if set.count() > 1 {
        table.set = Some(Arc::new(set));
    }
    Ok(parts)
}

/// What the user can do about the files in `missing`.
fn missing_warning(beside: &Beside<'_>, missing: &Parts, files: usize) -> Option<String> {
    let count = missing.missing.len();
    let named: Vec<String> = missing
        .missing
        .values()
        .take(NAMED)
        .map(|(name, _)| format!("“{name}”"))
        .collect();
    let more = count - named.len();
    let list = match more {
        0 => named.join(", "),
        _ => format!("{} and {more} more", named.join(", ")),
    };
    let files = match files {
        1 => "1 file is listed and cannot be read, because its data is not there".to_owned(),
        _ => {
            format!("{files} files are listed and cannot be read, because their data is not there")
        }
    };
    let place = match beside {
        Beside::Archive(_) => "ArcForge looks for it in the archive around this one.",
        _ => "Put what is missing in the folder of this file and open it again.",
    };
    (count > 0).then(|| format!("{files}: {list}. {place}"))
}

/// Compares the checksums of version 2.
#[derive(Debug)]
struct Sums {
    /// The data after the list.
    here: Span,
    parts: BTreeMap<u16, Span>,
    rows: Option<Span>,
    /// The MD5 of the file up to it.
    whole: Option<Span>,
}

/// The MD5 of `span`. `done` is told of each piece.
fn digest(
    reader: &mut BudgetReader,
    span: Span,
    done: &mut dyn FnMut(u64),
) -> Result<[u8; 16], ArchiveError> {
    let mut hash = Md5::new();
    let mut chunk = vec![0; CHUNK];
    let mut left = span.length;
    reader.seek(SeekFrom::Start(span.at))?;
    while left > 0 {
        let count = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        reader.read_exact(&mut chunk[..count])?;
        hash.update(&chunk[..count]);
        left -= count as u64;
        done(count as u64);
    }
    Ok(hash.finalize().into())
}

fn md5_at(reader: &mut BudgetReader, at: u64) -> Result<[u8; 16], ArchiveError> {
    let mut sum = [0; 16];
    reader.read_at(at, &mut sum)?;
    Ok(sum)
}

impl Rest for Sums {
    fn verify(
        &self,
        table: &Table,
        reader: &mut BudgetReader,
        read: &mut dyn FnMut(u64),
    ) -> Result<Option<String>, ArchiveError> {
        let mut total = 0;
        let mut done = |count: u64| {
            total += count;
            read(total);
        };
        let (mut wrong, mut first) = (0_u64, None);
        let rows = self.rows.unwrap_or_default();
        let mut block = vec![0; ROW * 1024];
        let mut at = rows.at;
        let end = rows.at + rows.length;
        while at < end {
            let count = usize::try_from(end - at).map_or(block.len(), |left| left.min(block.len()));
            reader.read_at(at, &mut block[..count])?;
            at += count as u64;
            for row in block[..count].as_chunks::<ROW>().0 {
                let Some((part, offset, length, sum)) = parse_row(row) else {
                    continue;
                };
                let file = if part == HERE {
                    self.here
                } else if let Some(&file) = self.parts.get(&part) {
                    file
                } else {
                    // The missing file was reported with the files in it.
                    continue;
                };
                let same = match file.part(offset, length) {
                    Some(span) => digest(reader, span, &mut done)? == sum,
                    None => false,
                };
                if !same {
                    wrong += 1;
                    first.get_or_insert_with(|| table.place(file.at.saturating_add(offset)));
                }
            }
        }
        if let Some(first) = first {
            return Ok(Some(match wrong {
                1 => format!("the MD5 of the block of data at {first} does not match"),
                _ => format!(
                    "the MD5 of {wrong} blocks of data does not match. The first is at {first}"
                ),
            }));
        }
        if let Some(span) = self.whole {
            let expected = md5_at(reader, span.length)?;
            if digest(reader, span, &mut done)? != expected {
                return Ok(Some(format!(
                    "the MD5 of the first {} bytes of the file does not match",
                    span.length
                )));
            }
        }
        Ok(None)
    }
}

fn blocks(count: u64) -> String {
    match count {
        1 => "1 block of data".into(),
        _ => format!("{count} blocks of data"),
    }
}

/// The file number, the offset, the length and the MD5. `None` for another
/// kind of hash.
fn parse_row(row: &[u8; ROW]) -> Option<(u16, u64, u64, [u8; 16])> {
    let word = |at: usize| u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
    let mut sum = [0; 16];
    sum.copy_from_slice(&row[12..]);
    (u16::from_le_bytes([row[2], row[3]]) == ROW_MD5).then(|| {
        (
            u16::from_le_bytes([row[0], row[1]]),
            word(4).into(),
            word(8).into(),
            sum,
        )
    })
}

/// How many rows have an MD5, and the MD5 of all rows.
fn rows(reader: &mut BudgetReader, span: Span) -> Result<(u64, [u8; 16]), ArchiveError> {
    let mut hash = Md5::new();
    let mut known = 0;
    let mut block = vec![0; ROW * 1024];
    let mut at = span.at;
    let end = span.at + span.length;
    while at < end {
        let count = usize::try_from(end - at).map_or(block.len(), |left| left.min(block.len()));
        reader.read_at(at, &mut block[..count])?;
        at += count as u64;
        hash.update(&block[..count]);
        let rows = block[..count].as_chunks::<ROW>().0;
        known += rows.iter().filter(|row| parse_row(row).is_some()).count() as u64;
    }
    Ok((known, hash.finalize().into()))
}

/// Find what version 2 has after the data, and compare the checksums of the
/// list. The others need all of the data, so a Test compares them.
fn trailer(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &mut Table,
    tree: Span,
    trailer: Trailer,
    sums: &mut Sums,
) -> Result<(), ArchiveError> {
    let Trailer {
        rows: span,
        sums: recorded,
        signature,
    } = trailer;
    let mut damage = |reason: &str| {
        table.damage.get_or_insert_with(|| reason.to_owned());
    };
    opening.allow(0, span.length)?;
    let mut compared = Vec::new();
    let mut not_compared = Vec::new();
    let (known, rows_sum) = rows(reader, span)?;
    let total = span.length / ROW as u64;
    if span.length % ROW as u64 != 0 {
        damage("its list of checksums ends inside a row");
    }
    if known > 0 {
        sums.rows = Some(Span::new(span.at, total * ROW as u64));
        compared.push(format!("the MD5 of {}", blocks(known)));
    }
    if known < total {
        not_compared.push(format!(
            "{} with a hash that is not MD5",
            blocks(total - known)
        ));
    }
    if let Some(recorded) = recorded {
        if digest(reader, tree, &mut |_| {})? != md5_at(reader, recorded.at)? {
            damage("the MD5 of the list of files does not match");
        }
        if rows_sum != md5_at(reader, recorded.at + 16)? {
            damage("the MD5 of its list of checksums does not match");
        }
        sums.whole = Some(Span::new(0, recorded.at + 32));
        compared.push("the MD5 of the file with the list".into());
        table.checks.push(
            "Opening compares the MD5 of the list of files and of the list of checksums.".into(),
        );
    }
    if signature.length > 0 {
        not_compared.push("the signature".into());
        table.details.push(FormatDetail::new(
            "Signature",
            format!("{} bytes, not checked", signature.length),
        ));
    }
    if !compared.is_empty() {
        table.checks.push(format!(
            "A test of the whole archive compares {}, too.",
            compared.join(" and ")
        ));
    }
    if !not_compared.is_empty() {
        table
            .checks
            .push(format!("Not compared: {}.", not_compared.join(", ")));
    }
    Ok(())
}

pub(super) fn open(mut opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    let mut reader = opening.reader(&opening.selected);
    let length = reader.len();
    let mut fields = Fields::new(&mut reader, 4, length, SUBJECT)?;
    let version = fields.u32()?;
    if !matches!(version, 1 | 2) {
        return Err(unsupported(format_args!(
            "This is version {version} of VPK, and ArcForge reads versions 1 and 2."
        )));
    }
    let tree_length = u64::from(fields.u32()?);
    let mut sections = [0_u64; 4];
    if version == 2 {
        for section in &mut sections {
            *section = fields.u32()?.into();
        }
    }
    let tree = Span::new(fields.at(), tree_length);
    drop(fields);
    let data = tree
        .end()
        .filter(|&end| end <= length)
        .ok_or_else(|| SUBJECT.invalid("the list of files runs past the end of the file"))?;
    opening.allow(0, tree.length)?;
    let mut table = Table::new(VPK, SUBJECT);
    let List {
        members,
        places,
        damage,
    } = list(&opening, &mut reader, tree)?;
    table.members = members;
    table.damage = damage;
    table
        .details
        .push(FormatDetail::new("Version", version.to_string()));
    table
        .checks
        .push("The CRC-32 of each file is compared when it is read.".into());

    let mut here = Span::new(data, length - data);
    let mut sums = Sums {
        here,
        parts: BTreeMap::new(),
        rows: None,
        whole: None,
    };
    if version == 2 {
        let [embedded, rows, other, signature] = sections;
        let rows = Span::new(data + embedded, rows);
        let sums_at = rows.at + rows.length;
        let signature = Span::new(sums_at + other, signature);
        if signature.at + signature.length > length {
            table.damage.get_or_insert_with(|| {
                format!(
                    "it is cut short: it has {length} bytes and its header says {}",
                    signature.at + signature.length
                )
            });
        } else {
            here.length = embedded;
            sums.here = here;
            let parts = Trailer {
                rows,
                sums: (other == SUMS).then(|| Span::new(sums_at, other)),
                signature,
            };
            trailer(&opening, &mut reader, &mut table, tree, parts, &mut sums)?;
        }
    }

    let parts = parts(&mut opening, &places, &mut table)?;
    let outside: Arc<str> = "its data lies outside the file that has it".into();
    let mut unread = 0;
    for (member, place) in table.members.iter_mut().zip(&places) {
        if place.length == 0 {
            continue;
        }
        let file = if place.part == HERE {
            here
        } else if let Some(&file) = parts.found.get(&place.part) {
            file
        } else {
            member.problem = parts
                .missing
                .get(&place.part)
                .map(|(_, reason)| Problem::Unread(Arc::clone(reason)));
            unread += 1;
            continue;
        };
        match file.part(place.offset.into(), place.length.into()) {
            Some(span) => member.body = span,
            None => member.problem = Some(Problem::Damaged(Arc::clone(&outside))),
        }
    }
    table
        .warnings
        .extend(missing_warning(&opening.beside, &parts, unread));
    if version == 2 {
        sums.parts = parts.found;
        table.rest = Some(Box::new(sums));
    }
    opening.finish(table)
}
