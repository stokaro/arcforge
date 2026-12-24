//! The node database of an Outlook store ([MS-PST] 2.2): the header, the
//! pages of the two B-trees, blocks, data trees and subnodes. Section
//! numbers are those of [MS-PST], which does not describe the layout with
//! 4 KiB pages. `docs/outlook.md` has the facts measured for that one.
//!
//! Nothing is read before it is needed. Every page and block has a checksum
//! and its own ID, and both are compared before the data is used.

use std::collections::HashMap;
use std::fmt::{self, Display};
use std::io::{self, Read};
use std::sync::Arc;

use super::NAME;
use super::encoding;
use crate::archive::provider::BudgetReader;
use crate::archive::{ArchiveError, lzfu};

pub(super) const SIGNATURE: &[u8; 4] = b"!BDN";
/// The longest header, which a store with 8-byte IDs has.
pub(super) const HEADER: usize = 564;
const SHORT_HEADER: usize = 512;

/// What the header's checksums cover, from this offset.
const SUMMED: usize = 8;
const PARTLY: usize = 471;
const FULLY: usize = 516;

const BLOCK_PAGES: u8 = 0x80;
const NODE_PAGES: u8 = 0x81;
/// No tree is as deep as this.
const MAX_LEVEL: u8 = 8;

/// What a part of the store could not be read for.
#[derive(Debug)]
pub(super) enum Fault {
    /// The part is damaged, and the others can still be read.
    Damaged(String),
    /// The work ends here: a cancel, a limit or a failed read.
    Stop(ArchiveError),
}

pub(super) type Result<T, E = Fault> = std::result::Result<T, E>;

impl From<ArchiveError> for Fault {
    fn from(error: ArchiveError) -> Self {
        match error {
            ArchiveError::InvalidArchive(problem) => Self::Damaged(problem),
            error => Self::Stop(error),
        }
    }
}

impl From<lzfu::Damage> for Fault {
    fn from(damage: lzfu::Damage) -> Self {
        Self::Damaged(damage.0.into())
    }
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        ArchiveError::from(error).into()
    }
}

impl From<Fault> for ArchiveError {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Damaged(problem) => Self::InvalidArchive(format!("invalid {NAME}: {problem}")),
            Fault::Stop(error) => error,
        }
    }
}

pub(super) fn damaged<T>(problem: impl Display) -> Result<T> {
    Err(Fault::Damaged(problem.to_string()))
}

fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N]> {
    match bytes.get(at..).and_then(|rest| rest.first_chunk()) {
        Some(field) => Ok(*field),
        None => damaged("a structure is cut short"),
    }
}

pub(super) fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(field(bytes, at)?))
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(field(bytes, at)?))
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(field(bytes, at)?))
}

/// 5.3: CRC-32 without the usual inversions at its start and end.
pub(super) fn checksum(bytes: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new_with_initial(u32::MAX);
    hasher.update(bytes);
    !hasher.finalize()
}

