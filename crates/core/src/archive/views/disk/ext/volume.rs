//! The superblock, the group table and the inodes. A damaged group takes
//! only its own inodes along.
use super::super::claims::{Claims, SYSTEM};
use super::features as flag;
use super::{ArchiveError, Index, Span, bad, check, le16, le32};

/// What is read at a time from an inode table: files that were made together
/// have neighboring inodes.
const WINDOW: u64 = 8192;
const WINDOWS: usize = 32;

pub(super) struct Volume {
    /// The part of the volume that the image has.
    image: Span,
    /// Its blocks, as the superblock counts them.
    blocks: u64,
    pub block: u64,
    pub inodes: u64,
    ipg: u64,
    inode_size: u64,
    /// The first inode that is not reserved.
    pub first_inode: u64,
    groups: Vec<Result<Span, &'static str>>,
    pub seed: Option<u32>,
    pub compatible: u64,
    pub incompatible: u64,
    pub read_only: u64,
    pub claims: Claims,
    /// Parts of inode tables, by their offset in the image.
    windows: Vec<(u64, Vec<u8>)>,
    oldest: usize,
}

fn has_superblock(group: u64, compatible: u64, read_only: u64, s: &[u8]) -> bool {
    if group == 0 {
        return true;
    }
    if compatible & flag::SPARSE_SUPER2 != 0 {
        return [588, 592].into_iter().any(|at| le32(s, at) == group);
    }
    read_only & 1 == 0
        || group == 1
        || [3, 5, 7].into_iter().any(|base| {
            let mut n = group;
            while n > 1 && n.is_multiple_of(base) {
                n /= base
            }
            n == 1
        })
}

impl Volume {
    pub fn read(ix: &mut Index<'_>, image: Span, s: &[u8]) -> Result<Self, ArchiveError> {
        let revision = le32(s, 76);
        if revision > 1 {
            return Err(ArchiveError::Unsupported(format!(
                "This ext volume has revision {revision}. ArcForge reads revisions 0 and 1."
            )));
        }
        // Revision 0 has no feature flags, and its sizes are fixed.
        let dynamic = revision == 1;
        let of = |at| if dynamic { le32(s, at) } else { 0 };
        let (compatible, incompatible, read_only) = (of(92), of(96), of(100));
        flag::require_known(incompatible)?;
        let seed = check::seed(s, incompatible, read_only)?;
        let block = 1024u64 << le32(s, 24).min(6);
        let first = le32(s, 20);
        let wide = incompatible & flag::WIDE != 0;
        let blocks = le32(s, 4) | if wide { le32(s, 336) << 32 } else { 0 };
        let ratio = if read_only & flag::BIGALLOC != 0 {
            1u64.checked_shl(le32(s, 28).saturating_sub(le32(s, 24)) as u32)
                .filter(|ratio| *ratio <= (1 << 30) / block)
                .ok_or_else(|| bad("the superblock has a wrong cluster size"))?
        } else {
            1
        };
        let bpg = le32(s, 32);
        let ipg = le32(s, 40);
        let inode_size = if dynamic { le16(s, 88) } else { 128 };
        if first > u64::from(block == 1024)
            || blocks <= first
            || bpg == 0
            || ipg == 0
            || bpg > 8 * block * ratio
            || ipg > 8 * block
            || !inode_size.is_power_of_two()
            || !(128..=block).contains(&inode_size)
        {
            return Err(bad("the ext superblock has wrong sizes"));
        }
        let count = (blocks - first).div_ceil(bpg);
        if le32(s, 0) != count.saturating_mul(ipg) {
            return Err(bad("wrong number of ext inode groups"));
        }
        let size = if wide { le16(s, 254) } else { 32 };
        if !size.is_power_of_two() || size > block || wide && size < 64 {
            return Err(bad("wrong size of the ext group descriptors"));
        }
        let length = blocks
            .checked_mul(block)
            .ok_or_else(|| bad("the ext volume is too long"))?;
        if length > image.len {
            ix.damaged(format!(
                "The image ends after {} of the {length} bytes of its ext volume. Items that are past the end cannot be read.",
                image.len
            ));
        }
        let mut volume = Self {
            image: image.part(0, length.min(image.len))?,
            blocks,
            block,
            inodes: le32(s, 0),
            ipg,
            inode_size,
            first_inode: if dynamic { le32(s, 84).max(11) } else { 11 },
            groups: Vec::new(),
            seed,
            compatible,
            incompatible,
            read_only,
            claims: Claims::default(),
            windows: Vec::new(),
            oldest: 0,
        };
        volume.load_groups(ix, s, (first, bpg, size, count))?;
        Ok(volume)
    }

