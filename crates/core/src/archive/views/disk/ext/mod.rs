//! Read clean, filetype-enabled ext volumes. Identify the on-disk
//! features, not the operating system or tool that created the volume.
mod blocks;
mod check;
mod volume;

use super::super::super::{ArchiveError, FormatDetail, ModifiedTime};
use super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::filesystem::{self, Node};
use super::{EXT2, EXT3, EXT4};
use std::collections::VecDeque;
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
    Some(
        if le32(s, 96) & 0x0002_22c0 != 0 || le32(s, 100) & 0x468 != 0 {
            EXT4
        } else if le32(s, 92) & 4 != 0 {
            EXT3
        } else {
            EXT2
        },
    )
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<&'static str, ArchiveError> {
    let s = ix.read(image.part(1024, 1024)?)?;
    let format = identify(&s).ok_or_else(|| bad("missing ext superblock"))?;
    let mut volume = Volume::read(ix, image, &s)?;
    ix.fact("File system", format);
    ix.fact("Block size", volume.block.to_string());
    ix.fact(
        "Metadata checksums",
        if volume.seed.is_some() {
            "CRC-32C"
        } else {
            "None"
        },
    );
    // An inode and at most five external extent nodes can be live at
    // once. The mapped extents themselves are charged as they are built.
    ix.with_scratch(7 * volume.block, |ix| {
        reserve_internal(ix, &mut volume)?;
        let mut pending = VecDeque::from([Pending {
            id: 2,
            parent: 2,
            path: String::new(),
            kind: 2,
            original: vec![],
        }]);
        while let Some(node) = pending.pop_front() {
            node.publish(ix, &mut volume, &mut pending)?;
        }
        Ok(format)
    })
}

fn reserve_internal(ix: &mut Index<'_>, volume: &mut Volume) -> Result<(), ArchiveError> {
    let (_, bad_blocks, _) = volume.inode(ix, 1)?;
    if le32(&bad_blocks, 28) != 0 || le16(&bad_blocks, 116) != 0 {
        return Err(ArchiveError::Unsupported(
            "The ext volume has a bad block list.".into(),
        ));
    }
    if volume.resize {
        // Backup group tables and their spare blocks are reserved with
        // their groups. Also reserve the double-indirect root of inode 7.
        let (_, i, _) = volume.inode(ix, 7)?;
        if i[40..92].iter().any(|b| *b != 0) || le32(&i, 96) != 0 {
            return Err(bad("unexpected ext resize inode map"));
        }
        let block = le32(&i, 92);
        if block != 0 {
            volume.claim_blocks(ix, block, 1)?;
        }
    }
    if volume.journal {
        let (_, i, seed) = volume.inode(ix, 8)?;
        let size = file_size(&i);
        if size == 0 || !size.is_multiple_of(volume.block) || le16(&i, 0) & 0xf000 != 0x8000 {
            return Err(bad("invalid ext journal inode"));
        }
        let runs = blocks::read(ix, volume, &i, size, seed)?;
        if runs.iter().any(|p| !matches!(p, Piece::Source(_))) {
            return Err(bad("unallocated block in ext journal"));
        }
    }
    Ok(())
}

fn file_size(data: &[u8]) -> u64 {
    le32(data, 4) | (le32(data, 108) << 32)
}

struct Pending {
    id: u64,
    parent: u64,
    path: String,
    original: Vec<u8>,
    kind: u8,
}

