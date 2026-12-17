//! The HFS+ catalog as paths. Records arrive in key order, by parent
//! folder and name; every record must be reached from the root folder or
//! from the private folder that holds the files behind hard links, and each
//! folder's valence must match the records found inside it.
use super::super::super::index::{Index, bad};
use super::super::unix::Inode;
use super::super::{filesystem, mac};
use super::btree::Tree;
use super::{Attributes, Overflow, RESOURCE, Volume, be16, be32, unix_time};
use crate::archive::{ArchiveError, EntryKind, FormatDetail};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

const ROOT_PARENT: u32 = 1;
const ROOT: u32 = 2;
/// Catalog node IDs below this one belong to the volume's own files.
const FIRST_USER_ID: u32 = 16;
const PRIVATE_FILES: &str = "\0\0\0\0HFS+ Private Data";
const PRIVATE_FOLDERS: &str = ".HFS+ Private Directory Data\r";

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
    fn compressed(&self) -> bool {
        u32::from(self.data[41]) & mac::COMPRESSED != 0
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
    let mut ids = HashSet::new();
    for (i, record) in records.iter().enumerate() {
        children.entry(record.parent).or_default().push(i);
        let id = record.id();
        if id < FIRST_USER_ID && !(record.folder() && id == ROOT) {
            return Err(bad("HFS+ catalog record with a reserved ID"));
        }
        if !ids.insert(id) {
            return Err(bad("repeated HFS+ catalog node ID"));
        }
        if record.folder() {
            folders.insert(id, i);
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
    let mut visited = HashSet::from([ROOT]);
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
                if !visited.insert(record.id()) {
                    return Err(bad("HFS+ folder reached twice"));
                }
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
        let pieces = if node.compressed() {
            let resource =
                self.volume
                    .fork(&node.data[168..248], node.id(), RESOURCE, self.overflow)?;
            mac::decompressed(ix, path, self.attributes.of(node.id()), Some(&resource))?
        } else {
            self.volume
                .fork(&node.data[88..168], node.id(), super::DATA, self.overflow)?
                .pieces()?
        };
        let at = mac::first_byte(&pieces);
        Self::inode(node).publish(ix, path.to_owned(), &link.raw, at, pieces)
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
        let compressed = !record.folder() && record.compressed();
        // A compressed file's resource fork holds its data, not a fork.
        let fork = if record.folder() || compressed {
            None
        } else {
            Some(
                self.volume
                    .fork(&record.data[168..248], record.id(), RESOURCE, self.overflow)?,
            )
        };
        mac::metadata(
            ix,
            parent,
            name,
            &record.raw,
            mac::Extras {
                finder_info: record.finder_info(),
                resource: fork.as_ref(),
                attributes: self.attributes.of(record.id()),
            },
        )
    }
}
