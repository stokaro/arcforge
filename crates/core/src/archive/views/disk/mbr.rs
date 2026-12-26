//! DOS partitions. A containing disk can supply its logical sector size.
//! The default for an unmarked disk is 512 bytes. An EBR's data is
//! relative to that record, its forward link to the extended partition.
use super::super::index::Ranges;
use super::{ArchiveError, Index, Partition, Span, bad, blocks, le32};

struct Entry {
    kind: u8,
    first: u64,
    count: u64,
}

impl Entry {
    /// A partition of a hybrid image, where the first one is often the whole
    /// image, and the last one can go on behind its end.
    fn of_hybrid(slot: &[u8], sectors: u64) -> Option<Self> {
        let (first, count) = (le32(slot, 8), le32(slot, 12));
        let count = count.min(sectors.checked_sub(first)?);
        (slot[4] != 0xee && count != 0).then_some(Self {
            kind: slot[4],
            first,
            count,
        })
    }

    fn parse(slot: &[u8]) -> Result<Option<Self>, ArchiveError> {
        if slot == [0; 16] {
            return Ok(None);
        }
        if !matches!(slot[0], 0 | 0x80) || slot[4] == 0 || slot[4] == 0xee {
            return Err(bad("ambiguous MBR partition record"));
        }
        let count = le32(slot, 12);
        if count == 0 {
            return Err(bad("zero-length MBR partition"));
        }
        Ok(Some(Self {
            kind: slot[4],
            first: le32(slot, 8),
            count,
        }))
    }

    fn extended(&self) -> bool {
        matches!(self.kind, 0x05 | 0x0f | 0x85)
    }

    fn publish(&self, ix: &mut Index<'_>, number: u64, span: Span) -> Result<(), ArchiveError> {
        Partition {
            number,
            span,
            kind: format!("0x{:02X}", self.kind),
            sector: ix.logical_sector().unwrap_or(512),
            label: "",
            original: b"",
            missing: None,
        }
        .publish(ix, vec![])
    }
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, head: &[u8]) -> Result<(), ArchiveError> {
    let sector = ix.logical_sector().unwrap_or(512);
    if !image.len.is_multiple_of(sector) {
        return Err(bad("incomplete MBR sector"));
    }
    if super::gpt::is_present(ix, image)? {
        ix.warnings.push(
            "The image has a GUID partition table, too, which can be older. Open As shows it."
                .into(),
        );
    }
    ix.fact("Sector size", sector.to_string());
    ix.fact("Disk signature", format!("{:08X}", le32(head, 440)));
    let mut primaries = Ranges::default();
    let mut extended = None;
    for (i, s) in head[446..510].as_chunks::<16>().0.iter().enumerate() {
        let Some(slot) = Entry::parse(s)? else {
            continue;
        };
        let span = blocks(image, slot.first, slot.count, sector)?;
        primaries.add(span)?;
        if slot.extended() {
            if extended.replace(span).is_some() {
                return Err(bad("multiple extended partitions"));
            }
        } else {
            slot.publish(ix, i as u64 + 1, span)?;
        }
    }
    if let Some(container) = extended {
        chain(ix, container)?;
    }
    Ok(())
}

/// The table of an image that a file system starts, such as an ISO image that
/// also starts from a USB stick.
pub(super) fn read_hybrid(
    ix: &mut Index<'_>,
    image: Span,
    head: &[u8],
) -> Result<(), ArchiveError> {
    let sector = ix.logical_sector().unwrap_or(512);
    ix.fact("Sector size", sector.to_string());
    ix.fact("Disk signature", format!("{:08X}", le32(head, 440)));
    for (i, slot) in head[446..510].as_chunks::<16>().0.iter().enumerate() {
        if let Some(slot) = Entry::of_hybrid(slot, image.len / sector) {
            let span = image.table(slot.first * sector, slot.count, sector)?;
            slot.publish(ix, i as u64 + 1, span)?;
        }
    }
    Ok(())
}

/// Whether there is a table with more than the entry that protects a GPT.
pub(super) fn is_present(head: &[u8], sectors: u64) -> bool {
    head.len() >= 512
        && head[510..512] == [0x55, 0xaa]
        && head[446..510]
            .as_chunks::<16>()
            .0
            .iter()
            .any(|slot| Entry::of_hybrid(slot, sectors).is_some())
}

fn chain(ix: &mut Index<'_>, container: Span) -> Result<(), ArchiveError> {
    let mut used = Ranges::default();
    let sector = ix.logical_sector().unwrap_or(512);
    let mut link = container;
    let mut number = 5;
    loop {
        ix.check_count(1)?;
        // Both the EBR sector and its data belong to this chain. A cycle,
        // or a link into an earlier file, fails before reading the sector.
        let record = link.part(0, sector)?;
        used.add(record)?;
        ix.retain(128)?;
        let bytes = ix.read(record)?;
        if bytes[510..512] != [0x55, 0xaa] {
            return Err(bad("missing extended partition signature"));
        }
        if bytes[478..510] != [0; 32] {
            return Err(bad("unexpected extra extended partition slots"));
        }
        let data = Entry::parse(&bytes[446..462])?.ok_or_else(|| bad("empty logical partition"))?;
        if data.extended() {
            return Err(bad("extended marker in a data slot"));
        }
        let span = blocks(link, data.first, data.count, sector)?;
        used.add(span)?;
        data.publish(ix, number, span)?;
        number += 1;
        let Some(next) = Entry::parse(&bytes[462..478])? else {
            return Ok(());
        };
        if !next.extended() {
            return Err(bad("expected an extended partition link"));
        }
        if next.first == 0 {
            return Err(bad("repeated extended partition record"));
        }
        link = blocks(container, next.first, next.count, sector)?;
    }
}
