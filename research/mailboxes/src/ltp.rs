//! Heaps, B-trees on heaps, property contexts and table contexts
//! ([MS-PST] 2.3) over one node of the database.

use crate::ndb::{Error, Ndb, Node, Result, bad, u16_at, u32_at};
use std::collections::{BTreeMap, VecDeque};

pub const INT: u16 = 0x03;
pub const BOOL: u16 = 0x0B;
pub const OBJECT: u16 = 0x0D;
pub const STRING8: u16 = 0x1E;
pub const STRING: u16 = 0x1F;

/// Heap pages kept in memory for one table or property context.
const CACHED_BLOCKS: usize = 4;

/// Where a value is: in the heap, or in a subnode of the context.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Heap(u32),
    Node(u32),
}

fn place(hnid: u32) -> Place {
    if hnid & 0x1F == 0 {
        Place::Heap(hnid)
    } else {
        Place::Node(hnid)
    }
}

/// Receives the key and the data of each record.
type Each<'a> = dyn FnMut(&[u8], &[u8]) -> Result<()> + 'a;

/// A heap-on-node, read a page at a time.
pub struct Heap {
    blocks: Vec<u64>,
    cache: VecDeque<(usize, Vec<u8>)>,
    pub subnodes: BTreeMap<u32, Node>,
    client: u8,
    root: u32,
}

impl Heap {
    pub fn open(ndb: &mut Ndb, node: Node) -> Result<Self> {
        let blocks = ndb.data_blocks(node.data)?;
        let subnodes = ndb.subnodes(node.sub)?;
        let mut heap = Self {
            blocks,
            cache: VecDeque::new(),
            subnodes,
            client: 0,
            root: 0,
        };
        let first = heap.page(ndb, 0)?;
        if first.len() < 12 || first[2] != 0xEC {
            return bad("a node is not a heap");
        }
        (heap.client, heap.root) = (first[3], u32_at(first, 4)?);
        Ok(heap)
    }

    fn page(&mut self, ndb: &mut Ndb, number: usize) -> Result<&[u8]> {
        if let Some(at) = self.cache.iter().position(|(n, _)| *n == number) {
            return Ok(&self.cache[at].1);
        }
        let Some(&id) = self.blocks.get(number) else {
            return bad("a heap ID names a page the heap does not have");
        };
        let block = ndb.block(id)?;
        let data = ndb.load(block)?;
        if self.cache.len() == CACHED_BLOCKS {
            self.cache.pop_front();
        }
        self.cache.push_back((number, data));
        Ok(&self.cache[self.cache.len() - 1].1)
    }

    /// 2.3.1.1: five type bits, eleven index bits and sixteen page bits.
    pub fn item(&mut self, ndb: &mut Ndb, hid: u32) -> Result<Vec<u8>> {
        let index = (hid >> 5 & 0x7FF) as usize;
        if hid & 0x1F != 0 || index == 0 {
            return bad(format!("{hid:#x} is not a heap ID"));
        }
        let page = self.page(ndb, (hid >> 16) as usize)?;
        let map = usize::from(u16_at(page, 0)?);
        if index > usize::from(u16_at(page, map)?) {
            return bad(format!("heap ID {hid:#x} names no item"));
        }
        let start = usize::from(u16_at(page, map + 2 + 2 * index)?);
        let end = usize::from(u16_at(page, map + 4 + 2 * index)?);
        match page.get(start..end) {
            Some(item) if end <= map => Ok(item.to_vec()),
            _ => bad(format!("heap item {hid:#x} is outside its page")),
        }
    }

    /// 2.3.2: passes each (key, value) record of a tree to `each`, in order.
    fn tree(&mut self, ndb: &mut Ndb, header: u32, each: &mut Each) -> Result<()> {
        let head = self.item(ndb, header)?;
        if head.len() < 8 || head[0] != 0xB5 || head[1] == 0 || head[3] > 8 {
            return bad("a heap tree has a wrong header");
        }
        let sizes = (usize::from(head[1]), usize::from(head[2]));
        match u32_at(&head, 4)? {
            0 => Ok(()),
            root => self.level(ndb, root, sizes, head[3], each),
        }
    }

    fn level(
        &mut self,
        ndb: &mut Ndb,
        hid: u32,
        sizes: (usize, usize),
        level: u8,
        each: &mut Each,
    ) -> Result<()> {
        let (key, value) = sizes;
        let item = self.item(ndb, hid)?;
        for row in item.chunks_exact(key + if level == 0 { value } else { 4 }) {
            if level == 0 {
                each(&row[..key], &row[key..])?;
            } else {
                self.level(ndb, u32_at(row, key)?, sizes, level - 1, each)?;
            }
        }
        Ok(())
    }

