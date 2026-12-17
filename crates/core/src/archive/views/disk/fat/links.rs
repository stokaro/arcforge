//! FAT12 stores two entries in three bytes. A 6 KiB window never
//! splits a pair and also covers whole FAT16 and FAT32 entries.
use super::super::super::index::Ranges;
use super::{ArchiveError, Index, Span, bad, le16, le32};

const PAGE: u64 = 6144;

pub(in crate::archive::views::disk) enum Layout {
    Classic(u32),
    ExFat,
}
pub(in crate::archive::views::disk) struct Links {
    bits: u32,
    exfat: bool,
    data: Span,
    table: Span,
    mirror: Option<Span>,
    unit: u64,
    cache: Vec<u8>,
    start: u64,
    used: Ranges,
}

impl Links {
    pub fn new(
        ix: &mut Index<'_>,
        layout: Layout,
        data: Span,
        table: Span,
        mirror: Option<Span>,
        unit: u64,
    ) -> Result<Self, ArchiveError> {
        let count = data.len / unit;
        let (bits, exfat, max_count) = match layout {
            Layout::Classic(bits) => (bits, false, 0x0fff_fff0 - 2),
            Layout::ExFat => (32, true, 0xffff_fff5),
        };
        if count == 0 || count > max_count || (count + 2) * u64::from(bits) > table.len * 8 {
            return Err(bad("wrong FAT length or cluster count"));
        }
        ix.retain(PAGE.min(table.len))?;
        Ok(Self {
            bits,
            exfat,
            data,
            table,
            mirror,
            unit,
            cache: Vec::new(),
            start: u64::MAX,
            used: Ranges::default(),
        })
    }

    fn max(&self) -> u64 {
        if self.exfat {
            0xffff_ffff
        } else {
            (1u64 << self.bits.min(28)) - 1
        }
    }

    pub fn reserved(&mut self, ix: &mut Index<'_>, media: u8) -> Result<(), ArchiveError> {
        let mask = self.max();
        if self.link(ix, 0)? != ((mask & !255) | u64::from(media)) || self.link(ix, 1)? != mask {
            return Err(bad("invalid reserved or dirty FAT entries"));
        }
        Ok(())
    }

    fn link(&mut self, ix: &mut Index<'_>, cluster: u64) -> Result<u64, ArchiveError> {
        let bit = cluster * u64::from(self.bits);
        let byte = bit / 8;
        let start = byte / PAGE * PAGE;
        if start != self.start {
            let len = PAGE.min(self.table.len - start);
            self.cache = ix.read(self.table.part(start, len)?)?;
            self.start = start;
            if let Some(other) = self.mirror {
                let mirror = ix.read(other.part(start, len)?)?;
                if self.cache != mirror {
                    // Ignore sector padding, the last unused half-byte of
                    // a FAT12 pair and the four reserved bits of FAT32.
                    let width = u64::from(self.bits);
                    let count =
                        (self.data.len / self.unit + 2 - start * 8 / width).min(len * 8 / width);
                    if (0..count).any(|i| {
                        self.value(&self.cache, i * width) != self.value(&mirror, i * width)
                    }) {
                        return Err(bad("FAT copies disagree"));
                    }
                }
            }
        }
        Ok(self.value(&self.cache, bit - start * 8))
    }
    fn value(&self, bytes: &[u8], bit: u64) -> u64 {
        let offset = (bit / 8) as usize;
        let n = if self.bits == 32 {
            le32(bytes, offset)
        } else {
            le16(bytes, offset) >> (bit % 8)
        };
        n & self.max()
    }

    fn check(&self, id: u64) -> Result<(), ArchiveError> {
        let reserved = if self.exfat {
            0xffff_fff7
        } else {
            self.max() - 15
        };
        if id < 2 || id >= reserved || id - 2 >= self.data.len / self.unit {
            return Err(bad("invalid FAT cluster number"));
        }
        Ok(())
    }

    /// With NoFatChain the allocation bitmap alone covers the run.
    pub fn contiguous(
        &mut self,
        ix: &mut Index<'_>,
        first: u64,
        len: u64,
    ) -> Result<Vec<Span>, ArchiveError> {
        self.check(first)?;
        let mut run =
            self.data
                .table((first - 2) * self.unit, len.div_ceil(self.unit), self.unit)?;
        ix.retain(128)?;
        self.used.add(run)?;
        run.len = len;
        Ok(vec![run])
    }

    /// Keep one extent for a consecutive run. Each jump closes a run
    /// and checks it against every earlier file, directory and run.
    pub fn chain(
        &mut self,
        ix: &mut Index<'_>,
        first: u64,
        size: Option<u64>,
    ) -> Result<Vec<Span>, ArchiveError> {
        if size == Some(0) {
            if first != 0 {
                return Err(bad("allocated cluster on an empty FAT file"));
            }
            return Ok(vec![]);
        }
        let mut spans = Vec::new();
        let mut cursor = first;
        let mut seen = 0;
        let mut start = first;
        loop {
            ix.check()?;
            self.check(cursor)?;
            let link = self.link(ix, cursor)?;
            let last = if self.exfat {
                link == self.max()
            } else {
                link >= self.max() - 7
            };
            if !last && (start..=cursor).contains(&link) {
                return Err(bad("overlapping or repeated FAT clusters"));
            }
            seen += 1;
            if let Some(n) = size {
                let need = n.div_ceil(self.unit);
                if last && seen < need {
                    return Err(bad("short FAT cluster chain"));
                }
                if !last && seen >= need {
                    return Err(bad("FAT chain longer than file"));
                }
            }
            if last || link != cursor + 1 {
                let mut span =
                    self.data
                        .table((start - 2) * self.unit, cursor - start + 1, self.unit)?;
                self.used.add(span)?;
                ix.retain(128)?;
                if last
                    && let Some(n) = size
                    && !n.is_multiple_of(self.unit)
                {
                    span.len -= self.unit - n % self.unit;
                }
                spans.push(span);
                start = link;
            }
            if last {
                return Ok(spans);
            }
            cursor = link;
        }
    }
}
