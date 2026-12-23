//! The records of an APFS file-system tree as paths. Inodes, directory
//! entries, file extents and extended attributes are collected first; every
//! inode must then be reached from the root folder or the private folder,
//! with as many entries as its link count and as many children as its
//! folder count.
use super::super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::super::filesystem;
use super::super::mac::{self, Fork, Run, Value};
use super::super::unix::Inode;
use super::{CASE_INSENSITIVE, Container, FSTREE, NORMALIZATION_INSENSITIVE, Volume, btree};
use crate::archive::{ArchiveError, EntryKind, FormatDetail};
use std::collections::{BTreeMap, HashMap, VecDeque};

const ROOT_PARENT: u64 = 1;
const ROOT: u64 = 2;
const PRIVATE: u64 = 3;
const ID_MASK: u64 = 0x0fff_ffff_ffff_ffff;
const INODE: u64 = 3;
const XATTR: u64 = 4;
const SIBLING_LINK: u64 = 5;
const DSTREAM_ID: u64 = 6;
const CRYPTO_STATE: u64 = 7;
const FILE_EXTENT: u64 = 8;
const DIR_REC: u64 = 9;
const DIR_STATS: u64 = 10;
const SIBLING_MAP: u64 = 12;
const FILE_INFO: u64 = 13;
const SPARSE: u64 = 0x200;
const SYMLINK: &str = "com.apple.fs.symlink";

struct Node {
    parent: u64,
    stream: u64,
    modified: u64,
    flags: u64,
    /// Children of a folder, links to a file.
    count: u64,
    bsd_flags: u64,
    uid: u32,
    gid: u32,
    mode: u32,
    size: Option<u64>,
    finder_info: Option<[u8; 32]>,
    device: Option<u32>,
}

impl Node {
    fn inode(&self) -> Inode {
        Inode {
            mode: self.mode,
            uid: self.uid,
            gid: self.gid,
            modified: u32::try_from(self.modified / 1_000_000_000)
                .ok()
                .filter(|&t| t > 0),
            device: self.device,
        }
    }
    fn folder(&self) -> bool {
        self.mode & 0xf000 == 0x4000
    }
}

struct Entry {
    parent: u64,
    raw: Vec<u8>,
    name: String,
    file: u64,
    kind: u64,
}

enum Data {
    Embedded(Vec<u8>, Span),
    Stream(u64, u64),
}

#[derive(Default)]
struct Records {
    nodes: HashMap<u64, Node>,
    entries: Vec<Entry>,
    extents: HashMap<u64, Vec<(u64, u64, u64)>>,
    attributes: HashMap<u64, Vec<(String, u64, Data)>>,
}

/// The fields after a value's fixed part: (type, data) pairs.
fn xfields(b: &[u8]) -> Result<Vec<(u8, &[u8])>, ArchiveError> {
    if b.is_empty() {
        return Ok(Vec::new());
    }
    if b.len() < 4 {
        return Err(bad("short APFS extended fields"));
    }
    let count = le16(b, 0) as usize;
    let mut at = 4 + 4 * count;
    if b.len() < at {
        return Err(bad("short APFS extended fields"));
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let size = le16(b, 4 + 4 * i + 2) as usize;
        let data = b
            .get(at..at + size)
            .ok_or_else(|| bad("APFS extended field outside its record"))?;
        out.push((b[4 + 4 * i], data));
        at += size.next_multiple_of(8);
    }
    Ok(out)
}

/// A NUL-terminated UTF-8 name of `len` bytes with the NUL.
pub(super) fn name(b: &[u8], len: usize) -> Result<(&[u8], &str), ArchiveError> {
    let raw = b
        .get(..len)
        .and_then(|raw| raw.strip_suffix(b"\0"))
        .ok_or_else(|| bad("invalid APFS name"))?;
    let text = std::str::from_utf8(raw).map_err(|_| bad("invalid APFS name"))?;
    Ok((raw, text))
}

