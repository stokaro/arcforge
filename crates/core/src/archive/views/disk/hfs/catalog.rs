//! The HFS+ catalog as paths. Records arrive in key order, by parent
//! folder and name; every record must be reached from the root folder or
//! from the private folder that holds the files behind hard links, and each
//! folder's valence must match the records found inside it.
use super::super::super::index::{Index, Piece, Span, bad};
use super::super::filesystem;
use super::super::packed::{Block, Codec};
use super::super::unix::Inode;
use super::btree::Tree;
use super::{Attributes, Overflow, RESOURCE, Value, Volume, be16, be32, unix_time};
use crate::archive::{ArchiveError, EntryKind, FormatDetail, apple_double};
use std::collections::{BTreeMap, HashMap, VecDeque};

const ROOT_PARENT: u32 = 1;
const ROOT: u32 = 2;
const PRIVATE_FILES: &str = "\0\0\0\0HFS+ Private Data";
const PRIVATE_FOLDERS: &str = ".HFS+ Private Directory Data\r";
const COMPRESSED: u8 = 0x20;

struct Record {
    parent: u32,
    raw: Vec<u8>,
    name: String,
    data: Vec<u8>,
}

impl Record {
    fn folder(&self) -> bool {
        be16(&self.data, 0) == 1
    }
    fn id(&self) -> u32 {
        be32(&self.data, 8) as u32
    }
    fn mode(&self) -> u32 {
        let mode = be16(&self.data, 42) as u32;
        match (mode & 0xf000, self.folder()) {
            (0, true) => 0o40755,
            (0, false) => 0o100644,
            _ => mode,
        }
    }
    fn file_type(&self) -> (&[u8], &[u8]) {
        (&self.data[48..52], &self.data[52..56])
    }
    /// The Finder info as macOS returns it: the document ID, the date
    /// added and the write counter that it keeps there are zero, and so are
    /// the private type and creator of a symbolic link.
    fn finder_info(&self) -> [u8; 32] {
        let mut info: [u8; 32] = self.data[48..80].try_into().expect("32 bytes");
        info[16..24].fill(0);
        info[28..32].fill(0);
        if !self.folder() && self.mode() & 0xf000 == 0xa000 {
            info[..8].fill(0);
        }
        info
    }
}

/// UTF-16BE text, as HFS+ stores names.
pub(super) fn utf16(raw: &[u8]) -> Option<String> {
    let units = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|u| u16::from_be_bytes(*u));
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

