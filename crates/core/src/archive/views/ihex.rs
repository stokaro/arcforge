//! Intel HEX: text lines with an address, data and a checksum. A gap between
//! addresses never becomes an allocation. What is wrong with one line is said
//! there, and the others are read.
use super::super::{ArchiveError, FormatDetail};
use super::index::{Index, Piece, Span};
use std::collections::BTreeSet;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(b":")
        && prefix
            .get(1..9)
            .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
}

/// A longer line is no record.
const MAX_LINE: usize = 1 + 2 * (255 + 5) + 2;
/// In a larger file the lines are not listed one by one. The file itself has
/// them, and there would be tens of thousands.
const LISTED: u64 = 1 << 20;
/// The addresses of one segment.
const SEGMENT: u64 = 1 << 16;

fn unpack(line: &[u8]) -> Result<Vec<u8>, &'static str> {
    let text = line.strip_prefix(b":").ok_or("not a record")?;
    if text.len() < 10 || !text.len().is_multiple_of(2) {
        return Err("invalid record length");
    }
    let nibble = |b: u8| {
        char::from(b)
            .to_digit(16)
            .map(|d| d as u8)
            .ok_or("expected hexadecimal digits")
    };
    let mut bytes = Vec::with_capacity(text.len() / 2);
    for pair in text.as_chunks::<2>().0 {
        bytes.push(nibble(pair[0])? * 16 + nibble(pair[1])?);
    }
    if usize::from(bytes[0]) + 5 != bytes.len() {
        return Err("incorrect data length");
    }
    if bytes.iter().copied().fold(0, u8::wrapping_add) != 0 {
        return Err("checksum mismatch");
    }
    let expected = match bytes[3] {
        1 => 0,
        2 | 4 => 2,
        3 | 5 => 4,
        _ => return Ok(bytes),
    };
    if usize::from(bytes[0]) != expected {
        return Err("wrong control record length");
    }
    Ok(bytes)
}

/// The data of one record. A record at the end of a segment has two.
struct Row {
    start: u64,
    /// Where its data is in the buffer for all of them.
    at: usize,
    len: usize,
    line: u64,
    offset: u64,
}

impl Row {
    fn end(&self) -> u64 {
        self.start + self.len as u64
    }
}

struct Map {
    listed: bool,
    line: u64,
    records: u64,
    ended: bool,
    /// The address of the present segment, or the upper half of an address of
    /// 32 bits.
    base: u64,
    linear: bool,
    /// An address after both kinds of bases, which programs read in two ways.
    mixed: bool,
    wrapped: bool,
    starts: Vec<u64>,
    data: Vec<u8>,
    rows: Vec<Row>,
    unsupported: BTreeSet<u8>,
    /// Lines that are no record, and the damaged ones with the first reason.
    foreign: u64,
    damaged: u64,
    first: Option<String>,
}

impl Map {
    fn line(&mut self, index: &mut Index<'_>, span: Span, raw: &[u8]) -> Result<(), ArchiveError> {
        self.line += 1;
        let line = raw.trim_ascii_end();
        if line.is_empty() {
            return Ok(());
        }
        let mut info = vec![FormatDetail::new("Source offset", span.at.to_string())];
        let mut problem = None;
        match unpack(line) {
            Ok(bytes) => self.record(index, span.at, &bytes, &mut info)?,
            Err(_) if !line.starts_with(b":") => {
                self.foreign += 1;
                problem = Some("This line is not a record.".into());
            }
            Err(reason) => {
                self.damaged += 1;
                self.first
                    .get_or_insert_with(|| format!("line {}: {reason}", self.line));
                problem = Some(format!("Damaged: {reason}."));
            }
        }
        if !self.listed {
            return Ok(());
        }
        info.push(FormatDetail::new("Transformation", "Original line".into()));
        let name = format!("{:06}.hex", self.line);
        let id = index.raw(format!("Records/{name}"), name.as_bytes(), span, info)?;
        index.row_mut(id).warnings.extend(problem);
        Ok(())
    }

