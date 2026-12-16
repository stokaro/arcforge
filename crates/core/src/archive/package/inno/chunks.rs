//! Map file records to checked subranges of a shared decoder. File names
//! and duplicates belong to the file table, not to the storage locations.
use super::super::digest::{Algorithm, Check, Recorded};
use super::super::input::{Layer, Part, Window};
use super::super::model::{Body, Item};
use super::{ArchiveError, Opening, Payload, bad, poll, range, u32_at, unsupported};
use crate::archive::stream::StreamFormat;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Codec {
    Stored,
    Zip,
    Bzip,
    Lzma,
    Lzma2,
}
impl Codec {
    pub(super) fn from_id(id: u8) -> Result<Self, ArchiveError> {
        match id {
            0 => Ok(Self::Stored),
            1 => Ok(Self::Zip),
            2 => Ok(Self::Bzip),
            3 => Ok(Self::Lzma),
            4 => Ok(Self::Lzma2),
            _ => Err(unsupported("unknown compression method")),
        }
    }

    /// The compiler can flush an empty stream between chunks. Never skip
    /// arbitrary gaps between the payload and the following record.
    fn empty(self) -> &'static [u8] {
        match self {
            Self::Stored => b"",
            Self::Zip => b"\x78\xda\x03\x00\x00\x00\x00\x01",
            Self::Bzip => b"BZh9\x17\x72\x45\x38\x50\x90\x00\x00\x00\x00",
            Self::Lzma => b"\x5d\x00\x00\x80\x00\x00\x83\xff\xfb\xff\xff\xc0\x00\x00\x00",
            Self::Lzma2 => b"\x16\x00",
        }
    }

    fn part(
        self,
        opening: &Opening<'_>,
        payload: &Payload,
        mut window: Window,
    ) -> Result<Part, ArchiveError> {
        let layer = match self {
            Self::Stored => return Ok(Part::stored(window)),
            Self::Zip => Layer::Stream(StreamFormat::Zlib),
            Self::Bzip => Layer::Stream(StreamFormat::Bzip2),
            Self::Lzma => Layer::SetupLzma,
            Self::Lzma2 => {
                let properties = payload.read(opening, range(window.start, 1, window.end())?)?;
                if properties != [22] {
                    return Err(unsupported("LZMA2 dictionary other than 8 MiB"));
                }
                window.start += 1;
                window.length -= 1;
                Layer::Stream(StreamFormat::Lzma2Raw)
            }
        };
        Ok(Part::encoded(window, vec![layer]))
    }
}

fn wide(row: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(row[at..at + 8].try_into().expect("fixed location field"))
}

struct Location {
    part: usize,
    packed: u64,
    offset: u64,
    size: u64,
    modified: Option<i64>,
    digest: Recorded,
    used: bool,
}

fn gap(
    opening: &Opening<'_>,
    payload: &Payload,
    codec: Codec,
    at: u64,
    next: u64,
) -> Result<(), ArchiveError> {
    if next == at {
        return Ok(());
    }
    let empty = codec.empty();
    let window = range(at, empty.len() as u64, next)?;
    if window.end() != next || payload.read(opening, window)? != empty {
        return Err(bad("unexpected bytes between data chunks"));
    }
    Ok(())
}

/// Layout and protection flags live in the setup index. Reject an
/// unsupported set before asking for a volume we cannot use.
pub(super) fn validate(
    opening: &Opening<'_>,
    bytes: &[u8],
    count: u32,
) -> Result<(), ArchiveError> {
    if bytes.len() as u64 != u64::from(count) * 74 {
        return Err(bad("incorrect location table length"));
    }

    for row in bytes.as_chunks::<74>().0 {
        poll(opening)?;
        if wide(row, 0) != 0 {
            return Err(unsupported("multiple volumes"));
        }
        let flags = u16::from_le_bytes([row[72], row[73]]);
        if flags & 64 != 0 {
            return Err(unsupported("encrypted chunk"));
        }
        if flags & !0x87 != 0 {
            return Err(unsupported("additional file transforms"));
        }
    }
    Ok(())
}

pub(super) fn map(
    opening: &Opening<'_>,
    payload: &Payload,
    bytes: &[u8],
    codec: Codec,
    files: Vec<(Item, u32)>,
    parts: &mut Vec<Part>,
) -> Result<Vec<Item>, ArchiveError> {
    let mut locations = Vec::new();
    let mut previous = None;
    let mut cursor = if payload.volume.is_some() {
        12
    } else {
        payload.base
    };
    let mut last_codec = Codec::Stored;
    for row in bytes.as_chunks::<74>().0 {
        poll(opening)?;
        let flags = u16::from_le_bytes([row[72], row[73]]);
        let method = if flags & 128 == 0 {
            Codec::Stored
        } else if codec == Codec::Stored {
            return Err(bad("compressed chunk without a codec"));
        } else {
            codec
        };
        let at = payload.base + u64::from(u32_at(row, 8));
        let offset = wide(row, 12);
        let size = wide(row, 20);
        let packed = wide(row, 28);
        let end = offset
            .checked_add(size)
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or_else(|| bad("invalid decoded file extent"))?;
        if previous == Some(at) {
            let part = parts.last_mut().expect("a preceding location has a part");
            if part.end != offset || method != last_codec || packed != cursor - (at + 4) {
                return Err(bad("inconsistent solid chunk"));
            }
            part.solid = true;
            part.end = end;
        } else {
            if offset != 0 {
                return Err(bad("missing start of a solid chunk"));
            }
            let stored = range(at + 4, packed, payload.end)?;
            gap(opening, payload, last_codec, cursor, at)?;
            if payload.read(opening, range(at, 4, payload.end)?)? != b"zlb\x1a" {
                return Err(bad("missing chunk marker"));
            }
            let mut part = method.part(opening, payload, stored)?;
            part.end = end;
            part.exact_end = true;
            parts.push(part);
            previous = Some(at);
            cursor = stored.end();
            last_codec = method;
        }
        let ticks = wide(row, 56);
        let modified =
            (flags & 4 != 0 && ticks != 0).then(|| (ticks / 10_000_000) as i64 - 11_644_473_600);
        locations.push(Location {
            part: parts.len() - 1,
            packed,
            offset,
            size,
            modified,
            digest: Recorded::from_bytes(Algorithm::Sha1, &row[36..56]).expect("fixed SHA-1 field"),
            used: false,
        });
    }
    gap(opening, payload, last_codec, cursor, payload.end)?;
    if parts
        .iter()
        .any(|p| p.is_stored() && p.window.length != p.end)
    {
        return Err(bad("incorrect stored size"));
    }
    let mut items = Vec::new();
    for (mut item, index) in files {
        poll(opening)?;
        let location = &mut locations[index as usize];
        let part = &parts[location.part];
        location.used = true;
        item.size = location.size;
        item.packed = (!part.solid).then_some(location.packed);
        item.modified = location.modified;
        item.codec = Some(part.codec());
        item.check = Some(Check::Digest(location.digest.clone()));
        item.body = Body::Range {
            part: location.part,
            offset: location.offset,
        };
        item.facts.push(("File location", (index + 1).to_string()));
        items.push(item);
    }
    if locations.iter().any(|l| !l.used) {
        return Err(unsupported("unreferenced data"));
    }
    Ok(items)
}