    /// The length of a value, without reading one that is in a subnode.
    pub fn size(&mut self, ndb: &mut Ndb, place: Place) -> Result<u64> {
        match place {
            Place::Heap(0) => Ok(0),
            Place::Heap(hid) => Ok(self.item(ndb, hid)?.len() as u64),
            Place::Node(nid) => {
                let data = self.subnode(nid)?.data;
                ndb.size(data)
            }
        }
    }

    pub fn stream(
        &mut self,
        ndb: &mut Ndb,
        place: Place,
        each: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<u64> {
        match place {
            Place::Heap(0) => Ok(0),
            Place::Heap(hid) => {
                let item = self.item(ndb, hid)?;
                each(&item)?;
                Ok(item.len() as u64)
            }
            Place::Node(nid) => {
                let data = self.subnode(nid)?.data;
                ndb.stream(data, each)
            }
        }
    }

    /// A whole value that has to be small, such as a name.
    pub fn small(&mut self, ndb: &mut Ndb, place: Place, limit: usize) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        self.stream(ndb, place, &mut |part| {
            if all.len() + part.len() > limit {
                return bad(format!("a value is longer than {limit} bytes"));
            }
            all.extend_from_slice(part);
            Ok(())
        })?;
        Ok(all)
    }

    pub fn subnode(&self, nid: u32) -> Result<Node> {
        self.subnodes
            .get(&nid)
            .copied()
            .ok_or_else(|| Error::Bad(format!("subnode {nid:#x} is missing")))
    }
}

/// 2.3.3: a property context.
pub struct Properties {
    pub heap: Heap,
    values: BTreeMap<u16, (u16, u32)>,
}

impl Properties {
    pub fn open(ndb: &mut Ndb, node: Node) -> Result<Self> {
        let mut heap = Heap::open(ndb, node)?;
        if heap.client != 0xBC {
            return bad("a node is not a property context");
        }
        let mut values = BTreeMap::new();
        heap.tree(ndb, heap.root, &mut |key, value| {
            if value.len() != 6 {
                return bad("a property context has another record size");
            }
            values.insert(u16_at(key, 0)?, (u16_at(value, 0)?, u32_at(value, 2)?));
            Ok(())
        })?;
        Ok(Self { heap, values })
    }

    pub fn int(&self, id: u16) -> Option<u32> {
        match self.values.get(&id) {
            Some(&(INT | BOOL, value)) => Some(value),
            _ => None,
        }
    }

    pub fn place(&self, id: u16) -> Option<(u16, Place)> {
        self.values
            .get(&id)
            .map(|&(kind, value)| (kind, place(value)))
    }

    /// An 8-byte value, such as a FILETIME.
    pub fn long(&mut self, ndb: &mut Ndb, id: u16) -> Result<Option<u64>> {
        let Some((_, place)) = self.place(id) else {
            return Ok(None);
        };
        let data = self.heap.small(ndb, place, 8)?;
        Ok(data.try_into().ok().map(u64::from_le_bytes))
    }

    /// 2.3.3.5: the subnode an object property names.
    pub fn object(&mut self, ndb: &mut Ndb, id: u16) -> Result<Option<Node>> {
        let Some((OBJECT, place)) = self.place(id) else {
            return Ok(None);
        };
        let data = self.heap.small(ndb, place, 8)?;
        self.heap.subnode(u32_at(&data, 0)?).map(Some)
    }

    pub fn text(&mut self, ndb: &mut Ndb, id: u16, page: u32) -> Result<Option<String>> {
        let Some((kind, place)) = self.place(id) else {
            return Ok(None);
        };
        let data = self.heap.small(ndb, place, 1 << 16)?;
        Ok(Some(decode(kind, &data, page)))
    }
}

/// Decodes a string property. 8-bit strings are in the message's code page.
pub fn decode(kind: u16, data: &[u8], page: u32) -> String {
    if kind != STRING8 {
        return encoding_rs::UTF_16LE
            .decode_without_bom_handling(data)
            .0
            .into_owned();
    }
    let encoding = match page {
        65001 => encoding_rs::UTF_8,
        932 => encoding_rs::SHIFT_JIS,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        _ => encoding_rs::WINDOWS_1252,
    };
    encoding.decode_without_bom_handling(data).0.into_owned()
}

/// 2.3.4: the row IDs of a table context, in row index order, which is
/// ascending. The prototype needs no column: names come from the objects.
pub fn row_ids(ndb: &mut Ndb, node: Node, limit: usize) -> Result<Vec<u32>> {
    let mut heap = Heap::open(ndb, node)?;
    if heap.client != 0x7C {
        return bad("a node is not a table");
    }
    let info = heap.item(ndb, heap.root)?;
    let mut ids = Vec::new();
    heap.tree(ndb, u32_at(&info, 10)?, &mut |key, _| {
        if ids.len() == limit {
            return bad(format!("a table has more than {limit} rows"));
        }
        ids.push(u32_at(key, 0)?);
        Ok(())
    })?;
    Ok(ids)
}