    fn record(
        &mut self,
        index: &mut Index<'_>,
        offset: u64,
        bytes: &[u8],
        info: &mut Vec<FormatDetail>,
    ) -> Result<(), ArchiveError> {
        self.records += 1;
        let address = u64::from(u16::from_be_bytes([bytes[1], bytes[2]]));
        let kind = bytes[3];
        let data = &bytes[4..bytes.len() - 1];
        info.push(FormatDetail::new("Record type", format!("0x{kind:02X}")));
        info.push(FormatDetail::new("Checksum", "Matches".into()));
        let word = |i: usize| u64::from(u16::from_be_bytes([data[i], data[i + 1]]));
        match kind {
            0 => {
                info.push(FormatDetail::new(
                    "Address",
                    format!("0x{:08X}", self.base + address),
                ));
                // An address of 32 bits goes on in the next 64 KiB. In a
                // segment the data goes on at its start.
                let end = if self.linear {
                    (1 << 32) - self.base
                } else {
                    SEGMENT
                };
                let first = data.len().min((end - address) as usize);
                self.wrapped |= first < data.len();
                index.retain((data.len() + 2 * size_of::<Row>()) as u64)?;
                let again = if self.linear { 0 } else { self.base };
                for (start, part) in [
                    (self.base + address, &data[..first]),
                    (again, &data[first..]),
                ] {
                    if !part.is_empty() {
                        self.rows.push(Row {
                            start,
                            at: self.data.len(),
                            len: part.len(),
                            line: self.line,
                            offset,
                        });
                        self.data.extend_from_slice(part);
                    }
                }
            }
            1 => self.ended = true,
            2 | 4 => {
                let linear = kind == 4;
                let base = word(0) << if linear { 16 } else { 4 };
                // GNU objcopy ends the segments with an empty one.
                self.mixed |= self.linear != linear && self.base != 0 && base != 0;
                (self.base, self.linear) = (base, linear);
                info.push(FormatDetail::new("Base address", format!("0x{base:08X}")));
            }
            3 | 5 => {
                let start = (word(0) << if kind == 3 { 4 } else { 16 }) + word(2);
                info.push(FormatDetail::new("Start address", format!("0x{start:08X}")));
                if !self.starts.contains(&start) && self.starts.len() < 16 {
                    self.starts.push(start);
                }
            }
            _ => {
                if self.unsupported.insert(kind) {
                    index.warnings.push(format!(
                        "Intel HEX record type 0x{kind:02X} is available only as an original line."
                    ));
                }
            }
        }
        Ok(())
    }

    fn finish(mut self, index: &mut Index<'_>) -> Result<(), ArchiveError> {
        if self.records == 0 {
            let reason = self.first.unwrap_or_else(|| "no record".into());
            return Err(ArchiveError::InvalidArchive(format!("Intel HEX, {reason}")));
        }
        index.fact("Records", self.records.to_string());
        if !self.listed {
            index.fact("Lines", format!("{}, not listed one by one", self.line));
        }
        for start in &self.starts {
            index.fact("Start address", format!("0x{start:08X}"));
        }
        if let Some(first) = &self.first {
            index.damaged(match self.damaged {
                1 => format!("One record is damaged and its data is left out: {first}."),
                count => format!(
                    "{count} records are damaged and their data is left out. The first one is {first}."
                ),
            });
        }
        if !self.ended {
            index.damaged(
                "The file has no end record. It can be cut off, and data can be missing.".into(),
            );
        }
        if self.foreign != 0 {
            index.warnings.push(match self.foreign {
                1 => "One line is not a record and has no data.".into(),
                count => format!("{count} lines are not records and have no data."),
            });
        }
        if self.mixed {
            index.warnings.push("The file has addresses with a segment and with 32 bits. The last record for an address counts here. Other programs add the two.".into());
        }
        if self.wrapped {
            index.warnings.push("A record goes on behind the end of its segment. Its data goes on at the start of the segment, as the format says. Other programs do not do that.".into());
        }
        self.ranges(index)
    }

