//! AppleSingle and AppleDouble (RFC 1740): a table of records, then their
//! bytes. AppleSingle holds a whole file. AppleDouble holds everything but
//! the data fork, which stays in the file beside it.
use super::super::index::{Index, Ranges, Span, bad};
use super::{Fork, MAX_NAME, MacFile, be16, be32, mac_roman, shown_name};
use crate::archive::apple_double::record_label;
use crate::archive::{ArchiveError, ModifiedTime};

const SINGLE: [u8; 4] = [0x00, 0x05, 0x16, 0x00];
const DOUBLE: [u8; 4] = [0x00, 0x05, 0x16, 0x07];
const TABLE: u64 = 26;
const RECORD: u64 = 12;
/// RFC 1740 defines 15 kinds of record, each at most once.
const MAX_RECORDS: u64 = 64;
/// Seconds from 1970 to 2000, where the dates of a record start.
const EPOCH_2000: i64 = 946_684_800;
/// A date that is not known.
const NO_DATE: i32 = i32::MIN;
const FINDER_INFO: u64 = 32;
/// Two bytes of padding, then the header of the extended attributes that
/// macOS keeps after the Finder information.
const ATTRIBUTES: usize = FINDER_INFO as usize + 2;
const ATTRIBUTE_HEADER: usize = 36;
/// The most bytes that the names and places of extended attributes take.
const MAX_ATTRIBUTE_TABLE: u64 = 1 << 20;

/// Whether `prefix` starts an AppleDouble file, for either of the formats.
pub(super) fn kind(prefix: &[u8]) -> Option<bool> {
    let known = matches!(prefix.get(4..8)?, [0, 1 | 2, 0, 0]);
    match *prefix.first_chunk::<4>()? {
        _ if !known => None,
        SINGLE => Some(false),
        DOUBLE => Some(true),
        _ => None,
    }
}

pub(super) fn read(ix: &mut Index<'_>, whole: Span, double: bool) -> Result<MacFile, ArchiveError> {
    let short = |_| bad("the record table runs past the end");
    let start = ix.read(whole.part(0, TABLE).map_err(short)?)?;
    let count = be16(&start, 24);
    if count > MAX_RECORDS {
        return Err(bad("the record table has too many records"));
    }
    let table = ix.read(whole.table(TABLE, count, RECORD).map_err(short)?)?;
    let version = if start[5] == 1 {
        "version 1"
    } else {
        "version 2"
    };
    let format = if double { "AppleDouble" } else { "AppleSingle" };
    ix.fact("Envelope", format!("{format}, {version}"));
    let mut file = MacFile {
        only_metadata: double,
        ..MacFile::default()
    };
    let mut ranges = Ranges::default();
    ranges.add(Span::whole(TABLE + count * RECORD))?;
    let mut seen = Vec::new();
    // Every record is in the file and can be read.
    let mut intact = true;
    for record in table.as_chunks::<{ RECORD as usize }>().0 {
        let (id, at, length) = (be32(record, 0), be32(record, 4), be32(record, 8));
        if id == 0 || seen.contains(&id) {
            return Err(bad("a record has no kind or appears twice"));
        }
        seen.push(id);
        let span = whole.part(at, length);
        if let Ok(span) = span {
            ranges.add(span)?;
        }
        intact &= span.is_ok();
        let label = record_label(id as u32);
        match (id, span) {
            (1, _) if double => {
                return Err(bad("an AppleDouble file with a data fork"));
            }
            (1, _) => file.data = Some(Fork::stored(whole, at, length, label)),
            (2, _) => file.resource = Some(Fork::stored(whole, at, length, label)),
            (_, Err(_)) => ix.warnings.push(format!(
                "The {label} is cut off. The file ends before it does."
            )),
            (3, Ok(span)) if length <= MAX_NAME => {
                let raw = ix.read(span)?;
                // The writer's own character set: UTF-8 from macOS, Mac OS
                // Roman from the systems before it.
                let name =
                    std::str::from_utf8(&raw).map_or_else(|_| mac_roman(&raw), str::to_owned);
                file.name = Some(shown_name(name));
                file.raw_name = raw;
            }
            (4, Ok(span)) if length <= MAX_ATTRIBUTE_TABLE => {
                let raw = ix.read(span)?;
                let text =
                    std::str::from_utf8(&raw).map_or_else(|_| mac_roman(&raw), str::to_owned);
                if !text.is_empty() {
                    file.detail("Comment", text);
                }
            }
            (8, Ok(span)) if length >= 16 => {
                let raw = ix.read(span.part(0, 16)?)?;
                if let Some((_, text)) = date(&raw[..4])
                    && let Some(text) = text
                {
                    file.detail("Created", text);
                }
                file.modified = date(&raw[4..8]);
            }
            (9, Ok(span)) if length >= FINDER_INFO => {
                let raw = ix.read(span.part(0, FINDER_INFO)?)?;
                file.finder_info.copy_from_slice(&raw);
                match attributes(ix, whole, span) {
                    Ok(attributes) => file.attributes = attributes,
                    Err(ArchiveError::InvalidArchive(_)) => {
                        intact = false;
                        ix.warnings.push(
                            "The extended attributes are damaged. ArcForge leaves them out.".into(),
                        );
                    }
                    Err(error) => return Err(error),
                }
            }
            (10, Ok(span)) if length >= 4 => {
                let raw = ix.read(span.part(0, 4)?)?;
                if raw[3] & 1 != 0 {
                    file.detail("Locked", "Yes");
                }
                if raw[3] & 2 != 0 {
                    file.detail("Protected", "Yes");
                }
            }
            _ => file.detail("Other record", format!("{label}, {length} bytes")),
        }
    }
    // The parser for `._name` items reads version 2 as it is.
    file.sidecar = (double && start[5] == 2 && intact).then_some(whole);
    Ok(file)
}

