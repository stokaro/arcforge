//! Intel HEX. Keep the text (including each line ending) and the physical
//! source of each decoded range. A gap never becomes an allocation.
use super::super::{ArchiveError, FormatDetail};
use super::index::{Index, Piece, Span};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(b":")
        && prefix
            .get(1..9)
            .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
}

fn bad(line: u64, why: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Intel HEX record {line}: {why}"))
}

const MAX_LINE: usize = 1 + 2 * (255 + 5) + 2;

fn unpack(line: u64, raw: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    let s = raw
        .strip_suffix(b"\r\n")
        .or_else(|| raw.strip_suffix(b"\n"))
        .unwrap_or(raw);
    let s = s
        .strip_prefix(b":")
        .ok_or_else(|| bad(line, "missing colon"))?;
    if s.len() < 10 || !s.len().is_multiple_of(2) {
        return Err(bad(line, "invalid record length"));
    }
    let nibble = |b: u8| {
        char::from(b)
            .to_digit(16)
            .map(|d| d as u8)
            .ok_or_else(|| bad(line, "expected hexadecimal digits"))
    };
    let mut bytes = Vec::with_capacity(s.len() / 2);
    for pair in s.as_chunks::<2>().0 {
        bytes.push(nibble(pair[0])? * 16 + nibble(pair[1])?);
    }
    if usize::from(bytes[0]) + 5 != bytes.len() {
        return Err(bad(line, "incorrect data length"));
    }
    if bytes.iter().copied().fold(0, u8::wrapping_add) != 0 {
        return Err(bad(line, "checksum mismatch"));
    }
    Ok(bytes)
}

struct Row {
    record: u64,
    offset: u64,
    payload: Vec<u8>,
}

#[derive(Default)]
struct Map {
    eof: bool,
    mode: Option<u8>,
    base: Option<u64>,
    start: Option<u64>,
    number: u64,
    rows: BTreeMap<u64, Row>,
    unsupported: BTreeSet<u8>,
}

impl Map {
    fn record(
        &mut self,
        index: &mut Index<'_>,
        offset: u64,
        raw: &[u8],
    ) -> Result<(), ArchiveError> {
        self.number += 1;
        let n = self.number;
        if self.eof {
            return Err(bad(n, "text after the end-of-file record"));
        }
        let bytes = unpack(n, raw)?;
        let address = u64::from(u16::from_be_bytes([bytes[1], bytes[2]]));
        let ty = bytes[3];
        let data = &bytes[4..bytes.len() - 1];
        let mut info = vec![
            FormatDetail::new("Source offset", offset.to_string()),
            FormatDetail::new("Record type", format!("0x{ty:02X}")),
            FormatDetail::new("Checksum", "Matches".into()),
            FormatDetail::new("Transformation", "Original line".into()),
        ];
        if (1..=5).contains(&ty) {
            if address != 0 {
                return Err(bad(n, "nonzero address on a control record"));
            }
            let expected = match ty {
                1 => 0,
                2 | 4 => 2,
                _ => 4,
            };
            if data.len() != expected {
                return Err(bad(n, "wrong control record length"));
            }
        }
        let word = |i: usize| u64::from(u16::from_be_bytes([data[i], data[i + 1]]));
        match ty {
            0 => {
                let base = self
                    .base
                    .ok_or_else(|| bad(n, "data after an unknown record needs an explicit base"))?;
                let start = base + address;
                let end = start + data.len() as u64;
                // Linear addresses carry into the next 64 KiB. Only a
                // segmented address (or a plain 16-bit record) would wrap.
                if (self.mode != Some(4) && address + data.len() as u64 > 1 << 16) || end > 1 << 32
                {
                    return Err(bad(n, "data crosses the address boundary"));
                }
                info.push(FormatDetail::new("Address", format!("0x{start:08X}")));
                if !data.is_empty() {
                    if self
                        .rows
                        .range(..end)
                        .next_back()
                        .is_some_and(|(&at, row)| at + row.payload.len() as u64 > start)
                    {
                        return Err(bad(n, "overlapping data records"));
                    }
                    // Account for the staging map as well as the final pieces.
                    index.retain((size_of::<Row>() + data.len() + 64) as u64)?;
                    self.rows.insert(
                        start,
                        Row {
                            record: n,
                            offset,
                            payload: data.to_vec(),
                        },
                    );
                }
            }
            1 => self.eof = true,
            2 | 4 => {
                self.mode(ty)?;
                let base = word(0) << if ty == 2 { 4 } else { 16 };
                self.base = Some(base);
                info.push(FormatDetail::new("Base address", format!("0x{base:08X}")));
            }
            3 | 5 => {
                self.mode(ty - 1)?;
                let start = if ty == 3 {
                    (word(0) << 4) + word(2)
                } else {
                    (word(0) << 16) + word(2)
                };
                if self.start.replace(start).is_some() {
                    return Err(bad(n, "more than one start address"));
                }
                info.push(FormatDetail::new("Start address", format!("0x{start:08X}")));
            }
            _ => {
                self.base = None;
                if self.unsupported.insert(ty) {
                    index.warnings.push(format!(
                        "Intel HEX record type 0x{ty:02X} is available only as an original line."
                    ));
                }
            }
        }
        let name = format!("{n:06}.hex");
        index.add(
            format!("Records/{name}"),
            name.as_bytes(),
            offset,
            vec![Piece::Ready(raw.to_vec())],
            info,
        )?;
        Ok(())
    }