pub(super) fn publish(
    ix: &mut Index<'_>,
    journaled: bool,
    volume: &Volume,
    overflow: &Overflow,
    catalog: &Tree,
    attributes: &Attributes,
) -> Result<(), ArchiveError> {
    let mut records = Vec::new();
    catalog.leaves(ix, |ix, key, data, _| {
        if key.len() < 6 {
            return Err(bad("short HFS+ catalog key"));
        }
        let units = be16(key, 4) as usize;
        let raw = key
            .get(6..6 + 2 * units)
            .ok_or_else(|| bad("short HFS+ catalog name"))?;
        let size = match be16(data, 0) {
            1 => 88,
            2 => 248,
            3 | 4 => return Ok(()), // Threads repeat the name and parent.
            _ => return Err(bad("unknown HFS+ catalog record")),
        };
        let data = data
            .get(..size)
            .ok_or_else(|| bad("short HFS+ catalog record"))?;
        let name = utf16(raw).ok_or_else(|| bad("invalid HFS+ file name"))?;
        ix.retain((size + 3 * raw.len() + 64) as u64)?;
        records.push(Record {
            parent: be32(key, 0) as u32,
            raw: raw.to_vec(),
            // A slash in a catalog name is a colon in macOS paths.
            name: name.replace('/', ":"),
            data: data.to_vec(),
        });
        Ok(())
    })?;
    let mut children: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    let mut folders = HashMap::new();
    for (i, record) in records.iter().enumerate() {
        children.entry(record.parent).or_default().push(i);
        if record.folder() && folders.insert(record.id(), i).is_some() {
            return Err(bad("repeated HFS+ folder ID"));
        }
    }
    let root = match children.get(&ROOT_PARENT).map(Vec::as_slice) {
        Some(&[i]) if records[i].folder() && records[i].id() == ROOT => i,
        _ => return Err(bad("missing HFS+ root folder")),
    };
    ix.fact("Volume name", records[root].name.clone());
    let private = |name: &str| {
        children
            .get(&ROOT)
            .into_iter()
            .flatten()
            .copied()
            .find(|&i| records[i].folder() && records[i].name == name.replace('/', ":"))
    };
    let links = private(PRIVATE_FILES);
    let hidden = [links, private(PRIVATE_FOLDERS)];
    let mut nodes: HashMap<u32, usize> = HashMap::new();
    if let Some(folder) = links {
        for &i in children.get(&records[folder].id()).into_iter().flatten() {
            if let Some(number) = records[i].name.strip_prefix("iNode")
                && let Ok(number) = number.parse()
                && !records[i].folder()
            {
                nodes.insert(number, i);
            }
        }
    }
    // The private folders and everything in them are reached as well.
    let mut reached = 1;
    let mut inside: Vec<usize> = hidden.into_iter().flatten().collect();
    while let Some(i) = inside.pop() {
        ix.check()?;
        reached += 1;
        if records[i].folder() && reached <= records.len() {
            inside.extend(children.get(&records[i].id()).into_iter().flatten());
        }
    }
    let catalog = Catalog {
        records: &records,
        volume,
        overflow,
        attributes,
    };
    catalog.metadata(ix, "", ".", root)?;
    let mut queue = VecDeque::from([(ROOT, String::new())]);
    while let Some((id, path)) = queue.pop_front() {
        let inside = children.get(&id).map_or(&[][..], Vec::as_slice);
        let folder = &records[folders[&id]];
        if be32(&folder.data, 4) != inside.len() as u64 {
            return Err(bad("HFS+ folder valence disagrees with its catalog"));
        }
        for &i in inside {
            // macOS hides the private folders, and the journal's files at
            // the top of a journaled volume.
            if hidden.contains(&Some(i))
                || (id == ROOT
                    && journaled
                    && matches!(records[i].name.as_str(), ".journal" | ".journal_info_block"))
            {
                if !hidden.contains(&Some(i)) {
                    reached += 1;
                }
                continue;
            }
            reached += 1;
            let record = &records[i];
            let child = filesystem::unix_path(&path, &record.name)?;
            if record.folder() {
                catalog.folder(ix, &child, record)?;
                catalog.metadata(ix, &path, &record.name, i)?;
                queue.push_back((record.id(), child));
            } else {
                let target = match record.file_type() {
                    (b"hlnk", b"hfs+") => {
                        let number = be32(&record.data, 44) as u32;
                        *nodes
                            .get(&number)
                            .ok_or_else(|| bad("HFS+ hard link without its file"))?
                    }
                    _ => i,
                };
                catalog.file(ix, &child, record, &records[target])?;
                catalog.metadata(ix, &path, &record.name, target)?;
            }
        }
    }
    if reached != records.len() {
        return Err(bad("HFS+ catalog records out of reach of the root folder"));
    }
    Ok(())
}

struct Catalog<'a> {
    records: &'a [Record],
    volume: &'a Volume,
    overflow: &'a Overflow,
    attributes: &'a Attributes,
}

