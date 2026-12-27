//! The superblock and the inodes. Numbers of blocks and inodes have the number
//! of the allocation group in their high bits.
use super::super::claims::Claims;
use super::features as flag;
use super::{
    ArchiveError, FormatDetail, Index, Span, bad, be16, be32, be64, identify, is_sound, log,
};

/// What is read at a time around an inode: files that were made together have
/// neighboring inodes.
const WINDOW: u64 = 16384;
const WINDOWS: usize = 32;
/// A block has at most 128 inodes, and a group fewer than 2^31 blocks.
const WIDEST: u64 = 63;

pub(super) struct Volume {
    /// The part of the volume that the image has.
    image: Span,
    pub block: u64,
    /// The size of a block of names.
    pub folder_block: u64,
    /// The inode of the top folder.
    pub top: u64,
    blocks: u64,
    group_blocks: u64,
    groups: u64,
    /// How many bits of a number are for the block in its group, and for the
    /// inode in its block.
    group_bits: u64,
    inode_bits: u64,
    inode_size: u64,
    /// The volume has checksums.
    pub is_v5: bool,
    /// What every record of metadata repeats.
    pub uuid: [u8; 16],
    /// Folders have the types of their items.
    pub has_types: bool,
    /// Two files can have the same blocks.
    pub shares: bool,
    pub claims: Claims,
    /// Parts of the volume with inodes, by their offset in the image.
    windows: Vec<(u64, Vec<u8>)>,
    oldest: usize,
}

