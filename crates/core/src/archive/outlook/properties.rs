//! What the nodes of an Outlook store hold ([MS-PST] 2.3): heaps, the
//! B-trees on them, properties and tables.

use std::collections::HashSet;

use super::charset::{Page, Text, wide};
use super::database::{
    Database, Each, Extent, Layout, Node, Result, damaged, key_of, u16_at, u32_at, u64_at,
};

const HEAP: u8 = 0xec;
const TREE: u8 = 0xb5;
const PROPERTIES: u8 = 0xbc;
const TABLE: u8 = 0x7c;

/// [MS-OXCDATA] 2.11.1: the types of values that ArcForge reads.
pub(super) const SHORT: u16 = 0x02;
pub(super) const LONG: u16 = 0x03;
pub(super) const BOOLEAN: u16 = 0x0b;
pub(super) const OBJECT: u16 = 0x0d;
pub(super) const INTEGER64: u16 = 0x14;
pub(super) const ANSI: u16 = 0x1e;
pub(super) const TEXT: u16 = 0x1f;
pub(super) const TIME: u16 = 0x40;

/// The longest text that is kept in memory, such as a name.
pub(super) const SHORT_TEXT: usize = 0x1_0000;
/// No heap has more blocks than its IDs can name.
const HEAP_BLOCKS: usize = 0x1_0000;
/// No item has more properties than there are IDs for them.
const MOST_PROPERTIES: usize = 0x1_0000;
/// How many records are read between two looks for a cancel.
const RECORDS: usize = 4096;

/// Where the bytes of a value are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Place {
    /// A part of one block of a heap.
    Heap { block: u64, start: u16, end: u16 },
    /// All the data under a block, as a subnode has it.
    Tree(u64),
}

impl Place {
    pub const EMPTY: Self = Self::Tree(0);

    pub fn extent(self, db: &mut Database<'_>) -> Result<Extent> {
        match self {
            Self::Heap { start, end, .. } => {
                let size = u64::from(end - start);
                Ok(Extent {
                    size,
                    stored: Some(size),
                })
            }
            Self::Tree(id) => db.extent(id),
        }
    }

    pub fn stream(self, db: &mut Database<'_>, each: Each<'_>) -> Result<()> {
        match self {
            Self::Heap { block, start, end } => {
                let bytes = db.shared(block)?;
                each(part(&bytes, start.into(), end.into())?)
            }
            Self::Tree(id) => db.stream(id, each),
        }
    }

    /// The first bytes, at most `most`.
    pub fn head(self, db: &mut Database<'_>, most: usize) -> Result<Vec<u8>> {
        match self {
            Self::Heap { block, start, end } => {
                let bytes = db.shared(block)?;
                let bytes = part(&bytes, start.into(), end.into())?;
                Ok(bytes[..bytes.len().min(most)].to_vec())
            }
            Self::Tree(id) => db.head(id, most),
        }
    }
}

fn part(bytes: &[u8], start: usize, end: usize) -> Result<&[u8]> {
    match bytes.get(start..end) {
        Some(part) => Ok(part),
        None => damaged("an item lies outside its heap"),
    }
}

/// 2.3.1: a heap on the data of a node.
#[derive(Debug)]
struct Heap {
    blocks: Vec<u64>,
    subnodes: u64,
    client: u8,
    root: u32,
}

impl Heap {
    fn open(db: &mut Database<'_>, node: Node) -> Result<Self> {
        let blocks = db.data_blocks(node.data, HEAP_BLOCKS)?;
        let Some(&first) = blocks.first() else {
            return damaged("a node has no data");
        };
        let first = db.shared(first)?;
        if first.len() < 12 || first[2] != HEAP {
            return damaged("the data of a node is not a heap");
        }
        // An item would have several IDs, and a tree could have it each time.
        let mut sorted: Vec<u64> = blocks.iter().map(|&block| key_of(block)).collect();
        sorted.sort_unstable();
        if let Some(twice) = sorted.windows(2).find(|pair| pair[0] == pair[1]) {
            return damaged(format_args!("a heap has the block {:#x} twice", twice[0]));
        }
        Ok(Self {
            client: first[3],
            root: u32_at(&first, 4)?,
            blocks,
            subnodes: node.subnodes,
        })
    }

