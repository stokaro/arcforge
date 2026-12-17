//! APFS B-trees: object maps with fixed-size records and file-system trees
//! with variable-size ones. Every node is read once, from the root down, and
//! the counts the root keeps must match what was found.
use super::super::super::index::{Index, Span, bad, le16, le32, le64};
use super::{BTREE, BTREE_NODE, Container};
use crate::archive::ArchiveError;
use std::collections::HashSet;

const ROOT: u64 = 0x1;
const LEAF: u64 = 0x2;
const FIXED: u64 = 0x4;
const KNOWN: u64 = 0x1 | 0x2 | 0x4 | 0x8000;
/// `btree_info_t` at the end of a root node.
const INFO: usize = 40;
const DATA: usize = 56;

type Visit<'a> = dyn FnMut(&mut Index<'_>, &[u8], &[u8], Span) -> Result<(), ArchiveError> + 'a;

/// Visit the key, value and value's image span of every leaf record of the
/// tree whose root object is `root`, in key order. `locate` turns a child's
/// object ID into a physical block; in a physical tree they are the same.
pub(super) fn walk(
    ix: &mut Index<'_>,
    c: &Container,
    root: u64,
    subtype: u64,
    locate: &dyn Fn(u64) -> Result<u64, ArchiveError>,
    physical: bool,
    visit: &mut Visit<'_>,
) -> Result<(), ArchiveError> {
    let block = c.block as usize;
    let mut seen = HashSet::new();
    let (mut records, mut nodes) = (0u64, 0u64);
    let mut info = None;
    // Object ID, the level it must have, or none at the root.
    let mut stack = vec![(root, None::<u64>)];
    while let Some((oid, level)) = stack.pop() {
        ix.check()?;
        let addr = locate(oid)?;
        if !seen.insert(addr) || seen.len() as u64 > c.blocks {
            return Err(bad("APFS B-tree node reached twice"));
        }
        let is_root = level.is_none();
        let kind = if is_root { BTREE } else { BTREE_NODE };
        let (node, span) = c.object(ix, addr, kind, subtype)?;
        if le64(&node, 8) != if physical { addr } else { oid } {
            return Err(bad("APFS B-tree node with the wrong object ID"));
        }
        nodes += 1;
        let flags = le16(&node, 32);
        let height = le16(&node, 34);
        let count = le32(&node, 36) as usize;
        if flags & !KNOWN != 0
            || (flags & ROOT != 0) != is_root
            || (flags & LEAF != 0) != (height == 0)
            || level.is_some_and(|level| level != height)
        {
            return Err(bad("APFS B-tree node with the wrong flags or level"));
        }
        if is_root {
            let i = &node[block - INFO..];
            if le32(i, 4) != c.block {
                return Err(bad("APFS B-tree node size is not the block size"));
            }
            info = Some((
                le32(i, 8) as usize,
                le32(i, 12) as usize,
                le64(i, 24),
                le64(i, 32),
            ));
        }
        let (key_size, value_size, _, _) = info.expect("root read first");
        let fixed = flags & FIXED != 0;
        let toc = DATA + le16(&node, 40) as usize;
        let keys = toc + le16(&node, 42) as usize;
        let end = if is_root { block - INFO } else { block };
        let width = if fixed { 4 } else { 8 };
        if keys > end || count * width > keys - toc {
            return Err(bad("APFS B-tree table outside its node"));
        }
        let mut children = Vec::new();
        for entry in node[toc..toc + count * width].chunks_exact(width) {
            let (k, klen, v, vlen) = if fixed {
                let vlen = if height == 0 { value_size } else { 8 };
                (
                    le16(entry, 0) as usize,
                    key_size,
                    le16(entry, 2) as usize,
                    vlen,
                )
            } else {
                let e = |i| le16(entry, i) as usize;
                (e(0), e(2), e(4), e(6))
            };
            let key = keys
                .checked_add(k)
                .and_then(|at| node.get(at..at.checked_add(klen)?))
                .filter(|_| keys + k + klen <= end)
                .ok_or_else(|| bad("APFS B-tree key outside its node"))?;
            let at = end
                .checked_sub(v)
                .filter(|&at| at >= keys && at + vlen <= end && v != 0xffff)
                .ok_or_else(|| bad("APFS B-tree value outside its node"))?;
            let value = &node[at..at + vlen];
            if height == 0 {
                records += 1;
                visit(ix, key, value, span.part(at as u64, vlen as u64)?)?;
            } else {
                if vlen < 8 {
                    return Err(bad("short APFS B-tree index value"));
                }
                children.push(le64(value, 0));
            }
        }
        let below = height.checked_sub(1);
        stack.extend(children.into_iter().rev().map(|child| (child, below)));
    }
    let (_, _, keys, count) = info.expect("root read");
    if keys != records || count != nodes {
        return Err(bad("APFS B-tree counts disagree with its nodes"));
    }
    Ok(())
}
