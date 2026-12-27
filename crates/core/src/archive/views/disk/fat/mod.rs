//! FAT12, FAT16 and FAT32 on a single volume. Identify the layout from
//! its geometry. A label in the boot sector alone cannot select a width.
pub(super) mod links;
mod names;

use super::super::super::{ArchiveError, FormatDetail, ModifiedTime, derived::dos_time};
use super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::filesystem::{self, Node};
use links::Links;
use names::LongName;
use std::collections::VecDeque;

pub(super) fn recognizes(b: &[u8]) -> bool {
    b.len() >= 512
        && b[510..512] == [0x55, 0xaa]
        && (b[0] == 0xe9 || (b[0] == 0xeb && b[2] == 0x90))
        && (matches!(&b[54..62], b"FAT12   " | b"FAT16   " | b"FAT     ")
            || &b[82..90] == b"FAT32   "
            // The type text is optional. A plausible BPB distinguishes a
            // volume from a partition table or an unrelated boot sector.
            || (matches!(le16(b,11),512|1024|2048|4096)
                && b[13].is_power_of_two()
                && le16(b,14)!=0 && matches!(b[16],1|2)
                && (le16(b,19)==0)!=(le32(b,32)==0)
                && matches!(b[21],0xf0|0xf8..=0xff)
                && (le16(b,22)!=0 || le32(b,36)!=0)))
}

/// How long the volume is whose boot sector is `b`.
pub(super) fn volume_size(b: &[u8]) -> Option<u64> {
    recognizes(b).then(|| le16(b, 19).max(le32(b, 32)) * le16(b, 11))
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<(), ArchiveError> {
    let sector = le16(b, 11);
    let per = u64::from(b[13]);
    let reserved = le16(b, 14);
    let copies = u64::from(b[16]);
    let root_entries = le16(b, 17);
    let short = le16(b, 19);
    let wide = le32(b, 32);
    let legacy = le16(b, 22);
    if !matches!(sector, 512 | 1024 | 2048 | 4096) || !per.is_power_of_two() || per * sector > 32768
    {
        return Err(bad("invalid FAT cluster or sector size"));
    }
    if reserved == 0
        || !matches!(copies, 1 | 2)
        || (short == 0) == (wide == 0)
        || !matches!(b[21], 0xf0 | 0xf8..=0xff)
    {
        return Err(bad("invalid FAT boot record"));
    }
    let sectors = short.max(wide);
    if sectors * sector > image.len {
        return Err(bad("volume length exceeds the partition"));
    }
    let volume = image.part(0, sectors * sector)?;
    let table_size = if legacy != 0 { legacy } else { le32(b, 36) };
    let fat = volume.table(reserved * sector, table_size, sector)?;
    let mirror = if copies == 2 {
        Some(volume.part(fat.end(), fat.len)?)
    } else {
        None
    };
    let root = volume.table(fat.at + copies * fat.len, root_entries, 32)?;
    if !root.len.is_multiple_of(sector) {
        return Err(bad("unaligned FAT root directory"));
    }
    let data = volume.part(root.end(), volume.len - root.end())?;
    let unit = per * sector;
    let bits = match data.len / unit {
        0..4085 => 12,
        4085..65525 => 16,
        _ => 32,
    };
    if table_size == 0 || (legacy == 0) != (bits == 32) || (root.len == 0) != (bits == 32) {
        return Err(bad("FAT geometry disagrees with cluster count"));
    }
    let mut links = Links::new(ix, links::Layout::Classic(bits), data, fat, mirror, unit)?;
    links.reserved(ix, b[21])?;
    let first = if bits == 32 {
        if le16(b, 40) != 0 || le16(b, 42) != 0 {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads FAT32 version 0 with mirrored tables.".into(),
            ));
        }
        links.chain(ix, le32(b, 44), None)?
    } else {
        vec![root]
    };
    ix.fact("File system", format!("FAT{bits}"));
    ix.fact("Sector size", sector.to_string());
    ix.fact("Cluster size", unit.to_string());
    // Children of the root record zero in their dot-dot entries, even
    // when FAT32 stores the root in an ordinary cluster chain.
    let mut queue = VecDeque::from([Directory {
        path: String::new(),
        own: 0,
        parent: 0,
        areas: first,
    }]);
    ix.retain(4096 + 520)?;
    while let Some(dir) = queue.pop_front() {
        dir.walk(ix, &mut links, &mut queue, bits)?;
    }
    Ok(())
}

