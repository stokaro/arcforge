//! Read stored Quake PAK files and WAD2/3 lumps, and the WAD files of Doom.
//! A type byte identifies a lump in its container. It does not imply a
//! rendered image or sound.
mod doom;

use super::index::{Index, Ranges, Span, bad, component, le32};
use crate::archive::registry::SignatureProbe;
use crate::archive::{ArchiveError, FormatDetail};

const PAK_ROW: usize = 64;

/// The container that these 12 bytes describe. A Git packfile can have the
/// same bytes as a PAK whose directory starts at 32 or 48 MiB.
pub(super) fn container(header: &[u8]) -> Option<&'static str> {
    let head = header.get(..12)?;
    match &head[..4] {
        b"PACK" if le32(head, 4) >= 12 && le32(head, 8).is_multiple_of(PAK_ROW as u64) => {
            Some("Quake PAK")
        }
        b"IWAD" | b"PWAD" if doom::recognizes(head) => Some("Doom WAD"),
        b"WAD2" => Some("Quake WAD2"),
        b"WAD3" => Some("GoldSrc WAD3"),
        _ => None,
    }
}

/// Git packfiles have the PAK magic and a big-endian version, 2 or 3.
fn git_version(header: &[u8]) -> bool {
    header.starts_with(b"PACK\0\0\0\x02") || header.starts_with(b"PACK\0\0\0\x03")
}

/// The container, if the header alone identifies it.
pub(super) fn label(header: &[u8]) -> Option<&'static str> {
    container(header).filter(|_| !git_version(header))
}

/// Tell a PAK from a Git packfile by the first row of the directory.
pub(super) fn directory_probe(header: &[u8]) -> Option<SignatureProbe> {
    container(header)?;
    (git_version(header) && le32(header, 8) != 0).then(|| SignatureProbe {
        offset: le32(header, 4),
        length: PAK_ROW,
        identify: |row| is_pak_row(row).then_some(super::QUAKE),
    })
}

// Compressed Git data can hold a short name by chance. Require the zero
// after the name and zeros in the rest of its field as well.
fn is_pak_row(row: &[u8]) -> bool {
    let Some((field, range)) = row.split_at_checked(56) else {
        return false;
    };
    name(field).is_ok_and(|text| {
        text.len() < field.len()
            && !text.iter().any(u8::is_ascii_control)
            && field[text.len()..].iter().all(|b| *b == 0)
    }) && le32(range, 0) >= 12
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
    if doom::recognizes(header) {
        return doom::read(index, file, header);
    }
    let pak = header.starts_with(b"PACK");
    let (a, b) = (le32(header, 4), le32(header, 8));
    let (start, count, width) = if pak {
        (a, b / PAK_ROW as u64, PAK_ROW as u64)
    } else {
        (b, a, 32)
    };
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
