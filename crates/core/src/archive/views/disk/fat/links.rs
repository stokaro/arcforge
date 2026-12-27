//! The allocation table of FAT and exFAT, and the chains of clusters in it.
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
    /// How many clusters there are.
    count: u64,
    /// Where the image ends, which can be before the volume does.
    end: u64,
    cache: Vec<u8>,
    start: u64,
    used: Ranges,
    /// The copies of the table are not the same.
    pub differ: bool,
}

/// Clusters in a row: the first one and their number.
pub(in crate::archive::views::disk) type Run = (u64, u64);

impl Links {
    pub fn new(
        ix: &mut Index<'_>,
        layout: Layout,
        data: Span,
        table: Span,
        mirror: Option<Span>,
        unit: u64,
        end: u64,
    ) -> Result<Self, ArchiveError> {
        let mut count = data.len / unit;
        let (bits, exfat, most) = match layout {
            Layout::Classic(bits) => (bits, false, 0x0fff_fff0 - 2),
            Layout::ExFat => (32, true, 0xffff_fff5),
        };
        let entries = table.len * 8 / u64::from(bits);
        if count == 0 || entries <= 2 || exfat && (count > most || count > entries - 2) {
            return Err(bad("wrong FAT length or cluster count"));
        }
        count = count.min(entries - 2).min(most);
        ix.retain(PAGE.min(table.len))?;
        Ok(Self {
            bits,
            exfat,
            data,
            table,
            mirror,
            unit,
            count,
            end,
            cache: Vec::new(),
            start: u64::MAX,
            used: Ranges::default(),
            differ: false,
        })
    }

    fn max(&self) -> u64 {
        if self.exfat {
            0xffff_ffff
        } else {
            (1u64 << self.bits.min(28)) - 1
        }
    }

    /// The first two entries, which belong to no cluster.
    pub fn reserved(&mut self, ix: &mut Index<'_>) -> Result<(u64, u64), ArchiveError> {
        Ok((self.link(ix, 0)?, self.link(ix, 1)?))
    }

    fn link(&mut self, ix: &mut Index<'_>, cluster: u64) -> Result<u64, ArchiveError> {
        let bit = cluster * u64::from(self.bits);
        let byte = bit / 8;
        let start = byte / PAGE * PAGE;
        if start != self.start {
            let len = PAGE.min(self.table.len - start);
            let page = self.table.part(start, len)?;
            if page.end() > self.end {
                return Err(bad(
                    "the image ends before its entries of the allocation table",
                ));
            }
            self.cache = ix.read(page)?;
            self.start = start;
            if let Some(other) = self.mirror
                && !self.differ
                && other.end() <= self.end
            {
                let mirror = ix.read(other.part(start, len)?)?;
                if self.cache != mirror {
                    // Ignore sector padding, the last unused half-byte of
                    // a FAT12 pair and the four reserved bits of FAT32.
                    let width = u64::from(self.bits);
                    let count = (self.count + 2 - start * 8 / width).min(len * 8 / width);
                    self.differ = (0..count).any(|i| {
                        self.value(&self.cache, i * width) != self.value(&mirror, i * width)
                    });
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

    /// Whether the volume has a cluster with this number.
    pub fn has(&self, id: u64) -> bool {
        id >= 2 && id - 2 < self.count
    }

    fn check(&self, id: u64) -> Result<(), ArchiveError> {
        if !self.has(id) {
            return Err(bad("its chain of clusters is broken"));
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
        let count = len.div_ceil(self.unit);
        self.data.table((first - 2) * self.unit, count, self.unit)?;
        ix.retain(128)?;
        self.used.add(Span {
            at: first,
            len: count,
        })?;
        Ok(self.spans(&[(first, count)], Some(len)))
    }

    /// Follow the chain of clusters from `first` to its end, or as far as the
    /// `need` clusters of a file. `runs` gets the part before an error, too.
    pub fn follow(
        &mut self,
        ix: &mut Index<'_>,
        first: u64,
        need: Option<u64>,
        runs: &mut Vec<Run>,
    ) -> Result<(), ArchiveError> {
        let mut own = Ranges::default();
        let (mut start, mut cursor, mut seen) = (first, first, 1);
        self.check(first)?;
        loop {
            ix.check()?;
            let next = if need == Some(seen) {
                Ok(None)
            } else {
                self.next(ix, cursor)
            };
            if matches!(next, Ok(Some(link)) if link == cursor + 1) {
                cursor += 1;
                seen += 1;
                continue;
            }
            let run = (start, cursor - start + 1);
            own.add(Span {
                at: run.0,
                len: run.1,
            })
            .map_err(|_| bad("its chain of clusters leads back"))?;
            ix.retain(128)?;
            runs.push(run);
            let Some(link) = next? else {
                return match need {
                    Some(need) if seen < need => Err(bad(
                        "the allocation table has fewer clusters for it than its size needs",
                    )),
                    _ => Ok(()),
                };
            };
            (start, cursor) = (link, link);
            seen += 1;
        }
    }

    /// The cluster after `cursor`, or `None` when the chain ends there.
    fn next(&mut self, ix: &mut Index<'_>, cursor: u64) -> Result<Option<u64>, ArchiveError> {
        let link = self.link(ix, cursor)?;
        let end = if self.exfat {
            link == self.max()
        } else {
            link >= self.max() - 7
        };
        if end {
            return Ok(None);
        }
        self.check(link)?;
        Ok(Some(link))
    }

    /// Where the data of `runs` is, cut to `size`.
    pub fn spans(&self, runs: &[Run], size: Option<u64>) -> Vec<Span> {
        let mut left = size.unwrap_or(u64::MAX);
        runs.iter()
            .map(|&(first, count)| {
                let len = (count * self.unit).min(left);
                left -= len;
                Span {
                    at: self.data.at + (first - 2) * self.unit,
                    len,
                }
            })
            .collect()
    }

    /// The data of one item of exFAT. Its chain has to have the length of the
    /// file, and no cluster is used twice.
    pub fn chain(
        &mut self,
        ix: &mut Index<'_>,
        first: u64,
        size: Option<u64>,
    ) -> Result<Vec<Span>, ArchiveError> {
        if size == Some(0) {
            if first != 0 {
                return Err(bad("allocated cluster on an empty exFAT file"));
            }
            return Ok(vec![]);
        }
        let mut runs = Vec::new();
        let need = size.map(|n| n.div_ceil(self.unit));
        self.follow(ix, first, need, &mut runs)?;
        if let Some(&(first, count)) = runs.last()
            && need.is_some()
            && self.next(ix, first + count - 1)?.is_some()
        {
            return Err(bad("exFAT chain longer than file"));
        }
        for &(at, len) in &runs {
            self.used.add(Span { at, len })?;
        }
        Ok(self.spans(&runs, size))
    }
}
