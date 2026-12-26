//! Read ext2, ext3 and ext4 volumes. Identify the on-disk features, not the
//! operating system or tool that created the volume. The volume is read as
//! it is: no journal is replayed and nothing is repaired.
mod attributes;
mod blocks;
mod check;
mod directory;
mod features;
mod files;
mod volume;

use super::super::super::ArchiveError;
use super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::claims::SYSTEM;
use super::filesystem::apart;
use super::{EXT2, EXT3, EXT4};
use crate::archive::FormatDetail;
use files::Inode;
use volume::Volume;

pub(super) fn identify(s: &[u8]) -> Option<&'static str> {
    if s.len() < 104
        || le16(s, 56) != 0xef53
        || le32(s, 0) == 0
        || le32(s, 4) == 0
        || le32(s, 24) > 6
    {
        return None;
    }
    Some(if le32(s, 76) == 0 {
        EXT2 // Revision 0 is from before the feature flags.
    } else if features::is_ext4(le32(s, 96), le32(s, 100)) {
        EXT4
    } else if le32(s, 92) & features::HAS_JOURNAL != 0 {
        EXT3
    } else {
        EXT2
    })
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<&'static str, ArchiveError> {
    let s = ix.read(image.part(1024, 1024)?)?;
    let format = identify(&s).ok_or_else(|| bad("missing ext superblock"))?;
    let mut volume = Volume::read(ix, image, &s)?;
    ix.fact("File system", format);
    let label = s[120..136].split(|b| *b == 0).next().unwrap_or_default();
    if !label.is_empty() {
        ix.fact("Volume name", String::from_utf8_lossy(label));
    }
    ix.fact("Block size", volume.block.to_string());
    ix.fact(
        "Metadata checksums",
        if volume.seed.is_some() {
            "CRC-32C"
        } else if volume.read_only & features::GDT_CSUM != 0 {
            "CRC-16 of the block groups"
        } else {
            "None"
        },
    );
    let features = features::list(volume.compatible, volume.incompatible, volume.read_only);
    if !features.is_empty() {
        ix.info.push(FormatDetail::list("Features", features));
    }
    state(ix, &s, &volume);
    reserve(ix, &s, &mut volume)?;
    // An inode and at most five external extent nodes can be live at
    // once. The mapped extents themselves are charged as they are built.
    ix.with_scratch(8 * volume.block, |ix| files::list(ix, &mut volume))?;
    Ok(format)
}

/// Give the blocks of the hidden files to the file system: the journal, the
/// usage of users, groups and projects, and the list of deleted files. What is
/// wrong with one of them does not matter to a reader.
fn reserve(ix: &mut Index<'_>, s: &[u8], volume: &mut Volume) -> Result<(), ArchiveError> {
    for (at, used) in [
        (224, volume.compatible & features::HAS_JOURNAL),
        (576, volume.read_only & features::QUOTA),
        (580, volume.read_only & features::QUOTA),
        (620, volume.read_only & features::PROJECT),
        (640, volume.compatible & features::ORPHAN_FILE),
    ] {
        let number = le32(s, at);
        if used != 0 && number != 0 {
            let inode = Inode::read(ix, volume, number);
            let blocks = inode.and_then(|inode| blocks::read(ix, volume, &inode, Some(SYSTEM)));
            let _ = apart(blocks)?;
        }
    }
    Ok(())
}

/// Say what the volume records about its own state. None of it stops the
/// reader: every item is checked when it is read.
fn state(ix: &mut Index<'_>, s: &[u8], volume: &Volume) {
    let state = le16(s, 58);
    let journal = volume.compatible & features::HAS_JOURNAL != 0;
    let mut text = Vec::new();
    if volume.incompatible & features::RECOVER != 0 {
        text.push(
            "Not unmounted cleanly. The journal has changes that are not in place yet, and ArcForge does not replay it: files and folders that changed last can be missing, or have old names, sizes and contents, and a file can have the data of another file."
        );
    } else if state & 1 == 0 {
        text.push(if journal {
            "Not unmounted cleanly. The journal needs no replay."
        } else {
            "Not unmounted cleanly. Files and folders that changed last can be incomplete, and a file can have the data of another file."
        });
    }
    if state & 2 != 0 {
        text.push("Linux found errors in this file system and recorded them. Items that ArcForge finds damaged are marked.");
    }
    if text.is_empty() {
        ix.fact("State", "Clean");
        return;
    }
    let text = text.join(" ");
    ix.note(text.clone());
    ix.fact("State", text);
}
