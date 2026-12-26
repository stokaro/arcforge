//! Go through the folders and publish each item. What is wrong with one item
//! or one folder is said there, and the others are read.
use super::super::filesystem::{self, Problem, apart};
use super::super::unix;
use super::attributes::{self, Attributes, Blocks};
use super::directory::{Layout, is_index, records};
use super::{Index, Piece, Volume, bad, blocks, check, features, le16, le32};
use crate::archive::{ArchiveError, EntryId, EntryKind, EntryLink, FormatDetail};
use std::collections::{HashMap, HashSet, VecDeque};

const ROOT: u64 = 2;
const COMPRESSED: u64 = 0x204;
const ENCRYPTED: u64 = 0x800;
const INDEXED: u64 = 0x1000;
const EXTENTS: u64 = 0x8_0000;
const INLINE: u64 = 0x1000_0000;

const KEY: &str = "Encrypted by Linux (fscrypt). The volume does not hold the key.";

/// An inode whose fixed fields were checked.
pub(super) struct Inode {
    pub number: u64,
    /// Its offset in the image.
    pub at: u64,
    pub data: Vec<u8>,
    /// What the checksums of its own blocks start with.
    pub seed: Option<u32>,
    pub mode: u32,
    pub flags: u64,
    pub size: u64,
    /// The block with its extended attributes, or 0.
    pub attributes: u64,
}

impl Inode {
    pub fn read(ix: &mut Index<'_>, v: &mut Volume, number: u64) -> Result<Self, ArchiveError> {
        let (at, data) = v.inode(ix, number)?;
        let seed = v
            .seed
            .map(|seed| check::inode(seed, number, &data))
            .transpose()?;
        if le16(&data, 26) == 0 {
            return Err(bad("its inode is marked as deleted"));
        }
        let mode = le16(&data, 0) as u32;
        // In a folder of an old volume the high half is something else.
        let high = match mode & 0xf000 {
            0x8000 => true,
            0x4000 => v.incompatible & features::LARGEDIR != 0,
            0xa000 | 0x1000 | 0x2000 | 0x6000 | 0xc000 => false,
            _ => return Err(bad("its inode has an unknown file type")),
        };
        let wide = v.incompatible & features::WIDE != 0;
        Ok(Self {
            number,
            at,
            seed,
            mode,
            flags: le32(&data, 32),
            size: le32(&data, 4) | if high { le32(&data, 108) << 32 } else { 0 },
            attributes: le32(&data, 104) | if wide { le16(&data, 118) << 32 } else { 0 },
            data,
        })
    }

    /// The 60 bytes that hold the block map, a short link or inline data.
    pub fn map(&self) -> &[u8] {
        &self.data[40..100]
    }

    fn kind(&self) -> u32 {
        self.mode & 0xf000
    }

    fn owner(&self) -> (u32, u32) {
        let half = |low, high| (le16(&self.data, low) | (le16(&self.data, high) << 16)) as u32;
        (half(2, 120), half(24, 122))
    }

    /// Seconds since 1970. Larger inodes have two more bits for the years
    /// after 2038.
    fn modified(&self) -> i64 {
        let seconds = i64::from(le32(&self.data, 16) as i32);
        let more = self.data.len() >= 140 && le16(&self.data, 128) >= 12;
        let epoch = if more { le32(&self.data, 136) & 3 } else { 0 };
        seconds + ((epoch as i64) << 32)
    }

    /// The major and minor number of a device.
    fn device(&self) -> Option<(u64, u64)> {
        if !matches!(self.kind(), 0x2000 | 0x6000) {
            return None;
        }
        let (old, new) = (le32(self.map(), 0), le32(self.map(), 4));
        Some(if old != 0 {
            (old >> 8 & 0xff, old & 0xff)
        } else {
            (new >> 8 & 0xfff, new & 0xff | (new >> 12 & 0xfff00))
        })
    }

    /// Why the data cannot be read, although nothing is damaged.
    fn unsupported(&self, v: &Volume) -> Option<Problem> {
        if self.flags & ENCRYPTED != 0 && matches!(self.kind(), 0x8000 | 0xa000) {
            return Some(Problem::unsupported(KEY));
        }
        (self.flags & COMPRESSED != 0
            && self.kind() == 0x8000
            && v.incompatible & features::COMPRESSION != 0)
            .then(|| {
                Problem::unsupported("Compressed by e2compr, a change to old Linux kernels. ArcForge does not read its blocks.")
            })
    }
}

