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

fn is_size(sector: u64) -> bool {
    matches!(sector, 512 | 2048 | 4096)
}

/// Whether a map starts in the second block.
pub(super) fn is_present(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
) -> Result<bool, ArchiveError> {
    let sector = be16(head, 2);
    Ok(head.starts_with(b"ER")
        && is_size(sector)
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
    // `is_present` had these bytes from another read, and the file can change since.
    if !is_size(sector) {
        return Err(bad("invalid Apple block size"));
    }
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

#[cfg(test)]
mod tests {
    use super::super::look;
    use super::*;
    use crate::archive::source::{HostFile, ReadMeter};
    use crate::archive::{ArchiveLimits, CancellationToken};

    #[test]
    fn a_first_block_without_a_block_size_is_refused() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/disk/apple.img");
        for (size, hybrid) in [(0, true), (0, false), (3, true)] {
            let source = std::sync::Arc::new(HostFile::open_selected(&path).unwrap());
            let (limits, cancel) = (ArchiveLimits::default(), CancellationToken::new());
            let result = look(
                source,
                &ReadMeter::default(),
                &limits,
                &cancel,
                |ix, whole| {
                    let mut head = ix.read(whole.part(0, 512)?)?;
                    assert!(is_present(ix, whole, &head)?);
                    head[2..4].copy_from_slice(&u16::to_be_bytes(size));
                    read(ix, whole, &head, hybrid).map(|()| true)
                },
            );
            assert_eq!(result, Err(bad("invalid Apple block size")));
        }
    }
}
