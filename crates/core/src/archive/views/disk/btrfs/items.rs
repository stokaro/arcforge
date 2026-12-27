//! Inodes and the names in folders.
use super::super::super::index::{Index, Piece, bad, le16, le32, le64};
use super::super::tree::{Facts, Name, Part};
use super::nodes::{Items, Root, location};
use super::volume::{FIRST, Id, Volume};
use super::{ArchiveError, FormatDetail, data, reason};

const INODE: u8 = 0x01;
const ATTRIBUTE: u8 = 0x18;
const INDEX: u8 = 0x60;
const ROOT_ITEM: u8 = 0x84;
/// How many names are read at a time.
const NAMES: usize = 1024;
/// How many extended attributes are shown.
const ATTRIBUTES: usize = 256;

pub(super) struct Inode {
    id: Id,
    /// Its tree. The place of a subvolume that is not there has none.
    root: Option<Root>,
    facts: Facts,
    /// Its data has checksums.
    checked: bool,
}

/// The parts of an item that names something: the key of that, the type, the
/// name, and the data behind it. Names with the same hash are in one item.
struct Record<'a> {
    location: (u64, u8, u64),
    kind: u8,
    name: &'a [u8],
    data: &'a [u8],
}

fn record<'a>(bytes: &mut &'a [u8]) -> Option<Record<'a>> {
    let (header, rest) = bytes.split_at_checked(30)?;
    let (name, rest) = rest.split_at_checked(le16(header, 27) as usize)?;
    let (data, rest) = rest.split_at_checked(le16(header, 25) as usize)?;
    *bytes = rest;
    Some(Record {
        location: location(header),
        kind: header[29],
        name,
        data,
    })
}

impl Inode {
    pub fn read(ix: &mut Index<'_>, v: &mut Volume, id: Id) -> Result<Self, ArchiveError> {
        /// The data has no checksums.
        const UNCHECKED: u64 = 1;
        if id.gone != 0 {
            return Self::gone(ix, v, id);
        }
        let subvolume = v.subvolumes.get(&id.tree);
        let root = subvolume
            .ok_or_else(|| bad("the volume does not have its subvolume"))?
            .root;
        let all = |kind| Items::new(root, (id.inode, kind, 0), (id.inode, kind, u64::MAX));
        let mut items = all(INODE);
        let item = items.next(&mut v.trees(ix))??;
        let item = item
            .filter(|item| item.bytes().len() >= 160)
            .ok_or_else(|| bad("the volume does not have its inode"))?;
        let b = item.bytes();
        let mode = le32(b, 52) as u32;
        let size = le64(b, 16);
        if size > i64::MAX as u64 {
            return Err(bad("its size is more than a file can have"));
        }
        if !matches!(
            mode & 0xf000,
            0x8000 | 0x4000 | 0xa000 | 0x1000 | 0x2000 | 0x6000 | 0xc000
        ) {
            return Err(bad("its inode has an unknown file type"));
        }
        let device = matches!(mode & 0xf000, 0x2000 | 0x6000).then(|| {
            let number = le64(b, 56);
            (number >> 20, number & 0xf_ffff)
        });
        let mut facts = Facts {
            at: item.place(),
            mode,
            uid: le32(b, 44) as u32,
            gid: le32(b, 48) as u32,
            links: le32(b, 40),
            size,
            modified: (le64(b, 136) as i64, le32(b, 144) as u32),
            device,
            ..Facts::default()
        };
        if facts.modified.1 >= 1_000_000_000 {
            facts.modified.1 = 0;
        }
        if id.inode == FIRST {
            facts.details = v.about(id.tree);
        }
        let checked = le64(b, 64) & UNCHECKED == 0;
        if mode & 0xf000 == 0x8000 && !checked && size != 0 {
            let note = "None. The volume keeps none for the data of this file.";
            facts
                .details
                .push(FormatDetail::new("Checksums", note.into()));
        }
        let mut names = Vec::new();
        let mut items = all(ATTRIBUTE);
        while names.len() < ATTRIBUTES {
            let item = match items.next(&mut v.trees(ix))? {
                Ok(Some(item)) => item,
                Ok(None) => break,
                Err(error) => {
                    let problem = reason(error);
                    facts.warnings.push(format!(
                        "Not all of its attributes can be shown: {problem}."
                    ));
                    break;
                }
            };
            let mut bytes = item.bytes();
            while let Some(record) = record(&mut bytes).filter(|_| names.len() < ATTRIBUTES) {
                let name = String::from_utf8_lossy(record.name);
                names.push(format!("{name} ({} bytes)", record.data.len()));
            }
        }
        if !names.is_empty() {
            ix.retain(names.iter().map(|name| name.len() as u64 + 24).sum())?;
            facts
                .details
                .push(FormatDetail::list("Extended attributes", names));
        }
        Ok(Self {
            id,
            root: Some(root),
            facts,
            checked,
        })
    }

