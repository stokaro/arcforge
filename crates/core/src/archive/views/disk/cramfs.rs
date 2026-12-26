//! CramFS v2. Both byte orders use three 32-bit words per inode, but
//! the fields inside the words switch sides as well.
use super::super::index::{Index, Piece, Ranges, Span, bad, le32};
use super::{ArchiveError, be32, filesystem, packed::Block, unix::Inode};
use std::collections::{BTreeMap, VecDeque};

const PAGE: u64 = 4096;
const HEADER: u64 = 76;
const MAGIC: u64 = 0x28cd3d45;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.len() >= 32
        && (le32(prefix, 0) == MAGIC || be32(prefix, 0) == MAGIC)
        && &prefix[16..32] == b"Compressed ROMFS"
}

struct Image {
    disk: Span,
    big: bool,
    occupied: Ranges,
    objects: BTreeMap<u64, u64>,
    files: u64,
    pages: u64,
    /// How many names are no UTF-8.
    odd: u64,
}

struct Record {
    meta: Inode,
    start: u64,
    size: u64,
    name: u64,
}

impl Image {
    fn number(&self, bytes: &[u8], at: usize) -> u64 {
        if self.big {
            be32(bytes, at)
        } else {
            le32(bytes, at)
        }
    }
    fn fields(&self, bytes: &[u8], at: usize, width: u32) -> (u64, u64) {
        let n = self.number(bytes, at);
        if self.big {
            (n >> (32 - width), n & ((1 << (32 - width)) - 1))
        } else {
            (n & ((1 << width) - 1), n >> width)
        }
    }
    fn record(&self, b: &[u8]) -> Record {
        let (mode, uid) = self.fields(b, 0, 16);
        let (size, gid) = self.fields(b, 4, 24);
        let (units, offset) = self.fields(b, 8, 6);
        Record {
            meta: Inode {
                mode: mode as u32,
                uid: uid as u32,
                gid: gid as u32,
                modified: None,
                device: matches!(mode & 0xf000, 0x2000 | 0x6000).then_some(size as u32),
            },
            size,
            start: offset * 4,
            name: units * 4,
        }
    }

    fn directory(&mut self, node: &Record) -> Result<Span, ArchiveError> {
        // An empty root has the place where its first entry would be.
        if node.size == 0 {
            return self.disk.part(0, 0);
        }
        if !node.size.is_multiple_of(4) || node.start == 0 {
            return Err(bad("invalid CramFS directory"));
        }
        let span = self.disk.part(node.start, node.size)?;
        self.occupied
            .add(span)
            .map_err(|_| bad("overlapping or cyclic CramFS directory"))?;
        Ok(span)
    }