/// A record's date, in seconds from 2000 in UTC.
fn date(raw: &[u8]) -> Option<(ModifiedTime, Option<String>)> {
    let seconds = i32::from_be_bytes(raw.try_into().ok()?);
    if seconds == NO_DATE {
        return None;
    }
    let time = ModifiedTime {
        utc_seconds: Some(EPOCH_2000 + i64::from(seconds)),
        dos_seconds: None,
    };
    let text = time.in_zone(&jiff::tz::TimeZone::UTC);
    Some((time, text))
}

/// The extended attributes that macOS keeps in the record of the Finder
/// information. Their places count from the start of the file.
fn attributes(
    ix: &mut Index<'_>,
    whole: Span,
    record: Span,
) -> Result<Vec<(String, Span)>, ArchiveError> {
    let head = (ATTRIBUTES + ATTRIBUTE_HEADER) as u64;
    if record.len < head {
        return Ok(Vec::new());
    }
    let header = ix.read(record.part(0, head)?)?;
    if &header[ATTRIBUTES..ATTRIBUTES + 4] != b"ATTR" {
        return Ok(Vec::new());
    }
    let count = be16(&header, ATTRIBUTES + 34);
    let values = be32(&header, ATTRIBUTES + 12);
    let table = values
        .checked_sub(record.at + head)
        .filter(|&length| length <= MAX_ATTRIBUTE_TABLE)
        .ok_or_else(|| bad("the attribute table is damaged"))?;
    let table = ix.read(record.part(head, table)?)?;
    let mut ranges = Ranges::default();
    let mut found = Vec::new();
    let mut at = 0;
    for _ in 0..count {
        let entry = table
            .get(at..at + 11)
            .ok_or_else(|| bad("the attribute table is damaged"))?;
        let length = usize::from(entry[10]);
        let name = table
            .get(at + 11..at + 11 + length)
            .and_then(|name| name.strip_suffix(&[0]))
            .and_then(|name| std::str::from_utf8(name).ok())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| bad("an attribute has no name"))?;
        let value = whole.part(be32(entry, 0), be32(entry, 4))?;
        if value.at < values || value.end() > record.end() {
            return Err(bad("an attribute is outside its record"));
        }
        ranges.add(value)?;
        ix.retain((name.len() + size_of::<(String, Span)>()) as u64)?;
        found.push((name.to_owned(), value));
        at += (11 + length).next_multiple_of(4);
    }
    Ok(found)
}
