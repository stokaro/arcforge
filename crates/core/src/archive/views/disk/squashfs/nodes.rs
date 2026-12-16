//! Parse complete inode records in table order. Directory entries must
//! point to the beginning of a record and repeat its number and type.
use super::super::super::index::Ranges;
use super::super::{filesystem, unix::Inode};
use super::{
    ArchiveError, Index, Piece, Span, bad,
    files::{File, Files},
    le16, le32,
    table::Table,
    wide,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(super) struct Tree<'a> {
    pub count: u64,
    pub page: u64,
    pub root: u64,
    pub ids: &'a [u8],
    pub indices: &'a [u8],
    pub nodes: &'a Table,
    pub dirs: &'a Table,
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
        Ok(wide(self.take(8)?, 0))
    }
    fn no_xattr(&mut self) -> Result<(), ArchiveError> {
        if self.word()? != u32::MAX as u64 {
            return Err(bad("unexpected SquashFS extended attributes"));
        }
        Ok(())
    }
}

struct Directory {
    reference: u64,
    length: u64,
    parent: u64,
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
    links: u64,
    inode: Inode,
    data: Content<'a>,
}

fn base_kind(tag: u64) -> Result<(u64, bool), ArchiveError> {
    match tag {
        1..=7 => Ok((tag, false)),
        8..=14 => Ok((tag - 7, true)),
        _ => Err(bad("invalid SquashFS inode type")),
    }
}
const NONE: u64 = u32::MAX as u64;
impl<'a> Tree<'a> {
    fn id(&self, n: u64) -> Result<u32, ArchiveError> {
        if n >= self.ids.len() as u64 / 4 {
            return Err(bad("invalid SquashFS user or group index"));
        }
        Ok(le32(self.ids, 4 * n as usize) as u32)
    }

