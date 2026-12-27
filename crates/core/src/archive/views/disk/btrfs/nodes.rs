//! The trees of a volume. Each node has a checksum, its own address and the
//! number of the transaction that wrote it, so a wrong or an old one is seen,
//! and another copy is used.
use super::super::super::index::{Index, Span, bad, le32, le64};
use super::map::Map;
use super::sums::Kind;
use super::{ArchiveError, ReadSource};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// The object, the type of the item and a number that depends on the type.
pub(super) type Key = (u64, u8, u64);

const HEADER: usize = 0x65;
const POINTER: usize = 33;
const ITEM: usize = 25;
const DEEPEST: u8 = 7;

/// Where the bytes of a node come from.
pub(super) trait Input {
    /// Whether the operation goes on.
    fn check(&self) -> Result<(), ArchiveError>;
    fn bytes(&mut self, place: Span) -> Result<Vec<u8>, ArchiveError>;
}

impl Input for Index<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        Index::check(self)
    }
    fn bytes(&mut self, place: Span) -> Result<Vec<u8>, ArchiveError> {
        self.read(place)
    }
}

/// The image, after it was opened.
pub(super) struct Stream<'a> {
    pub source: &'a dyn ReadSource,
    pub charged: &'a mut u64,
}

impl Stream<'_> {
    pub fn fill(&mut self, at: u64, bytes: &mut [u8]) -> Result<(), ArchiveError> {
        let mut done = 0;
        while done < bytes.len() {
            let place = at + done as u64;
            match self
                .source
                .read_counted(place, &mut bytes[done..], self.charged)?
            {
                0 => return Err(bad("a part of it is past the end of the image")),
                n => done += n,
            }
        }
        Ok(())
    }
}

impl Input for Stream<'_> {
    /// The copy checks it between two parts.
    fn check(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
    fn bytes(&mut self, place: Span) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = vec![0; place.len as usize];
        self.fill(place.at, &mut bytes)?;
        Ok(bytes)
    }
}

/// What a parent says about a node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Root {
    pub at: u64,
    pub level: u8,
    pub generation: u64,
}

fn key(bytes: &[u8]) -> Key {
    (le64(bytes, 0), bytes[8], le64(bytes, 9))
}

/// The key that the item of a folder has for what it names.
pub(super) fn location(bytes: &[u8]) -> Key {
    key(bytes)
}

#[derive(Debug)]
pub(super) struct Node {
    level: u8,
    count: usize,
    /// Its offset in the image.
    place: u64,
    bytes: Vec<u8>,
}

impl Node {
    fn width(&self) -> usize {
        if self.level == 0 { ITEM } else { POINTER }
    }

    fn record(&self, n: usize) -> &[u8] {
        &self.bytes[HEADER + n * self.width()..][..self.width()]
    }

    fn key(&self, n: usize) -> Key {
        key(self.record(n))
    }

    /// How many keys are before `key`, or are the same when `with` is set.
    fn before(&self, key: Key, with: bool) -> usize {
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = low.midpoint(high);
            let other = self.key(middle);
            if other < key || with && other == key {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }

    fn child(&self, n: usize) -> Root {
        let record = self.record(n);
        Root {
            at: le64(record, 17),
            level: self.level - 1,
            generation: le64(record, 25),
        }
    }

    fn data(&self, n: usize) -> Range<usize> {
        let record = self.record(n);
        let start = HEADER + le32(record, 17) as usize;
        start..start + le32(record, 21) as usize
    }

    /// Check what the records of the node say about its parts.
    fn is_sound(&self) -> bool {
        let room = self.bytes.len() - HEADER;
        if self.count > room / self.width() || self.level > 0 && self.count == 0 {
            return false;
        }
        let ends = (0..self.count).all(|n| {
            let record = self.record(n);
            self.level > 0
                || le32(record, 17) >= (self.count * ITEM) as u64
                    && le32(record, 17) + le32(record, 21) <= room as u64
        });
        ends && (1..self.count).all(|n| self.key(n - 1) < self.key(n))
    }
}

/// How the nodes of a volume are checked.
#[derive(Debug)]
pub(super) struct Form {
    pub size: u64,
    pub sector: u64,
    pub uuid: [u8; 16],
    pub sums: Kind,
}

/// The nodes that were read last.
#[derive(Debug)]
pub(super) struct Cache {
    nodes: HashMap<u64, (u64, Arc<Node>)>,
    most: usize,
    clock: u64,
}

impl Cache {
    pub fn new(memory: u64, form: &Form) -> Self {
        Self {
            nodes: HashMap::new(),
            most: (memory / form.size).max(4) as usize,
            clock: 0,
        }
    }

    fn get(&mut self, root: Root) -> Option<Arc<Node>> {
        self.clock += 1;
        let (used, node) = self.nodes.get_mut(&root.at)?;
        *used = self.clock;
        Some(Arc::clone(node))
    }

    fn put(&mut self, at: u64, node: &Arc<Node>) {
        if self.nodes.len() >= self.most {
            // Drop the older half.
            let mut times: Vec<u64> = self.nodes.values().map(|(used, _)| *used).collect();
            let middle = times.len() / 2;
            let limit = *times.select_nth_unstable(middle).1;
            self.nodes.retain(|_, (used, _)| *used > limit);
        }
        self.nodes.insert(at, (self.clock, Arc::clone(node)));
    }
}

/// What is wrong with one part of a tree, or what ends the whole operation.
pub(super) type Found<T> = Result<Result<T, ArchiveError>, ArchiveError>;

pub(super) fn soft<T>(result: Result<T, ArchiveError>) -> Found<T> {
    match result {
        Err(error @ (ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))) => {
            Ok(Err(error))
        }
        Err(error) => Err(error),
        Ok(value) => Ok(Ok(value)),
    }
}