/// A folder whose names are to be read.
struct Folder {
    inode: Inode,
    path: String,
    /// Its own entry. The root has none.
    entry: Option<EntryId>,
}

struct Walk<'a> {
    v: &'a mut Volume,
    layout: Layout,
    queue: VecDeque<Folder>,
    folders: HashSet<u64>,
    /// The first name of each inode that is no folder, and why it is not
    /// read. Its other names are not read either then.
    files: HashMap<u64, (EntryId, Option<Problem>)>,
    attributes: Blocks,
    /// Every entry with its inode.
    items: Vec<(EntryId, u64)>,
    /// How many names are no UTF-8.
    odd: u64,
}

pub(super) fn list(ix: &mut Index<'_>, v: &mut Volume) -> Result<(), ArchiveError> {
    let root = Inode::read(ix, v, ROOT)?;
    if root.kind() != 0x4000 {
        return Err(bad("the root of the ext volume is no folder"));
    }
    let layout = Layout {
        block: v.block,
        typed: v.incompatible & features::FILETYPE != 0,
    };
    let mut walk = Walk {
        v,
        layout,
        queue: VecDeque::from([Folder {
            inode: root,
            path: String::new(),
            entry: None,
        }]),
        folders: HashSet::from([ROOT]),
        files: HashMap::new(),
        attributes: Blocks::default(),
        items: Vec::new(),
        odd: 0,
    };
    while let Some(folder) = walk.queue.pop_front() {
        walk.folder(ix, &folder)?;
    }
    filesystem::note_names(ix, walk.odd, "UTF-8");
    walk.v.claims.mark(ix, &walk.items, ROOT, "blocks")
}

/// What stops a part of a folder from being read.
#[derive(Default)]
struct Damage {
    /// The first problem, with the place.
    first: Option<String>,
    /// Names whose paths would be longer than ArcForge reads.
    long: u64,
}