    /// 2.3.1.1: the block and the number of an item. A block of 64 KiB can
    /// have more items than 11 bits count, so its IDs use 14.
    fn split(layout: Layout, id: u32) -> (usize, usize) {
        let bits = if layout == Layout::Large { 14 } else { 11 };
        let number = (id >> 5) & ((1 << bits) - 1);
        ((id >> (5 + bits)) as usize, number as usize)
    }

    fn item(&self, db: &mut Database<'_>, id: u32) -> Result<Place> {
        let (block, number) = Self::split(db.header.layout, id);
        let (0, 1.., Some(&block)) = (id & 0x1f, number, self.blocks.get(block)) else {
            return damaged(format_args!("{id:#x} is not the ID of an item in a heap"));
        };
        let bytes = db.shared(block)?;
        // 2.3.1.5: the ends of the items follow their number.
        let map = usize::from(u16_at(&bytes, 0)?);
        if number > usize::from(u16_at(&bytes, map)?) {
            return damaged(format_args!("the heap has no item {id:#x}"));
        }
        let start = u16_at(&bytes, map + 2 + 2 * number)?;
        let end = u16_at(&bytes, map + 4 + 2 * number)?;
        if start > end || usize::from(end) > map {
            return damaged(format_args!("the item {id:#x} lies outside its heap"));
        }
        Ok(Place::Heap { block, start, end })
    }

    fn bytes(&self, db: &mut Database<'_>, id: u32) -> Result<Vec<u8>> {
        self.item(db, id)?.head(db, usize::MAX)
    }

    /// 2.3.3.2: a value is in the heap or, when it is long, in a subnode.
    fn place(&self, db: &mut Database<'_>, id: u32) -> Result<Place> {
        if id == 0 {
            return Ok(Place::EMPTY);
        }
        if id & 0x1f == 0 {
            return self.item(db, id);
        }
        self.subnode(db, id).map(|node| Place::Tree(node.data))
    }

    fn subnode(&self, db: &mut Database<'_>, id: u32) -> Result<Node> {
        match db.subnode(self.subnodes, id)? {
            Some(node) => Ok(node),
            None => damaged(format_args!("the subnode {id:#x} is missing")),
        }
    }

    /// 2.3.2: give the key and the data of each record of the tree with the
    /// header `id` to `each`, in the order of the keys.
    fn records(
        &self,
        db: &mut Database<'_>,
        id: u32,
        sizes: (usize, usize),
        each: &mut EachRecord<'_>,
    ) -> Result<()> {
        let header = self.bytes(db, id)?;
        let expected = [sizes.0 as u8, sizes.1 as u8];
        if header.len() < 8 || header[0] != TREE || header[1..3] != expected || header[3] > 8 {
            return damaged("a tree in a heap has a wrong header");
        }
        // An item that is in a tree twice would make it endless.
        let mut seen = HashSet::new();
        // Items do not overlap, so they are not longer than the heap.
        let mut room = self.blocks.len() * db.header.layout.block_size();
        let mut left = vec![(u32_at(&header, 4)?, header[3])];
        while let Some((id, level)) = left.pop() {
            if id == 0 {
                continue;
            }
            if !seen.insert(id) {
                return damaged("a tree in a heap contains itself");
            }
            db.reader.check()?;
            let item = self.bytes(db, id)?;
            room = match room.checked_sub(item.len()) {
                Some(room) => room,
                None => return damaged("a tree in a heap is longer than the heap"),
            };
            if level == 0 {
                for record in item.chunks_exact(sizes.0 + sizes.1) {
                    let (key, data) = record.split_at(sizes.0);
                    each(key, data)?;
                }
                continue;
            }
            for record in item.chunks_exact(sizes.0 + 4).rev() {
                left.push((u32_at(record, sizes.0)?, level - 1));
            }
        }
        Ok(())
    }
}

/// What takes the key and the data of a record.
type EachRecord<'a> = dyn FnMut(&[u8], &[u8]) -> Result<()> + 'a;

/// A value as its record has it.
#[derive(Clone, Copy, Debug)]
struct Value {
    id: u16,
    kind: u16,
    /// The value, or where it is when it has more than 4 bytes.
    word: u32,
}

/// 2.3.3: the properties of a folder, a message or an attachment.
#[derive(Debug)]
pub(super) struct Properties {
    heap: Heap,
    values: Vec<Value>,
}