    fn inode(
        &self,
        ix: &mut Index<'_>,
        bytes: &mut Fields<'a>,
        files: &mut Files,
    ) -> Result<Node<'a>, ArchiveError> {
        let (kind, extended) = base_kind(bytes.short()?)?;
        let bits = bytes.short()?;
        let uid = self.id(bytes.short()?)?;
        let gid = self.id(bytes.short()?)?;
        let modified = Some(bytes.word()? as u32);
        let number = bytes.word()?;
        if bits > 0o7777 || number == 0 || number > self.count {
            return Err(bad("invalid SquashFS mode or inode number"));
        }
        let mode = bits as u32
            | [0, 0x4000, 0x8000, 0xa000, 0x6000, 0x2000, 0x1000, 0xc000][kind as usize];
        let mut inode = Inode {
            mode,
            uid,
            gid,
            modified,
            device: None,
        };
        let links;
        let data = match kind {
            1 => {
                let (block, size, parent, offset, indices);
                if extended {
                    links = bytes.word()?;
                    size = bytes.word()?;
                    block = bytes.word()?;
                    parent = bytes.word()?;
                    indices = bytes.short()?;
                    offset = bytes.short()?;
                    bytes.no_xattr()?;
                } else {
                    block = bytes.word()?;
                    links = bytes.word()?;
                    size = bytes.short()?;
                    offset = bytes.short()?;
                    parent = bytes.word()?;
                    indices = 0;
                }
                let length = size
                    .checked_sub(3)
                    .ok_or_else(|| bad("short SquashFS directory"))?;
                let reference = (block << 16) | offset;
                let start = if length != 0 {
                    self.dirs.location(reference)?
                } else {
                    0
                };
                if length > (self.dirs.data.len() - start) as u64 || links < 2 {
                    return Err(bad("invalid SquashFS directory size"));
                }
                let mut previous = 0;
                for _ in 0..indices {
                    ix.check()?;
                    let relative = bytes.word()?;
                    let location = bytes.word()?;
                    let n = bytes.word()? + 1;
                    if n > 256
                        || relative >= length
                        || relative <= previous
                        || self.dirs.location(location << 16)?
                            != (start + relative as usize) / 8192 * 8192
                    {
                        return Err(bad("invalid SquashFS directory index"));
                    }
                    bytes.take(n)?;
                    previous = relative;
                }
                Content::Directory(Directory {
                    reference,
                    length,
                    parent,
                })
            }
            2 => {
                let (start, size, fragment, offset);
                if extended {
                    start = bytes.long()?;
                    size = bytes.long()?;
                    let sparse = bytes.long()?;
                    if sparse > size {
                        return Err(bad("invalid sparse SquashFS length"));
                    }
                    links = bytes.word()?;
                    fragment = bytes.word()?;
                    offset = bytes.word()?;
                    bytes.no_xattr()?;
                } else {
                    start = bytes.word()?;
                    fragment = bytes.word()?;
                    offset = bytes.word()?;
                    size = bytes.word()?;
                    links = 1;
                }
                let tail = (fragment != NONE).then_some((fragment as usize, offset));
                let count = if tail.is_some() {
                    size / self.page
                } else {
                    size.div_ceil(self.page)
                };
                let file = File {
                    start,
                    size,
                    tail,
                    lengths: bytes.take(count * 4)?,
                };
                files.register(ix, &file)?;
                Content::File(file)
            }
            3 => {
                links = bytes.word()?;
                let n = bytes.word()?;
                if !(1..=4096).contains(&n) {
                    return Err(bad("invalid SquashFS symbolic link length"));
                }
                let target = bytes.take(n)?;
                if extended {
                    bytes.no_xattr()?
                }
                Content::Link(target)
            }
            _ => {
                links = bytes.word()?;
                if matches!(kind, 4 | 5) {
                    inode.device = Some(bytes.word()? as u32);
                }
                if extended {
                    bytes.no_xattr()?
                }
                Content::Special
            }
        };
        if links == 0 {
            return Err(bad("SquashFS inode has no links"));
        }
        Ok(Node {
            number,
            kind,
            links,
            inode,
            data,
        })
    }

    pub fn list(&self, ix: &mut Index<'_>, files: &mut Files) -> Result<(), ArchiveError> {
        let mut fields = Fields(&self.nodes.data);
        let mut records = BTreeMap::new();
        let mut numbers = BTreeSet::new();
        while !fields.0.is_empty() {
            ix.check()?;
            ix.retain(384)?;
            let pos = self.nodes.data.len() - fields.0.len();
            let node = self.inode(ix, &mut fields, files)?;
            if !numbers.insert(node.number) {
                return Err(bad("duplicate SquashFS inode number"));
            }
            if !self.indices.is_empty()
                && self
                    .nodes
                    .location(wide(self.indices, 8 * (node.number - 1) as usize))?
                    != pos
            {
                return Err(bad("incorrect SquashFS export table reference"));
            }
            records.insert(pos, node);
        }
        if records.len() as u64 != self.count {
            return Err(bad("inconsistent SquashFS inode count"));
        }
        files.finish()?;
        let root = self.nodes.location(self.root)?;
        let mut queue = VecDeque::from([(root, String::new())]);
        let mut seen = BTreeMap::from([(root, 1u64)]);
        let mut regions = Ranges::default();
        while let Some((pos, path)) = queue.pop_front() {
            ix.check()?;
            let parent = records
                .get(&pos)
                .ok_or_else(|| bad("unknown SquashFS directory inode"))?;
            let Content::Directory(dir) = &parent.data else {
                return Err(bad("expected SquashFS directory"));
            };
            let mut rows = if dir.length == 0 {
                Fields(&[])
            } else {
                let begin = self.dirs.location(dir.reference)?;
                regions.add(Span {
                    at: begin as u64,
                    len: dir.length,
                })?;
                Fields(&self.dirs.data[begin..begin + dir.length as usize])
            };
            let mut subdirs = 0;
            let mut last = "";
            while !rows.0.is_empty() {
                let count = rows.word()? + 1;
                if count > 256 {
                    return Err(bad("invalid SquashFS directory group size"));
                }
                ix.check_count(count)?;
                let block = rows.word()?;
                let base = rows.word()?;
                for _ in 0..count {
                    let reference = (block << 16) | rows.short()?;
                    let number = base as i64 + rows.short()? as i16 as i64;
                    let typ = rows.short()?;
                    let len = rows.short()? + 1;
                    if len > 256 {
                        return Err(bad("overlong SquashFS name"));
                    }
                    let raw = rows.take(len)?;
                    let name = std::str::from_utf8(raw).map_err(|_| {
                        ArchiveError::Unsupported("ArcForge needs UTF-8 SquashFS names.".into())
                    })?;
                    if last >= name {
                        return Err(bad("duplicate or unordered SquashFS name"));
                    }
                    last = name;
                    let child = filesystem::unix_path(&path, name)?;
                    let pos = self.nodes.location(reference)?;
                    let node = records
                        .get(&pos)
                        .ok_or_else(|| bad("unknown SquashFS inode"))?;
                    if node.number as i64 != number || node.kind != typ {
                        return Err(bad("SquashFS directory disagrees with inode"));
                    }
                    let visits = seen.entry(pos).or_default();
                    *visits += 1;
                    let pieces = match &node.data {
                        Content::Directory(next) => {
                            if *visits != 1 || next.parent != parent.number {
                                return Err(bad("cyclic or misplaced SquashFS directory"));
                            }
                            subdirs += 1;
                            ix.retain(128 + child.len() as u64)?;
                            queue.push_back((pos, child.clone()));
                            Vec::new()
                        }
                        Content::Link(data) => vec![Piece::Ready(data.to_vec())],
                        Content::File(file) => files.pieces(ix, file)?,
                        Content::Special => Vec::new(),
                    };
                    node.inode.publish(ix, child, raw, reference, pieces)?;
                }
            }
            if parent.links != subdirs + 2 {
                return Err(bad("wrong SquashFS directory link count"));
            }
        }
        for (pos, node) in &records {
            let expected = if node.kind == 1 { 1 } else { node.links };
            if seen.get(pos) != Some(&expected) {
                return Err(bad("missing or repeated SquashFS entry"));
            }
        }
        Ok(())
    }
}