/// Reads the trees of one volume.
pub(super) struct Trees<'a, I> {
    pub map: &'a Map,
    pub form: &'a Form,
    pub cache: &'a mut Cache,
    pub input: &'a mut I,
}

/// A leaf, and the first key behind it.
struct Leaf {
    node: Result<Arc<Node>, ArchiveError>,
    after: Option<Key>,
}

impl<I: Input> Trees<'_, I> {
    fn node(&mut self, root: Root) -> Result<Arc<Node>, ArchiveError> {
        if let Some(node) = self.cache.get(root)
            && node.level == root.level
        {
            return Ok(node);
        }
        let place = self.map.locate(root.at)?;
        let size = self.form.size;
        let mut problem = place.missing();
        for at in &place.copies {
            if place.len < size {
                problem = bad("a node of a tree is not in one piece");
                break;
            }
            let bytes = self.input.bytes(Span { at: *at, len: size })?;
            match self.checked(root, *at, bytes) {
                Ok(node) => {
                    let node = Arc::new(node);
                    self.cache.put(root.at, &node);
                    return Ok(node);
                }
                Err(reason) => problem = bad(reason),
            }
        }
        Err(problem)
    }

    fn checked(&self, root: Root, place: u64, bytes: Vec<u8>) -> Result<Node, &'static str> {
        if !self.form.sums.matches(&bytes[32..], &bytes[..32]) {
            return Err("the checksum of a node of a tree is wrong");
        }
        if le64(&bytes, 0x30) != root.at || bytes[0x20..0x30] != self.form.uuid {
            return Err("a node of a tree belongs to something else");
        }
        if le64(&bytes, 0x50) != root.generation || bytes[0x64] != root.level {
            return Err("a node of a tree is not the newest one");
        }
        let node = Node {
            level: root.level,
            count: le32(&bytes, 0x60) as usize,
            place,
            bytes,
        };
        if !node.is_sound() {
            return Err("a node of a tree has wrong records");
        }
        Ok(node)
    }

    /// The leaf that has `key`, or the place for it.
    fn leaf(&mut self, root: Root, key: Key) -> Result<Leaf, ArchiveError> {
        self.input.check()?;
        let (mut place, mut first, mut after) = (root, None, None);
        if root.level > DEEPEST {
            let node = Err(bad("a tree of the volume is too deep"));
            return Ok(Leaf { node, after });
        }
        loop {
            let node = match soft(self.node(place))? {
                Ok(node) => node,
                Err(error) => {
                    let node = Err(error);
                    return Ok(Leaf { node, after });
                }
            };
            // So no part of a tree is read twice, whatever it says.
            let is_inside = first.is_none_or(|key| node.count > 0 && node.key(0) == key)
                && after.is_none_or(|key| node.count == 0 || node.key(node.count - 1) < key);
            if !is_inside {
                let node = Err(bad("a node of a tree has keys of another one"));
                return Ok(Leaf { node, after });
            }
            if node.level == 0 {
                let node = Ok(node);
                return Ok(Leaf { node, after });
            }
            let n = node.before(key, true).saturating_sub(1);
            if n + 1 < node.count {
                after = Some(node.key(n + 1));
            }
            first = Some(node.key(n));
            place = node.child(n);
        }
    }

    /// The last item whose key is not behind `key`.
    pub fn last(&mut self, root: Root, key: Key) -> Result<Option<Item>, ArchiveError> {
        let node = self.leaf(root, key)?.node?;
        let n = node.before(key, true).checked_sub(1);
        Ok(n.map(|n| Item::new(&node, n)))
    }
}

/// An item of a leaf.
pub(super) struct Item {
    pub key: Key,
    node: Arc<Node>,
    data: Range<usize>,
}

impl Item {
    fn new(node: &Arc<Node>, n: usize) -> Self {
        Self {
            key: node.key(n),
            data: node.data(n),
            node: Arc::clone(node),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.node.bytes[self.data.clone()]
    }

    /// Where its bytes are in the image.
    pub fn place(&self) -> u64 {
        self.node.place + self.data.start as u64
    }
}

/// Goes through the items from one key to another.
pub(super) struct Items {
    root: Root,
    next: Option<Key>,
    last: Key,
    leaf: Option<(Arc<Node>, usize)>,
}

impl Items {
    pub fn new(root: Root, first: Key, last: Key) -> Self {
        Self {
            root,
            next: Some(first),
            last,
            leaf: None,
        }
    }

    /// The next item. A part of the tree that cannot be read is an error, and
    /// the item after it follows.
    pub fn next<I: Input>(&mut self, trees: &mut Trees<'_, I>) -> Found<Option<Item>> {
        loop {
            if let Some((node, n)) = &mut self.leaf {
                if *n < node.count {
                    let item = Item::new(node, *n);
                    *n += 1;
                    return Ok(Ok((item.key <= self.last).then_some(item)));
                }
                self.leaf = None;
            }
            let Some(from) = self.next.take().filter(|key| *key <= self.last) else {
                return Ok(Ok(None));
            };
            let leaf = trees.leaf(self.root, from)?;
            self.next = leaf.after;
            match leaf.node {
                Ok(node) => {
                    let n = node.before(from, false);
                    self.leaf = Some((node, n));
                }
                Err(error) => return Ok(Err(error)),
            }
        }
    }
}
