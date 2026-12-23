//! The catalog of the volume, a B-tree in fixed nodes. Only the start of
//! each node stays in memory, and a node is written when somebody reads it.
//!
//! See Apple's Technical Note TN1150, "HFS Plus Volume Format".

use crate::archive::{ArchiveError, CancellationToken};

use super::Rows;

pub(super) const NODE: usize = 8192;
/// Descriptor, header record and user record before the map.
const MAP_START: usize = 14 + 106 + 128;
const HEADER_MAP: usize = NODE - MAP_START - 8;
/// A map node holds one record of whole 32-bit words.
const NODE_MAP: usize = NODE - 14 - 6;

const LEAF: i8 = -1;
const INDEX: i8 = 0;
const HEADER: i8 = 1;
const MAP: i8 = 2;

/// Sorted by folder number, then name. A folder's own thread has no name
/// and comes before its children.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Record {
    /// What a parent says about its child.
    Entry(u32),
    /// Where a child finds its parent and name.
    Thread(u32),
}

/// A place in the sequence of all records.
#[derive(Clone, Copy)]
struct Cursor {
    row: u32,
    step: u32,
}

impl Cursor {
    fn next(mut self, rows: &Rows) -> Option<(Record, Self)> {
        loop {
            // The root is the only child of a folder that does not exist.
            let steps = if self.row == 0 { 1 } else { 0 };
            let record = match self.step {
                0 if self.row == 0 => Some(Record::Entry(0)),
                step if step == steps => Some(Record::Thread(self.row)),
                step => rows
                    .children(self.row)
                    .get((step - steps - 1) as usize)
                    .map(|&child| Record::Entry(child)),
            };
            if let Some(record) = record {
                self.step += 1;
                return Some((record, self));
            }
            self.row = rows.after(self.row)?;
            self.step = 0;
        }
    }
}

pub(super) struct Catalog {
    /// The first record of every leaf.
    leaves: Vec<Cursor>,
    /// For each level above, the first child of every node, counted from the
    /// start of the level below.
    levels: Vec<Vec<u32>>,
    records: u32,
    maps: u32,
}

/// Splits items into nodes and reports where each node starts.
struct Fill {
    used: usize,
    records: usize,
}

impl Fill {
    fn new() -> Self {
        Self {
            used: NODE,
            records: 0,
        }
    }

    /// Whether a record of this size starts a new node.
    fn starts(&mut self, size: usize) -> bool {
        // One offset for each record and one for the free space.
        let fits = self.used + size + 2 * (self.records + 2) <= NODE;
        if fits {
            self.used += size;
            self.records += 1;
        } else {
            self.used = 14 + size;
            self.records = 1;
        }
        !fits
    }
}

impl Catalog {
    pub(super) fn new(rows: &Rows, cancel: &CancellationToken) -> Result<Self, ArchiveError> {
        let mut leaves = Vec::new();
        let mut records = 0_u32;
        let mut fill = Fill::new();
        let mut at = Cursor { row: 0, step: 0 };
        while let Some((record, next)) = at.next(rows) {
            if records.is_multiple_of(4096) {
                cancel.check()?;
            }
            if fill.starts(rows.size_of(record)) {
                leaves.push(at);
            }
            records += 1;
            at = next;
        }
        let mut catalog = Self {
            leaves,
            levels: Vec::new(),
            records,
            maps: 0,
        };
        loop {
            let level = catalog.levels.len();
            let below = catalog.nodes_in(level);
            if below == 1 {
                break;
            }
            cancel.check()?;
            let mut fill = Fill::new();
            let starts = (0..below)
                .filter(|&node| {
                    let (_, name) = rows.key(catalog.first_record(rows, level, node));
                    fill.starts(8 + 2 * name.len() + 4)
                })
                .collect();
            catalog.levels.push(starts);
        }
        // The map has a bit for every node, the map's own nodes included.
        while catalog.used_nodes() as usize > 8 * (HEADER_MAP + catalog.maps as usize * NODE_MAP) {
            catalog.maps += 1;
        }
        Ok(catalog)
    }

    /// Nodes of one level. The leaves are level 0.
    fn nodes_in(&self, level: usize) -> u32 {
        match level {
            0 => self.leaves.len() as u32,
            level => self.levels[level - 1].len() as u32,
        }
    }

    pub(super) fn used_nodes(&self) -> u32 {
        1 + self.maps
            + (0..=self.levels.len())
                .map(|level| self.nodes_in(level))
                .sum::<u32>()
    }

    /// The number of a level's first node.
    fn base(&self, level: usize) -> u32 {
        1 + self.maps + (0..level).map(|level| self.nodes_in(level)).sum::<u32>()
    }

    fn first_record(&self, rows: &Rows, level: usize, node: u32) -> Record {
        let leaf = (0..level)
            .rev()
            .fold(node, |node, below| self.levels[below][node as usize]);
        match self.leaves[leaf as usize].next(rows) {
            Some((record, _)) => record,
            None => unreachable!("a leaf starts with a record"),
        }
    }