    /// Linux shows an empty folder where a snapshot has the name of a subvolume.
    fn gone(ix: &mut Index<'_>, v: &mut Volume, id: Id) -> Result<Self, ArchiveError> {
        let folder = Self::read(ix, v, Id { gone: 0, ..id })?;
        let facts = Facts {
            mode: 0x4000 | 0o755,
            links: 1,
            details: vec![FormatDetail::new(
                "Subvolume",
                "Not a part of the snapshot. Its folder is empty.".into(),
            )],
            ..folder.facts
        };
        Ok(Self {
            id,
            root: None,
            facts,
            checked: true,
        })
    }

    /// Its facts, once: the walker asks for them again for a folder only.
    pub fn facts(&self) -> Facts {
        let facts = &self.facts;
        Facts {
            details: facts.details.clone(),
            warnings: facts.warnings.clone(),
            unread: None,
            ..*facts
        }
    }

    pub fn contents(&self, ix: &mut Index<'_>, v: &mut Volume) -> Result<Vec<Piece>, ArchiveError> {
        let root = self.root.ok_or_else(|| bad("it has no data"))?;
        data::contents(ix, v, self.id, (root, self.facts.size, self.checked))
    }

    /// The target of a link, which is always in its item.
    pub fn target(&self, ix: &mut Index<'_>, v: &mut Volume) -> Result<Vec<u8>, ArchiveError> {
        match self.contents(ix, v)?.as_slice() {
            [Piece::Source(area)] => ix.read(*area),
            _ => Err(bad("the target of the link has a wrong length")),
        }
    }
}

/// The names that are left of a folder.
pub(super) struct Folder {
    id: Id,
    items: Option<Items>,
}

impl Folder {
    pub fn open(inode: &Inode) -> Self {
        let Id { inode: number, .. } = inode.id;
        Self {
            id: inode.id,
            items: inode
                .root
                .map(|root| Items::new(root, (number, INDEX, 0), (number, INDEX, u64::MAX))),
        }
    }

    pub fn next(
        &mut self,
        ix: &mut Index<'_>,
        v: &mut Volume,
    ) -> Result<Option<Part<Id>>, ArchiveError> {
        let Some(items) = &mut self.items else {
            return Ok(None);
        };
        let mut part = Part {
            names: Vec::new(),
            problem: None,
        };
        while part.names.len() < NAMES {
            let item = match items.next(&mut v.trees(ix))? {
                Ok(Some(item)) => item,
                Ok(None) => {
                    self.items = None;
                    break;
                }
                Err(error) => {
                    part.problem = Some(reason(error));
                    break;
                }
            };
            let mut bytes = item.bytes();
            let found = record(&mut bytes);
            let name = found.and_then(|found| {
                let id = place(v, self.id, item.key.2, &found)?;
                Some(Name {
                    id,
                    kind: kind(found.kind),
                    raw: found.name.to_vec(),
                })
            });
            match name {
                Some(name) => part.names.push(name),
                None => part.problem = Some("one of its names has a wrong record".into()),
            }
        }
        let is_end = self.items.is_none() && part.names.is_empty() && part.problem.is_none();
        Ok((!is_end).then_some(part))
    }
}

/// What the name at `index` of a folder is the name of.
fn place(v: &Volume, folder: Id, index: u64, found: &Record<'_>) -> Option<Id> {
    match found.location {
        (inode, INODE, _) => Some(Id {
            tree: folder.tree,
            inode,
            gone: 0,
        }),
        (tree, ROOT_ITEM, _) => {
            let own = v.names.get(&(folder.tree, tree));
            let is_own = own.is_some_and(|(inode, name)| {
                *inode == folder.inode && name.as_slice() == found.name
            });
            Some(if is_own {
                Id {
                    tree,
                    inode: FIRST,
                    gone: 0,
                }
            } else {
                Id {
                    gone: index.max(1),
                    ..folder
                }
            })
        }
        _ => None,
    }
}

/// The bits of the mode for the type in a folder.
fn kind(number: u8) -> Option<u32> {
    Some(match number {
        1 => 0x8000,
        2 => 0x4000,
        3 => 0x2000,
        4 => 0x6000,
        5 => 0x1000,
        6 => 0xc000,
        7 => 0xa000,
        _ => return None,
    })
}