impl Properties {
    pub fn open(db: &mut Database<'_>, node: Node) -> Result<Self> {
        let heap = Heap::open(db, node)?;
        if heap.client != PROPERTIES {
            return damaged("a node has no properties");
        }
        let mut values = Vec::new();
        heap.records(db, heap.root, (2, 6), &mut |key, data| {
            if values.len() == MOST_PROPERTIES {
                return damaged("a node has more properties than there are IDs for them");
            }
            values.push(Value {
                id: u16_at(key, 0)?,
                kind: u16_at(data, 0)?,
                word: u32_at(data, 2)?,
            });
            Ok(())
        })?;
        // They are in this order. A second value of one ID is not used.
        values.sort_by_key(|value: &Value| value.id);
        values.dedup_by_key(|value| value.id);
        Ok(Self { heap, values })
    }

    fn value(&self, id: u16) -> Option<Value> {
        let at = self.values.binary_search_by_key(&id, |value| value.id);
        Some(self.values[at.ok()?])
    }

    /// The IDs and types of all values, in the order of the IDs.
    pub fn list(&self) -> impl Iterator<Item = (u16, u16)> {
        self.values.iter().map(|value| (value.id, value.kind))
    }

    pub fn number(&self, id: u16) -> Option<u32> {
        let value = self.value(id)?;
        match value.kind {
            LONG => Some(value.word),
            SHORT => Some(value.word & 0xffff),
            BOOLEAN => Some(u32::from(value.word & 0xff != 0)),
            _ => None,
        }
    }

    /// The type of a value with a length of its own, and where it is.
    pub fn place(&self, db: &mut Database<'_>, id: u16) -> Result<Option<(u16, Place)>> {
        let Some(value) = self.value(id) else {
            return Ok(None);
        };
        Ok(Some((value.kind, self.heap.place(db, value.word)?)))
    }

