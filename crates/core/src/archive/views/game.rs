//! Read stored Quake PAK files and WAD2/3 lumps. A type byte identifies
//! a lump in its container. It does not imply a rendered image or sound.
use super::index::{Index, Ranges, Span, bad, component, le32};
use crate::archive::{ArchiveError, FormatDetail};

pub(super) fn label(header: &[u8]) -> Option<&'static str> {
    let head = header.get(..12)?;
    match &head[..4] {
        // Git packfiles have the same magic and a big-endian version.
        b"PACK"
            if !matches!(&head[4..8], [0, 0, 0, 2 | 3])
                && le32(head, 4) >= 12
                && le32(head, 8).is_multiple_of(64) =>
        {
            Some("Quake PAK")
        }
        b"WAD2" => Some("Quake WAD2"),
        b"WAD3" => Some("GoldSrc WAD3"),
        _ => None,
    }
}

fn name(field: &[u8]) -> Result<&[u8], ArchiveError> {
    let bytes = field.split(|b| *b == 0).next().unwrap_or_default();
    if bytes.is_empty()
        || bytes.contains(&b'\\')
        || bytes.contains(&b':')
        || bytes
            .split(|b| *b == b'/')
            .any(|p| matches!(p, b"" | b"." | b".."))
    {
        return Err(bad("invalid resource path"));
    }
    Ok(bytes)
}

pub(super) fn read(
    index: &mut Index<'_>,
    file: Span,
    header: &[u8],
    format: &'static str,
) -> Result<(), ArchiveError> {
    let pak = header.starts_with(b"PACK");
    let (a, b) = (le32(header, 4), le32(header, 8));
    let (start, count, width) = if pak { (a, b / 64, 64) } else { (b, a, 32) };
    index.check_count(count)?;
    let table = file.table(start, count, width)?;
    let mut ranges = Ranges::default();
    ranges.add(file.part(0, 12)?)?;
    ranges.add(table)?;
    index.fact("Container", format);
    // Keep only a small batch of directory rows in memory alongside the
    // entry index. Account for the range map as it grows.
    let mut pos = 0;
    while pos < count {
        let n = (count - pos).min(128);
        let rows = index.read(table.table(pos * width, n, width)?)?;
        for row in rows.chunks_exact(width as usize) {
            index.check()?;
            let (raw, path, data, details) = if pak {
                let raw = name(&row[..56])?;
                let path = raw
                    .split(|b| *b == b'/')
                    .map(component)
                    .collect::<Vec<_>>()
                    .join("/");
                (
                    raw,
                    path,
                    file.part(le32(row, 56), le32(row, 60))?,
                    Vec::new(),
                )
            } else {
                if row[13] != 0 {
                    return Err(ArchiveError::Unsupported("Compressed WAD lumps.".into()));
                }
                if le32(row, 4) != le32(row, 8) {
                    return Err(bad("inconsistent stored WAD lump length"));
                }
                let raw = name(&row[16..])?;
                if raw.contains(&b'/') {
                    return Err(bad("invalid WAD lump name"));
                }
                let path = format!("{}.{:02x}.lmp", component(raw), row[12]);
                let kind = FormatDetail::new("Lump type", format!("0x{:02X}", row[12]));
                (
                    raw,
                    path,
                    file.part(le32(row, 0), le32(row, 4))?,
                    vec![kind],
                )
            };
            index.retain(64)?;
            ranges.add(data)?;
            index.raw(path, raw, data, details)?;
        }
        pos += n;
    }
    Ok(())
}