impl Volume {
    pub fn read(ix: &mut Index<'_>, image: Span) -> Result<Self, ArchiveError> {
        let first = ix.read(image.part(0, 512)?)?;
        if !identify(&first) {
            return Err(bad("missing superblock of XFS"));
        }
        let s = ix.read(image.part(0, be16(&first, 102))?)?;
        // It is another read of the same bytes.
        if s[..512] != first[..] {
            return Err(bad("the start of the volume changed while it was read"));
        }
        let version = be16(&s, 100) & 15;
        if !matches!(version, 4 | 5) {
            return Err(ArchiveError::Unsupported(format!(
                "This XFS volume has version {version}. ArcForge reads versions 4 and 5."
            )));
        }
        let is_v5 = version == 5;
        if is_v5 && !is_sound(&s, 224) {
            return Err(bad("the checksum of the superblock of XFS is wrong"));
        }
        if be16(&s, 100) & flag::FOLDERS_2 == 0 {
            return Err(ArchiveError::Unsupported(
                "This XFS volume has folders of version 1, which ArcForge does not read.".into(),
            ));
        }
        let (read_only, incompatible) = if is_v5 {
            (be32(&s, 212), be32(&s, 216))
        } else {
            (0, 0)
        };
        flag::require_known(incompatible)?;
        let more = if be16(&s, 100) & flag::MORE_BITS != 0 {
            be32(&s, 200)
        } else {
            0
        };
        let block = be32(&s, 4);
        let blocks = be64(&s, 8);
        let (group_blocks, groups) = (be32(&s, 84), be32(&s, 88));
        let inode_size = be16(&s, 104);
        let (group_bits, inode_bits) = (u64::from(s[124]), u64::from(s[123]));
        let folder_block = block.checked_shl(s[192].into()).unwrap_or(0);
        let length = blocks.checked_mul(block);
        if !(512..=65536).contains(&block)
            || !matches!(inode_size, 256 | 512 | 1024 | 2048)
            || inode_size > block
            || block != inode_size << inode_bits.min(16)
            || !(1..32).contains(&group_bits)
            || group_blocks == 0
            || group_blocks > 1 << group_bits
            || groups == 0
            || blocks > group_blocks.saturating_mul(groups)
            || blocks <= group_blocks.saturating_mul(groups - 1)
            || !(block..=65536).contains(&folder_block)
            || group_bits + inode_bits + u64::from(64 - groups.leading_zeros()) > WIDEST
        {
            return Err(bad("the superblock of XFS has wrong sizes"));
        }
        let length = length.ok_or_else(|| bad("the XFS volume is too long"))?;
        if length > image.len {
            ix.damaged(format!(
                "The image ends after {} of the {length} bytes of its XFS volume. Items that are past the end cannot be read.",
                image.len
            ));
        }
        let uuid = if incompatible & flag::META_UUID != 0 {
            248
        } else {
            32
        };
        let mut own = [0; 16];
        own.copy_from_slice(&s[uuid..uuid + 16]);
        let volume = Self {
            image: image.part(0, length.min(image.len))?,
            block,
            folder_block,
            top: be64(&s, 56),
            blocks,
            group_blocks,
            groups,
            group_bits,
            inode_bits,
            inode_size,
            is_v5,
            uuid: own,
            has_types: incompatible & flag::TYPES != 0 || !is_v5 && more & flag::TYPES_4 != 0,
            shares: read_only & flag::REFLINK != 0,
            claims: Claims::default(),
            windows: Vec::new(),
            oldest: 0,
        };
        ix.fact("File system", format!("XFS, version {version}"));
        let name = s[108..120].split(|byte| *byte == 0).next();
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            ix.fact("Volume name", String::from_utf8_lossy(name));
        }
        ix.fact("Block size", block.to_string());
        ix.fact("Metadata checksums", if is_v5 { "CRC-32C" } else { "None" });
        let features = flag::list(read_only, incompatible);
        if !features.is_empty() {
            ix.info.push(FormatDetail::list("Features", features));
        }
        if be64(&s, 16) != 0 {
            ix.note(
                "The volume has an area for real time. Files with their data there are marked and not read."
                    .into(),
            );
        }
        let mut state = Vec::new();
        if incompatible & flag::NEEDS_REPAIR != 0 {
            state.push("The volume says that it has to be repaired. Items that ArcForge finds damaged are marked.".to_owned());
        }
        let log = (be64(&s, 48), be32(&s, 96));
        state.extend(log::state(ix, &volume, log)?);
        if state.is_empty() {
            ix.fact("State", "Clean");
        } else {
            let state = state.join(" ");
            ix.note(state.clone());
            ix.fact("State", state);
        }
        Ok(volume)
    }

    /// Where `count` blocks are, from the one with this number on. A run of
    /// blocks never goes on in the next group.
    pub fn region(&self, number: u64, count: u64) -> Result<Span, ArchiveError> {
        let (group, block) = (
            number >> self.group_bits,
            number & ((1 << self.group_bits) - 1),
        );
        if group >= self.groups || block + count > self.group_blocks {
            return Err(bad("a block number is out of range"));
        }
        let first = group * self.group_blocks + block;
        if first + count > self.blocks {
            return Err(bad("a block number is out of range"));
        }
        self.image
            .part(first * self.block, count * self.block)
            .map_err(|_| bad("a part of it is past the end of the image"))
    }

    /// The bytes of an inode and their place in the image.
    pub fn inode(&mut self, ix: &mut Index<'_>, id: u64) -> Result<(u64, Vec<u8>), ArchiveError> {
        let place = self
            .region(id >> self.inode_bits, 1)
            .map_err(|_| bad(&format!("the volume has no inode {id}")))?;
        let number = id & ((1 << self.inode_bits) - 1);
        let place = place.part(number * self.inode_size, self.inode_size)?;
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

    /// Check a block of metadata of version 5: its checksum, whose volume it is
    /// of, and which inode it belongs to.
    pub fn check(
        &self,
        block: &[u8],
        (sum, uuid, owner): (usize, usize, usize),
        inode: u64,
    ) -> Result<(), &'static str> {
        if !self.is_v5 {
            return Ok(());
        }
        if !is_sound(block, sum) {
            return Err("the checksum of a block of it is wrong");
        }
        if block[uuid..uuid + 16] != self.uuid || be64(block, owner) != inode {
            return Err("a block of it belongs to something else");
        }
        Ok(())
    }
}