struct Directory {
    path: String,
    own: u64,
    parent: u64,
    areas: Vec<Span>,
}

impl Directory {
    fn walk(
        &self,
        ix: &mut Index<'_>,
        links: &mut Links,
        queue: &mut VecDeque<Self>,
        bits: u32,
    ) -> Result<(), ArchiveError> {
        let mut long = LongName::default();
        let mut position = 0;
        'outer: for span in &self.areas {
            let mut start = 0;
            while start < span.len {
                let run = span.part(start, (span.len - start).min(4096))?;
                let data = ix.read(run)?;
                start += run.len;
                for (i, s) in data.as_chunks::<32>().0.iter().enumerate() {
                    let at = run.at + 32 * i as u64;
                    if s[0] == 0 {
                        break 'outer;
                    }
                    let attr = s[11];
                    let hi = if bits == 32 { le16(s, 20) } else { 0 };
                    let cluster = hi << 16 | le16(s, 26);
                    let size = le32(s, 28);
                    let directory = attr & 16 != 0;
                    let slot = position;
                    position += 1;
                    if self.own != 0 && slot < 2 {
                        let (name, id) = if slot == 0 {
                            (b".          ", self.own)
                        } else {
                            (b"..         ", self.parent)
                        };
                        if &s[..11] != name || !directory || cluster != id || size != 0 {
                            return Err(bad("wrong FAT directory or parent link"));
                        }
                        continue;
                    }
                    if s[0] == 0xe5 {
                        long = LongName::default();
                        continue;
                    }
                    if attr == 0x0f {
                        long.push(s)?;
                        continue;
                    }
                    if attr & 0xc0 != 0 || directory && size != 0 {
                        return Err(bad("invalid FAT file attributes or directory size"));
                    }
                    if attr & 8 != 0 {
                        if self.own != 0 || directory || size != 0 || cluster != 0 || long.pending()
                        {
                            return Err(bad("invalid FAT volume label"));
                        }
                        continue;
                    }
                    let (name, original) = std::mem::take(&mut long).finish(s)?;
                    if name.contains(['*', '?', '<', '>', '"', '|'])
                        || name.chars().any(|c| c.is_control())
                    {
                        return Err(bad("invalid FAT file name"));
                    }
                    let path = filesystem::path(&self.path, &name)?;
                    ix.check_count(1)?;
                    let areas = links.chain(ix, cluster, (!directory).then_some(size))?;
                    let parts = if directory {
                        ix.retain((128 + path.len()) as u64)?;
                        queue.push_back(Directory {
                            path: path.clone(),
                            own: cluster,
                            parent: self.own,
                            areas,
                        });
                        vec![]
                    } else {
                        areas.into_iter().map(Piece::Source).collect()
                    };
                    let (dos_seconds, modified) = dos_time(le16(s, 24) as u16, le16(s, 22) as u16);
                    let details = vec![
                        FormatDetail::new("First cluster", cluster.to_string()),
                        FormatDetail::new("Directory record", at.to_string()),
                        FormatDetail::new("FAT attributes", format!("0x{attr:02X}")),
                    ];
                    Node {
                        path,
                        original: &original,
                        at,
                        directory,
                        time: ModifiedTime {
                            utc_seconds: None,
                            dos_seconds,
                        },
                        modified,
                        details,
                    }
                    .publish(ix, parts)?;
                }
            }
        }
        if long.pending() || self.own != 0 && position < 2 {
            return Err(bad("incomplete FAT directory records"));
        }
        Ok(())
    }
}