    /// List the data that has no gap as one file each.
    fn ranges(&mut self, index: &mut Index<'_>) -> Result<(), ArchiveError> {
        let mut rows = std::mem::take(&mut self.rows);
        rows.sort_unstable_by_key(|row| (row.start, row.line));
        let (mut ranges, mut twice, mut different) = (0u64, 0u64, 0u64);
        let mut rest = rows.as_mut_slice();
        while let Some(first) = rest.first() {
            let start = first.start;
            let mut end = first.end();
            let mut count = 1;
            while let Some(row) = rest.get(count).filter(|row| row.start <= end) {
                end = end.max(row.end());
                count += 1;
            }
            let (part, others) = std::mem::take(&mut rest).split_at_mut(count);
            rest = others;
            // Where two records have the same address, the later one counts.
            part.sort_unstable_by_key(|row| row.line);
            index.check()?;
            let len = (end - start) as usize;
            // The entry books its buffer, and this is the rest of the work.
            index.with_list(len as u64, |index| {
                let mut bytes = vec![0; len];
                let mut filled = vec![false; len];
                for row in part.iter() {
                    let at = (row.start - start) as usize;
                    let data = &self.data[row.at..row.at + row.len];
                    let old = &mut bytes[at..at + row.len];
                    let known = &mut filled[at..at + row.len];
                    let mut other = false;
                    let mut same = false;
                    for (i, byte) in data.iter().enumerate() {
                        if known[i] {
                            other |= old[i] != *byte;
                            same = true;
                        }
                    }
                    different += u64::from(other);
                    twice += u64::from(same && !other);
                    old.copy_from_slice(data);
                    known.fill(true);
                }
                let name = format!("0x{start:08X}.bin");
                index
                    .add(
                        format!("Data/{name}"),
                        name.as_bytes(),
                        part[0].offset,
                        vec![Piece::Ready(bytes)],
                        vec![
                            FormatDetail::new(
                                "Address",
                                format!("0x{start:08X} through 0x{:08X}", end - 1),
                            ),
                            FormatDetail::new("Source records", lines(part)),
                            FormatDetail::new(
                                "Transformation",
                                "Decoded hexadecimal data in address order".into(),
                            ),
                        ],
                    )
                    .map(drop)
            })?;
            ranges += 1;
        }
        index.fact("Contiguous ranges", ranges.to_string());
        if different != 0 {
            index.damaged(format!(
                "{} other data for an address that has some already. The later data counts, as in GNU objcopy.",
                records(different, "has", "have")
            ));
        }
        if twice != 0 {
            index.warnings.push(format!(
                "{} the same data once more.",
                records(twice, "has", "have")
            ));
        }
        Ok(())
    }
}

fn records(count: u64, one: &str, more: &str) -> String {
    match count {
        1 => format!("One record {one}"),
        count => format!("{count} records {more}"),
    }
}

/// The lines of the rows, which are in their order: "2-4096, 4098".
fn lines(rows: &[Row]) -> String {
    use std::fmt::Write as _;
    /// More of them say nothing to a reader.
    const MOST: usize = 64;
    let mut text = String::new();
    let mut rows = rows.iter().map(|row| row.line).peekable();
    for _ in 0..MOST {
        let Some(first) = rows.next() else {
            return text;
        };
        let mut last = first;
        while let Some(next) = rows.next_if(|line| *line <= last + 1) {
            last = next;
        }
        let comma = if text.is_empty() { "" } else { ", " };
        let _ = if first == last {
            write!(text, "{comma}{first}")
        } else {
            write!(text, "{comma}{first}-{last}")
        };
    }
    if rows.peek().is_some() {
        text.push_str(", …");
    }
    text
}

pub(super) fn read(index: &mut Index<'_>, file: Span) -> Result<(), ArchiveError> {
    let mut map = Map {
        listed: file.len <= LISTED,
        line: 0,
        records: 0,
        ended: false,
        base: 0,
        linear: false,
        mixed: false,
        wrapped: false,
        starts: Vec::new(),
        data: Vec::new(),
        rows: Vec::new(),
        unsupported: BTreeSet::new(),
        foreign: 0,
        damaged: 0,
        first: None,
    };
    let mut line = Vec::new();
    let (mut at, mut start) = (0, 0);
    'file: while at < file.len {
        let block = index.read(file.part(at, (file.len - at).min(32768))?)?;
        for bytes in block.split_inclusive(|&b| b == b'\n') {
            // The rest of a long line is not needed to see that it is none.
            let room = (MAX_LINE + 1).saturating_sub(line.len()).min(bytes.len());
            line.extend_from_slice(&bytes[..room]);
            at += bytes.len() as u64;
            if bytes.ends_with(b"\n") {
                map.line(index, file.part(start, at - start)?, &line)?;
                line.clear();
                start = at;
                if map.ended {
                    break 'file;
                }
            }
        }
    }
    if start < at && !map.ended {
        map.line(index, file.part(start, at - start)?, &line)?;
        start = at;
    }
    behind(index, file.part(start, file.len - start)?)?;
    map.finish(index)
}

/// What comes after the end record is not read. Empty lines and the marks of
/// old systems for the end of a text say nothing.
fn behind(index: &mut Index<'_>, rest: Span) -> Result<(), ArchiveError> {
    let mut at = 0;
    while at < rest.len {
        let len = (rest.len - at).min(32768);
        let mut empty = true;
        index.visit_payload(rest.part(at, len)?, |bytes| {
            empty = bytes
                .iter()
                .all(|byte| byte.is_ascii_whitespace() || matches!(byte, 0 | 0x1a));
        })?;
        if !empty {
            let name = "Behind the end record.txt";
            index.raw(name.into(), name.as_bytes(), rest, Vec::new())?;
            index.warnings.push(
                "The file goes on behind its end record. ArcForge does not read records there."
                    .into(),
            );
            break;
        }
        at += len;
    }
    Ok(())
}