impl Pending {
    fn publish(
        self,
        ix: &mut Index<'_>,
        volume: &mut Volume,
        pending: &mut VecDeque<Self>,
    ) -> Result<(), ArchiveError> {
        let (at, inode, seed) = volume.inode(ix, self.id)?;
        let mode = le16(&inode, 0);
        let directory = match mode & 0xf000 {
            0x4000 => true,
            0x8000 => false,
            0xa000 => {
                return Err(ArchiveError::Unsupported(
                    "Symbolic links on ext volumes are unsupported.".into(),
                ));
            }
            _ => {
                return Err(ArchiveError::Unsupported(
                    "Special files on ext volumes are unsupported.".into(),
                ));
            }
        };
        let flags = le32(&inode, 32);
        if flags & 0x800 != 0 {
            return Err(ArchiveError::Unsupported(
                "Encrypted ext files are unsupported.".into(),
            ));
        }
        if flags & !0x800f8 != 0 || le32(&inode, 104) != 0 || le16(&inode, 118) != 0 {
            return Err(ArchiveError::Unsupported("The ext inode uses an unsupported layout, indexed directory or external attribute block.".into()));
        }
        if self.kind != 0 && self.kind != if directory { 2 } else { 1 } || le32(&inode, 20) != 0 {
            return Err(bad("ext directory entry disagrees with inode"));
        }
        let links = le16(&inode, 26);
        if links == 0 {
            return Err(bad("referenced ext inode with no links"));
        }
        if !directory && links != 1 {
            return Err(ArchiveError::Unsupported(
                "Multiple ext hard links are unsupported.".into(),
            ));
        }
        let size = file_size(&inode);
        if directory && (size == 0 || !size.is_multiple_of(volume.block)) {
            return Err(bad("invalid ext directory size"));
        }
        let mut parts = blocks::read(ix, volume, &inode, size, seed)?;
        if directory {
            let mut reader = Directory {
                owner: &self,
                pending,
                links: 2,
                position: 0,
            };
            for piece in parts.drain(..) {
                let Piece::Source(area) = piece else {
                    return Err(bad("unallocated directory block"));
                };
                for n in 0..area.len / volume.block {
                    let block = ix.read(area.part(n * volume.block, volume.block)?)?;
                    reader.block(ix, volume, &block, seed)?;
                }
            }
            if reader.position < 2 || reader.links != links {
                return Err(bad("invalid ext directory link count"));
            }
        }
        if self.id == 2 {
            return Ok(());
        }
        let mut seconds = i64::from(le32(&inode, 16) as i32);
        if inode.len() > 128 {
            let extra = le16(&inode, 128);
            if 128 + extra > inode.len() as u64 {
                return Err(bad("invalid ext extra inode size"));
            }
            if extra >= 12 {
                seconds += ((le32(&inode, 136) & 3) as i64) << 32;
            }
        }
        let time = ModifiedTime {
            utc_seconds: Some(seconds),
            dos_seconds: None,
        };
        let modified = time.in_zone(&jiff::tz::TimeZone::UTC);
        let details = vec![
            FormatDetail::new("Inode", self.id.to_string()),
            FormatDetail::new("Mode", format!("{:04o}", mode & 0xfff)),
            FormatDetail::new("Flags", format!("0x{flags:08X}")),
        ];
        Node {
            path: self.path,
            original: &self.original,
            at,
            directory,
            time,
            modified,
            details,
        }
        .publish(ix, parts)
    }
}

struct Directory<'a> {
    owner: &'a Pending,
    pending: &'a mut VecDeque<Pending>,
    links: u64,
    position: u64,
}
impl Directory<'_> {
    fn block(
        &mut self,
        ix: &mut Index<'_>,
        volume: &mut Volume,
        block: &[u8],
        seed: Option<u32>,
    ) -> Result<(), ArchiveError> {
        let mut data = if let Some(seed) = seed {
            check::directory(seed, block)?;
            &block[..block.len() - 12]
        } else {
            block
        };
        while !data.is_empty() {
            if data.len() < 8 {
                return Err(bad("short ext directory record"));
            }
            let id = le32(data, 0);
            let len = le16(data, 4) as usize;
            let name_len = usize::from(data[6]);
            let kind = data[7];
            if len < 8 + name_len || len > data.len() || !len.is_multiple_of(4) {
                return Err(bad("invalid ext directory record length"));
            }
            let raw = &data[8..8 + name_len];
            data = &data[len..];
            if id == 0 {
                continue;
            }
            let pos = self.position;
            self.position += 1;
            if pos < 2 {
                let ok = if pos == 0 {
                    raw == b"." && id == self.owner.id
                } else {
                    raw == b".." && id == self.owner.parent
                };
                if !ok || !matches!(kind, 0 | 2) {
                    return Err(bad("invalid ext directory parent"));
                }
                continue;
            }
            if id == self.owner.id || id == self.owner.parent {
                return Err(bad("ext directory cycle"));
            }
            if id < 11 {
                return Err(bad("ext directory references a reserved inode"));
            }
            if kind == 2 || (kind == 0 && volume.is_directory(ix, id)?) {
                self.links += 1;
            }
            ix.check_count(self.pending.len() as u64 + 1)?;
            let name = std::str::from_utf8(raw).map_err(|_| {
                ArchiveError::Unsupported("Only UTF-8 ext names are supported.".into())
            })?;
            let path = filesystem::unix_path(&self.owner.path, name)?;
            ix.retain((size_of::<Pending>() * 2 + raw.len() + path.len()) as u64)?;
            self.pending.push_back(Pending {
                id,
                parent: self.owner.id,
                path,
                kind,
                original: raw.to_vec(),
            })
        }
        Ok(())
    }
}