    fn mode(&mut self, mode: u8) -> Result<(), ArchiveError> {
        if self
            .mode
            .replace(mode)
            .is_some_and(|previous| previous != mode)
        {
            return Err(bad(self.number, "mixed segment and linear address modes"));
        }
        Ok(())
    }

    fn finish(self, index: &mut Index<'_>) -> Result<(), ArchiveError> {
        if !self.eof {
            return Err(bad(self.number, "missing end-of-file record"));
        }
        index.fact("Records", self.number.to_string());
        if let Some(start) = self.start {
            index.fact("Start address", format!("0x{start:08X}"));
        }
        let mut ranges = 0u64;
        let mut rows = self.rows.into_iter().peekable();
        while let Some((at, first)) = rows.next() {
            let mut end = at + first.payload.len() as u64;
            let mut records = first.record.to_string();
            let mut payload = vec![Piece::Ready(first.payload)];
            while let Some((_, row)) = rows.next_if(|(next, _)| *next == end) {
                index.check()?;
                use std::fmt::Write as _;
                write!(records, ", {}", row.record).unwrap();
                end += row.payload.len() as u64;
                payload.push(Piece::Ready(row.payload));
            }
            let name = format!("0x{at:08X}.bin");
            index.add(
                format!("Data/{name}"),
                name.as_bytes(),
                first.offset,
                payload,
                vec![
                    FormatDetail::new("Address", format!("0x{at:08X} through 0x{:08X}", end - 1)),
                    FormatDetail::new("Source records", records),
                    FormatDetail::new(
                        "Transformation",
                        "Decoded hexadecimal data in address order".into(),
                    ),
                ],
            )?;
            ranges += 1;
        }
        index.fact("Contiguous ranges", ranges.to_string());
        Ok(())
    }
}

pub(super) fn read(index: &mut Index<'_>, file: Span) -> Result<(), ArchiveError> {
    let mut map = Map {
        base: Some(0),
        ..Map::default()
    };
    let mut line = Vec::new();
    let mut pos = 0;
    let mut start = 0;
    while pos < file.len {
        let block = index.read(file.part(pos, (file.len - pos).min(32768))?)?;
        for bytes in block.split_inclusive(|&b| b == b'\n') {
            if line.len() + bytes.len() > MAX_LINE {
                return Err(bad(
                    map.number + 1,
                    "line exceeds the maximum record length",
                ));
            }
            line.extend_from_slice(bytes);
            pos += bytes.len() as u64;
            if line.ends_with(b"\n") {
                map.record(index, start, &line)?;
                line.clear();
                start = pos;
            }
        }
    }
    if !line.is_empty() {
        map.record(index, start, &line)?;
    }
    map.finish(index)
}