    /// An 8-byte value, such as a time.
    pub fn long(&self, db: &mut Database<'_>, id: u16) -> Result<Option<u64>> {
        match self.value(id) {
            Some(value) if matches!(value.kind, TIME | INTEGER64) => {
                let bytes = self.heap.place(db, value.word)?.head(db, 8)?;
                u64_at(&bytes, 0).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// A short text, whose page is `page` when it is 8-bit text. A longer
    /// one is cut.
    pub fn text(&self, db: &mut Database<'_>, id: u16, page: Page) -> Result<Option<Text>> {
        Ok(match self.place(db, id)? {
            Some((TEXT, place)) => Some(Text::Known(wide(&place.head(db, SHORT_TEXT)?))),
            Some((ANSI, place)) => Some(Text::of(&place.head(db, SHORT_TEXT)?, page)),
            _ => None,
        })
    }

    /// 2.3.3.5: the subnode of an object, with its own subnodes.
    pub fn object(&self, db: &mut Database<'_>, id: u16) -> Result<Option<Node>> {
        match self.place(db, id)? {
            Some((OBJECT, place)) => {
                let bytes = place.head(db, 8)?;
                self.heap.subnode(db, u32_at(&bytes, 0)?).map(Some)
            }
            _ => Ok(None),
        }
    }

    pub fn subnode(&self, db: &mut Database<'_>, id: u32) -> Result<Option<Node>> {
        db.subnode(self.heap.subnodes, id)
    }

    /// What the store says of the encoding of 8-bit text in a message.
    pub fn page(&self) -> Page {
        Page::of(self.number(0x3ffd), self.number(0x3fde))
    }
}

/// A column of a table.
#[derive(Clone, Copy, Debug)]
struct Column {
    id: u16,
    kind: u16,
    at: usize,
    size: usize,
    /// The bit that says whether a row has the cell.
    bit: usize,
}

/// 2.3.4: a table, such as the recipients of a message.
#[derive(Debug)]
pub(super) struct Table {
    heap: Heap,
    index: u32,
    rows: u32,
    columns: Vec<Column>,
    /// Where the bits of a row start, and where the row ends.
    bits: usize,
    width: usize,
}

/// One row of a [`Table`].
pub(super) struct Row<'a> {
    table: &'a Table,
    bytes: Vec<u8>,
}

impl Table {
    pub fn open(db: &mut Database<'_>, node: Node) -> Result<Self> {
        let heap = Heap::open(db, node)?;
        if heap.client != TABLE {
            return damaged("a node has no table");
        }
        let info = heap.bytes(db, heap.root)?;
        let count = usize::from(*info.get(1).unwrap_or(&0));
        if info.len() < 22 + 8 * count || info[0] != TABLE {
            return damaged("a table has a wrong header");
        }
        let columns = info[22..]
            .as_chunks::<8>()
            .0
            .iter()
            .take(count)
            .map(|column| {
                Ok(Column {
                    kind: u16_at(column, 0)?,
                    id: u16_at(column, 2)?,
                    at: usize::from(u16_at(column, 4)?),
                    size: usize::from(column[6]),
                    bit: usize::from(column[7]),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            index: u32_at(&info, 10)?,
            rows: u32_at(&info, 14)?,
            bits: usize::from(u16_at(&info, 6)?),
            width: usize::from(u16_at(&info, 8)?),
            columns,
            heap,
        })
    }

    /// The ID of each row, and where it is in the rows. The order is that
    /// of the IDs.
    pub fn index(&self, db: &mut Database<'_>) -> Result<Vec<(u32, u32)>> {
        let short = db.header.layout == Layout::Ansi;
        // No file has less than a byte for each row, packed or not.
        let most = db.reader.len();
        let mut rows = Vec::new();
        self.heap.records(
            db,
            self.index,
            (4, if short { 2 } else { 4 }),
            &mut |key, data| {
                if rows.len() as u64 >= most {
                    return damaged("a table has more rows than the file has room for");
                }
                let at = if short {
                    u32::from(u16_at(data, 0)?)
                } else {
                    u32_at(data, 0)?
                };
                rows.push((u32_at(key, 0)?, at));
                Ok(())
            },
        )?;
        Ok(rows)
    }

    /// Give each row to `each`, in the order of the index.
    pub fn rows(
        &self,
        db: &mut Database<'_>,
        each: &mut dyn FnMut(&mut Database<'_>, Row<'_>) -> Result<()>,
    ) -> Result<()> {
        let index = self.index(db)?;
        if index.is_empty() {
            return Ok(());
        }
        if self.width == 0 || self.bits > self.width {
            return damaged("the rows of a table have an impossible size");
        }
        // 2.3.4.4: rows do not cross from one block to the next.
        let (blocks, whole) = if self.rows != 0 && self.rows & 0x1f == 0 {
            (Vec::new(), Some(self.heap.bytes(db, self.rows)?))
        } else {
            let node = self.heap.subnode(db, self.rows)?;
            (db.data_blocks(node.data, usize::MAX)?, None)
        };
        let in_block = db.header.layout.block_size() / self.width;
        for (done, (_, number)) in index.into_iter().enumerate() {
            if done % RECORDS == 0 {
                db.reader.check()?;
            }
            let number = number as usize;
            let missing = || damaged("a table has no data for one of its rows");
            let row = |bytes: &[u8], number: usize| {
                let start = number.checked_mul(self.width)?;
                bytes.get(start..start + self.width).map(<[u8]>::to_vec)
            };
            let bytes = match &whole {
                Some(bytes) => row(bytes, number),
                None if in_block == 0 => None,
                None => match blocks.get(number / in_block) {
                    Some(&block) => row(&db.shared(block)?, number % in_block),
                    None => None,
                },
            };
            let Some(bytes) = bytes else {
                return missing();
            };
            each(db, Row { table: self, bytes })?;
        }
        Ok(())
    }
}

impl Row<'_> {
    /// The bytes of a cell and its type.
    fn cell(&self, id: u16) -> Option<(u16, &[u8])> {
        let column = self.table.columns.iter().find(|column| column.id == id)?;
        let bits = self.bytes.get(self.table.bits + column.bit / 8)?;
        if bits & (0x80 >> (column.bit % 8)) == 0 {
            return None;
        }
        let bytes = self.bytes.get(column.at..column.at + column.size)?;
        Some((column.kind, bytes))
    }

    pub fn number(&self, id: u16) -> Option<u32> {
        match self.cell(id)? {
            (LONG, bytes) => u32_at(bytes, 0).ok(),
            _ => None,
        }
    }

    pub fn text(&self, db: &mut Database<'_>, id: u16, page: Page) -> Result<Option<Text>> {
        let (kind, cell) = match self.cell(id) {
            Some((kind @ (TEXT | ANSI), cell)) => (kind, cell),
            _ => return Ok(None),
        };
        let place = self.table.heap.place(db, u32_at(cell, 0)?)?;
        let bytes = place.head(db, SHORT_TEXT)?;
        Ok(Some(match kind {
            TEXT => Text::Known(wide(&bytes)),
            _ => Text::of(&bytes, page),
        }))
    }
}