    /// Write one node. `nodes` is the size of the whole file, whose last
    /// ones can be unused.
    pub(super) fn node(&self, rows: &Rows, number: u32, nodes: u32) -> Vec<u8> {
        if number == 0 {
            return self.header(nodes);
        }
        if number <= self.maps {
            return self.map(number);
        }
        for level in 0..=self.levels.len() {
            let base = self.base(level);
            let count = self.nodes_in(level);
            if number >= base + count {
                continue;
            }
            let at = number - base;
            let kind = if level == 0 { LEAF } else { INDEX };
            let mut node = Node::new(kind, level as u8 + 1);
            node.link(
                if at + 1 < count { number + 1 } else { 0 },
                if at > 0 { number - 1 } else { 0 },
            );
            if level == 0 {
                let end = self.leaves.get(at as usize + 1);
                let mut cursor = self.leaves[at as usize];
                while let Some((record, next)) = cursor.next(rows) {
                    if end.is_some_and(|end| (end.row, end.step) == (cursor.row, cursor.step)) {
                        break;
                    }
                    node.record(|out| rows.write(record, out));
                    cursor = next;
                }
            } else {
                let starts = &self.levels[level - 1];
                let end = starts.get(at as usize + 1).copied();
                for child in starts[at as usize]..end.unwrap_or(self.nodes_in(level - 1)) {
                    let first = self.first_record(rows, level - 1, child);
                    node.record(|out| {
                        rows.write_key(first, out);
                        out.extend((self.base(level - 1) + child).to_be_bytes());
                    });
                }
            }
            return node.finish(NODE);
        }
        vec![0; NODE]
    }

    fn header(&self, nodes: u32) -> Vec<u8> {
        let depth = self.levels.len();
        let leaves = self.base(0);
        header_node(&Header {
            size: NODE,
            depth: depth as u16 + 1,
            root: self.base(depth),
            records: self.records,
            first: leaves,
            last: leaves + self.nodes_in(0) - 1,
            longest_key: 516,
            nodes,
            used: self.used_nodes(),
            // Names compare by their exact units.
            compare: 0xbc,
            attributes: 0b110,
            next: u32::from(self.maps > 0),
        })
    }

    fn map(&self, number: u32) -> Vec<u8> {
        let mut node = Node::new(MAP, 0);
        node.link(if number < self.maps { number + 1 } else { 0 }, 0);
        let before = 8 * (HEADER_MAP + (number as usize - 1) * NODE_MAP);
        let used = (self.used_nodes() as usize).saturating_sub(before);
        node.record(|out| out.extend(bits(used, NODE_MAP)));
        node.finish(NODE)
    }
}

/// The first `set` bits of a map, starting with the highest bit of a byte.
pub(super) fn bits(set: usize, bytes: usize) -> impl Iterator<Item = u8> {
    (0..bytes).map(move |at| match set.saturating_sub(8 * at) {
        0 => 0,
        left @ 1..8 => 0xff << (8 - left),
        _ => 0xff,
    })
}

struct Header {
    size: usize,
    depth: u16,
    root: u32,
    records: u32,
    first: u32,
    last: u32,
    longest_key: u16,
    nodes: u32,
    used: u32,
    compare: u8,
    attributes: u32,
    next: u32,
}

fn header_node(header: &Header) -> Vec<u8> {
    let mut node = Node::new(HEADER, 0);
    node.link(header.next, 0);
    node.record(|out| {
        out.extend(header.depth.to_be_bytes());
        for value in [header.root, header.records, header.first, header.last] {
            out.extend(value.to_be_bytes());
        }
        out.extend((header.size as u16).to_be_bytes());
        out.extend(header.longest_key.to_be_bytes());
        out.extend(header.nodes.to_be_bytes());
        out.extend((header.nodes - header.used).to_be_bytes());
        out.extend([0; 2]);
        out.extend((header.size as u32).to_be_bytes());
        out.extend([0, header.compare]);
        out.extend(header.attributes.to_be_bytes());
        out.extend([0; 64]);
    });
    node.record(|out| out.extend([0; 128]));
    node.record(|out| out.extend(bits(header.used as usize, header.size - MAP_START - 8)));
    node.finish(header.size)
}

/// The tree for files in more than eight pieces. There are none.
pub(super) fn empty_tree(size: usize, nodes: u32) -> Vec<u8> {
    header_node(&Header {
        size,
        depth: 0,
        root: 0,
        records: 0,
        first: 0,
        last: 0,
        longest_key: 10,
        nodes,
        used: 1,
        compare: 0,
        attributes: 0b10,
        next: 0,
    })
}

struct Node {
    bytes: Vec<u8>,
    offsets: Vec<u16>,
}

impl Node {
    fn new(kind: i8, height: u8) -> Self {
        let mut bytes = vec![0; 14];
        bytes[8] = kind as u8;
        bytes[9] = height;
        Self {
            bytes,
            offsets: Vec::new(),
        }
    }

    fn link(&mut self, next: u32, previous: u32) {
        self.bytes[..4].copy_from_slice(&next.to_be_bytes());
        self.bytes[4..8].copy_from_slice(&previous.to_be_bytes());
    }

    fn record(&mut self, write: impl FnOnce(&mut Vec<u8>)) {
        self.offsets.push(self.bytes.len() as u16);
        write(&mut self.bytes);
    }

    fn finish(mut self, size: usize) -> Vec<u8> {
        self.bytes[10..12].copy_from_slice(&(self.offsets.len() as u16).to_be_bytes());
        self.offsets.push(self.bytes.len() as u16);
        self.bytes.resize(size, 0);
        for (at, offset) in self.offsets.iter().enumerate() {
            let end = size - 2 * at;
            self.bytes[end - 2..end].copy_from_slice(&offset.to_be_bytes());
        }
        self.bytes
    }
}