/// 5.5: what a page or a block has besides its ID to say where it belongs.
fn signature(at: u64, id: u64) -> u16 {
    let mixed = (at ^ id) as u32;
    (mixed >> 16) as u16 ^ mixed as u16
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layout {
    /// 4-byte IDs and offsets, of Outlook 97 to 2002.
    Ansi,
    /// 8-byte IDs and offsets, since Outlook 2003.
    Unicode,
    /// 4 KiB pages and packed blocks, of offline files since Outlook 2013.
    Large,
}

/// The places in a B-tree page.
struct PageShape {
    size: usize,
    counts: usize,
    trailer: usize,
}

impl Layout {
    pub fn id_size(self) -> usize {
        match self {
            Self::Ansi => 4,
            Self::Unicode | Self::Large => 8,
        }
    }

    pub fn id(self, bytes: &[u8], number: usize) -> Result<u64> {
        match self {
            Self::Ansi => Ok(u64::from(u32_at(bytes, number * 4)?)),
            Self::Unicode | Self::Large => u64_at(bytes, number * 8),
        }
    }

    fn page(self) -> PageShape {
        let (size, counts, trailer) = match self {
            Self::Ansi => (512, 496, 500),
            Self::Unicode => (512, 488, 496),
            Self::Large => (4096, 4056, 4072),
        };
        PageShape {
            size,
            counts,
            trailer,
        }
    }

    /// The most bytes that a block holds.
    pub fn block_size(self) -> usize {
        match self {
            Self::Ansi => 8180,
            Self::Unicode => 8176,
            Self::Large => 65512,
        }
    }

    /// What a block with its trailer is a multiple of, and the trailer.
    fn slot(self) -> (usize, usize) {
        match self {
            Self::Ansi => (64, 12),
            Self::Unicode => (64, 16),
            Self::Large => (512, 24),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Encoding {
    None,
    Permute,
    Cyclic,
}

/// Where a page is, and the ID it has to have.
#[derive(Clone, Copy, Debug)]
struct Reference {
    id: u64,
    at: u64,
}

/// 2.2.2.6: what a reader needs of the header.
#[derive(Clone, Copy, Debug)]
pub(super) struct Header {
    pub layout: Layout,
    /// An offline copy of a mailbox and not a personal folders file.
    pub offline: bool,
    pub version: u16,
    pub encoding: Encoding,
    /// The checksum of the whole header, which changes with every write.
    pub sum: u32,
    nodes: Reference,
    blocks: Reference,
}

/// Why a store of a kind that ArcForge knows is not read, if it is one.
fn refusal(offline: bool, version: u16) -> Option<&'static str> {
    match (offline, version) {
        (true, 14 | 15) => Some(
            "This OST file has the layout of Outlook 97 to 2002. ArcForge does not read it, because no file to check it with is known.",
        ),
        (_, 37) => Some(
            "This file is encrypted by Windows Information Protection. Only a Windows account of the organization that protects it can read it.",
        ),
        _ => None,
    }
}

impl Header {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if !bytes.starts_with(SIGNATURE) {
            return damaged("it has no signature");
        }
        let unsupported = |reason: String| Err(Fault::Stop(ArchiveError::Unsupported(reason)));
        let offline = match bytes.get(8..10) {
            Some(b"SM") => false,
            Some(b"SO") => true,
            Some(b"AB") => {
                return unsupported(
                    "This file is an Outlook address book (PAB). ArcForge reads PST and OST files."
                        .into(),
                );
            }
            Some(other) => {
                return unsupported(format!(
                    "This Outlook file is of the unknown kind {:02x} {:02x}. ArcForge reads PST and OST files.",
                    other[0], other[1]
                ));
            }
            None => return damaged("the header is cut short"),
        };
        let version = u16_at(bytes, 10)?;
        if let Some(reason) = refusal(offline, version) {
            return unsupported(reason.into());
        }
        let layout = match version {
            14 | 15 => Layout::Ansi,
            // Writers other than Outlook use numbers between the two.
            16..=23 => Layout::Unicode,
            36 => Layout::Large,
            _ => {
                return unsupported(format!(
                    "This Outlook file has version {version}. ArcForge reads versions 14, 15, 23 and 36."
                ));
            }
        };
        let length = if layout == Layout::Ansi {
            SHORT_HEADER
        } else {
            HEADER
        };
        let Some(bytes) = bytes.get(..length) else {
            return damaged("the header is cut short");
        };
        if checksum(&bytes[SUMMED..SUMMED + PARTLY]) != u32_at(bytes, 4)? {
            return damaged("the header has a wrong checksum");
        }
        let root = if layout == Layout::Ansi { 184 } else { 216 };
        let reference = |number| {
            Ok::<_, Fault>(Reference {
                id: layout.id(&bytes[root..], number)?,
                at: layout.id(&bytes[root..], number + 1)?,
            })
        };
        let method = if layout == Layout::Ansi {
            bytes[461]
        } else {
            // The first checksum ends before the byte with the encoding.
            if checksum(&bytes[SUMMED..SUMMED + FULLY]) != u32_at(bytes, 524)? {
                return damaged("the header has a wrong checksum");
            }
            bytes[513]
        };
        let encoding = match method {
            0 => Encoding::None,
            1 => Encoding::Permute,
            2 => Encoding::Cyclic,
            0x10 => {
                return unsupported(refusal(offline, 37).unwrap_or_default().into());
            }
            other => {
                return unsupported(format!(
                    "The data of this Outlook file is encoded with the unknown method {other}."
                ));
            }
        };
        Ok(Self {
            layout,
            offline,
            version,
            encoding,
            sum: checksum(bytes),
            nodes: reference(0)?,
            blocks: reference(2)?,
        })
    }
}

/// What was read last, up to a number of bytes. What is used again stays.
#[derive(Debug)]
struct Recent<T> {
    young: HashMap<u64, Arc<T>>,
    old: HashMap<u64, Arc<T>>,
    /// What the young half holds.
    bytes: usize,
}

/// The most that one half of a [`Recent`] holds.
const HALF: usize = 2 * 1024 * 1024;

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self {
            young: HashMap::new(),
            old: HashMap::new(),
            bytes: 0,
        }
    }
}

