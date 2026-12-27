use super::super::super::super::{FormatDetail, ModifiedTime, derived::dos_time};
use super::super::super::index::Piece;
use super::super::filesystem::{self, Node};
use super::{ArchiveError, Index, Span, Tables, VecDeque, bad, le16, le32, le64, metadata};

pub(super) struct Directory {
    path: String,
    pub data: Vec<u8>,
    pub areas: Vec<Span>,
}
type Pending = VecDeque<(String, Vec<Span>)>;

impl Directory {
    pub fn load(ix: &mut Index<'_>, path: String, areas: Vec<Span>) -> Result<Self, ArchiveError> {
        let data = metadata(ix, &areas)?;
        Ok(Self { data, path, areas })
    }
    pub fn publish(
        &self,
        ix: &mut Index<'_>,
        tables: &mut Tables,
        queue: &mut Pending,
    ) -> Result<(), ArchiveError> {
        let root = self.path.is_empty();
        let mut pos = 0;
        let mut start = 0;
        let mut run = 0;
        while pos < self.data.len() {
            ix.check()?;
            let rest = &self.data[pos..];
            // Runs are full clusters. A primary entry starts at a record
            // boundary, but its secondary records may be in a later run.
            while pos as u64 - start >= self.areas[run].len {
                start += self.areas[run].len;
                run += 1;
            }
            let at = self.areas[run].at + (pos as u64 - start);
            match rest[0] {
                0 => return Ok(()),
                1..=0x7f => {} // Deleted or otherwise unused.
                0x81 | 0x82 if root => {}
                0x83 if root && rest[1] <= 11 => {}
                0x85 => {
                    ix.check_count(1)?;
                    let count = usize::from(rest[1]);
                    if !(2..=18).contains(&count) {
                        return Err(bad("invalid exFAT secondary count"));
                    }
                    let n = (count + 1) * 32;
                    let data = rest
                        .get(..n)
                        .ok_or_else(|| bad("short exFAT directory set"))?;
                    let sum = checksum(data[..2].iter().chain(&data[4..]).copied());
                    if sum != le16(data, 2) {
                        return Err(bad("exFAT directory set checksum mismatch"));
                    }
                    self.file(ix, tables, queue, at, data)?;
                    pos += n;
                    continue;
                }
                _ => {
                    return Err(ArchiveError::Unsupported(
                        "ArcForge reads exFAT files, folders and the standard volume records."
                            .into(),
                    ));
                }
            }
            pos += 32;
        }
        Ok(())
    }

    fn file(
        &self,
        ix: &mut Index<'_>,
        tables: &mut Tables,
        queue: &mut Pending,
        at: u64,
        data: &[u8],
    ) -> Result<(), ArchiveError> {
        let flags = le16(data, 4);
        let directory = flags & 16 != 0;
        if flags & !0x37 != 0 || data[32] != 0xc0 || !matches!(data[33], 1 | 3) {
            return Err(bad("invalid exFAT attributes or stream"));
        }
        let (name, original) = decode_name(data, &tables.uppercase)?;
        let path = filesystem::path(&self.path, &name)?;
        let first = le32(data, 52);
        let valid = le64(data, 40);
        let size = le64(data, 56);
        if valid > size
            || directory
                && (valid != size
                    || size == 0
                    || size > 256 << 20
                    || !size.is_multiple_of(tables.unit))
        {
            return Err(bad("invalid exFAT valid data length"));
        }
        let spans = tables.stream(ix, first, size, data[33] == 3)?;
        let parts = if directory {
            ix.retain(path.len() as u64 + 128)?;
            queue.push_back((path.clone(), spans));
            vec![]
        } else {
            contents(spans, valid, size)
        };
        let details = vec![
            FormatDetail::new("First cluster", first.to_string()),
            FormatDetail::new("Directory record", at.to_string()),
            FormatDetail::new("exFAT attributes", format!("0x{flags:04X}")),
            FormatDetail::new("Valid data length", valid.to_string()),
        ];
        let (time, modified) = modified(data);
        Node {
            path,
            original: &original,
            at,
            directory,
            time,
            modified,
            details,
        }
        .publish(ix, parts)
        .map(drop)
    }
}

fn checksum(bytes: impl Iterator<Item = u8>) -> u64 {
    u64::from(bytes.fold(0u16, |n, b| n.rotate_right(1).wrapping_add(u16::from(b))))
}

fn decode_name(data: &[u8], upper: &[u16]) -> Result<(String, Vec<u8>), ArchiveError> {
    let len = usize::from(data[35]);
    if len == 0 || data.len() != 64 + len.div_ceil(15) * 32 {
        return Err(bad("invalid exFAT name length"));
    }
    let mut original = Vec::with_capacity(len * 2);
    for record in data[64..].as_chunks::<32>().0 {
        if record[..2] != [0xc1, 0] {
            return Err(bad("missing exFAT name record"));
        }
        let n = (len * 2 - original.len()).min(30);
        original.extend_from_slice(&record[2..2 + n]);
    }
    let units = original
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes);
    if checksum(
        units
            .clone()
            .flat_map(|u| upper[usize::from(u)].to_le_bytes()),
    ) != le16(data, 36)
    {
        return Err(bad("exFAT name hash mismatch"));
    }
    let name = char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| bad("invalid UTF-16 exFAT name"))?;
    if name.chars().any(|c| c < ' ') || name.contains(['*', '?', '<', '>', '"', '|']) {
        return Err(bad("invalid exFAT file name"));
    }
    Ok((name, original))
}

fn modified(data: &[u8]) -> (ModifiedTime, Option<String>) {
    let (seconds, _) = dos_time(le16(data, 14) as u16, le16(data, 12) as u16);
    let Some(s) = seconds.filter(|_| data[21] < 200) else {
        return (ModifiedTime::default(), None);
    };
    let local = s + i64::from(data[21] / 100);
    let offset = data[23];
    if offset & 0x80 == 0 {
        let time = ModifiedTime {
            utc_seconds: None,
            dos_seconds: Some(local),
        };
        let display = jiff::Timestamp::from_second(local)
            .ok()
            .map(|t| t.strftime("%Y-%m-%d %H:%M:%S").to_string());
        return (time, display);
    }
    let quarters = ((offset << 1) as i8) >> 1;
    let time = ModifiedTime {
        utc_seconds: Some(local - i64::from(quarters) * 900),
        dos_seconds: None,
    };
    (time, time.in_zone(&jiff::tz::TimeZone::UTC))
}

fn contents(spans: Vec<Span>, valid: u64, size: u64) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut left = valid;
    for mut span in spans {
        if left == 0 {
            break;
        }
        span.len = span.len.min(left);
        left -= span.len;
        out.push(Piece::Source(span));
    }
    if size > valid {
        out.push(Piece::Zero(size - valid));
    }
    out
}