fn collect(ix: &mut Index<'_>, c: &Container, volume: &Volume) -> Result<Records, ArchiveError> {
    let hashed = volume.features & (CASE_INSENSITIVE | NORMALIZATION_INSENSITIVE) != 0;
    let mut r = Records::default();
    let omap = &volume.omap;
    let xid = volume.xid;
    btree::walk(
        ix,
        c,
        volume.root,
        FSTREE,
        &|oid| omap.find(oid, xid),
        false,
        &mut |ix, key, value, span| {
            if key.len() < 8 {
                return Err(bad("short APFS file-system key"));
            }
            let header = le64(key, 0);
            let id = header & ID_MASK;
            ix.retain((key.len() + value.len() + 64) as u64)?;
            match header >> 60 {
                INODE => {
                    if value.len() < 92 {
                        return Err(bad("short APFS inode"));
                    }
                    let mut node = Node {
                        parent: le64(value, 0),
                        stream: le64(value, 8),
                        modified: le64(value, 24),
                        flags: le64(value, 48),
                        count: le32(value, 56),
                        bsd_flags: le32(value, 68),
                        uid: le32(value, 72) as u32,
                        gid: le32(value, 76) as u32,
                        mode: le16(value, 80) as u32,
                        size: None,
                        finder_info: None,
                        device: None,
                    };
                    for (kind, data) in xfields(&value[92..])? {
                        match kind {
                            8 if data.len() >= 8 => node.size = Some(le64(data, 0)),
                            7 if data.len() == 32 => {
                                node.finder_info = Some(data.try_into().expect("32 bytes"))
                            }
                            14 if data.len() >= 4 => node.device = Some(le32(data, 0) as u32),
                            _ => {}
                        }
                    }
                    if r.nodes.insert(id, node).is_some() {
                        return Err(bad("repeated APFS inode"));
                    }
                }
                DIR_REC => {
                    let at = if hashed { 12 } else { 10 };
                    if key.len() < at || value.len() < 18 {
                        return Err(bad("invalid APFS directory entry"));
                    }
                    let len = if hashed {
                        le32(key, 8) as usize & 0x3ff
                    } else {
                        le16(key, 8) as usize
                    };
                    if key.len() != at + len {
                        return Err(bad("invalid APFS directory entry"));
                    }
                    let (raw, text) = name(&key[at..], len)?;
                    if text.is_empty() || text == "." || text == ".." || text.contains('/') {
                        return Err(bad("invalid APFS file name"));
                    }
                    r.entries.push(Entry {
                        parent: id,
                        raw: raw.to_vec(),
                        name: text.to_owned(),
                        file: le64(value, 0),
                        kind: le16(value, 16) & 0xf,
                    });
                }
                FILE_EXTENT => {
                    if key.len() < 16 || value.len() < 24 {
                        return Err(bad("short APFS file extent"));
                    }
                    let len = le64(value, 0) & 0x00ff_ffff_ffff_ffff;
                    r.extents
                        .entry(id)
                        .or_default()
                        .push((le64(key, 8), len, le64(value, 8)));
                }
                XATTR => {
                    if key.len() < 10 || value.len() < 4 {
                        return Err(bad("short APFS extended attribute"));
                    }
                    let (_, text) = name(&key[10..], le16(key, 8) as usize)?;
                    let flags = le16(value, 0);
                    let len = le16(value, 2) as usize;
                    let data = value
                        .get(4..4 + len)
                        .ok_or_else(|| bad("APFS attribute outside its record"))?;
                    let data = match flags & 0x3 {
                        0x2 => Data::Embedded(data.to_vec(), span.part(4, len as u64)?),
                        0x1 if len >= 16 => Data::Stream(le64(data, 0), le64(data, 8)),
                        _ => return Err(bad("invalid APFS extended attribute")),
                    };
                    r.attributes
                        .entry(id)
                        .or_default()
                        .push((text.to_owned(), flags, data));
                }
                SIBLING_LINK | SIBLING_MAP | DSTREAM_ID | DIR_STATS | FILE_INFO | CRYPTO_STATE => {}
                _ => return Err(bad("unknown APFS file-system record")),
            }
            Ok(())
        },
    )?;
    Ok(r)
}