    fn blocks(&mut self, ix: &mut Index<'_>, node: &Record) -> Result<Vec<Piece>, ArchiveError> {
        if node.start == 0 || node.size == 0 {
            return if node.start == node.size {
                Ok(Vec::new())
            } else {
                Err(bad("invalid CramFS file block offset"))
            };
        }
        let count = node.size.div_ceil(PAGE);
        let table = self.disk.table(node.start, count, 4)?;
        let pointers = ix.read(table)?;
        let mut first = table.end();
        let mut remaining = node.size;
        let mut parts = Vec::with_capacity(count as usize);
        for b in pointers.as_chunks::<4>().0 {
            let end = self.number(b, 0);
            if end <= first || end > self.disk.len || end - first > PAGE * 2 {
                return Err(bad("invalid CramFS block end"));
            }
            let n = remaining.min(PAGE);
            parts.push(Piece::Packed(Block::new(
                self.disk.part(first, end - first)?,
                n,
                0,
                n,
            )?));
            remaining -= n;
            first = end;
        }
        // Identical file contents can share an entire pointer table.
        if let Some(size) = self.objects.get(&node.start) {
            if *size != node.size {
                return Err(bad("overlapping CramFS file records"));
            }
        } else {
            self.occupied
                .add(self.disk.part(node.start, first - node.start)?)?;
            self.objects.insert(node.start, node.size);
            self.pages += count;
        }
        Ok(parts)
    }
    fn list(&mut self, ix: &mut Index<'_>, root: Span, expected: u64) -> Result<(), ArchiveError> {
        let mut queue = VecDeque::from([(root, String::new())]);
        while let Some((mut dir, parent)) = queue.pop_front() {
            let mut last = Vec::new();
            while dir.len > 0 {
                ix.check_count(1)?;
                self.files += 1;
                if self.files > expected {
                    return Err(bad("wrong CramFS inode count"));
                }
                let header = ix.read(dir.part(0, 12)?)?;
                let node = self.record(&header);
                let mut raw = ix.read(dir.part(12, node.name)?)?;
                while raw.last() == Some(&0) {
                    raw.pop();
                }
                if node.name - raw.len() as u64 > 3 {
                    return Err(bad("invalid CramFS name padding"));
                }
                if raw <= last {
                    return Err(bad("duplicate or unordered CramFS directory entry"));
                }
                let (name, valid) = filesystem::component(&raw);
                self.odd += u64::from(!valid);
                let path = filesystem::unix_path(&parent, &name)?;
                ix.retain((path.len() + 128) as u64)?;
                last = raw.clone();
                let scratch = if matches!(node.meta.mode & 0xf000, 0x8000 | 0xa000) {
                    node.size.div_ceil(PAGE) * (4 + size_of::<Piece>() as u64)
                } else {
                    0
                };
                let parts = ix.with_scratch(scratch, |ix| match node.meta.mode & 0xf000 {
                    0x4000 => {
                        queue.push_back((self.directory(&node)?, path.clone()));
                        Ok(Vec::new())
                    }
                    0xa000 if node.size == 0 || node.size > PAGE => {
                        Err(bad("invalid CramFS symbolic link length"))
                    }
                    0x8000 | 0xa000 => self.blocks(ix, &node),
                    _ if node.start != 0 => Err(bad("unexpected CramFS special file data")),
                    _ => Ok(Vec::new()),
                })?;
                let skip = 12 + node.name;
                node.meta.publish(ix, path, &raw, dir.at, parts)?;
                dir = dir.part(skip, dir.len - skip)?;
            }
        }
        Ok(())
    }
}

pub(super) fn read(ix: &mut Index<'_>, disk: Span, head: &[u8]) -> Result<(), ArchiveError> {
    disk.part(0, HEADER)?;
    let mut image = Image {
        disk,
        big: be32(head, 0) == MAGIC,
        occupied: Ranges::default(),
        objects: BTreeMap::new(),
        files: 1,
        pages: 0,
        odd: 0,
    };
    let flags = image.number(head, 8);
    if flags != 3 || image.number(head, 12) != 0 {
        return Err(ArchiveError::Unsupported("ArcForge reads CramFS v2 with sorted directories and standard block pointers, without hole flags.".into()));
    }
    let size = image.number(head, 4);
    if size < HEADER || size > disk.len {
        return Err(bad("invalid CramFS size"));
    }
    image.disk = disk.part(0, size)?;
    let files = image.number(head, 44);
    if files == 0 || files > 1 + (size - HEADER) / 16 {
        return Err(bad("invalid CramFS file count"));
    }
    ix.check_count(files - 1)?;
    image.occupied.add(disk.part(0, HEADER)?)?;
    let root = image.record(&head[64..76]);
    if root.meta.mode & 0xf000 != 0x4000
        || root.name != 0
        || (root.start != HEADER && root.size != 0)
    {
        return Err(bad("invalid CramFS root directory"));
    }
    let mut hash = crc32fast::Hasher::new();
    let mut at = 0;
    while at < size {
        let n = (size - at).min(32768);
        ix.visit_payload(image.disk.part(at, n)?, |bytes| {
            if at == 0 {
                bytes[32..36].fill(0);
            }
            hash.update(bytes);
        })?;
        at += n;
    }
    if u64::from(hash.finalize()) != image.number(head, 32) {
        return Err(bad("CramFS checksum mismatch"));
    }
    let directory = image.directory(&root)?;
    image.list(ix, directory, files)?;
    filesystem::note_names(ix, image.odd, "UTF-8");
    if image.files != files || image.pages != image.number(head, 40) {
        return Err(bad("inconsistent CramFS file or block count"));
    }
    ix.fact("File system", "CramFS v2");
    ix.fact(
        "Byte order",
        if image.big {
            "Big-endian"
        } else {
            "Little-endian"
        },
    );
    ix.fact("Edition", image.number(head, 36).to_string());
    ix.fact("Block size", PAGE.to_string());
    Ok(())
}
