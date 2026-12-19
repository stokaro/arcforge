//! The node database of a PST or OST: header, B-trees, blocks, data trees
//! and subnodes. Section numbers are those of [MS-PST]. Nothing is loaded
//! ahead of use: a lookup walks the pages on its path, through a small cache.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Bad(String),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Bad(why) => f.write_str(why),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn bad<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::Bad(why.into()))
}

pub fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    match b.get(at..at + 2) {
        Some(b) => Ok(u16::from_le_bytes([b[0], b[1]])),
        None => bad("a structure ends early"),
    }
}

pub fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from(u16_at(b, at)?) | u32::from(u16_at(b, at + 2)?) << 16)
}

fn u64_at(b: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from(u32_at(b, at)?) | u64::from(u32_at(b, at + 4)?) << 32)
}

/// The file, with the cancellation check and the counters every read passes.
pub struct Source {
    file: File,
    pub len: u64,
    pub reads: u64,
    pub bytes: u64,
    pub cancel: Arc<AtomicBool>,
    /// Cancel after this many reads, for the tests.
    pub cancel_after: Option<u64>,
}

impl Source {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            file,
            len,
            reads: 0,
            bytes: 0,
            cancel: Arc::default(),
            cancel_after: None,
        })
    }

    pub fn read(&mut self, at: u64, size: usize) -> Result<Vec<u8>> {
        if self.cancel_after.is_some_and(|n| self.reads >= n) {
            self.cancel.store(true, Ordering::Relaxed);
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if at.checked_add(size as u64).is_none_or(|end| end > self.len) {
            return bad(format!("{size} bytes at {at} are past the end of the file"));
        }
        self.reads += 1;
        self.bytes += size as u64;
        let mut data = vec![0; size];
        self.file.seek(SeekFrom::Start(at))?;
        self.file.read_exact(&mut data)?;
        Ok(data)
    }
}

/// 5.3: CRC-32 with no initial or final inversion, a byte at a time.
pub fn crc(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut n = 0;
        while n < 256 {
            let (mut c, mut k) = (n as u32, 0);
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ c >> 1
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[n] = c;
            n += 1;
        }
        table
    };
    data.iter().fold(0, |c, &b| {
        TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ c >> 8
    })
}

/// 5.5
pub fn signature(at: u64, id: u64) -> u16 {
    let x = (at ^ id) as u32;
    (x >> 16) as u16 ^ x as u16
}

/// 5.1: the encoding table, the middle table and the decoding table.
struct Tables([u8; 768]);

impl Tables {
    fn new() -> Self {
        let mut tables = [0; 768];
        let hex = include_str!("../tables.txt")
            .bytes()
            .filter(u8::is_ascii_hexdigit);
        for (n, c) in hex.enumerate() {
            let digit = (c as char).to_digit(16).unwrap_or(0) as u8;
            tables[n / 2] = tables[n / 2] << 4 | digit;
        }
        Self(tables)
    }