/// The data of stream `id` of `size` bytes, from its extents in order.
/// A range no extent covers, or one at block zero, is a hole.
fn stream(
    c: &Container,
    extents: &HashMap<u64, Vec<(u64, u64, u64)>>,
    id: u64,
    size: u64,
    sparse: bool,
) -> Result<Fork, ArchiveError> {
    let mut runs = Vec::new();
    let mut have = 0u64;
    for &(logical, len, start) in extents.get(&id).map_or(&[][..], Vec::as_slice) {
        if logical < have || len == 0 || len % c.block != 0 {
            return Err(bad("APFS file extents overlap or are not whole blocks"));
        }
        if logical > have {
            runs.push(Run::Hole(logical - have));
        }
        runs.push(if start == 0 {
            Run::Hole(len)
        } else {
            Run::Data(c.blocks(start, len / c.block)?)
        });
        have = logical
            .checked_add(len)
            .ok_or_else(|| bad("APFS file extent past the largest offset"))?;
    }
    if have < size {
        if !sparse {
            return Err(bad("APFS file larger than its extents"));
        }
        runs.push(Run::Hole(size - have));
    }
    Fork::new(size, runs)
}

/// Add the folder that holds a volume of several, under a unique name. A
/// volume that is not read is a special item instead.
pub(super) fn volume_folder(
    ix: &mut Index<'_>,
    name: &str,
    used: &mut Vec<String>,
    details: Vec<FormatDetail>,
    refused: bool,
) -> Result<String, ArchiveError> {
    let base = if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        "Volume".to_owned()
    } else {
        name.to_owned()
    };
    let mut folder = base.clone();
    let mut n = 2;
    while used.contains(&folder) {
        folder = format!("{base} {n}");
        n += 1;
    }
    used.push(folder.clone());
    let path = filesystem::unix_path("", &folder)?;
    let id = ix.add(path.clone(), name.as_bytes(), 0, Vec::new(), details)?;
    let row = ix.row_mut(id);
    if refused {
        row.kind = EntryKind::Special;
    } else {
        row.kind = EntryKind::Directory;
        row.is_directory = true;
    }
    Ok(path)
}

