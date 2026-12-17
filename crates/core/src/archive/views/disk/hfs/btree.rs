//! HFS and HFS+ B-trees: only the header node and the chain of leaf nodes
//! are read. Every leaf is visited once, the chain must link back, and the
//! records it yields must add up to the count in the header. HFS keys
//! start with a one-byte length, HFS+ keys with a two-byte one.
use super::super::super::index::{Index, bad};
use super::super::{be16, be32};
use super::Fork;
use crate::archive::ArchiveError;

pub(super) struct Tree {
    /// "HFS" or "HFS+", for messages.
    name: &'static str,
    classic: bool,
    fork: Fork,
    node: u64,
    nodes: u64,
    first: u64,
    records: u64,
    /// 0xcf: case-insensitive name order; 0xbc: binary (HFSX).
    pub compare: u8,
}

impl Tree {
    /// `classic` for an HFS tree, with 512-byte nodes and short keys.
    pub fn open(ix: &mut Index<'_>, fork: Fork, classic: bool) -> Result<Self, ArchiveError> {
        let name = if classic { "HFS" } else { "HFS+" };
        let head = fork.read(ix, 0, 512.min(fork.size))?;
        if head.len() < 106 || head[8] != 1 || be16(&head, 10) != 3 {
            return Err(bad(&format!("invalid {name} B-tree header node")));
        }
        let node = be16(&head, 32);
        let nodes = be32(&head, 36);
        if !node.is_power_of_two()
            || !(512..=32768).contains(&node)
            || nodes == 0
            || nodes.checked_mul(node).is_none_or(|n| n > fork.size)
            // HFS+ keys have two-byte lengths, and HFS nodes are 512 bytes.
            || (be32(&head, 52) & 2 == 0) != classic
            || (classic && node != 512)
        {
            return Err(bad(&format!("invalid {name} B-tree size")));
        }
        let (first, last, records) = (be32(&head, 24), be32(&head, 28), be32(&head, 20));
        if (records == 0) != (first == 0) || (first == 0) != (last == 0) {
            return Err(bad(&format!("invalid {name} B-tree leaf range")));
        }
        Ok(Self {
            name,
            classic,
            fork,
            node,
            nodes,
            first,
            records,
            compare: head[51],
        })
    }

    pub fn fork(&self) -> &Fork {
        &self.fork
    }

    /// Visit each leaf record's key, data and the offset of its data in
    /// the tree's fork, in tree order.
    pub fn leaves(
        &self,
        ix: &mut Index<'_>,
        mut visit: impl FnMut(&mut Index<'_>, &[u8], &[u8], u64) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        let name = self.name;
        let fail = |what: &str| bad(&format!("{name} B-tree {what}"));
        let mut seen = vec![0u8; self.nodes.div_ceil(8) as usize];
        ix.with_scratch(seen.len() as u64 + self.node, |ix| {
            let (mut at, mut previous, mut count) = (self.first, 0, 0u64);
            while at != 0 {
                ix.check()?;
                let bit = 1 << (at % 8);
                if at >= self.nodes || seen[(at / 8) as usize] & bit != 0 {
                    return Err(fail("leaf chain loops or leaves the tree"));
                }
                seen[(at / 8) as usize] |= bit;
                let n = self.fork.read(ix, at * self.node, self.node)?;
                if n[8] != 0xff || n[9] != 1 || be32(&n, 4) != previous {
                    return Err(fail("has an invalid leaf node"));
                }
                let used = be16(&n, 10) as usize;
                let size = n.len();
                let offset = |i: usize| be16(&n, size - 2 * (i + 1)) as usize;
                if 2 * (used + 1) > size - 14 {
                    return Err(fail("has too many records in a node"));
                }
                for i in 0..used {
                    let (start, end) = (offset(i), offset(i + 1));
                    if start < 14 || end <= start || end > size - 2 * (used + 1) {
                        return Err(fail("has an invalid record offset"));
                    }
                    let record = &n[start..end];
                    // The key length, then the key, then the data from an
                    // even offset.
                    let width = if self.classic { 1 } else { 2 };
                    if record.len() < width {
                        return Err(fail("has an invalid key length"));
                    }
                    let key = if self.classic {
                        usize::from(record[0])
                    } else {
                        be16(record, 0) as usize
                    };
                    let data = (width + key + 1) & !1;
                    if data > record.len() {
                        return Err(fail("has an invalid key length"));
                    }
                    let place = at * self.node + (start + data) as u64;
                    visit(ix, &record[width..width + key], &record[data..], place)?;
                }
                count += used as u64;
                previous = at;
                at = be32(&n, 0);
            }
            if count != self.records {
                return Err(fail("leaf records disagree with its header"));
            }
            Ok(())
        })
    }
}