    fn decode(&self, crypt: u8, id: u64, data: &mut [u8]) {
        let (r, rest) = self.0.split_at(256);
        let (s, i) = rest.split_at(256);
        match crypt {
            1 => data.iter_mut().for_each(|b| *b = i[usize::from(*b)]),
            2 => {
                let mut w = (id as u32 ^ id as u32 >> 16) as u16;
                for b in data {
                    let [low, high] = w.to_le_bytes();
                    let x = r[usize::from(b.wrapping_add(low))].wrapping_add(high);
                    *b = i[usize::from(s[usize::from(x)].wrapping_sub(high))].wrapping_sub(low);
                    w = w.wrapping_add(1);
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Ansi,
    Unicode,
    /// The 4 KiB pages and compressed blocks of Outlook 2013 and later.
    Unicode4k,
}

#[derive(Clone, Copy, Debug)]
struct Reference {
    id: u64,
    at: u64,
}

/// A block B-tree entry.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub id: u64,
    pub at: u64,
    stored: usize,
    pub size: usize,
}

/// A node: its data and its subnodes, as block IDs (0 is none).
#[derive(Clone, Copy, Debug, Default)]
pub struct Node {
    pub data: u64,
    pub sub: u64,
}

const CACHED_PAGES: usize = 64;
/// Subnode entries held for one node before the node is refused.
const MAX_SUBNODES: usize = 1 << 20;
const PAGE_BLOCKS: u8 = 0x80;
const PAGE_NODES: u8 = 0x81;

pub struct Ndb {
    pub source: Source,
    pub layout: Layout,
    pub crypt: u8,
    pub offline: bool,
    nodes: Reference,
    blocks: Reference,
    cache: VecDeque<(u64, Rc<Vec<u8>>)>,
    tables: Tables,
}

impl Ndb {
    /// 2.2.2.6
    pub fn open(mut source: Source) -> Result<Self> {
        let head = source.read(0, 512)?;
        if head[..4] != *b"!BDN" {
            return bad("not a PST or OST file");
        }
        let offline = match &head[8..10] {
            b"SM" => false,
            b"SO" => true,
            other => return bad(format!("client signature {other:02x?} is not supported")),
        };
        let version = u16_at(&head, 10)?;
        let layout = match version {
            14 | 15 => Layout::Ansi,
            23 => Layout::Unicode,
            36 => Layout::Unicode4k,
            37 => return bad("version 37: written for Windows Information Protection"),
            other => return bad(format!("file version {other} is not supported")),
        };
        if crc(&head[8..479]) != u32_at(&head, 4)? {
            return bad("the header checksum is wrong");
        }
        let (crypt, nodes, blocks) = if layout == Layout::Ansi {
            let at = |n| Ok::<_, Error>(u64::from(u32_at(&head, n)?));
            let pair = |n| {
                Ok::<_, Error>(Reference {
                    id: at(n)?,
                    at: at(n + 4)?,
                })
            };
            (head[461], pair(184)?, pair(192)?)
        } else {
            let pair = |n| {
                Ok::<_, Error>(Reference {
                    id: u64_at(&head, n)?,
                    at: u64_at(&head, n + 8)?,
                })
            };
            (source.read(512, 2)?[1], pair(216)?, pair(232)?)
        };
        match crypt {
            0..=2 => {}
            0x10 => return bad("encrypted by Windows Information Protection"),
            other => return bad(format!("encoding {other} is not supported")),
        }
        let cache = VecDeque::new();
        Ok(Self {
            source,
            layout,
            crypt,
            offline,
            nodes,
            blocks,
            cache,
            tables: Tables::new(),
        })
    }

    fn id(&self, b: &[u8], n: usize) -> Result<u64> {
        match self.layout {
            Layout::Ansi => Ok(u64::from(u32_at(b, n * 4)?)),
            _ => u64_at(b, n * 8),
        }
    }

    fn id_size(&self) -> usize {
        if self.layout == Layout::Ansi { 4 } else { 8 }
    }

    /// The most bytes one block holds.
    pub fn max_data(&self) -> usize {
        match self.layout {
            Layout::Ansi => 8180,
            Layout::Unicode => 8176,
            Layout::Unicode4k => 65512,
        }
    }

    /// 2.2.2.7: one checked B-tree page, as (entries, entry size, level).
    fn page(&mut self, page: Reference, kind: u8) -> Result<(Rc<Vec<u8>>, usize, usize, u8)> {
        let (size, entries, trailer) = match self.layout {
            Layout::Ansi => (512, 496, 500),
            Layout::Unicode => (512, 488, 496),
            Layout::Unicode4k => (4096, 4056, 4072),
        };
        let data = match self.cache.iter().find(|(at, _)| *at == page.at) {
            Some((_, data)) => data.clone(),
            None => {
                let data = Rc::new(self.source.read(page.at, size)?);
                let (check, id) = match self.layout {
                    Layout::Ansi => (trailer + 8, u64::from(u32_at(&data, trailer + 4)?)),
                    _ => (trailer + 4, u64_at(&data, trailer + 8)?),
                };
                if crc(&data[..trailer]) != u32_at(&data, check)? {
                    return bad(format!(
                        "the B-tree page at {} has a wrong checksum",
                        page.at
                    ));
                }
                if id != page.id || u16_at(&data, trailer + 2)? != signature(page.at, id) {
                    return bad(format!(
                        "the page at {} is not the one its parent names",
                        page.at
                    ));
                }
                if self.cache.len() == CACHED_PAGES {
                    self.cache.pop_front();
                }
                self.cache.push_back((page.at, data.clone()));
                data
            }
        };
        if data[trailer] != kind || data[trailer + 1] != kind {
            return bad(format!("the page at {} has another type", page.at));
        }
        let (count, width, level) = if self.layout == Layout::Unicode4k {
            (
                usize::from(u16_at(&data, entries)?),
                usize::from(data[entries + 4]),
                data[entries + 5],
            )
        } else {
            (
                usize::from(data[entries]),
                usize::from(data[entries + 2]),
                data[entries + 3],
            )
        };
        let least = match (level, kind) {
            (0, PAGE_NODES) => 3 * self.id_size() + 4,
            (0, _) => 2 * self.id_size() + 4,
            _ => 3 * self.id_size(),
        };
        if width < least || count * width > entries || level > 8 {
            return bad(format!("the page at {} has impossible counts", page.at));
        }
        Ok((data, count, width, level))
    }

    /// The leaf entry for `key`. A child has to be one level below its
    /// parent, so a page that points back at itself ends the search.
    fn find(&mut self, root: Reference, kind: u8, key: u64) -> Result<Option<Vec<u8>>> {
        let (mut page, mut expected) = (root, None);
        loop {
            let (data, count, width, level) = self.page(page, kind)?;
            if expected.is_some_and(|e| e != level) {
                return bad(format!(
                    "the B-tree page at {} is at the wrong level",
                    page.at
                ));
            }
            // Bit 0 of a block ID is reserved and not part of the key.
            let mask = if kind == PAGE_BLOCKS { !1 } else { !0 };
            let mut low = 0;
            let mut high = count;
            while low < high {
                let middle = (low + high) / 2;
                if self.id(&data[middle * width..], 0)? & mask <= key & mask {
                    low = middle + 1;
                } else {
                    high = middle;
                }
            }
            if low == 0 {
                return Ok(None);
            }
            let entry = &data[(low - 1) * width..low * width];
            if level == 0 {
                let found = self.id(entry, 0)? & mask == key & mask;
                return Ok(found.then(|| entry.to_vec()));
            }
            page = Reference {
                id: self.id(entry, 1)?,
                at: self.id(entry, 2)?,
            };
            expected = Some(level - 1);
        }
    }

    pub fn node(&mut self, nid: u32) -> Result<Option<Node>> {
        let Some(entry) = self.find(self.nodes, PAGE_NODES, u64::from(nid))? else {
            return Ok(None);
        };
        Ok(Some(Node {
            data: self.id(&entry, 1)?,
            sub: self.id(&entry, 2)?,
        }))
    }

    pub fn block(&mut self, id: u64) -> Result<Block> {
        let Some(entry) = self.find(self.blocks, PAGE_BLOCKS, id)? else {
            return bad(format!("block {id:#x} is not in the file"));
        };
        self.block_entry(&entry)
    }

    fn block_entry(&self, entry: &[u8]) -> Result<Block> {
        let at = 2 * self.id_size();
        let stored = usize::from(u16_at(entry, at)?);
        let size = match self.layout {
            Layout::Unicode4k => usize::from(u16_at(entry, at + 2)?),
            _ => stored,
        };
        Ok(Block {
            id: self.id(entry, 0)?,
            at: self.id(entry, 1)?,
            stored,
            size,
        })
    }

    /// 2.2.2.8: one checked, inflated and decoded block.
    pub fn load(&mut self, block: Block) -> Result<Vec<u8>> {
        let (align, trailer) = match self.layout {
            Layout::Ansi => (64, 12),
            Layout::Unicode => (64, 16),
            Layout::Unicode4k => (512, 24),
        };
        if block.stored == 0 || block.stored.max(block.size) > self.max_data() {
            return bad(format!("block {:#x} has an impossible size", block.id));
        }
        let slot = (block.stored + trailer).next_multiple_of(align);
        let mut data = self.source.read(block.at, slot)?;
        let tail = data.split_off(slot - trailer);
        data.truncate(block.stored);
        let (check, id) = match self.layout {
            Layout::Ansi => (u32_at(&tail, 8)?, u64::from(u32_at(&tail, 4)?)),
            _ => (u32_at(&tail, 4)?, u64_at(&tail, 8)?),
        };
        if usize::from(u16_at(&tail, 0)?) != block.stored || id & !1 != block.id & !1 {
            return bad(format!("block {:#x} is not where the file says", block.id));
        }
        if crc(&data) != check {
            return bad(format!("block {:#x} has a wrong checksum", block.id));
        }
        if block.size != block.stored {
            let mut full = Vec::with_capacity(block.size);
            let limit = block.size as u64 + 1;
            let done = flate2::read::ZlibDecoder::new(&data[..])
                .take(limit)
                .read_to_end(&mut full);
            if done.is_err() || full.len() != block.size {
                return bad(format!(
                    "block {:#x} does not inflate to its size",
                    block.id
                ));
            }
            data = full;
        }
        if block.id & 2 == 0 {
            self.tables.decode(self.crypt, id, &mut data);
        }
        Ok(data)
    }

    /// The length of a node's data, without reading the data.
    pub fn size(&mut self, id: u64) -> Result<u64> {
        if id == 0 {
            return Ok(0);
        }
        let block = self.block(id)?;
        if id & 2 == 0 {
            return Ok(block.size as u64);
        }
        Ok(u64::from(u32_at(&self.load(block)?, 4)?))
    }

    /// 2.2.2.8.3.2: passes a node's data to `each`, a block at a time. At
    /// most three blocks are in memory: an XXBLOCK, an XBLOCK and the data.
    pub fn stream(&mut self, id: u64, each: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<u64> {
        if id == 0 {
            return Ok(0);
        }
        self.stream_level(id, None, each)
    }

    fn stream_level(
        &mut self,
        id: u64,
        expected: Option<u8>,
        each: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<u64> {
        let block = self.block(id)?;
        let data = self.load(block)?;
        if id & 2 == 0 {
            if expected.is_some_and(|level| level != 0) {
                return bad(format!("block {id:#x} is at the wrong level of its tree"));
            }
            each(&data)?;
            return Ok(data.len() as u64);
        }
        let (children, level, total) = self.children(&data, id)?;
        if expected.is_some_and(|e| e != level) {
            return bad(format!("block {id:#x} is at the wrong level of its tree"));
        }
        let mut done = 0;
        for child in children {
            done += self.stream_level(child, Some(level - 1), each)?;
            if done > total {
                return bad(format!("the tree of block {id:#x} holds more than it says"));
            }
        }
        if done != total {
            return bad(format!(
                "the tree of block {id:#x} holds {done} bytes of {total}"
            ));
        }
        Ok(done)
    }

    fn children(&self, data: &[u8], id: u64) -> Result<(Vec<u64>, u8, u64)> {
        let (count, level) = (usize::from(u16_at(data, 2)?), data[1]);
        if data[0] != 1 || !(1..=2).contains(&level) || 8 + count * self.id_size() > data.len() {
            return bad(format!("block {id:#x} is not a data tree"));
        }
        let ids = (0..count)
            .map(|n| self.id(&data[8..], n))
            .collect::<Result<_>>()?;
        Ok((ids, level, u64::from(u32_at(data, 4)?)))
    }

    /// The data blocks of a node, in order, without reading them.
    pub fn data_blocks(&mut self, id: u64) -> Result<Vec<u64>> {
        if id == 0 {
            return Ok(Vec::new());
        }
        if id & 2 == 0 {
            return Ok(vec![id]);
        }
        let block = self.block(id)?;
        let data = self.load(block)?;
        let (ids, level, _) = self.children(&data, id)?;
        if level == 1 {
            return Ok(ids);
        }
        let mut all = Vec::new();
        for id in ids {
            let block = self.block(id)?;
            let data = self.load(block)?;
            let (ids, level, _) = self.children(&data, id)?;
            // A heap and a row matrix address their blocks with 16 bits.
            if level != 1 || all.len() > 1 << 16 {
                return bad(format!("block {id:#x} is at the wrong level of its tree"));
            }
            all.extend(ids);
        }
        Ok(all)
    }

    /// 2.2.2.8.3.3: the subnodes under `id`.
    pub fn subnodes(&mut self, id: u64) -> Result<BTreeMap<u32, Node>> {
        let mut found = BTreeMap::new();
        if id != 0 {
            self.subnodes_level(id, None, &mut found)?;
        }
        Ok(found)
    }

    fn subnodes_level(
        &mut self,
        id: u64,
        expected: Option<u8>,
        found: &mut BTreeMap<u32, Node>,
    ) -> Result<()> {
        let block = self.block(id)?;
        let data = self.load(block)?;
        let (count, level) = (usize::from(u16_at(&data, 2)?), data[1]);
        let head = if self.layout == Layout::Ansi { 4 } else { 8 };
        let width = self.id_size() * if level == 0 { 3 } else { 2 };
        if id & 2 == 0 || data[0] != 2 || level > 1 || head + count * width > data.len() {
            return bad(format!("block {id:#x} is not a subnode tree"));
        }
        if expected.is_some_and(|e| e != level) || found.len() + count > MAX_SUBNODES {
            return bad(format!(
                "the subnode tree of block {id:#x} is too deep or too large"
            ));
        }
        for row in data[head..head + count * width].chunks_exact(width) {
            let nid = self.id(row, 0)? as u32;
            if level == 0 {
                found.insert(
                    nid,
                    Node {
                        data: self.id(row, 1)?,
                        sub: self.id(row, 2)?,
                    },
                );
            } else {
                self.subnodes_level(self.id(row, 1)?, Some(0), found)?;
            }
        }
        Ok(())
    }

    /// Reads and checks every block the block B-tree names.
    pub fn check(&mut self) -> Result<(u64, Vec<String>)> {
        let (mut blocks, mut damage) = (0, Vec::new());
        let mut pending = vec![(self.blocks, None)];
        while let Some((page, expected)) = pending.pop() {
            let (data, count, width, level) = match self.page(page, PAGE_BLOCKS) {
                Err(Error::Bad(why)) => {
                    damage.push(why);
                    continue;
                }
                page => page?,
            };
            if expected.is_some_and(|e| e != level) {
                damage.push(format!(
                    "the B-tree page at {} is at the wrong level",
                    page.at
                ));
                continue;
            }
            for entry in data[..count * width].chunks_exact(width) {
                if level > 0 {
                    let child = Reference {
                        id: self.id(entry, 1)?,
                        at: self.id(entry, 2)?,
                    };
                    pending.push((child, Some(level - 1)));
                    continue;
                }
                blocks += 1;
                let block = self.block_entry(entry)?;
                match self.load(block) {
                    Err(Error::Bad(why)) => damage.push(why),
                    done => drop(done?),
                }
            }
        }
        Ok((blocks, damage))
    }
}
