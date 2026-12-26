//! Follow the tree from the root inode. A directory entry must point to an
//! inode of its type, and repeat its number.
use super::super::super::index::Ranges;
use super::super::{filesystem, unix::Inode};
use super::attributes::Attributes;
use super::{
    ArchiveError, Index, Piece, Span, bad,
    files::{File, Files},
    le16, le32, le64,
    table::Table,
};
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, VecDeque};

pub(super) struct Tree<'a> {
    /// How many inodes the image has.
    pub count: u64,
    pub root: u64,
    pub ids: &'a [u8],
    pub nodes: &'a Table,
    pub dirs: &'a Table,
    pub files: Files,
    pub attributes: Attributes,
    /// Names that are not UTF-8.
    pub unreadable: u64,
    /// The files with blocks. A small image can have a long file with many
    /// names, so its blocks are not looked at again for each of them.
    pub names: HashMap<usize, Names>,
}

pub(super) enum Names {
    One,
    /// The pieces of the file, once they are known.
    Several(Option<Vec<Piece>>),
}

struct Fields<'a>(&'a [u8]);
impl<'a> Fields<'a> {
    fn take(&mut self, len: u64) -> Result<&'a [u8], ArchiveError> {
        if len > self.0.len() as u64 {
            return Err(bad("short SquashFS metadata record"));
        }
        let (part, rest) = self.0.split_at(len as usize);
        self.0 = rest;
        Ok(part)
    }
    fn short(&mut self) -> Result<u64, ArchiveError> {
        Ok(le16(self.take(2)?, 0))
    }
    fn word(&mut self) -> Result<u64, ArchiveError> {
        Ok(le32(self.take(4)?, 0))
    }
    fn long(&mut self) -> Result<u64, ArchiveError> {
        Ok(le64(self.take(8)?, 0))
    }
}

struct Directory {
    reference: u64,
    length: u64,
}
enum Content<'a> {
    Directory(Directory),
    File(File<'a>),
    Link(&'a [u8]),
    Special,
}
struct Node<'a> {
    number: u64,
    kind: u64,
    inode: Inode,
    data: Content<'a>,
    attributes: u64,
}

/// A name in a directory.
struct Row<'a> {
    path: String,
    name: &'a [u8],
    reference: u64,
    node: usize,
}

/// What an entry of [`Tree::names`] takes.
const NAME: u64 = 2 * size_of::<(usize, Names)>() as u64;

const DIRECTORY: u64 = 1;
const NONE: u64 = u32::MAX as u64;

fn base_kind(tag: u64) -> Result<(u64, bool), ArchiveError> {
    match tag {
        1..=7 => Ok((tag, false)),
        8..=14 => Ok((tag - 7, true)),
        _ => Err(bad("invalid SquashFS inode type")),
    }
}

impl<'a> Tree<'a> {
    fn id(&self, n: u64) -> Result<u32, ArchiveError> {
        if n >= self.ids.len() as u64 / 4 {
            return Err(bad("invalid SquashFS user or group index"));
        }
        Ok(le32(self.ids, 4 * n as usize) as u32)
    }

