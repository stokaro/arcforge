//! Method 3: one Huffman code for the whole fork. Its tree comes first, each
//! branch before its two sides, and the highest bit of a byte is first.
use super::fork::{HighBits, Io, Stop};

/// A tree of all 256 bytes has 255 branches.
const MAX_BRANCHES: usize = 255;
pub(super) const WORKSPACE: u64 = 8 * (2 * MAX_BRANCHES as u64 + 1);

#[derive(Clone, Copy)]
enum Node {
    Leaf(u8),
    /// The nodes for a bit of 0 and of 1. Both come after the branch.
    Branch([u16; 2]),
}

fn read_tree(io: &mut Io<'_, '_>, bits: &mut HighBits) -> Result<Vec<Node>, Stop> {
    let mut nodes = Vec::with_capacity(2 * MAX_BRANCHES + 1);
    // The branches whose first side is not complete, the innermost last.
    let mut open = Vec::new();
    let mut branches = 0;
    loop {
        let next = nodes.len() as u16 + 1;
        if bits.read(io, 1)? == 0 {
            if branches == MAX_BRANCHES {
                return Err(Stop::Damaged("its tree has more than 256 leaves"));
            }
            branches += 1;
            open.push(nodes.len());
            nodes.push(Node::Branch([next, 0]));
            continue;
        }
        nodes.push(Node::Leaf(bits.read(io, 8)? as u8));
        // A leaf ends the first side of a branch, or the whole tree.
        let Some(branch) = open.pop() else {
            return Ok(nodes);
        };
        if let Node::Branch(sides) = &mut nodes[branch] {
            sides[1] = next;
        }
    }
}

pub(super) fn decode(io: &mut Io<'_, '_>) -> Result<(), Stop> {
    let mut bits = HighBits::default();
    let nodes = read_tree(io, &mut bits)?;
    if let Node::Leaf(byte) = nodes[0] {
        // A tree of one leaf has codes of no bits.
        return io.run(byte, io.left());
    }
    while io.left() > 0 {
        let mut node = nodes[0];
        loop {
            match node {
                Node::Leaf(byte) => break io.put(byte)?,
                Node::Branch(sides) => {
                    node = nodes[usize::from(sides[bits.read(io, 1)? as usize])];
                }
            }
        }
    }
    Ok(())
}
