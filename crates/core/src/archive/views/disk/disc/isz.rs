//! UltraISO compressed images (ISZ version 1). A little-endian header
//! gives the sector size and count, the chunk size and a table of chunk
//! pointers, each `ptr_len` bytes and masked with the complement of
//! "IsZ!". A pointer's top two bits give the chunk type (zeros, stored,
//! zlib or bzip2) and the rest its stored length; chunks follow each
//! other from the data offset. The image is listed as one ISO file.
mod segments;
use super::super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::super::Block;
use crate::archive::{ArchiveError, FormatDetail};
pub(super) use segments::open_set;

const SIGNATURE: &[u8; 4] = b"IsZ!";
/// The largest chunk the shared block reader decodes.
const MAX_CHUNK: u64 = 1 << 20;

pub(in crate::archive::views) fn recognizes(prefix: &[u8]) -> bool {
    prefix.len() >= 48 && prefix.starts_with(SIGNATURE) && matches!(prefix[4], 48 | 64)
}

pub(in super::super) fn segmented(header: &[u8]) -> bool {
    if !recognizes(header) {
        return false;
    }
    le64(header, 17) != 0 || le32(header, 39) != 0 || header[34] != 0
}

struct Header {
    header_size: u64,
    total: u64,
    size: u64,
    count: u64,
    chunk: u64,
    width: u64,
    data: u64,
    table: u64,
}

fn header(h: &[u8]) -> Result<Header, ArchiveError> {
    if !recognizes(h) || h[5] != 1 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads ISZ version 1 images.".into(),
        ));
    }
    let header_size = u64::from(h[4]);
    let sector = le16(h, 10);
    let total = le32(h, 12);
    if h[16] != 0 {
        return Err(ArchiveError::Unsupported(
            "Encrypted ISZ images are not supported.".into(),
        ));
    }
    if h[34] != 0 {
        return Err(ArchiveError::Unsupported(
            "Open the first segment of the ISZ image.".into(),
        ));
    }
    let count = le32(h, 25);
    let chunk = le32(h, 29);
    let width = u64::from(h[33]);
    let (table, data) = (le32(h, 35), le32(h, 43));
    if sector != 2048 {
        return Err(ArchiveError::Unsupported(format!(
            "ISZ images with {sector}-byte sectors are not supported."
        )));
    }
    let size = total
        .checked_mul(sector)
        .filter(|n| *n > 0)
        .ok_or_else(|| bad("invalid ISZ sector count"))?;
    if chunk == 0 || !chunk.is_multiple_of(sector) || chunk > MAX_CHUNK {
        return Err(bad("invalid ISZ chunk size"));
    }
    if count != size.div_ceil(chunk) || !(1..=4).contains(&width) || data < header_size {
        return Err(bad("invalid ISZ chunk table"));
    }
    if table != 0 && (table < header_size || table + width * count > data) {
        return Err(bad("ISZ chunk table overlaps the header or data"));
    }
    Ok(Header {
        header_size,
        total,
        size,
        count,
        chunk,
        width,
        data,
        table,
    })
}

pub(in crate::archive::views) fn read(ix: &mut Index<'_>, whole: Span) -> Result<(), ArchiveError> {
    let h = ix.read(whole.part(0, 48)?)?;
    let fields = header(&h)?;
    if segmented(&h) {
        return Err(ArchiveError::Unsupported(
            "Open the first ISZ segment from its own folder.".into(),
        ));
    }
    read_chunks(ix, whole, fields, &[])
}

fn read_chunks(
    ix: &mut Index<'_>,
    whole: Span,
    fields: Header,
    segments: &[segments::Part],
) -> Result<(), ArchiveError> {
    let Header {
        total,
        size,
        count,
        chunk,
        width,
        data,
        table,
        ..
    } = fields;
    let bits = width * 8 - 2;
    let pointers = if table == 0 {
        None
    } else {
        let mut bytes = ix.read(whole.table(table, count, width)?)?;
        for (i, b) in bytes.iter_mut().enumerate() {
            *b ^= !SIGNATURE[i % 4];
        }
        Some(bytes)
    };
    ix.retain(count.saturating_mul(size_of::<Piece>() as u64))?;
    let mut parts: Vec<Piece> = Vec::new();
    let mut boundaries = segments.iter().peekable();
    let mut at = data;
    let mut kinds = [false; 4];
    for i in 0..count {
        ix.check()?;
        let logical = chunk.min(size - i * chunk);
        let (kind, stored) = match &pointers {
            None => (1, logical),
            Some(bytes) => {
                let mut value = 0u64;
                for k in (0..width).rev() {
                    value = value << 8 | u64::from(bytes[(i * width + k) as usize]);
                }
                (value >> bits, value & ((1 << bits) - 1))
            }
        };
        let area = whole.part(at, stored)?;
        at += stored;
        while let Some(part) = boundaries.next_if(|part| part.past_chunk == i + 1) {
            if at != part.end || (part.carry != 0 && part.carry >= stored) {
                return Err(bad("ISZ segment table disagrees with the chunk data"));
            }
        }
        let piece = match kind {
            0 => Piece::Zero(logical),
            1 if stored == logical => Piece::Source(area),
            1 => return Err(bad("stored ISZ chunk with the wrong length")),
            2 => Piece::Packed(Block::new(area, logical, 0, logical)?),
            _ => Piece::Packed(Block::new(area, logical, 0, logical)?.isz_bzip2()?),
        };
        kinds[kind as usize] = true;
        // Neighbors of the same kind become one piece.
        match (parts.last_mut(), piece) {
            (Some(Piece::Zero(n)), Piece::Zero(more)) => *n += more,
            (Some(Piece::Source(span)), Piece::Source(next)) if span.end() == next.at => {
                span.len += next.len
            }
            (_, piece) => parts.push(piece),
        }
    }
    if !segments.is_empty() && (boundaries.next().is_some() || at != whole.len) {
        return Err(bad("inconsistent ISZ segment length"));
    }
    let codecs: Vec<_> = ["zero chunks", "stored", "zlib", "bzip2"]
        .iter()
        .zip(kinds)
        .filter_map(|(name, used)| used.then_some(*name))
        .collect();
    ix.fact("Disc format", "ISZ version 1");
    ix.fact("Logical bytes", size.to_string());
    ix.fact("Chunk size", chunk.to_string());
    ix.fact("Compression", codecs.join(", "));
    let id = ix.add(
        "Image.iso".into(),
        b"",
        data,
        parts,
        vec![
            FormatDetail::new("Sectors", total.to_string()),
            FormatDetail::new("Chunks", count.to_string()),
        ],
    )?;
    if kinds[3] {
        // The index names every compressed piece deflate.
        let row = ix.row_mut(id);
        row.container.codec = Some(
            if kinds[2] {
                "deflate and bzip2"
            } else {
                "bzip2"
            }
            .into(),
        );
    }
    Ok(())
}