    fn node(&self, at: usize) -> Result<Node<'a>, ArchiveError> {
        let nodes: &'a Table = self.nodes;
        let mut bytes = Fields(&nodes.data[at..]);
        let (kind, extended) = base_kind(bytes.short()?)?;
        let bits = bytes.short()?;
        let uid = self.id(bytes.short()?)?;
        let gid = self.id(bytes.short()?)?;
        let modified = Some(bytes.word()? as u32);
        let number = bytes.word()?;
        let mode = (bits & 0o7777) as u32
            | [0, 0x4000, 0x8000, 0xa000, 0x6000, 0x2000, 0x1000, 0xc000][kind as usize];
        let mut inode = Inode {
            mode,
            uid,
            gid,
            modified,
            device: None,
        };
        let mut attributes = NONE;
        let data = match kind {
            DIRECTORY => {
                let (block, size, offset);
                if extended {
                    bytes.word()?; // links
                    size = bytes.word()?;
                    block = bytes.word()?;
                    bytes.word()?; // parent
                    bytes.short()?; // entries of an index for a faster search
                    offset = bytes.short()?;
                    attributes = bytes.word()?;
                } else {
                    block = bytes.word()?;
                    bytes.word()?; // links
                    size = bytes.short()?;
                    offset = bytes.short()?;
                }
                // The size counts the "." and ".." that the image leaves out.
                let length = size
                    .checked_sub(3)
                    .ok_or_else(|| bad("short SquashFS directory"))?;
                Content::Directory(Directory {
                    reference: (block << 16) | offset,
                    length,
                })
            }
            2 => {
                let (start, size, fragment, offset);
                if extended {
                    start = bytes.long()?;
                    size = bytes.long()?;
                    bytes.long()?; // zeros that are not stored
                    bytes.word()?; // links
                    fragment = bytes.word()?;
                    offset = bytes.word()?;
                    attributes = bytes.word()?;
                } else {
                    start = bytes.word()?;
                    fragment = bytes.word()?;
                    offset = bytes.word()?;
                    size = bytes.word()?;
                }
                let tail = (fragment != NONE).then_some((fragment as usize, offset));
                let page = self.files.page();
                let count = if tail.is_some() {
                    size / page
                } else {
                    size.div_ceil(page)
                };
                let lengths = count
                    .checked_mul(4)
                    .ok_or_else(|| bad("SquashFS file size"))?;
                Content::File(File {
                    start,
                    size,
                    tail,
                    lengths: bytes.take(lengths)?,
                })
            }
            3 => {
                bytes.word()?; // links
                let n = bytes.word()?;
                if !(1..=65535).contains(&n) {
                    return Err(bad("invalid SquashFS symbolic link length"));
                }
                let target = bytes.take(n)?;
                if extended {
                    attributes = bytes.word()?;
                }
                Content::Link(target)
            }
            _ => {
                bytes.word()?; // links
                if matches!(kind, 4 | 5) {
                    inode.device = Some(bytes.word()? as u32);
                }
                if extended {
                    attributes = bytes.word()?;
                }
                Content::Special
            }
        };
        Ok(Node {
            number,
            kind,
            inode,
            data,
            attributes,
        })
    }

    pub fn list(mut self, ix: &mut Index<'_>) -> Result<(), ArchiveError> {
        let rows = self.walk(ix)?;
        for row in rows {
            ix.check()?;
            let node = self.node(row.node)?;
            let pieces = match &node.data {
                Content::Link(target) => vec![Piece::Ready(target.to_vec())],
                Content::File(file) => match self.names.get_mut(&row.node) {
                    Some(Names::Several(Some(known))) => Files::again(ix, known)?,
                    Some(Names::Several(known)) => {
                        let pieces = self.files.pieces(ix, file)?;
                        ix.retain(size_of_val(pieces.as_slice()) as u64)?;
                        *known = Some(Files::again(ix, &pieces)?);
                        pieces
                    }
                    _ => self.files.pieces(ix, file)?,
                },
                Content::Directory(_) | Content::Special => Vec::new(),
            };
            let details = if node.attributes == NONE {
                Vec::new()
            } else {
                self.attributes.of(ix, node.attributes)?
            };
            node.inode
                .publish_with(ix, row.path, row.name, row.reference, pieces, details)?;
        }
        if self.unreadable != 0 {
            ix.warnings.push(format!(
                "{} not UTF-8. ArcForge shows “�” for each byte that it cannot read.",
                match self.unreadable {
                    1 => "One name is".to_owned(),
                    n => format!("{n} names are"),
                }
            ));
        }
        self.attributes.finish(ix);
        Ok(())
    }

    /// Every name of the tree. Reading them all first shows how much of each
    /// fragment the files use.
    fn walk(&mut self, ix: &mut Index<'_>) -> Result<Vec<Row<'a>>, ArchiveError> {
        let root = self.nodes.location(self.root)?;
        let mut rows = Vec::new();
        let mut queue = VecDeque::from([(root, String::new())]);
        let mut seen = BTreeSet::from([root]);
        let mut regions = Ranges::default();
        while let Some((at, path)) = queue.pop_front() {
            ix.check()?;
            let Content::Directory(dir) = self.node(at)?.data else {
                return Err(bad("expected SquashFS directory"));
            };
            if dir.length == 0 {
                continue;
            }
            let begin = self.dirs.location(dir.reference)?;
            let area = Span {
                at: begin as u64,
                len: dir.length,
            };
            let dirs: &'a Table = self.dirs;
            let mut names = Fields(
                dirs.data
                    .get(begin..begin + dir.length as usize)
                    .ok_or_else(|| bad("invalid SquashFS directory size"))?,
            );
            // Directories that share their names would repeat them without
            // end.
            regions.add(area)?;
            while !names.0.is_empty() {
                let count = names.word()? + 1;
                if count > 256 {
                    return Err(bad("invalid SquashFS directory group size"));
                }
                ix.check_count(rows.len() as u64 + count)?;
                let block = names.word()?;
                let base = names.word()?;
                for _ in 0..count {
                    let reference = (block << 16) | names.short()?;
                    let number = base as i64 + names.short()? as i16 as i64;
                    let kind = names.short()?;
                    let len = names.short()? + 1;
                    let raw = names.take(len)?;
                    let name = String::from_utf8_lossy(raw);
                    if matches!(name, std::borrow::Cow::Owned(_)) {
                        self.unreadable += 1;
                    }
                    let child = filesystem::unix_path(&path, &name)?;
                    let at = self.nodes.location(reference)?;
                    let node = self.node(at)?;
                    if node.number as i64 != number || node.kind != kind {
                        return Err(bad("SquashFS directory disagrees with inode"));
                    }
                    if node.number == 0 || node.number > self.count {
                        return Err(bad("invalid SquashFS inode number"));
                    }
                    match &node.data {
                        Content::Directory(_) => {
                            if !seen.insert(at) {
                                return Err(bad("cyclic or repeated SquashFS directory"));
                            }
                            ix.retain(128 + child.len() as u64)?;
                            queue.push_back((at, child.clone()));
                        }
                        Content::File(file) if file.lengths.is_empty() => {
                            self.files.register(ix, file)?;
                        }
                        Content::File(file) => {
                            ix.retain(NAME)?;
                            match self.names.entry(at) {
                                Entry::Vacant(new) => {
                                    new.insert(Names::One);
                                    self.files.register(ix, file)?;
                                }
                                Entry::Occupied(mut known) => {
                                    known.insert(Names::Several(None));
                                }
                            }
                        }
                        Content::Link(_) | Content::Special => {}
                    }
                    ix.retain((size_of::<Row<'_>>() + child.len()) as u64)?;
                    rows.push(Row {
                        path: child,
                        name: raw,
                        reference,
                        node: at,
                    });
                }
            }
        }
        Ok(rows)
    }
}