impl Walk<'_> {
    fn folder(&mut self, ix: &mut Index<'_>, folder: &Folder) -> Result<(), ArchiveError> {
        let mut damage = Damage::default();
        match self.names(ix, folder, &mut damage) {
            Ok(()) => {}
            // Without the top folder there is nothing to show.
            Err(error) if folder.entry.is_none() => return Err(error),
            Err(error) => {
                damage.first.get_or_insert(Problem::of(error)?.reason);
            }
        }
        let name = if folder.path.is_empty() {
            "The top folder of the volume".to_owned()
        } else {
            format!("The folder “{}”", folder.path)
        };
        if let Some(reason) = damage.first {
            let reason = reason.trim_start_matches("Damaged: ").trim_end_matches('.');
            ix.damaged(format!(
                "{name} is damaged, and names in it can be missing: {reason}."
            ));
            if let Some(id) = folder.entry {
                ix.row_mut(id).warnings.push(format!(
                    "The folder is damaged, and names in it can be missing: {reason}."
                ));
            }
        }
        if damage.long > 0
            && let Some(id) = folder.entry
        {
            ix.not_read(
                id,
                format!(
                    "{} items in this folder are not listed, because their paths are longer than 4095 bytes.",
                    damage.long
                ),
                false,
            )?;
        }
        Ok(())
    }

    fn names(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder,
        damage: &mut Damage,
    ) -> Result<(), ArchiveError> {
        let inode = &folder.inode;
        if inode.flags & INLINE != 0 {
            let found = attributes::read(ix, self.v, &mut self.attributes, inode)?;
            let data = attributes::inline(inode, &found)?;
            // The number of the parent, then the names. The part in the
            // attribute starts a new run of records.
            let (first, rest) = data.split_at(data.len().min(60));
            for part in [first.get(4..).unwrap_or_default(), rest] {
                self.records(ix, folder, part, damage, "its inline data")?;
            }
            return Ok(());
        }
        let parts = blocks::read(ix, self.v, inode, Some(inode.number))?;
        if !inode.size.is_multiple_of(self.v.block) {
            damage.first = Some("its size is no whole number of blocks".into());
        }
        let mut number = 0;
        for piece in parts {
            let area = match piece {
                Piece::Source(area) => area,
                Piece::Zero(len) => {
                    damage
                        .first
                        .get_or_insert_with(|| format!("block {number} is missing"));
                    number += len.div_ceil(self.v.block);
                    continue;
                }
                _ => continue,
            };
            for n in 0..area.len / self.v.block {
                let block = ix.read(area.part(n * self.v.block, self.v.block)?)?;
                // The blocks of an index name no file, except for the two links
                // of the first. Their checksum is in another place.
                let index =
                    inode.flags & INDEXED != 0 && (number == 0 || is_index(&block, self.layout));
                let mut names = &block[..];
                if let Some(seed) = inode.seed {
                    let right = if index {
                        check::index(seed, &block, number == 0)
                    } else {
                        names = &block[..block.len() - 12];
                        check::directory(seed, &block)
                    };
                    if !right {
                        damage.first.get_or_insert_with(|| {
                            format!("the checksum of its block {number} is wrong")
                        });
                    }
                }
                let place = format!("its block {number}");
                self.records(ix, folder, names, damage, &place)?;
                number += 1;
            }
        }
        Ok(())
    }

    fn records(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder,
        data: &[u8],
        damage: &mut Damage,
        place: &str,
    ) -> Result<(), ArchiveError> {
        let (found, wrong) = records(data, self.layout);
        if wrong {
            damage
                .first
                .get_or_insert_with(|| format!("{place} has a wrong record"));
        }
        for record in found {
            match record.name {
                b"." => {
                    if record.inode != folder.inode.number {
                        damage
                            .first
                            .get_or_insert_with(|| format!("{place} belongs to another folder"));
                    }
                }
                b".." => {}
                name => self.item(ix, folder, record.inode, record.kind, name, damage)?,
            }
        }
        Ok(())
    }

    fn item(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder,
        number: u64,
        kind: u8,
        raw: &[u8],
        damage: &mut Damage,
    ) -> Result<(), ArchiveError> {
        ix.check_count(1)?;
        // The names in an encrypted folder are encrypted too.
        let encrypted = folder.inode.flags & ENCRYPTED != 0;
        let (name, valid) = if encrypted {
            (format!("Encrypted item {number}"), true)
        } else {
            filesystem::component(raw)
        };
        let path = match filesystem::unix_path(&folder.path, &name) {
            Ok(path) => path,
            Err(ArchiveError::Unsupported(_)) => {
                damage.long += 1;
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let reserved = number < self.v.first_inode;
        let inode = if self.folders.contains(&number) {
            Err(Problem::of(bad(
                "the same folder is in another place as well",
            ))?)
        } else if reserved {
            Err(Problem::of(bad(&format!(
                "inode {number} is reserved for the file system itself"
            )))?)
        } else {
            apart(Inode::read(ix, self.v, number))?
        };
        let id = match inode {
            Ok(inode) => self.publish(ix, path, raw, kind, inode)?,
            Err(problem) => {
                let details = vec![FormatDetail::new("Inode", number.to_string())];
                let id = ix.add(path, raw, 0, vec![problem.piece(None)], details)?;
                let row = ix.row_mut(id);
                (row.kind, row.is_directory) = match kind {
                    2 => (EntryKind::Directory, true),
                    3..=6 => (EntryKind::Special, false),
                    _ => (EntryKind::File, false),
                };
                id
            }
        };
        ix.retain(2 * size_of::<(EntryId, u64)>() as u64)?;
        self.items.push((id, number));
        if !valid {
            self.odd += 1;
        } else if encrypted {
            ix.row_mut(id)
                .warnings
                .push("The name is encrypted, so ArcForge shows the number of the item.".into());
        }
        Ok(())
    }

    /// Who gets the blocks of an inode: nobody for one that had a name before.
    fn owner(&self, inode: &Inode) -> Option<u64> {
        (!self.files.contains_key(&inode.number)).then_some(inode.number)
    }

    /// The contents of an item, and the target of a link as text.
    fn contents(
        &mut self,
        ix: &mut Index<'_>,
        inode: &Inode,
        attributes: &Attributes,
    ) -> Result<(Vec<Piece>, Option<String>), ArchiveError> {
        match inode.kind() {
            0x8000 if inode.flags & INLINE != 0 => {
                let data = attributes::inline(inode, attributes)?;
                Ok((vec![Piece::Ready(data)], None))
            }
            0x8000 => {
                let owner = self.owner(inode);
                blocks::read(ix, self.v, inode, owner).map(|pieces| (pieces, None))
            }
            0xa000 => {
                let target = self.target(ix, inode, attributes)?;
                let text = String::from_utf8(target.clone()).ok();
                Ok((vec![Piece::Ready(target)], text))
            }
            _ => Ok((Vec::new(), None)),
        }
    }

    fn target(
        &mut self,
        ix: &mut Index<'_>,
        inode: &Inode,
        attributes: &Attributes,
    ) -> Result<Vec<u8>, ArchiveError> {
        if inode.size == 0 || inode.size > self.v.block {
            return Err(bad("the target of the link has a wrong length"));
        }
        if inode.flags & INLINE != 0 {
            return attributes::inline(inode, attributes);
        }
        // A target of up to 59 bytes takes the place of the block map.
        if inode.size < 60 && inode.flags & EXTENTS == 0 {
            return Ok(inode.map()[..inode.size as usize].to_vec());
        }
        let owner = self.owner(inode);
        let mut target = Vec::new();
        for piece in blocks::read(ix, self.v, inode, owner)? {
            match piece {
                Piece::Source(area) => target.extend_from_slice(&ix.read(area)?),
                _ => return Err(bad("the target of the link is missing")),
            }
        }
        Ok(target)
    }

    fn publish(
        &mut self,
        ix: &mut Index<'_>,
        path: String,
        raw: &[u8],
        kind: u8,
        inode: Inode,
    ) -> Result<EntryId, ArchiveError> {
        let attributes = attributes::read(ix, self.v, &mut self.attributes, &inode)?;
        let known = self.files.get(&inode.number).cloned();
        let mut target = None;
        let problem = match (&known, inode.unsupported(self.v)) {
            (Some((_, Some(problem))), _) => Err(problem.clone()),
            (_, Some(problem)) => {
                // Its blocks are not read, but no other item can have them.
                let _ = apart(self.contents(ix, &inode, &attributes))?;
                Err(problem)
            }
            _ => apart(self.contents(ix, &inode, &attributes))?.map(|(pieces, text)| {
                target = text;
                pieces
            }),
        };
        let (pieces, problem) = match problem {
            Ok(pieces) => (pieces, None),
            Err(problem) => {
                // A size past every limit is a part of the damage.
                let size =
                    (inode.kind() == 0x8000 && inode.size <= blocks::MOST).then_some(inode.size);
                (vec![problem.clone().piece(size)], Some(problem))
            }
        };
        let links = le16(&inode.data, 26);
        let mut details = vec![
            FormatDetail::new("Inode", inode.number.to_string()),
            FormatDetail::new("Flags", format!("0x{:08X}", inode.flags)),
        ];
        if inode.kind() != 0x4000 && links > 1 {
            details.push(FormatDetail::new(
                "Hard links",
                format!("{links} names of this file on the volume"),
            ));
        }
        if let Some((major, minor)) = inode.device() {
            details.push(FormatDetail::new("Device", format!("{major}, {minor}")));
        }
        if !attributes.names.is_empty() {
            let shown: Vec<String> = attributes
                .names
                .iter()
                .map(|(name, size)| format!("{name} ({size} bytes)"))
                .collect();
            ix.retain(shown.iter().map(|text| text.len() as u64 + 24).sum())?;
            details.push(FormatDetail::list("Extended attributes", shown));
        }
        let (uid, gid) = inode.owner();
        let meta = unix::Inode {
            mode: inode.mode,
            uid,
            gid,
            modified: None,
            device: None,
        };
        let id = meta.publish_with(ix, path.clone(), raw, inode.at, pieces, details)?;
        let row = ix.row_mut(id);
        row.modified_time.utc_seconds = Some(inode.modified());
        row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        if let Some(EntryLink::Symbolic { target: shown, .. }) = &mut row.link {
            *shown = target;
        }
        if let Some(problem) = attributes.problem {
            row.warnings
                .push(format!("Not all of it can be shown: {problem}."));
        }
        // The type is stored twice. Linux goes by the inode.
        let expected = match inode.kind() {
            0x8000 => 1,
            0x4000 => 2,
            0x2000 => 3,
            0x6000 => 4,
            0x1000 => 5,
            0xc000 => 6,
            _ => 7,
        };
        if kind != 0 && kind != expected {
            row.warnings
                .push("Its folder gives it another type than its inode.".into());
        }
        if inode.kind() == 0x4000 {
            if inode.flags & ENCRYPTED != 0 {
                row.warnings.push(KEY.into());
            }
            ix.retain((size_of::<Folder>() + inode.data.len() + path.len() + 32) as u64)?;
            self.folders.insert(inode.number);
            self.queue.push_back(Folder {
                inode,
                path,
                entry: Some(id),
            });
        } else if let Some((source, _)) = known {
            if inode.kind() == 0x8000 {
                row.link = Some(EntryLink::HardLink { source });
            }
        } else {
            ix.retain(64)?;
            self.files.insert(inode.number, (id, problem));
        }
        Ok(id)
    }
}
