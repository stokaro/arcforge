//! All positions stay relative to the selected volume. Consume allocation
//! bits once, including the backup superblocks and group tables.
use super::{ArchiveError, Index, Span, bad, check, le16, le32};

pub(super) struct Volume {
    image: Span,
    first: u64,
    pub block: u64,
    bpg: u64,
    ipg: u64,
    inode_size: u64,
    groups: Vec<Group>,
    pub seed: Option<u32>,
    pub extents: bool,
    pub journal: bool,
    pub resize: bool,
}

struct Group {
    table: Span,
    inodes: Vec<u8>,
    blocks: Vec<u8>,
}

fn has_backup(n: u64, sparse: bool) -> bool {
    !sparse
        || n <= 1
        || [3, 5, 7].into_iter().any(|base| {
            let mut v = n;
            while v > 1 && v.is_multiple_of(base) {
                v /= base
            }
            v == 1
        })
}

fn remove(map: &mut [u8], bit: u64) -> bool {
    let Some(byte) = map.get_mut((bit / 8) as usize) else {
        return false;
    };
    let mask = 1 << (bit % 8);
    let used = (*byte & mask) != 0;
    *byte &= !mask;
    used
}

impl Volume {
    pub fn read(ix: &mut Index<'_>, image: Span, s: &[u8]) -> Result<Self, ArchiveError> {
        let seed = check::seed(s)?;
        let compat = le32(s, 92);
        let incompat = le32(s, 96);
        let ro = le32(s, 100);
        if le16(s, 58) != 1 || incompat & 4 != 0 || le32(s, 232) != 0 {
            return Err(ArchiveError::Unsupported(
                "The ext volume needs recovery. ArcForge does not replay a journal.".into(),
            ));
        }
        let journal = compat & 4 != 0;
        if incompat & 0x1_0000 != 0 {
            return Err(ArchiveError::Unsupported(
                "Encrypted ext4 directories are unsupported.".into(),
            ));
        }
        if compat & !0x3c != 0
            || incompat & !0x22c2 != 0
            || ro & !0x46b != 0
            || incompat & 2 == 0
            || le32(s, 72) != 0
            || le32(s, 76) != 1
            || le32(s, 84) != 11
            || journal && (le32(s, 224) != 8 || le32(s, 228) != 0)
        {
            return Err(ArchiveError::Unsupported(
                "The ext volume has unsupported features or an external journal.".into(),
            ));
        }
        let shift = le32(s, 24);
        if shift > 2 || le32(s, 28) != shift {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads ext blocks from 1 to 4 KiB without bigalloc.".into(),
            ));
        }
        let block = 1024u64 << shift;
        let first = le32(s, 20);
        let wide = incompat & 0x80 != 0;
        let blocks = le32(s, 4) | if wide { le32(s, 336) << 32 } else { 0 };
        let bpg = le32(s, 32);
        let ipg = le32(s, 40);
        let inode_size = le16(s, 88);
        if first != u64::from(block == 1024)
            || blocks <= first
            || bpg == 0
            || ipg == 0
            || bpg > 8 * block
            || ipg > 8 * block
            || !bpg.is_multiple_of(8)
            || !ipg.is_multiple_of(8)
            || le32(s, 36) != bpg
            || !inode_size.is_power_of_two()
            || !(128..=block).contains(&inode_size)
            || !(ipg * inode_size).is_multiple_of(block)
        {
            return Err(bad("invalid ext group geometry"));
        }
        let image = image.table(0, blocks, block)?;
        let count = (blocks - first).div_ceil(bpg);
        if le32(s, 0) == 0 || le32(s, 0).div_ceil(ipg) != count || !le32(s, 0).is_multiple_of(ipg) {
            return Err(bad("wrong number of ext inode groups"));
        }
        let size = if wide { le16(s, 254) } else { 32 };
        if !matches!((wide, size), (true, 64) | (false, 32)) {
            return Err(ArchiveError::Unsupported(
                "Unsupported ext group descriptor width.".into(),
            ));
        }
        let table = image.table((first + 1) * block, count, size)?;
        let resize = compat & 16 != 0;
        let reserve = if resize { le16(s, 206) } else { 0 };
        let mut v = Self {
            image,
            first,
            block,
            bpg,
            ipg,
            inode_size,
            groups: vec![],
            seed,
            extents: incompat & 64 != 0,
            journal,
            resize,
        };
        let mut reserved = Vec::new();
        for n in 0..count {
            ix.retain(2 * size_of::<Group>() as u64 + 128)?;
            let g = ix.read(table.part(n * size, size)?)?;
            let group = v.load_group(ix, n, &g, &mut reserved)?;
            if has_backup(n, ro & 1 != 0) {
                let length = 1 + table.len.div_ceil(block) + reserve;
                if length > bpg {
                    return Err(bad("ext backup spans several groups"));
                }
                reserved.push(image.table((first + n * bpg) * block, length, block)?);
            }
            v.groups.push(group);
        }
        // A group with BLOCK_UNINIT has no bitmap to consume. A backup
        // superblock or group table can still live in it. Check all
        // reservations for overlap independently from allocation bits.
        reserved.sort_unstable_by_key(|s| s.at);
        let mut end = 0;
        for area in reserved {
            if area.at < end {
                return Err(bad("overlapping ext metadata"));
            }
            end = area.end();
            v.claim(ix, area.at / block, area.len / block, true)?;
        }
        Ok(v)
    }

    fn load_group(
        &self,
        ix: &mut Index<'_>,
        n: u64,
        g: &[u8],
        reserved: &mut Vec<Span>,
    ) -> Result<Group, ArchiveError> {
        if let Some(seed) = self.seed {
            check::descriptor(seed, n, g)?
        }
        let field = |offset| {
            le32(g, offset)
                | if g.len() == 64 {
                    le32(g, offset + 32) << 32
                } else {
                    0
                }
        };
        let blocks = self.region(field(0), 1)?;
        let inodes = self.region(field(4), 1)?;
        let table = self.region(field(8), self.ipg * self.inode_size / self.block)?;
        reserved.extend([blocks, inodes, table]);
        let flags = le16(g, 18);
        if flags & !7 != 0 || (flags & 3 != 0 && (self.seed.is_none() || n == 0)) {
            return Err(bad("invalid ext group flags"));
        }
        let mut bitmap = |area: Span, inode: bool| -> Result<Vec<u8>, ArchiveError> {
            if flags & if inode { 1 } else { 2 } != 0 {
                return Ok(vec![]);
            }
            let len = (if inode { self.ipg } else { self.bpg }) / 8;
            let data = ix.read(area.part(0, len)?)?;
            if let Some(seed) = self.seed {
                check::bitmap(seed, g, &data, inode)?
            }
            ix.retain(len)?;
            Ok(data)
        };
        Ok(Group {
            table,
            inodes: bitmap(inodes, true)?,
            blocks: bitmap(blocks, false)?,
        })
    }

    fn region(&self, block: u64, count: u64) -> Result<Span, ArchiveError> {
        let at = block
            .checked_mul(self.block)
            .ok_or_else(|| bad("ext block offset overflow"))?;
        self.image.table(at, count, self.block)
    }

    pub fn claim_blocks(
        &mut self,
        ix: &Index<'_>,
        start: u64,
        count: u64,
    ) -> Result<Span, ArchiveError> {
        self.claim(ix, start, count, false)
    }

    fn claim(
        &mut self,
        ix: &Index<'_>,
        start: u64,
        count: u64,
        metadata: bool,
    ) -> Result<Span, ArchiveError> {
        let area = self.region(start, count)?;
        let first = start
            .checked_sub(self.first)
            .ok_or_else(|| bad("reserved ext block"))?;
        for block in first..first + count {
            if block.is_multiple_of(4096) {
                ix.check()?
            }
            let group = &mut self.groups[(block / self.bpg) as usize];
            if metadata && group.blocks.is_empty() {
                continue;
            }
            if !remove(&mut group.blocks, block % self.bpg) {
                return Err(bad("unallocated or overlapping ext block"));
            }
        }
        Ok(area)
    }

    fn inode_slot(&mut self, id: u64) -> Result<(&mut Group, u64, Span), ArchiveError> {
        let no = id.checked_sub(1).ok_or_else(|| bad("zero ext inode"))?;
        let i = no % self.ipg;
        let g = self
            .groups
            .get_mut((no / self.ipg) as usize)
            .ok_or_else(|| bad("ext inode number out of range"))?;
        let area = g.table.part(i * self.inode_size, self.inode_size)?;
        Ok((g, i, area))
    }

    // EXT*_FT_UNKNOWN in a directory record leaves the child type to
    // its inode. The queued child still has to pass full validation.
    pub fn is_directory(&mut self, ix: &mut Index<'_>, id: u64) -> Result<bool, ArchiveError> {
        let (_, _, area) = self.inode_slot(id)?;
        let mode = ix.read(area.part(0, 2)?)?;
        Ok(le16(&mode, 0) & 0xf000 == 0x4000)
    }

    pub fn inode(
        &mut self,
        ix: &mut Index<'_>,
        id: u64,
    ) -> Result<(u64, Vec<u8>, Option<u32>), ArchiveError> {
        let (g, i, area) = self.inode_slot(id)?;
        if !remove(&mut g.inodes, i) {
            return Err(bad("unallocated or repeated ext inode (link or cycle)"));
        }
        let data = ix.read(area)?;
        let seed = self.seed.map(|s| check::inode(s, id, &data)).transpose()?;
        Ok((area.at, data, seed))
    }
}
