//! The feature flags of ext2, ext3 and ext4, by the names that e2fsprogs
//! gives them. The format has three sets. A reader may ignore every flag it
//! does not know in the first two; one of the third set can change how files
//! are read, so an unknown one refuses the volume.
use super::ArchiveError;

pub(super) type Flags = [(u64, &'static str)];

pub(super) const HAS_JOURNAL: u64 = 0x4;
pub(super) const SPARSE_SUPER2: u64 = 0x200;
pub(super) const ORPHAN_FILE: u64 = 0x1000;

/// None of these changes how a file is found or read.
const COMPATIBLE: &Flags = &[
    // How many blocks a new folder gets.
    (0x1, "dir_prealloc"),
    (0x2, "imagic_inodes"),
    // The journal is not replayed: see `State`.
    (HAS_JOURNAL, "has_journal"),
    // Attributes are read wherever an inode points to them.
    (0x8, "ext_attr"),
    // Spare blocks for a longer group table, in inode 7.
    (0x10, "resize_inode"),
    // The index of a folder is stored in records that name no file, so a
    // reader that goes through all blocks meets every name once.
    (0x20, "dir_index"),
    (0x40, "lazy_bg"),
    (0x80, "exclude_inode"),
    (0x100, "exclude_bitmap"),
    // Where the copies of the superblock are, which are not read.
    (SPARSE_SUPER2, "sparse_super2"),
    // Another kind of journal record.
    (0x400, "fast_commit"),
    // A promise not to renumber inodes.
    (0x800, "stable_inodes"),
    // A hidden file for files that are deleted while they are open.
    (ORPHAN_FILE, "orphan_file"),
];

/// These only forbid writing to a program that does not know them.
const READ_ONLY: &Flags = &[
    // Which groups have copies of the superblock.
    (0x1, "sparse_super"),
    // The size of a regular file has 64 bits, which are always read.
    (0x2, "large_file"),
    (0x4, "btree_dir"),
    // Counts the blocks of a file in another unit. The map of the file says
    // where its data is, and the count is not used.
    (0x8, "huge_file"),
    // A CRC-16 for each group, which is checked, and marks for groups that
    // were never used.
    (0x10, "uninit_bg"),
    // A folder with over 65,000 folders counts one link. Not used.
    (0x20, "dir_nlink"),
    // Each inode says how long it is, which is always read.
    (0x40, "extra_isize"),
    (0x80, "snapshot"),
    // Hidden files with the usage of users, groups and projects.
    (QUOTA, "quota"),
    // Space is given in clusters. A map still counts blocks.
    (BIGALLOC, "bigalloc"),
    // CRC-32C of the metadata, which is checked.
    (METADATA_CSUM, "metadata_csum"),
    (0x800, "replica"),
    // Asks to mount read-only.
    (0x1000, "read-only"),
    (PROJECT, "project"),
    // Files with equal data use the same blocks, as in Android images.
    (SHARED_BLOCKS, "shared_blocks"),
    // The hash tree of a file is after its last byte, and not read.
    (0x8000, "verity"),
    // The hidden file of `orphan_file` names files that were not removed.
    (ORPHAN_PRESENT, "orphan_present"),
];

pub(super) const GDT_CSUM: u64 = 0x10;
pub(super) const QUOTA: u64 = 0x100;
pub(super) const BIGALLOC: u64 = 0x200;
pub(super) const METADATA_CSUM: u64 = 0x400;
pub(super) const PROJECT: u64 = 0x2000;
pub(super) const SHARED_BLOCKS: u64 = 0x4000;
pub(super) const ORPHAN_PRESENT: u64 = 0x1_0000;

pub(super) const COMPRESSION: u64 = 0x1;
pub(super) const FILETYPE: u64 = 0x2;
pub(super) const RECOVER: u64 = 0x4;
const JOURNAL_DEV: u64 = 0x8;
pub(super) const META_BG: u64 = 0x10;
pub(super) const WIDE: u64 = 0x80;
const DIRDATA: u64 = 0x1000;
pub(super) const CSUM_SEED: u64 = 0x2000;
pub(super) const LARGEDIR: u64 = 0x4000;

/// Each of these can change what a reader has to do.
const INCOMPATIBLE: &Flags = &[
    // Files with compressed blocks (e2compr) are marked as not read.
    (COMPRESSION, "compression"),
    (FILETYPE, "filetype"),
    // The journal has changes that are not in place yet.
    (RECOVER, "needs_recovery"),
    (JOURNAL_DEV, "journal_dev"),
    // The group table is spread over the volume.
    (META_BG, "meta_bg"),
    (0x40, "extent"),
    (WIDE, "64bit"),
    // A block that says which computer has the volume mounted.
    (0x100, "mmp"),
    // Where the tables of a group are. Its descriptor says that anyway.
    (0x200, "flex_bg"),
    // Long attributes in inodes of their own, which only their size is
    // needed of.
    (0x400, "ea_inode"),
    (DIRDATA, "dirdata"),
    (CSUM_SEED, "metadata_csum_seed"),
    // Folders of over 2 GiB, with a deeper index.
    (LARGEDIR, "large_dir"),
    // Small files and folders inside the inode.
    (0x8000, "inline_data"),
    // Encrypted files are marked as not read.
    (0x1_0000, "encrypt"),
    // How names are compared. They are stored as they were given.
    (0x2_0000, "casefold"),
];

/// What a volume can have and still be called ext3, or ext2 when it has no
/// journal.
const EXT3_INCOMPATIBLE: u64 = FILETYPE | RECOVER | JOURNAL_DEV | META_BG;
const EXT3_READ_ONLY: u64 = 0x7;

pub(super) fn is_ext4(incompatible: u64, read_only: u64) -> bool {
    incompatible & !EXT3_INCOMPATIBLE != 0 || read_only & !EXT3_READ_ONLY != 0
}

/// Refuse a volume whose files cannot be found without knowing more.
pub(super) fn require_known(incompatible: u64) -> Result<(), ArchiveError> {
    if incompatible & JOURNAL_DEV != 0 {
        return Err(ArchiveError::Unsupported(
            "This is the external journal of an ext volume. It has no files.".into(),
        ));
    }
    let known = INCOMPATIBLE.iter().fold(0, |all, (bit, _)| all | bit) & !DIRDATA;
    if incompatible & !known == 0 {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(format!(
        "This ext4 volume has a feature that ArcForge does not read: {}.",
        names(incompatible & !known, INCOMPATIBLE).join(", ")
    )))
}

fn names(flags: u64, table: &Flags) -> Vec<String> {
    let mut names: Vec<String> = table
        .iter()
        .filter(|(bit, _)| flags & bit != 0)
        .map(|(_, name)| (*name).to_owned())
        .collect();
    let rest = flags & !table.iter().fold(0, |all, (bit, _)| all | bit);
    if rest != 0 {
        names.push(format!("flag {rest:#x}"));
    }
    names
}

/// The names of all features of a volume, for Info.
pub(super) fn list(compatible: u64, incompatible: u64, read_only: u64) -> Vec<String> {
    let mut all = names(compatible, COMPATIBLE);
    all.extend(names(incompatible, INCOMPATIBLE));
    all.extend(names(read_only, READ_ONLY));
    all
}