    /// Where the inodes of each group are. A group whose descriptor is wrong
    /// keeps the reason.
    fn load_groups(
        &mut self,
        ix: &mut Index<'_>,
        s: &[u8],
        (first, bpg, size, count): (u64, u64, u64, u64),
    ) -> Result<(), ArchiveError> {
        let per = self.block / size;
        let superblock = 1024 / self.block;
        let meta = if self.incompatible & flag::META_BG != 0 {
            le32(s, 260)
        } else {
            u64::MAX
        };
        self.claims.take(ix, superblock, 1, SYSTEM)?;
        let tables = (self.ipg * self.inode_size).div_ceil(self.block);
        for n in 0..count.div_ceil(per) {
            let at = if n < meta {
                superblock + 1 + n
            } else {
                // The first group of each run of groups has the descriptors
                // of the run, after its superblock if it has one.
                let group = n * per;
                let has = has_superblock(group, self.compatible, self.read_only, s);
                let at = first + group * bpg + u64::from(has);
                at + u64::from(group == 0 && superblock > first)
            };
            let Ok(place) = self.region(at, 1) else {
                break; // Past the end of a cut image: no inode is there.
            };
            self.claims.take(ix, at, 1, SYSTEM)?;
            let data = ix.read(place)?;
            let here = (count - n * per).min(per);
            ix.retain(here * size_of::<Result<Span, &str>>() as u64)?;
            for i in 0..here {
                let descriptor = &data[(i * size) as usize..][..size as usize];
                let group = self.group(ix, s, n * per + i, descriptor, tables)?;
                self.groups.push(group);
            }
        }
        Ok(())
    }

    fn group(
        &mut self,
        ix: &mut Index<'_>,
        s: &[u8],
        n: u64,
        b: &[u8],
        tables: u64,
    ) -> Result<Result<Span, &'static str>, ArchiveError> {
        if !check::descriptor(self.seed, self.read_only, s, n, b) {
            return Ok(Err("the checksum of its block group is wrong"));
        }
        let field = |at: usize| {
            le32(b, at)
                | if b.len() >= 64 {
                    le32(b, at + 32) << 32
                } else {
                    0
                }
        };
        for bitmap in [field(0), field(4)] {
            self.claims.take(ix, bitmap, 1, SYSTEM)?;
        }
        let start = field(8);
        let Ok(table) = self.region(start, tables) else {
            return Ok(Err(
                "the inode table of its block group is not in the image",
            ));
        };
        if start == 0 || !self.claims.take(ix, start, tables, SYSTEM)? {
            return Ok(Err(
                "the inode table of its block group is where other data is",
            ));
        }
        Ok(Ok(table))
    }

    fn region(&self, block: u64, count: u64) -> Result<Span, ArchiveError> {
        if block.checked_add(count).is_none_or(|end| end > self.blocks) {
            return Err(bad("a block number is out of range"));
        }
        self.image
            .part(block * self.block, count * self.block)
            .map_err(|_| bad("a part of it is past the end of the image"))
    }

    /// The image bytes of blocks. The claims note what `owner` shares with
    /// another item; without an owner nothing is claimed.
    pub fn blocks(
        &mut self,
        ix: &mut Index<'_>,
        start: u64,
        count: u64,
        owner: Option<u64>,
    ) -> Result<Span, ArchiveError> {
        if start == 0 {
            return Err(bad("it points to the first block of the volume"));
        }
        let area = self.region(start, count)?;
        if let Some(owner) = owner {
            self.claims.take(ix, start, count, owner)?;
        }
        Ok(area)
    }

    /// The bytes of an inode and their place in the image.
    pub fn inode(&mut self, ix: &mut Index<'_>, id: u64) -> Result<(u64, Vec<u8>), ArchiveError> {
        if id == 0 || id > self.inodes {
            return Err(bad(&format!("the volume has no inode {id}")));
        }
        let table = match self.groups.get(((id - 1) / self.ipg) as usize) {
            Some(Ok(table)) => *table,
            Some(Err(reason)) => return Err(bad(reason)),
            None => return Err(bad("its inode is past the end of the image")),
        };
        let place = table.part((id - 1) % self.ipg * self.inode_size, self.inode_size)?;
        if self.inode_size >= WINDOW {
            return Ok((place.at, ix.read(place)?));
        }
        let within = place.at - self.image.at;
        let start = within / WINDOW * WINDOW;
        let from = (within - start) as usize;
        let to = from + self.inode_size as usize;
        if let Some((_, bytes)) = self.windows.iter().find(|(at, _)| *at == start) {
            return Ok((place.at, bytes[from..to].to_vec()));
        }
        let len = WINDOW.min(self.image.len - start);
        let bytes = ix.read(self.image.part(start, len)?)?;
        let inode = bytes[from..to].to_vec();
        if self.windows.len() < WINDOWS {
            ix.retain(len)?;
            self.windows.push((start, bytes));
        } else {
            self.windows[self.oldest] = (start, bytes);
            self.oldest = (self.oldest + 1) % WINDOWS;
        }
        Ok((place.at, inode))
    }
}

impl Volume {
    /// Whether two files may have the same blocks.
    pub fn shares_blocks(&self) -> bool {
        self.read_only & flag::SHARED_BLOCKS != 0
    }
}
