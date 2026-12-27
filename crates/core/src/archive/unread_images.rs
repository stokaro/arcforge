//! File systems, partitions and disk images that ArcForge does not read, by
//! name. A magic number alone is two or four bytes, which other data can have
//! as well. So each one needs a second sign: a checksum, a size that fits, or
//! a field that repeats what is known.

/// How much of the start of a file [`name`] looks at. The super blocks of
/// Btrfs, ReiserFS and UFS 2 are behind the first 64 KiB.
pub(super) const HEAD: usize = 0x11000;

/// The start of a file or partition.
struct Head<'a>(&'a [u8]);

impl Head<'_> {
    fn has(&self, at: usize, bytes: &[u8]) -> bool {
        self.0.get(at..at + bytes.len()) == Some(bytes)
    }
    fn le16(&self, at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(self.0.get(at..at + 2)?.try_into().ok()?))
    }
    fn be16(&self, at: usize) -> Option<u16> {
        self.le16(at).map(u16::swap_bytes)
    }
    fn le32(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.0.get(at..at + 4)?.try_into().ok()?))
    }
    fn be32(&self, at: usize) -> Option<u32> {
        self.le32(at).map(u32::swap_bytes)
    }
    fn le64(&self, at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(self.0.get(at..at + 8)?.try_into().ok()?))
    }
}

/// The kind of a file system or image that starts with `head`, as in
/// "Btrfs file system".
pub(super) fn name(head: &[u8]) -> Option<&'static str> {
    let head = Head(head);
    KINDS
        .iter()
        .find(|(_, is)| is(&head) == Some(true))
        .map(|(name, _)| *name)
}

/// Whether `name` is one of the kinds here, and no archive.
pub(super) fn is_kind(name: &str) -> bool {
    KINDS.iter().any(|(kind, _)| *kind == name)
}