impl<T> Recent<T> {
    fn get(&mut self, key: u64, size: impl Fn(&T) -> usize) -> Option<Arc<T>> {
        if let Some(found) = self.young.get(&key) {
            return Some(Arc::clone(found));
        }
        let found = self.old.remove(&key)?;
        self.put(key, Arc::clone(&found), size(&found));
        Some(found)
    }

    fn put(&mut self, key: u64, value: Arc<T>, size: usize) {
        if self.bytes + size > HALF {
            self.old = std::mem::take(&mut self.young);
            self.bytes = 0;
        }
        self.bytes += size;
        self.young.insert(key, value);
    }
}

/// A checked page of a B-tree.
#[derive(Debug)]
struct Page {
    id: u64,
    kind: u8,
    level: u8,
    width: usize,
    entries: Vec<u8>,
}

/// The pages and blocks that one pass over the store used last.
#[derive(Debug, Default)]
pub(super) struct Cache {
    pages: Recent<Page>,
    blocks: Recent<Vec<u8>>,
}

/// The memory that a [`Cache`] and the blocks in work take.
pub(super) const WORKSPACE: u64 = 4 * HALF as u64 + 4 * 65536;

/// An entry of the B-tree of blocks.
#[derive(Clone, Copy, Debug)]
struct Block {
    id: u64,
    at: u64,
    /// The length in the file, which is shorter than `size` when packed.
    stored: usize,
    size: usize,
}

/// A node or a subnode: the blocks of its data and of its own subnodes, as
/// IDs. 0 is none.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Node {
    pub data: u64,
    pub subnodes: u64,
}

/// The size of some data, and what it takes in the file when that is known
/// without reading all of its blocks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Extent {
    pub size: u64,
    pub stored: Option<u64>,
}

/// Whether the block with this ID points at others and has no data itself.
fn internal(id: u64) -> bool {
    id & 2 != 0
}

/// The ID of a block without the bit that is reserved.
pub(super) fn key_of(id: u64) -> u64 {
    id & !1
}

pub(super) struct Database<'a> {
    pub header: &'a Header,
    pub cache: &'a mut Cache,
    pub reader: &'a mut BudgetReader,
}

pub(super) type Each<'a> = &'a mut dyn FnMut(&[u8]) -> Result<()>;