pub(super) fn publish(
    ix: &mut Index<'_>,
    c: &Container,
    volume: &Volume,
    folder: &str,
) -> Result<(), ArchiveError> {
    let r = collect(ix, c, volume)?;
    let mut children: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    let mut links: HashMap<u64, u64> = HashMap::new();
    for (i, entry) in r.entries.iter().enumerate() {
        children.entry(entry.parent).or_default().push(i);
        *links.entry(entry.file).or_default() += 1;
        let node = r
            .nodes
            .get(&entry.file)
            .ok_or_else(|| bad("APFS directory entry without its inode"))?;
        if u64::from(node.mode >> 12) != entry.kind {
            return Err(bad("APFS directory entry type disagrees with its inode"));
        }
    }
    for list in children.values_mut() {
        list.sort_by(|&a, &b| r.entries[a].name.cmp(&r.entries[b].name));
    }
    let root = r
        .nodes
        .get(&ROOT)
        .filter(|node| node.folder() && node.parent == ROOT_PARENT)
        .ok_or_else(|| bad("missing APFS root folder"))?;
    for (&id, node) in &r.nodes {
        let inside = children.get(&id).map_or(0, Vec::len) as u64;
        let wanted = if node.folder() {
            inside
        } else {
            links.get(&id).copied().unwrap_or(0)
        };
        if node.count != wanted {
            return Err(bad("APFS link or child count disagrees with its entries"));
        }
    }
    let attributes = |id: u64| -> Result<Vec<(String, Value)>, ArchiveError> {
        let mut out = Vec::new();
        for (name, flags, data) in r.attributes.get(&id).into_iter().flatten() {
            // The file system's own attributes, such as a link's target.
            if flags & 0x4 != 0 || name == SYMLINK {
                continue;
            }
            out.push((
                name.clone(),
                match data {
                    Data::Embedded(bytes, span) => Value::Inline(bytes.clone(), vec![*span]),
                    Data::Stream(stream_id, size) => {
                        Value::Fork(stream(c, &r.extents, *stream_id, *size, false)?)
                    }
                },
            ));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    };
    let mut reached = HashMap::new();
    reached.insert(ROOT, ());
    let root_attributes = attributes(ROOT)?;
    mac::metadata(
        ix,
        folder,
        ".",
        b".",
        mac::Extras {
            finder_info: finder_info(root, &root_attributes),
            resource: None,
            attributes: &root_attributes,
        },
    )?;
    let mut queue = VecDeque::from([(ROOT, folder.to_owned())]);
    while let Some((id, path)) = queue.pop_front() {
        ix.check()?;
        for &i in children.get(&id).map_or(&[][..], Vec::as_slice) {
            let entry = &r.entries[i];
            let node = &r.nodes[&entry.file];
            let child = filesystem::unix_path(&path, &entry.name)?;
            let first = reached.insert(entry.file, ()).is_none();
            let found = attributes(entry.file)?;
            let compressed = node.bsd_flags & u64::from(mac::COMPRESSED) != 0;
            let resource = if compressed {
                None
            } else {
                found
                    .iter()
                    .find(|(n, _)| n == crate::archive::apple_double::RESOURCE_FORK_NAME)
                    .map(|(_, v)| v.fork())
                    .transpose()?
            };
            if node.folder() {
                if !first {
                    return Err(bad("APFS folder reached twice"));
                }
                node.inode()
                    .publish(ix, child.clone(), &entry.raw, 0, Vec::new())?;
                queue.push_back((entry.file, child));
            } else {
                let pieces = match node.mode & 0xf000 {
                    0x8000 if compressed => {
                        let fork = found
                            .iter()
                            .find(|(n, _)| n == crate::archive::apple_double::RESOURCE_FORK_NAME)
                            .map(|(_, v)| v.fork())
                            .transpose()?;
                        mac::decompressed(ix, &child, &found, fork.as_ref())?
                    }
                    0x8000 => stream(
                        c,
                        &r.extents,
                        node.stream,
                        node.size.unwrap_or(0),
                        node.flags & SPARSE != 0,
                    )?
                    .pieces()?,
                    0xa000 => {
                        let target = r
                            .attributes
                            .get(&entry.file)
                            .into_iter()
                            .flatten()
                            .find_map(|(n, _, data)| match data {
                                Data::Embedded(bytes, _) if n == SYMLINK => Some(bytes),
                                _ => None,
                            })
                            .ok_or_else(|| bad("APFS symbolic link without its target"))?;
                        let (raw, _) = name(target, target.len())?;
                        vec![Piece::Ready(raw.to_vec())]
                    }
                    _ => Vec::new(),
                };
                let at = mac::first_byte(&pieces);
                node.inode().publish(ix, child, &entry.raw, at, pieces)?;
            }
            mac::metadata(
                ix,
                &path,
                &entry.name,
                &entry.raw,
                mac::Extras {
                    finder_info: finder_info(node, &found),
                    resource: resource.as_ref(),
                    attributes: &found,
                },
            )?;
        }
    }
    // The private folder and what it holds are reached as well.
    let mut inside = vec![PRIVATE];
    while let Some(id) = inside.pop() {
        ix.check()?;
        if reached.insert(id, ()).is_none() {
            inside.extend(
                children
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|&i| r.entries[i].file),
            );
        }
    }
    reached.retain(|id, _| r.nodes.contains_key(id));
    if reached.len() != r.nodes.len() {
        return Err(bad("APFS inodes out of reach of the root folder"));
    }
    Ok(())
}

/// The Finder info of an item: its attribute, or for a folder the field
/// that APFS keeps in the inode.
fn finder_info(node: &Node, attributes: &[(String, Value)]) -> [u8; 32] {
    attributes
        .iter()
        .find_map(|(name, value)| match value {
            Value::Inline(bytes, _) if name == crate::archive::apple_double::FINDER_INFO_NAME => {
                bytes.as_slice().try_into().ok()
            }
            _ => None,
        })
        .or(node.finder_info)
        .unwrap_or([0; 32])
}
