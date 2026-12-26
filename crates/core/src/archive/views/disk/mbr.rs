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
    /// image.
    fn of_hybrid(slot: &[u8]) -> Option<Self> {
        let (first, count) = (le32(slot, 8), le32(slot, 12));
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

    fn publish(
        &self,
        ix: &mut Index<'_>,
        number: u64,
        span: Span,
        missing: Option<&'static str>,
    ) -> Result<(), ArchiveError> {
        Partition {
            number,
            span,
            kind: format!("0x{:02X}", self.kind),
            sector: ix.logical_sector().unwrap_or(512),
            label: "",
            original: b"",
            missing,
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
            slot.publish(ix, i as u64 + 1, span, None)?;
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
    let mut cut = 0;
    for (i, slot) in head[446..510].as_chunks::<16>().0.iter().enumerate() {
        let Some(slot) = Entry::of_hybrid(slot) else {
            continue;
        };
        let number = i as u64 + 1;
        let mut span = Span {
            at: slot.first * sector,
            len: slot.count * sector,
        };
        let behind = span.end().saturating_sub(image.len);
        if behind != 0 && padding(ix, image, span)? {
            span = image.part(span.at, span.len - behind)?;
            ix.warnings.push(format!(
                "Partition {number} goes on for {behind} bytes behind the end of the image. That is space that fills up a USB stick, and the disc is whole."
            ));
        }
        let missing = (span.end() > image.len).then_some(super::CUT);
        cut += u64::from(missing.is_some());
        slot.publish(ix, number, span, missing)?;
    }
    super::cut_partitions(ix, cut);
    Ok(())
}

/// Whether the part of a partition behind the end of the image is only what
/// fills up its last cylinder: the partition is the whole disc, and all that
/// the disc says it has is there.
fn padding(ix: &mut Index<'_>, image: Span, span: Span) -> Result<bool, ArchiveError> {
    /// The largest cylinder that a BIOS knows, of 255 heads and 63 sectors.
    const CYLINDER: u64 = 255 * 63 * 512;
    const DISC: u64 = 32 << 10;
    if span.at > DISC || span.end() - image.len >= CYLINDER || image.len < DISC + 2048 {
        return Ok(false);
    }
    let volume = ix.read(image.part(DISC, 2048)?)?;
    Ok(&volume[1..6] == b"CD001" && le32(&volume, 80) * 2048 <= image.len)
}

/// Whether there is a table with more than the entry that protects a GPT.
pub(super) fn is_present(head: &[u8], sectors: u64) -> bool {
    head.len() >= 512
        && head[510..512] == [0x55, 0xaa]
        && head[446..510]
            .as_chunks::<16>()
            .0
            .iter()
            .any(|slot| Entry::of_hybrid(slot).is_some_and(|slot| slot.first < sectors))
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
        data.publish(ix, number, span, None)?;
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