impl Database<'_> {
    fn read(&mut self, at: u64, size: usize) -> Result<Vec<u8>> {
        if at
            .checked_add(size as u64)
            .is_none_or(|end| end > self.reader.len())
        {
            return damaged(format_args!("{size} bytes at {at} lie outside the file"));
        }
        let mut bytes = vec![0; size];
        self.reader.read_at(at, &mut bytes)?;
        Ok(bytes)
    }

    /// 2.2.2.7
    fn page(&mut self, page: Reference, kind: u8) -> Result<Arc<Page>> {
        let known = self.cache.pages.get(page.at, |page| page.entries.len());
        let found = match known {
            Some(found) => found,
            None => {
                let found = Arc::new(self.read_page(page.at)?);
                self.cache
                    .pages
                    .put(page.at, Arc::clone(&found), found.entries.len());
                found
            }
        };
        if found.id != page.id || found.kind != kind {
            return damaged(format_args!(
                "the page at {} is not the one that the tree names",
                page.at
            ));
        }
        Ok(found)
    }

    fn read_page(&mut self, at: u64) -> Result<Page> {
        let layout = self.header.layout;
        let shape = layout.page();
        let mut bytes = self.read(at, shape.size)?;
        let trailer = &bytes[shape.trailer..];
        let kind = trailer[0];
        let (sum, id) = match layout {
            Layout::Ansi => (u32_at(trailer, 8)?, u64::from(u32_at(trailer, 4)?)),
            Layout::Unicode | Layout::Large => (u32_at(trailer, 4)?, u64_at(trailer, 8)?),
        };
        if checksum(&bytes[..shape.trailer]) != sum {
            return damaged(format_args!("the page at {at} has a wrong checksum"));
        }
        if trailer[1] != kind || u16_at(trailer, 2)? != signature(at, id) {
            return damaged(format_args!("the page at {at} belongs elsewhere"));
        }
        let counts = &bytes[shape.counts..];
        let (count, width, level) = if layout == Layout::Large {
            (usize::from(u16_at(counts, 0)?), counts[4], counts[5])
        } else {
            (usize::from(counts[0]), counts[2], counts[3])
        };
        let width = usize::from(width);
        let least = match (level, kind) {
            (0, NODE_PAGES) => 3 * layout.id_size() + 4,
            (0, _) => 2 * layout.id_size() + 4,
            _ => 3 * layout.id_size(),
        };
        if width < least || count * width > shape.counts || level > MAX_LEVEL {
            return damaged(format_args!("the page at {at} has impossible counts"));
        }
        bytes.truncate(count * width);
        Ok(Page {
            id,
            kind,
            level,
            width,
            entries: bytes,
        })
    }

    /// The entry with `key` in the tree under `page`. A page is one level
    /// below the one that names it, so a tree that points back at itself
    /// ends the search.
    fn find(&mut self, mut page: Reference, kind: u8, key: u64) -> Result<Option<Vec<u8>>> {
        let layout = self.header.layout;
        let id = |entry: &[u8]| {
            let id = layout.id(entry, 0)?;
            Ok::<_, Fault>(if kind == BLOCK_PAGES { key_of(id) } else { id })
        };
        let mut expected = None;
        loop {
            let found = self.page(page, kind)?;
            if expected.is_some_and(|level| level != found.level) {
                return damaged(format_args!(
                    "the page at {} is at the wrong level of its tree",
                    page.at
                ));
            }
            let (mut low, mut high) = (0, found.entries.len() / found.width);
            while low < high {
                let middle = low.midpoint(high);
                if id(&found.entries[middle * found.width..])? <= key {
                    low = middle + 1;
                } else {
                    high = middle;
                }
            }
            let Some(at) = low.checked_sub(1) else {
                return Ok(None);
            };
            let entry = &found.entries[at * found.width..][..found.width];
            if found.level == 0 {
                return Ok((id(entry)? == key).then(|| entry.to_vec()));
            }
            page = Reference {
                id: layout.id(entry, 1)?,
                at: layout.id(entry, 2)?,
            };
            expected = Some(found.level - 1);
        }
    }

    pub fn node(&mut self, id: u32) -> Result<Option<Node>> {
        let layout = self.header.layout;
        self.find(self.header.nodes, NODE_PAGES, u64::from(id))?
            .map(|entry| {
                Ok(Node {
                    data: layout.id(&entry, 1)?,
                    subnodes: layout.id(&entry, 2)?,
                })
            })
            .transpose()
    }

    fn block(&mut self, id: u64) -> Result<Block> {
        let layout = self.header.layout;
        let Some(entry) = self.find(self.header.blocks, BLOCK_PAGES, key_of(id))? else {
            return damaged(format_args!("the block {id:#x} is not in the file"));
        };
        let sizes = 2 * layout.id_size();
        let stored = usize::from(u16_at(&entry, sizes)?);
        let size = match layout {
            Layout::Large => usize::from(u16_at(&entry, sizes + 2)?),
            Layout::Ansi | Layout::Unicode => stored,
        };
        if stored == 0 || stored.max(size) > layout.block_size() {
            return damaged(format_args!("the block {id:#x} has an impossible size"));
        }
        Ok(Block {
            id: layout.id(&entry, 0)?,
            at: layout.id(&entry, 1)?,
            stored,
            size,
        })
    }

    /// Where the stored bytes of a block are, and how many.
    #[cfg(test)]
    pub fn place_of(&mut self, id: u64) -> Result<(u64, usize)> {
        self.block(id).map(|block| (block.at, block.stored))
    }

    /// 2.2.2.8: the data of a block, checked, unpacked and decoded.
    fn load(&mut self, id: u64) -> Result<Vec<u8>> {
        let block = self.block(id)?;
        let layout = self.header.layout;
        let (align, trailer) = layout.slot();
        let slot = (block.stored + trailer).next_multiple_of(align);
        let mut bytes = self.read(block.at, slot)?;
        let end = &bytes[slot - trailer..];
        let (sum, own) = match layout {
            Layout::Ansi => (u32_at(end, 8)?, u64::from(u32_at(end, 4)?)),
            Layout::Unicode | Layout::Large => (u32_at(end, 4)?, u64_at(end, 8)?),
        };
        if usize::from(u16_at(end, 0)?) != block.stored || key_of(own) != key_of(block.id) {
            return damaged(format_args!("the block {id:#x} is not where the tree says"));
        }
        bytes.truncate(block.stored);
        if checksum(&bytes) != sum {
            return damaged(format_args!("the block {id:#x} has a wrong checksum"));
        }
        if block.size != block.stored {
            bytes = self.unpack(&bytes, block)?;
        }
        if !internal(id) {
            match self.header.encoding {
                Encoding::None => {}
                Encoding::Permute => encoding::permute(&mut bytes),
                Encoding::Cyclic => encoding::cyclic(&mut bytes, own),
            }
        }
        Ok(bytes)
    }

    fn unpack(&self, packed: &[u8], block: Block) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(block.size + 1);
        // One byte more than the size shows data that is too long.
        let read = flate2::read::ZlibDecoder::new(packed)
            .take(block.size as u64 + 1)
            .read_to_end(&mut bytes);
        if read.is_err() {
            return damaged(format_args!(
                "the packed data of the block {:#x} is damaged",
                block.id
            ));
        }
        if bytes.len() != block.size {
            return damaged(format_args!(
                "the block {:#x} does not unpack to its size of {} bytes",
                block.id, block.size
            ));
        }
        Ok(bytes)
    }

    /// A block that is likely to be used again, such as one with a list or
    /// with the properties of a message.
    pub fn shared(&mut self, id: u64) -> Result<Arc<Vec<u8>>> {
        if let Some(found) = self.cache.blocks.get(id, Vec::len) {
            return Ok(found);
        }
        let found = Arc::new(self.load(id)?);
        self.cache.blocks.put(id, Arc::clone(&found), found.len());
        Ok(found)
    }

    /// The size of the data under `id`, without reading the data.
    pub fn extent(&mut self, id: u64) -> Result<Extent> {
        if id == 0 {
            return Ok(Extent {
                size: 0,
                stored: Some(0),
            });
        }
        if !internal(id) {
            let block = self.block(id)?;
            return Ok(Extent {
                size: block.size as u64,
                stored: Some(block.stored as u64),
            });
        }
        let (_, _, size) = self.children(id)?;
        Ok(Extent {
            size,
            stored: (self.header.layout != Layout::Large).then_some(size),
        })
    }

    /// 2.2.2.8.3.2: the blocks below a block, its level, and the size of
    /// the data under it.
    fn children(&mut self, id: u64) -> Result<(Vec<u64>, u8, u64)> {
        let layout = self.header.layout;
        let bytes = self.shared(id)?;
        let count = usize::from(u16_at(&bytes, 2)?);
        let level = bytes[1];
        if bytes[0] != 1 || !(1..=2).contains(&level) || bytes.len() < 8 + count * layout.id_size()
        {
            return damaged(format_args!("the block {id:#x} is no list of data blocks"));
        }
        let ids = (0..count)
            .map(|number| layout.id(&bytes[8..], number))
            .collect::<Result<_>>()?;
        Ok((ids, level, u64::from(u32_at(&bytes, 4)?)))
    }

    /// Give the data under `id` to `each`, a block at a time. A list of
    /// lists, a list and one block are in memory at most.
    pub fn stream(&mut self, id: u64, each: Each<'_>) -> Result<()> {
        self.stream_while(id, &mut |bytes| each(bytes).map(|()| true))
    }

    /// The first bytes under `id`, at most `most`.
    pub fn head(&mut self, id: u64, most: usize) -> Result<Vec<u8>> {
        let mut head = Vec::new();
        self.stream_while(id, &mut |bytes| {
            head.extend_from_slice(&bytes[..bytes.len().min(most - head.len())]);
            Ok(head.len() < most)
        })?;
        Ok(head)
    }

    /// [`stream`](Self::stream) until `each` says that it has enough.
    fn stream_while(&mut self, id: u64, each: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<()> {
        if id != 0 {
            self.stream_level(id, None, each)?;
        }
        Ok(())
    }

    /// The bytes that `each` got, or `None` when it has enough.
    fn stream_level(
        &mut self,
        id: u64,
        expected: Option<u8>,
        each: &mut dyn FnMut(&[u8]) -> Result<bool>,
    ) -> Result<Option<u64>> {
        let (children, level, size) = if internal(id) {
            self.children(id)?
        } else {
            (Vec::new(), 0, 0)
        };
        if expected.is_some_and(|expected| expected != level) {
            return damaged(format_args!(
                "the block {id:#x} is at the wrong level of its list"
            ));
        }
        if level == 0 {
            let bytes = self.load(id)?;
            return Ok(each(&bytes)?.then_some(bytes.len() as u64));
        }
        let mut done = 0;
        for child in children {
            let Some(read) = self.stream_level(child, Some(level - 1), each)? else {
                return Ok(None);
            };
            done += read;
            if done > size {
                return damaged(format_args!(
                    "the data under the block {id:#x} is longer than its recorded size"
                ));
            }
        }
        if done < size {
            return damaged(format_args!(
                "the data under the block {id:#x} is shorter than its recorded size"
            ));
        }
        Ok(Some(done))
    }

    /// The data blocks under `id` in order, for data that is addressed by
    /// the number of a block. There are at most `most`.
    pub fn data_blocks(&mut self, id: u64, most: usize) -> Result<Vec<u64>> {
        // 2.2.2.8: every block has a place of its own in the file.
        let (align, _) = self.header.layout.slot();
        let places = self.reader.len() / align as u64;
        let most = most.min(usize::try_from(places).unwrap_or(usize::MAX));
        if id == 0 {
            return Ok(Vec::new());
        }
        if !internal(id) {
            return Ok(vec![id]);
        }
        let too_many = || damaged(format_args!("the block {id:#x} lists too many blocks"));
        let (children, level, _) = self.children(id)?;
        if level == 1 {
            return if children.len() > most {
                too_many()
            } else {
                Ok(children)
            };
        }
        let mut all = Vec::new();
        for child in children {
            self.reader.check()?;
            let (blocks, level, _) = self.children(child)?;
            if level != 1 {
                return damaged(format_args!(
                    "the block {child:#x} is at the wrong level of its list"
                ));
            }
            if all.len() + blocks.len() > most {
                return too_many();
            }
            all.extend(blocks);
        }
        Ok(all)
    }

    /// 2.2.2.8.3.3: the subnode `id` in the tree under the block `tree`.
    pub fn subnode(&mut self, tree: u64, id: u32) -> Result<Option<Node>> {
        if tree == 0 {
            return Ok(None);
        }
        let (level, found) = self.subnode_entry(tree, id)?;
        match (level, found) {
            (_, None) => Ok(None),
            (0, Some(node)) => Ok(Some(node)),
            // The entry of a list of lists has the block in place of data.
            (_, Some(Node { data: leaf, .. })) => match self.subnode_entry(leaf, id)? {
                (0, found) => Ok(found),
                _ => damaged(format_args!(
                    "the block {leaf:#x} is at the wrong level of its list of subnodes"
                )),
            },
        }
    }

    /// The entry for `id` in one block of a subnode tree, and the level of
    /// the block. On level 1 it is the last one that does not come after.
    fn subnode_entry(&mut self, block: u64, id: u32) -> Result<(u8, Option<Node>)> {
        let layout = self.header.layout;
        let bytes = self.shared(block)?;
        let (count, level) = (usize::from(u16_at(&bytes, 2)?), bytes[1]);
        let start = if layout == Layout::Ansi { 4 } else { 8 };
        let width = layout.id_size() * if level == 0 { 3 } else { 2 };
        let entries = bytes.get(start..start + count * width);
        let (true, Some(entries)) = (internal(block) && bytes[0] == 2 && level <= 1, entries)
        else {
            return damaged(format_args!("the block {block:#x} is no list of subnodes"));
        };
        let mut found = None;
        for entry in entries.chunks_exact(width) {
            // Only the low half of the 8-byte form is used.
            let key = layout.id(entry, 0)? as u32;
            if (level == 0 && key == id) || (level == 1 && key <= id) {
                found = Some(Node {
                    data: layout.id(entry, 1)?,
                    subnodes: if level == 0 { layout.id(entry, 2)? } else { 0 },
                });
            }
        }
        Ok((level, found))
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::None => "None",
            Self::Permute => "Compressible (a fixed substitution)",
            Self::Cyclic => "High (a substitution that depends on the block)",
        })
    }
}
