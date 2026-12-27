//! The metadata of a thin pool: a tree of the volumes, whose values are the
//! trees with the blocks of each. The layout is checked against what
//! `thin_dump` shows; no source of it was read.
use super::super::super::super::ArchiveError;
use super::super::crc32c;
use super::{Index, Span, bad, le32, le64};

pub(super) const BLOCK: u64 = 4096;
const SECTOR: u64 = 512;
/// No pool has a higher tree.
const DEEPEST: usize = 16;

/// Where the blocks of a thin volume are in the data of its pool.
pub(super) struct Blocks {
    /// The size of a block in bytes.
    pub size: u64,
    /// The number of each block that has data, with its place.
    pub places: Vec<(u64, u64)>,
}

/// Where a block of the metadata is in the image.
type Locate<'a> = &'a dyn Fn(&mut Index<'_>, u64) -> Result<Span, ArchiveError>;

fn read(
    ix: &mut Index<'_>,
    locate: Locate<'_>,
    number: u64,
    mark: u32,
) -> Result<Vec<u8>, ArchiveError> {
    let at = number
        .checked_mul(BLOCK)
        .ok_or_else(|| bad("the metadata of its pool has a wrong block"))?;
    let place = locate(ix, at)?;
    let block = ix.read(place)?;
    if u64::from(crc32c(u32::MAX, &block[4..]) ^ mark) != le32(&block, 0)
        || le64(&block, 8) != number
    {
        return Err(bad("the checksum of the metadata of its pool is wrong"));
    }
    Ok(block)
}

/// The blocks of the volume `device`.
pub(super) fn blocks(
    ix: &mut Index<'_>,
    locate: Locate<'_>,
    device: u64,
) -> Result<Blocks, ArchiveError> {
    const MARK: u32 = 160_774;
    const MAGIC: u64 = 27_022_010;
    let head = read(ix, locate, 0, MARK)?;
    let size = le32(&head, 336) * SECTOR;
    if le64(&head, 32) != MAGIC || !(64 << 10..=1 << 30).contains(&size) {
        return Err(bad("the metadata of its pool has a wrong header"));
    }
    if le32(&head, 40) > 2 {
        return Err(ArchiveError::Unsupported(
            "The metadata of its pool has a version that ArcForge does not know.".into(),
        ));
    }
    let mut roots = Vec::new();
    walk(ix, locate, le64(&head, 320), 0, &mut roots)?;
    let root = roots.iter().find(|(id, _)| *id == device);
    let (_, root) = root.ok_or_else(|| bad("its pool does not know the volume"))?;
    let mut places = Vec::new();
    walk(ix, locate, *root, 0, &mut places)?;
    for (_, place) in &mut places {
        // The low bits have the time of the last snapshot.
        *place >>= 24;
    }
    Ok(Blocks { size, places })
}

/// Collect the leaves of the tree at `number` in the order of their keys.
fn walk(
    ix: &mut Index<'_>,
    locate: Locate<'_>,
    number: u64,
    depth: usize,
    found: &mut Vec<(u64, u64)>,
) -> Result<(), ArchiveError> {
    const MARK: u32 = 121_107;
    const INNER: u64 = 1;
    const HEADER: usize = 32;
    let wrong = || bad("the metadata of its pool has a wrong node");
    if depth > DEEPEST {
        return Err(wrong());
    }
    let node = read(ix, locate, number, MARK)?;
    let (count, room) = (le32(&node, 16) as usize, le32(&node, 20) as usize);
    let values = HEADER + room.saturating_mul(8);
    if count > room || le32(&node, 24) != 8 || values + room * 8 > node.len() {
        return Err(wrong());
    }
    let is_inner = le32(&node, 4) & INNER != 0;
    ix.retain(2 * 16 * count as u64)?;
    for n in 0..count {
        let (key, value) = (le64(&node, HEADER + n * 8), le64(&node, values + n * 8));
        if is_inner {
            walk(ix, locate, value, depth + 1, found)?;
        } else if found.last().is_some_and(|(last, _)| *last >= key) {
            return Err(wrong());
        } else {
            found.push((key, value));
        }
    }
    Ok(())
}