impl Catalog<'_> {
    fn inode(record: &Record) -> Inode {
        let mode = record.mode();
        Inode {
            mode,
            uid: be32(&record.data, 32) as u32,
            gid: be32(&record.data, 36) as u32,
            modified: unix_time(be32(&record.data, 16)),
            device: matches!(mode & 0xf000, 0x2000 | 0x6000).then(|| be32(&record.data, 44) as u32),
        }
    }

    fn folder(&self, ix: &mut Index<'_>, path: &str, record: &Record) -> Result<(), ArchiveError> {
        if record.mode() & 0xf000 != 0x4000 {
            return Err(bad("HFS+ folder with a file mode"));
        }
        Self::inode(record).publish(ix, path.to_owned(), &record.raw, 0, Vec::new())
    }

    /// `link` names the file; `node` holds it, the same record unless
    /// `link` is a hard link.
    fn file(
        &self,
        ix: &mut Index<'_>,
        path: &str,
        link: &Record,
        node: &Record,
    ) -> Result<(), ArchiveError> {
        if node.file_type() == (b"fdrp", b"MACS") {
            let id = ix.add(
                path.to_owned(),
                &link.raw,
                0,
                Vec::new(),
                vec![FormatDetail::new(
                    "Directory hard link",
                    "A folder hard link, as Time Machine makes; ArcForge does not follow it."
                        .into(),
                )],
            )?;
            ix.row_mut(id).kind = EntryKind::Special;
            return Ok(());
        }
        let pieces = if node.data[41] & COMPRESSED != 0 {
            self.decompressed(ix, path, node)?
        } else {
            self.volume
                .fork(&node.data[88..168], node.id(), super::DATA, self.overflow)?
                .pieces()?
        };
        let at = pieces.iter().find_map(|piece| match piece {
            Piece::Source(span) => Some(span.at),
            Piece::Packed(block) => Some(block.source.at),
            _ => None,
        });
        Self::inode(node).publish(ix, path.to_owned(), &link.raw, at.unwrap_or(0), pieces)
    }

    /// A file with Apple file compression: its `com.apple.decmpfs`
    /// attribute names the method and size and holds small data; larger
    /// data is in 64 KiB chunks in the resource fork.
    fn decompressed(
        &self,
        ix: &mut Index<'_>,
        path: &str,
        node: &Record,
    ) -> Result<Vec<Piece>, ArchiveError> {
        const CHUNK: u64 = 1 << 16;
        let (header, place) = match self
            .attributes
            .of(node.id())
            .iter()
            .find(|(name, _)| name == "com.apple.decmpfs")
        {
            Some((_, Value::Inline(bytes, place))) => (bytes.as_slice(), place.as_slice()),
            _ => return Err(bad("HFS+ compressed file without its decmpfs attribute")),
        };
        if header.len() < 16 || &header[..4] != b"fpmc" {
            return Err(bad("invalid decmpfs header"));
        }
        let method = u32::from_le_bytes(header[4..8].try_into().expect("four bytes"));
        let size = u64::from_le_bytes(header[8..16].try_into().expect("eight bytes"));
        let codec = match method {
            3 | 4 => Codec::AppleZlib,
            7 | 8 => Codec::AppleLzvn,
            11 | 12 => Codec::AppleLzfse,
            _ => {
                return Err(ArchiveError::Unsupported(format!(
                    "{path} uses Apple file compression type {method}, which ArcForge does not read."
                )));
            }
        };
        if size == 0 {
            return Ok(Vec::new());
        }
        let block = |span: Span, decoded: u64| {
            Block::coded(codec, span, decoded, 0, decoded).map(Piece::Packed)
        };
        if matches!(method, 3 | 7 | 11) {
            // The data follows the header in the attribute.
            let data = &header[16..];
            let spans = cut(place, 16, data.len() as u64)?;
            let stored = match codec {
                Codec::AppleZlib => data.first().is_some_and(|b| b & 0x0f == 0x0f),
                Codec::AppleLzvn => data.first() == Some(&6),
                _ => false,
            };
            if stored {
                if data.len() as u64 - 1 != size {
                    return Err(bad("wrong decmpfs stored length"));
                }
                return Ok(cut(&spans, 1, size)?
                    .into_iter()
                    .map(Piece::Source)
                    .collect());
            }
            return match spans.as_slice() {
                [span] if size <= CHUNK * 16 => Ok(vec![block(*span, size)?]),
                _ => Err(ArchiveError::Unsupported(format!(
                    "{path} keeps its compressed data in an unusual place, which ArcForge does not read."
                ))),
            };
        }
        let fork = self
            .volume
            .fork(&node.data[168..248], node.id(), RESOURCE, self.overflow)?;
        let count = size.div_ceil(CHUNK);
        ix.check_count(0)?;
        let chunks: Vec<(u64, u64)> = if method == 4 {
            // A resource map: chunk offsets count from 4 bytes past the
            // start of its data.
            let head = fork.read(ix, 0, 16)?;
            let base = be32(&head, 0) + 4;
            let table = fork.read(ix, base, 4 + 8 * count)?;
            if u64::from(u32::from_le_bytes(
                table[..4].try_into().expect("four bytes"),
            )) != count
            {
                return Err(bad("decmpfs chunk count disagrees with the size"));
            }
            table[4..]
                .as_chunks::<8>()
                .0
                .iter()
                .map(|e| {
                    let at = u32::from_le_bytes(e[..4].try_into().expect("four bytes"));
                    let len = u32::from_le_bytes(e[4..].try_into().expect("four bytes"));
                    (base + u64::from(at), u64::from(len))
                })
                .collect()
        } else {
            let table = fork.read(ix, 0, 4 * (count + 1))?;
            let offsets: Vec<u64> = table
                .as_chunks::<4>()
                .0
                .iter()
                .map(|e| u64::from(u32::from_le_bytes(*e)))
                .collect();
            if offsets[0] != 4 * (count + 1) {
                return Err(bad("invalid decmpfs chunk table"));
            }
            offsets
                .windows(2)
                .map(|pair| (pair[0], pair[1].saturating_sub(pair[0])))
                .collect()
        };
        let mut pieces = Vec::with_capacity(chunks.len());
        for (i, (at, len)) in chunks.into_iter().enumerate() {
            let decoded = (size - i as u64 * CHUNK).min(CHUNK);
            if len == 0 {
                return Err(bad("empty decmpfs chunk"));
            }
            match fork.spans(at, len)?.as_slice() {
                [span] => pieces.push(block(*span, decoded)?),
                _ => {
                    return Err(ArchiveError::Unsupported(format!(
                        "{path} has a compressed chunk split across two extents, which ArcForge does not read yet."
                    )));
                }
            }
        }
        Ok(pieces)
    }

    /// The AppleDouble member `._name` in `parent` for what macOS keeps
    /// outside the data fork of record `i`, when it keeps anything.
    fn metadata(
        &self,
        ix: &mut Index<'_>,
        parent: &str,
        name: &str,
        i: usize,
    ) -> Result<(), ArchiveError> {
        let record = &self.records[i];
        let finder_info = record.finder_info();
        let compressed = !record.folder() && record.data[41] & COMPRESSED != 0;
        // A compressed file's resource fork holds its data, not a fork.
        let fork = if record.folder() || compressed {
            None
        } else {
            Some(
                self.volume
                    .fork(&record.data[168..248], record.id(), RESOURCE, self.overflow)?,
            )
        }
        .filter(|fork| fork.size > 0);
        let kept: Vec<&(String, Value)> = self
            .attributes
            .of(record.id())
            .iter()
            .filter(|(name, _)| {
                name != "com.apple.decmpfs"
                    && name != apple_double::FINDER_INFO_NAME
                    && name != apple_double::RESOURCE_FORK_NAME
                    && !name.starts_with("com.apple.system.")
            })
            .collect();
        if finder_info == [0; 32] && fork.is_none() && kept.is_empty() {
            return Ok(());
        }
        let sizes: Vec<(&str, u64)> = kept.iter().map(|(n, v)| (n.as_str(), v.len())).collect();
        let size = fork.as_ref().map_or(0, |f| f.size);
        let header = apple_double::layout(finder_info, &sizes, size).map_err(bad)?;
        let mut pieces = vec![Piece::Ready(header)];
        for (_, value) in &kept {
            match value {
                Value::Inline(bytes, _) => pieces.push(Piece::Ready(bytes.clone())),
                Value::Fork(fork) => pieces.extend(fork.pieces()?),
            }
        }
        if let Some(fork) = &fork {
            pieces.extend(fork.pieces()?);
        }
        let mut holds = Vec::new();
        if finder_info != [0; 32] {
            holds.push("Finder info".to_owned());
        }
        if size > 0 {
            holds.push(format!("a {size}-byte resource fork"));
        }
        if !kept.is_empty() {
            holds.push(format!("{} extended attributes", kept.len()));
        }
        let path = filesystem::unix_path(parent, &format!("._{name}"))?;
        ix.add(
            path,
            &record.raw,
            0,
            pieces,
            vec![FormatDetail::new(
                "Mac metadata",
                format!("The {} of {name}, as AppleDouble.", holds.join(", ")),
            )],
        )?;
        Ok(())
    }
}

/// The part `start..start + len` of the bytes that `spans` hold in order.
fn cut(spans: &[Span], start: u64, len: u64) -> Result<Vec<Span>, ArchiveError> {
    let mut out = Vec::new();
    let (mut skip, mut left) = (start, len);
    for span in spans {
        if left == 0 {
            break;
        }
        if skip >= span.len {
            skip -= span.len;
            continue;
        }
        let n = (span.len - skip).min(left);
        out.push(span.part(skip, n)?);
        left -= n;
        skip = 0;
    }
    if left != 0 {
        return Err(bad("range outside its HFS+ attribute"));
    }
    Ok(out)
}
