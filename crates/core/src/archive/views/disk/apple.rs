//! Big-endian Apple Partition Map with a driver descriptor at block zero.
//! The table describes itself. Apple_Free ranges are checked but never exported.
use super::super::index::Ranges;
use super::{ArchiveError, Index, Partition, Span, bad, be16, be32, blocks};

fn name(bytes: &[u8]) -> Result<&str, ArchiveError> {
    let bytes = bytes.split(|&v| v == 0).next().unwrap_or_default();
    if !bytes.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads ASCII Apple partition names and types.".into(),
        ));
    }
    Ok(std::str::from_utf8(bytes).expect("ASCII"))
}

/// Whether a map starts in the second block.
pub(super) fn is_present(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
) -> Result<bool, ArchiveError> {
    let sector = be16(head, 2);
    Ok(head.starts_with(b"ER")
        && matches!(sector, 512 | 2048 | 4096)
        && image.len > 2 * sector
        && ix.read(image.part(sector, 2)?)? == b"PM")
}

/// The first block of a `hybrid` image is a program for a PC, too. Only its
/// first four bytes are for this map.
pub(super) fn read(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
    hybrid: bool,
) -> Result<(), ArchiveError> {
    let sector = be16(head, 2);
    if !hybrid && be32(head, 4) * sector != image.len {
        return Err(bad("Apple disk block count does not match the image"));
    }
    if !hybrid && be16(head, 16) != 0 {
        return Err(ArchiveError::Unsupported(
            "Apple driver descriptors are not supported.".into(),
        ));
    }
    let first = ix.read(image.part(sector, 512)?)?;
    let count = be32(&first, 4);
    if count == 0 || count >= image.len / sector {
        return Err(bad("Apple partition map count outside the disk"));
    }
    ix.fact("Sector size", sector.to_string());
    let mut seen = Ranges::default();
    for number in 1..=count {
        let record = ix.read(image.part(number * sector, 512)?)?;
        if !record.starts_with(b"PM") {
            return Err(bad("invalid Apple map signature"));
        }
        if be32(&record, 4) != count {
            return Err(bad("Apple map entry count mismatch"));
        }
        let start = be32(&record, 8);
        let size = be32(&record, 12);
        let span = blocks(image, start, size, sector)?;
        seen.add(span)?;
        ix.retain(64)?;
        let kind = name(&record[48..80])?;
        if number == 1 {
            if kind != "Apple_partition_map" || start != 1 || size < count {
                return Err(bad(
                    "the first record does not cover the Apple partition map",
                ));
            }
            continue;
        }
        if kind.is_empty() || kind == "Apple_partition_map" {
            return Err(bad("invalid Apple partition type"));
        }
        if be32(&record, 80) + be32(&record, 84) > size {
            return Err(bad("Apple data area exceeds its partition"));
        }
        if kind != "Apple_Free" {
            let label = name(&record[16..48])?;
            Partition {
                number,
                label,
                original: label.as_bytes(),
                span,
                kind: kind.into(),
                sector,
                missing: None,
            }
            .publish(ix, vec![])?;
        }
    }
    Ok(())
}