type Check = fn(&Head<'_>) -> Option<bool>;

const KINDS: [(&str, Check); 25] = [
    ("XFS file system", xfs),
    ("Btrfs file system", btrfs),
    ("EROFS file system", erofs),
    ("F2FS file system", f2fs),
    ("ReiserFS file system", reiserfs),
    ("Reiser4 file system", reiser4),
    ("JFS file system", jfs),
    ("NILFS2 file system", nilfs),
    ("Minix file system", minix),
    ("UFS file system", ufs),
    ("romfs file system", romfs),
    ("JFFS2 file system", jffs2),
    ("UBI image", ubi),
    ("UBIFS file system", ubifs),
    ("Linux swap space", swap),
    ("LUKS encrypted volume", luks),
    ("LVM physical volume", lvm),
    ("Android sparse image", android_sparse),
    ("Android boot image", android_boot),
    ("U-Boot image", uboot),
    ("device tree", device_tree),
    ("CHD disk image", chd),
    ("EnCase disk image", encase),
    ("QED disk image", qed),
    ("Parallels disk image", parallels),
];

/// A block or sector size: a power of two between two others.
fn is_size(size: u32, least: u32, most: u32) -> bool {
    size.is_power_of_two() && (least..=most).contains(&size)
}

fn xfs(head: &Head<'_>) -> Option<bool> {
    Some(
        head.has(0, b"XFSB")
            && is_size(head.be32(4)?, 512, 65536)
            && is_size(head.be16(102)?.into(), 512, 32768),
    )
}

/// The super block says where it is.
fn btrfs(head: &Head<'_>) -> Option<bool> {
    const AT: usize = 0x10000;
    Some(head.has(AT + 0x40, b"_BHRfS_M") && head.le64(AT + 0x30)? == AT as u64)
}

fn erofs(head: &Head<'_>) -> Option<bool> {
    Some(head.le32(1024)? == 0xe0f5_e1e2 && (9..=16).contains(head.0.get(1024 + 12)?))
}

/// The size of a block is the product of two others.
fn f2fs(head: &Head<'_>) -> Option<bool> {
    let sector = head.le32(1024 + 8)?;
    Some(
        head.le32(1024)? == 0xf2f5_2010
            && (9..=16).contains(&sector)
            && sector.checked_add(head.le32(1024 + 12)?) == head.le32(1024 + 16),
    )
}

fn reiserfs(head: &Head<'_>) -> Option<bool> {
    // Old versions have the super block at 8 KiB.
    let found = [0x10000, 0x2000].into_iter().any(|at| {
        [&b"ReIsErFs"[..], b"ReIsEr2Fs", b"ReIsEr3Fs"]
            .iter()
            .any(|magic| head.has(at + 52, magic))
            && head
                .le16(at + 44)
                .is_some_and(|size| is_size(size.into(), 512, 32768))
    });
    Some(found)
}

fn reiser4(head: &Head<'_>) -> Option<bool> {
    // The magic has 16 bytes, and the rest of them are zeros. The size of a
    // block follows the number of the plugin.
    Some(
        head.has(0x10000, b"ReIsEr4\0\0\0\0\0\0\0\0\0")
            && is_size(head.le16(0x10000 + 18)?.into(), 512, 32768),
    )
}

fn jfs(head: &Head<'_>) -> Option<bool> {
    let size = head.le32(0x8000 + 16)?;
    Some(
        head.has(0x8000, b"JFS1")
            && is_size(size, 512, 4096)
            && head.le16(0x8000 + 20)? == size.trailing_zeros() as u16,
    )
}

fn nilfs(head: &Head<'_>) -> Option<bool> {
    // The revision, the length of the super block and the size of a block.
    Some(
        head.le16(1024 + 6)? == 0x3434
            && head.le32(1024)? == 2
            && (64..=1024).contains(&head.le16(1024 + 8)?)
            && head.le32(1024 + 20)? <= 6,
    )
}

/// The parts of a volume follow each other, so their sizes give the place of
/// the first file.
fn minix(head: &Head<'_>) -> Option<bool> {
    let field = |at: usize| head.le16(1024 + at).map(u32::from);
    let inode = match field(16)? {
        0x137f | 0x138f => 32,
        0x2468 | 0x2478 => 64,
        _ if field(24)? == 0x4d5a => {
            // The third version has other fields in front of its number.
            let maps = field(6)? != 0 && field(8)? != 0;
            return Some(maps && is_size(field(28)?, 1024, 4096) && head.le32(1024)? != 0);
        }
        _ => return Some(false),
    };
    let (inodes, inode_map, zone_map) = (field(0)?, field(4)?, field(6)?);
    let table = (inodes * inode).div_ceil(1024);
    Some(inode_map != 0 && zone_map != 0 && field(8)? == 2 + inode_map + zone_map + table)
}

/// The super block of FreeBSD is at 64 KiB. NetBSD and makefs have the one of
/// both versions at 8 KiB.
fn ufs(head: &Head<'_>) -> Option<bool> {
    const MAGIC: [u32; 2] = [0x0001_1954, 0x1954_0119];
    let found = [0x2000, 0x10000].into_iter().any(|at| {
        let field = |at, little| match little {
            true => head.le32(at),
            false => head.be32(at),
        };
        [true, false].into_iter().any(|little| {
            let magic = field(at + 1372, little);
            let block = field(at + 48, little).unwrap_or(0);
            let fragment = field(at + 52, little).unwrap_or(0);
            magic.is_some_and(|magic| MAGIC.contains(&magic))
                && is_size(block, 4096, 65536)
                && is_size(fragment, 512, block)
        })
    });
    Some(found)
}

/// The words of the first 512 bytes have the sum zero.
fn romfs(head: &Head<'_>) -> Option<bool> {
    if !head.has(0, b"-rom1fs-") {
        return Some(false);
    }
    let len = (head.be32(8)? as usize).min(512);
    let words = head.0.get(..len)?.as_chunks::<4>().0.iter();
    let sum = words.fold(0u32, |sum, word| {
        sum.wrapping_add(u32::from_be_bytes(*word))
    });
    Some(len >= 32 && sum == 0)
}

/// The CRC-32 of the flash file systems of Linux starts with `first` and is
/// not inverted at the end.
fn flash_crc(bytes: &[u8], first: u32) -> u32 {
    let mut crc = crc32fast::Hasher::new_with_initial(!first);
    crc.update(bytes);
    !crc.finalize()
}

/// The header of a node has a checksum of its own.
fn jffs2(head: &Head<'_>) -> Option<bool> {
    let (little, big) = (head.le16(0)? == 0x1985, head.be16(0)? == 0x1985);
    let stored = if little { head.le32(8)? } else { head.be32(8)? };
    Some((little || big) && flash_crc(head.0.get(..8)?, 0) == stored)
}

fn ubi(head: &Head<'_>) -> Option<bool> {
    Some(head.has(0, b"UBI#") && flash_crc(head.0.get(..60)?, u32::MAX) == head.be32(60)?)
}

fn ubifs(head: &Head<'_>) -> Option<bool> {
    if head.le32(0)? != 0x0610_1831 {
        return Some(false);
    }
    let len = head.le32(16)? as usize;
    Some((24..=8192).contains(&len) && flash_crc(head.0.get(8..len)?, u32::MAX) == head.le32(4)?)
}

/// The mark is at the end of the first memory page, whose size depends on the
/// computer.
fn swap(head: &Head<'_>) -> Option<bool> {
    let marked = (12..=16).any(|bits| head.has((1 << bits) - 10, b"SWAPSPACE2"));
    Some(marked && [head.le32(1024)?, head.be32(1024)?].contains(&1) && head.le32(1028)? != 0)
}

fn luks(head: &Head<'_>) -> Option<bool> {
    Some(head.has(0, b"LUKS\xba\xbe") && matches!(head.be16(6)?, 1 | 2))
}

/// The label is in one of the first four sectors and says in which.
fn lvm(head: &Head<'_>) -> Option<bool> {
    Some((0..4usize).any(|sector| {
        let at = sector * 512;
        head.has(at, b"LABELONE")
            && head.le64(at + 8) == Some(sector as u64)
            && head.has(at + 24, b"LVM2 001")
    }))
}

fn android_sparse(head: &Head<'_>) -> Option<bool> {
    let block = head.le32(12)?;
    Some(
        head.le32(0)? == 0xed26_ff3a
            && head.le16(4)? == 1
            && head.le16(8)? >= 28
            && head.le16(10)? >= 12
            && block >= 4
            && block % 4 == 0,
    )
}

fn android_boot(head: &Head<'_>) -> Option<bool> {
    // The first versions have the size of a page. The later ones have the
    // version in the same place as before.
    let version = head.le32(40)?;
    Some(
        head.has(0, b"ANDROID!")
            && (is_size(head.le32(36)?, 2048, 1 << 20) || matches!(version, 3 | 4))
            || head.has(0, b"VNDRBOOT") && matches!(head.le32(8)?, 3 | 4),
    )
}

/// The checksum of the header is counted with zeros in its own place.
fn uboot(head: &Head<'_>) -> Option<bool> {
    if head.be32(0)? != 0x2705_1956 {
        return Some(false);
    }
    let mut header: [u8; 64] = head.0.get(..64)?.try_into().ok()?;
    header[4..8].fill(0);
    Some(crc32fast::hash(&header) == head.be32(4)?)
}

fn device_tree(head: &Head<'_>) -> Option<bool> {
    let (size, tree, names) = (head.be32(4)?, head.be32(8)?, head.be32(12)?);
    let (version, oldest) = (head.be32(20)?, head.be32(24)?);
    Some(
        head.be32(0)? == 0xd00d_feed
            && (40..size).contains(&tree)
            && (40..=size).contains(&names)
            && (1..=17).contains(&oldest)
            && (oldest..64).contains(&version),
    )
}

fn chd(head: &Head<'_>) -> Option<bool> {
    // Each version has a header of its own length.
    let version = head.be32(12)?;
    let len = [76, 80, 120, 108, 124].get((version as usize).wrapping_sub(1));
    Some(head.has(0, b"MComprHD") && len == Some(&head.be32(8)?))
}

fn encase(head: &Head<'_>) -> Option<bool> {
    Some(
        head.has(0, b"EVF\x09\x0d\x0a\xff\x00\x01") && head.le16(9)? != 0 && head.le16(11)? == 0
            || head.has(0, b"EVF2\r\n\x81\x00") && matches!(head.0.get(8)?, 1 | 2),
    )
}

fn qed(head: &Head<'_>) -> Option<bool> {
    Some(
        head.has(0, b"QED\0")
            && is_size(head.le32(4)?, 4096, 64 << 20)
            && is_size(head.le32(8)?, 1, 16),
    )
}

fn parallels(head: &Head<'_>) -> Option<bool> {
    let magic = head.has(0, b"WithoutFreeSpace") || head.has(0, b"WithouFreSpacExt");
    Some(magic && head.le32(16)? == 2)
}

#[cfg(test)]
mod tests;
